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

/// Whether a source may have the assembler read another file, with `global_asm!` and the like. rustc does not say
/// which, because it does not know either.
pub(crate) fn assembles_files(source: &str) -> bool {
    [".incbin", ".include"].iter().any(|directive| {
        // In Rust there can be a method with one of these names, but not with a text after it.
        source
            .match_indices(directive)
            .any(|(at, _)| source[at + directive.len()..].trim_start().trim_start_matches(['\\', '#']).starts_with('"'))
    })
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
        ] {
            assert!(assembles_files(source), "{source}");
        }
        for source in [r#"cc::Build::new().include("src")"#, "/// Like .incbin.", r#"asm!("nop")"#] {
            assert!(!assembles_files(source), "{source}");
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
