//! Whether a result is only good for the worktree where it was made, by what its sources say.
//!
//! Code can have its own directory inside, through `env!`. rustc says which variables a crate asked for, so
//! we know when that may have happened. Most crates that ask for one only do it to include a file, and
//! nothing of the directory is left in what comes out.

/// Whether a text of Rust mentions a variable for anything else than including a file.
pub(crate) fn uses_value(source: &str, variable: &str) -> bool {
    let mention = format!("\"{variable}\"");
    source.match_indices(&mention).any(|(at, _)| {
        let before: String = source[..at].split_whitespace().collect();
        let including = ["include!", "include_bytes!", "include_str!"]
            .iter()
            .find_map(|include| before.strip_suffix("(concat!(env!(")?.strip_suffix(include));
        // `not_include!` would be something else.
        including.is_none_or(|it| it.ends_with(|it: char| it.is_alphanumeric() || it == '_'))
    })
}

/// How a source tells the assembler to read another file, in small letters. LLVM takes capitals too.
pub(crate) const READ_BY_THE_ASSEMBLER: [&str; 2] = [".incbin", ".include"];

/// Whether a source may have the assembler read another file, with `global_asm!` and the like. rustc does not say
/// which, because it does not know either.
pub(crate) fn assembles_files(source: &str) -> bool {
    let source = source.to_ascii_lowercase();
    READ_BY_THE_ASSEMBLER.iter().any(|directive| {
        // In Rust there can be a method with one of these names, but not with a text after it. What comes after a `\`
        // can be a quote, a tab, or the name of a parameter of a macro of the assembler.
        source
            .match_indices(directive)
            .any(|(at, _)| source[at + directive.len()..].trim_start().starts_with(['"', '\\', '#']))
    })
}

/// Whether a source may name a library as its file is called, with `#[link]`. For the linker of GNU a colon before the
/// name is enough. Then it can end in any way, and among the libraries of a folder we do not count one that does not
/// end like the others. If a macro fills something in, nobody knows what.
pub(crate) fn names_any_file(source: &str) -> bool {
    let has_colon = |after: &str| {
        let value = after.trim_start().strip_prefix('=').unwrap_or_default();
        value.trim_start().trim_start_matches(['r', '#']).starts_with("\":")
    };
    // Not `unlink(`, nor a method.
    let is_another = |it: char| it.is_alphanumeric() || it == '_' || it == '.';
    let mut links = source
        .match_indices("link")
        .filter(|(at, _)| !source[..*at].ends_with(is_another))
        .filter_map(|(at, link)| source[at + link.len()..].trim_start().strip_prefix('('))
        .map(until_it_closes);
    source.contains("+verbatim") || links.any(|it| it.contains('$') || it.split("name").skip(1).any(has_colon))
}

/// What there is after a parenthesis until the one that closes it.
fn until_it_closes(after: &str) -> &str {
    let mut open = 1;
    let end = after.find(|it| {
        open += i32::from(it == '(') - i32::from(it == ')');
        open == 0
    });
    &after[..end.unwrap_or(after.len())]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_assembler_can_read_files_too() {
        for source in [
            r#"global_asm!(".incbin \"leaf/blob.bin\"");"#,
            r##"global_asm!(r#".include "macros.s""#);"##,
            "// start.s\n\t.incbin\t\"kernel.img\"\n",
            r#"global_asm!("\t.incbin\t\"kernel.img\"\n");"#,
            r#"global_asm!(".macro bring name:vararg", ".incbin \\name", ".endm");"#,
            "// start.s\n\t.IncBin\t\"kernel.img\"\n",
        ] {
            assert!(assembles_files(source), "{source}");
        }
        for source in [r#"cc::Build::new().include("src")"#, "/// Like .incbin.", r#"asm!("nop")"#] {
            assert!(!assembles_files(source), "{source}");
        }
    }

    #[test]
    fn a_library_can_be_called_in_any_way() {
        for source in [
            r#"#[link(name = "native.bin", kind = "static", modifiers = "+verbatim")]"#,
            r#"#[link(name = ":native.bin")]"#,
            "#[link(\n    kind=\"dylib\",\n    name=\":native.bin\",\n)]",
            r##"#[link(name = r#":native.bin"#)]"##,
            r#"#[cfg_attr(unix, link(cfg(any()), name = ":native.bin"))]"#,
            r#"macro_rules! native { ($name:literal) => { #[link(name = $name)] extern "C" {} } }"#,
        ] {
            assert!(names_any_file(source), "{source}");
        }
        for source in [
            r#"#[link(name = "native")]"#,
            r#"let name = "a:b";"#,
            r#"println!("name: {name}")"#,
            "name",
            // A command of a program, in the arguments of a macro.
            r#"#[link(name = "z")] extern {} say!(help, name = ":remove");"#,
            r#"app.link(first); say!(help, name = ":remove", at = $line)"#,
            "macro_rules! remove { ($path:expr) => { libc::unlink($path); self.link($path) } }",
        ] {
            assert!(!names_any_file(source), "{source}");
        }
    }

    #[test]
    fn including_a_file_leaves_nothing_of_the_directory() {
        for source in [
            r#"include!(concat!(env!("OUT_DIR"), "/table.rs"));"#,
            "const HELP: &str = include_str!(concat!(\n    env!(\"OUT_DIR\"),\n    \"/help.txt\"\n));",
            r#"static ICON: &[u8] = include_bytes!(concat!(env!( "OUT_DIR" ), "/icon"));"#,
            r#"std::include!(concat!(env!("OUT_DIR"), "/a.rs")); include!(concat!(env!("OUT_DIR"), "/b.rs"));"#,
            "fn nothing() {}",
            r#"println!("cargo::rerun-if-env-changed=OUT_DIR_OF_ANOTHER")"#,
        ] {
            assert!(!uses_value(source, "OUT_DIR"), "{source}");
        }
    }

    #[test]
    fn anything_else_may_leave_it() {
        for source in [
            r#"const DIR: &str = env!("OUT_DIR");"#,
            r#"let file = Path::new(env!("OUT_DIR")).join("x");"#,
            r#"const FILE: &str = concat!(env!("OUT_DIR"), "/x");"#,
            r#"option_env!("OUT_DIR")"#,
            r#"include!(concat!(env!("OUT_DIR"), "/a.rs")); const LENGTH: usize = env!("OUT_DIR").len();"#,
            r#"not_include!(concat!(env!("OUT_DIR"), "/a.rs"));"#,
            r##"env!(r"OUT_DIR")"##,
        ] {
            assert!(uses_value(source, "OUT_DIR"), "{source}");
        }
    }
}
