//! What a rustc command line asks for, as far as we understand it.
//!
//! Every option we know has its place here. One we do not know may name a file, or change the output in a
//! way we cannot see, so its compile is not shared.

use std::fmt;
use std::path::{Path, PathBuf};

/// Why a compile cannot be shared, in words for the person who asks.
pub(crate) type Reason = String;

/// What a command line asks for.
#[derive(Debug, PartialEq)]
pub(crate) enum Request {
    /// Something about the compiler itself, such as `-vV`, or about its target.
    Question { target: Option<String> },
    /// To compile a crate.
    Compile(Box<Compile>),
}

/// A compile we understand.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Compile {
    pub crate_name: String,
    /// The first file of the crate, as it was given.
    pub source: String,
    pub makes: Product,
    pub out_dir: PathBuf,
    /// The kind of machine it is for, if somebody said it.
    pub target: Option<String>,
    pub externs: Vec<Extern>,
    /// Where Cargo has the libraries that those use.
    pub dependencies: Vec<PathBuf>,
    /// Where rustc and the linker look for libraries that nobody gave by name.
    pub searched: Vec<PathBuf>,
    /// Where rustc remembers its work for the next edit, if Cargo wants it to.
    pub incremental: Option<PathBuf>,
    /// The columns of the terminal that the messages are drawn for.
    pub width: Option<String>,
    /// Everything else, in order and spelled in one way.
    pub settings: Vec<String>,
}

/// What a compile makes, which decides whether the linker runs.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Product {
    /// Only what other crates need: nothing is linked.
    #[default]
    Library,
    /// A library that the compiler itself loads.
    Macro,
    /// Something to run: a program, a test or a build script.
    Program,
}

/// A crate that this one uses.
#[derive(Debug, PartialEq)]
pub(crate) struct Extern {
    /// Its name, with the modifiers it was given.
    pub name: String,
    /// Where it is, or nothing if it comes with the compiler.
    pub file: Option<PathBuf>,
}

/// Codegen options that say how to generate code. None of them names a file.
const CODEGEN: &[&str] = &[
    "code-model",
    "codegen-units",
    "collapse-macro-debuginfo",
    "debug-assertions",
    "debuginfo",
    "dwarf-version",
    "embed-bitcode",
    "extra-filename",
    "force-frame-pointers",
    "force-unwind-tables",
    "inline-threshold",
    "lto",
    "metadata",
    "no-prepopulate-passes",
    "no-vectorize-loops",
    "no-vectorize-slp",
    "opt-level",
    "overflow-checks",
    "panic",
    "prefer-dynamic",
    "relocation-model",
    "split-debuginfo",
    "strip",
    "symbol-mangling-version",
    "target-cpu",
    "target-feature",
];

/// What somebody can tell LLVM. Some of its options read files, write them or load a library, so each one has to be here
/// with its value.
const FOR_LLVM: &[&str] = &[
    // Leaves out a pass that compiles some correct code wrongly since Rust 1.99:
    // https://github.com/rust-lang/rust/issues/165528
    "-enable-dfa-jump-thread=false",
];

/// Codegen options that only the linker sees.
const LINKING: &[&str] = &["link-arg", "link-args", "link-dead-code", "link-self-contained", "linker", "linker-flavor"];

/// What rustc can print without compiling anything.
const ABOUT_ITSELF: &[&str] = &[
    "calling-conventions",
    "cfg",
    "check-cfg",
    "code-models",
    "crate-name",
    "deployment-target",
    "file-names",
    "host-tuple",
    "relocation-models",
    "split-debuginfo",
    "supported-crate-types",
    "sysroot",
    "target-cpus",
    "target-features",
    "target-libdir",
    "target-list",
    "tls-models",
];

/// How the codegen option starts that says where to remember things.
const INCREMENTAL: &str = "incremental=";

/// Unstable options that change nothing but the code, or not even that.
const UNSTABLE: &[&str] = &["share-generics", "threads", "unstable-options"];

impl Compile {
    /// How the names of its outputs start, without the `lib` of some of them.
    pub fn stem(&self) -> String {
        let extra = self.settings.iter().find_map(|it| it.strip_prefix("-Cextra-filename="));
        format!("{}{}", self.crate_name, extra.unwrap_or_default())
    }

    /// What it writes, as Cargo asks for it.
    pub fn emits(&self) -> impl Iterator<Item = &str> {
        self.settings.iter().filter_map(|it| it.strip_prefix("--emit=")).flat_map(|it| it.split(','))
    }

    /// Whether it can use a crate that does not come with the compiler. Otherwise nobody looks for what those use.
    pub fn can_use_others(&self) -> bool {
        self.externs.iter().any(|it| it.file.is_some()) || !self.searched.is_empty()
    }
}

/// Reads a command line, without the name of the program.
pub(crate) fn parse(args: &[String]) -> Result<Request, Reason> {
    let options = split(args)?;
    if options.iter().any(|it| matches!(it.name, "--print" | "--version")) {
        return question(&options).map(|target| Request::Question { target });
    }
    let mut compile = Compile::default();
    let (mut types, mut emitted, mut announced, mut for_the_linker) = (Vec::new(), Vec::new(), false, Vec::new());
    for option in &options {
        let value = option.value;
        match option.name {
            "" if value == "-" => return Err("the source comes from standard input".into()),
            "" if compile.source.is_empty() => value.clone_into(&mut compile.source),
            "" => return Err(format!("two sources, {} and {value}", compile.source)),
            "--out-dir" => compile.out_dir = value.into(),
            "--extern" => compile.externs.push(Extern::parse(value)),
            "--diagnostic-width" => compile.width = Some(value.into()),
            "-L" => match value.split_once('=').unwrap_or(("all", value)) {
                ("dependency", place) => compile.dependencies.push(place.into()),
                ("all" | "crate" | "framework" | "native", place) => compile.searched.push(place.into()),
                _ => compile.searched.push(value.into()),
            },
            "-C" if value.starts_with(INCREMENTAL) => compile.incremental = Some(value[INCREMENTAL.len()..].into()),
            name => {
                match name {
                    "--crate-name" => value.clone_into(&mut compile.crate_name),
                    "--crate-type" => types.extend(value.split(',')),
                    "--test" => types.push("bin"),
                    "--emit" => emitted.extend(value.split(',')),
                    "--json" => announced |= value.split(',').any(|it| it == "artifacts"),
                    "--target" => compile.target = Some(built_in(value)?.into()),
                    "-C" => for_the_linker.extend(codegen(value)?),
                    "-Z" => unstable(value)?,
                    "-l" if value.contains("verbatim") => {
                        return Err(format!("a library with a verbatim name, {value}"));
                    }
                    _ => {}
                }
                compile.settings.push(option.to_string());
            }
        }
    }
    if let Some(other) = emitted.iter().find(|it| !["dep-info", "metadata", "link"].contains(it)) {
        return Err(format!("it emits {other}"));
    }
    if !emitted.contains(&"dep-info") {
        return Err("it does not say what it reads".into());
    }
    if !announced || compile.out_dir.as_os_str().is_empty() {
        return Err("it does not say what it writes".into());
    }
    compile.makes = match types.as_slice() {
        _ if !emitted.contains(&"link") => Product::Library,
        // A test or a benchmark without the harness comes with no type, and then rustc makes a program.
        ["bin"] | [] => Product::Program,
        ["proc-macro"] => Product::Macro,
        _ if types.iter().all(|it| ["lib", "rlib"].contains(it)) => Product::Library,
        _ => return Err(format!("it makes {}", types.join(" and "))),
    };
    if compile.makes != Product::Library
        && let Some(option) = for_the_linker.first()
    {
        return Err(format!("the linker gets {option}"));
    }
    Ok(Request::Compile(compile.into()))
}

/// The same command line with another output directory.
pub(crate) fn with_out_dir(args: &[String], out_dir: &Path) -> Result<Vec<String>, Reason> {
    let options = split(args)?;
    let out_dir = ["--out-dir".into(), text(out_dir)?];
    let words = options.iter().map(|it| if it.name == "--out-dir" { &out_dir[..] } else { it.words });
    Ok(words.flatten().cloned().collect())
}

/// The same command line, with another folder for what rustc remembers, if it does.
pub(crate) fn with_sessions_in(args: &[String], folder: &Path) -> Result<Vec<String>, Reason> {
    let options = split(args)?;
    let ours = ["-C".into(), format!("{INCREMENTAL}{}", text(folder)?)];
    let words = options.iter().map(|it| if it.is_about_sessions() { &ours[..] } else { it.words });
    Ok(words.flatten().cloned().collect())
}

/// The command line that compiles what comes from standard input, which uses nothing, with the same options. It leaves
/// everything in `folder`.
pub(crate) fn of_nothing(args: &[String], folder: &Path) -> Result<Vec<String>, Reason> {
    let options = split(args)?;
    let is_about_this_one =
        |it: &&Written| !["", "--extern", "--out-dir", "-L"].contains(&it.name) && !it.is_about_sessions();
    let folder = text(folder)?;
    let ours = ["-", "--out-dir", &folder, "-C", &format!("{INCREMENTAL}{folder}"), "-C", "linker=/usr/bin/true"];
    let words = options.iter().filter(is_about_this_one).flat_map(|it| it.words).cloned();
    Ok(words.chain(ours.map(str::to_owned)).collect())
}

/// A path as an argument, if it can be one.
fn text(path: &Path) -> Result<String, Reason> {
    path.to_str().map(str::to_owned).ok_or_else(|| format!("odd path {}", path.display()))
}

/// Checks that the answer depends on nothing but the compiler and the words of the question, and gives the
/// target that it is about.
fn question(options: &[Written]) -> Result<Option<String>, Reason> {
    let mut target = None;
    for option in options {
        match option.name {
            "" if option.value != "-" => return Err(format!("a question about {}", option.value)),
            "--extern" | "--out-dir" | "--emit" | "-L" => return Err(format!("a question with {}", option.name)),
            "--print" if !ABOUT_ITSELF.contains(&option.value) => {
                return Err(format!("unknown question {}", option.value));
            }
            "--target" => target = Some(built_in(option.value)?.into()),
            "-C" => drop(codegen(option.value)?),
            "-Z" => unstable(option.value)?,
            _ => {}
        }
    }
    Ok(target)
}

/// The name of a target that comes with the compiler. The others are files.
pub(crate) fn built_in(target: &str) -> Result<&str, Reason> {
    let is_file = target.contains(['/', '.']);
    if is_file { Err(format!("the target is a file, {target}")) } else { Ok(target) }
}

/// Checks a codegen option, and gives it back if it is for the linker.
pub(crate) fn codegen(option: &str) -> Result<Option<&str>, Reason> {
    let (name, value) = option.split_once('=').unwrap_or((option, ""));
    let name = name.replace('_', "-");
    match name.as_str() {
        "target-cpu" if value == "native" => Err("target-cpu=native depends on the machine".into()),
        // On a Mac the objects stay where they are. Elsewhere each one gets a second file.
        "split-debuginfo" if value == "packed" || (value == "unpacked" && !cfg!(target_os = "macos")) => {
            Err("its debug information goes to other files".into())
        }
        "llvm-args" => match value.split_whitespace().find(|it| !FOR_LLVM.contains(it)) {
            Some(other) => Err(format!("unknown option {other} for LLVM")),
            None => Ok(None),
        },
        name if CODEGEN.contains(&name) => Ok(None),
        name if LINKING.contains(&name) => Ok(Some(option)),
        name => Err(format!("unknown option -C{name}")),
    }
}

pub(crate) fn unstable(option: &str) -> Result<(), Reason> {
    let name = option.split('=').next().unwrap_or_default();
    if UNSTABLE.contains(&name) { Ok(()) } else { Err(format!("unknown option -Z{name}")) }
}

impl Extern {
    fn parse(value: &str) -> Self {
        let (name, file) = value.split_once('=').map_or((value, None), |(name, file)| (name, Some(file.into())));
        Self { name: name.into(), file }
    }
}

/// An option under the only name we give it. What is not an option has no name.
pub(crate) struct Written<'a> {
    pub name: &'static str,
    pub value: &'a str,
    /// How it was written.
    words: &'a [String],
}

impl Written<'_> {
    /// Whether it says where rustc remembers things.
    fn is_about_sessions(&self) -> bool {
        self.name == "-C" && self.value.starts_with(INCREMENTAL)
    }
}

/// All of them spelled in one way, so that two spellings give one key.
impl fmt::Display for Written<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.name {
            "-C" => {
                let (name, value) = self.value.split_at(self.value.find('=').unwrap_or(self.value.len()));
                write!(f, "-C{}{value}", name.replace('_', "-"))
            }
            "-l" | "-Z" => write!(f, "{}{}", self.name, self.value),
            name if ALONE.contains(&name) => f.write_str(name),
            name => write!(f, "{name}={}", self.value),
        }
    }
}

const ALONE: &[&str] = &["--test", "--verbose", "--version"];

const WITH_VALUE: &[&str] = &[
    "--allow",
    "--cap-lints",
    "--cfg",
    "--check-cfg",
    "--codegen",
    "--crate-name",
    "--crate-type",
    "--deny",
    "--diagnostic-width",
    "--edition",
    "--emit",
    "--error-format",
    "--extern",
    "--forbid",
    "--force-warn",
    "--json",
    "--out-dir",
    "--print",
    "--remap-path-prefix",
    "--target",
    "--warn",
];

/// Short options that take a value, and the name they get here.
const SHORT: &[(&str, &str)] = &[
    ("-A", "--allow"),
    ("-C", "-C"),
    ("-D", "--deny"),
    ("-F", "--forbid"),
    ("-L", "-L"),
    ("-W", "--warn"),
    ("-Z", "-Z"),
    ("-l", "-l"),
];

/// Tells options from values as rustc does.
pub(crate) fn split(args: &[String]) -> Result<Vec<Written<'_>>, Reason> {
    let find = |names: &[&'static str], name: &str| names.iter().copied().find(|it| *it == name);
    let mut options = Vec::new();
    let mut rest = args;
    while let Some(arg) = rest.first().map(String::as_str) {
        let (name, inside) = if arg.starts_with("--") {
            let (name, value) = arg.split_once('=').map_or((arg, None), |(name, value)| (name, Some(value)));
            match find(ALONE, name) {
                Some(name) if value.is_none() => (name, Some("")),
                _ => (find(WITH_VALUE, name).ok_or_else(|| format!("unknown option {name}"))?, value),
            }
        } else if let Some((_, name)) = SHORT.iter().find(|(short, _)| arg.starts_with(short)) {
            (*name, Some(&arg[2..]).filter(|it| !it.is_empty()))
        } else if arg.starts_with('@') || (arg.starts_with('-') && arg != "-") {
            if !["-v", "-V", "-vV"].contains(&arg) {
                return Err(format!("unknown option {arg}"));
            }
            (if arg == "-v" { "--verbose" } else { "--version" }, Some(arg))
        } else {
            ("", Some(arg))
        };
        let words;
        (words, rest) = rest.split_at(if inside.is_some() { 1 } else { rest.len().min(2) });
        let value = inside.or_else(|| words.get(1).map(String::as_str));
        let value = value.ok_or_else(|| format!("{arg} without its value"))?;
        options.push(Written { name: if name == "--codegen" { "-C" } else { name }, value, words });
    }
    Ok(options)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Cargo 1.100.1 says for a library of a workspace.
    const LIBRARY: &str = "--crate-name mid --edition=2024 mid/src/lib.rs --error-format=json \
        --json=diagnostic-rendered-ansi,artifacts,future-incompat,unused-externs-silent --crate-type lib \
        --emit=dep-info,metadata,link -C embed-bitcode=no -C debuginfo=2 \
        --check-cfg cfg(docsrs,test) --check-cfg cfg(feature,values()) -C metadata=a30b -C extra-filename=-09aa \
        --out-dir /w/target/debug/build/mid/09aa/out -C incremental=/w/target/debug/incremental \
        -L dependency=/w/target/debug/build/deep/77/out \
        --extern leaf=/w/target/debug/build/leaf/2bc6/out/libleaf-2bc6.rmeta \
        --extern priv,noprelude:mac=/w/target/debug/build/mac/0ede/out/libmac-0ede.dylib \
        --extern proc_macro --force-warn=unused_crate_dependencies";

    fn read(line: &str) -> Result<Request, Reason> {
        parse(&line.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
    }

    fn compile(line: &str) -> Compile {
        match read(line) {
            Ok(Request::Compile(compile)) => *compile,
            other => panic!("{other:?}"),
        }
    }

    fn refusal(line: &str) -> Reason {
        read(line).expect_err(line)
    }

    #[test]
    fn what_rustc_remembers_can_go_somewhere_else() {
        let words = |line: &str| line.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        let aside = |line: &str| with_sessions_in(&words(line), Path::new("/aside")).unwrap();
        assert_eq!(aside(LIBRARY), words(&LIBRARY.replace("/w/target/debug/incremental", "/aside")));
        let forgetful = LIBRARY.replace("-C incremental=/w/target/debug/incremental ", "");
        assert_eq!(aside(&forgetful), words(&forgetful));
    }

    #[test]
    fn a_library_as_cargo_asks_for_it() {
        let library = compile(LIBRARY);
        assert_eq!(library.crate_name, "mid");
        assert_eq!(library.source, "mid/src/lib.rs");
        assert_eq!(library.makes, Product::Library);
        assert_eq!(library.out_dir, PathBuf::from("/w/target/debug/build/mid/09aa/out"));
        assert_eq!(library.stem(), "mid-09aa");
        assert_eq!(library.dependencies, [PathBuf::from("/w/target/debug/build/deep/77/out")]);
        assert_eq!(library.incremental, Some("/w/target/debug/incremental".into()));
        assert_eq!(library.width, None);
        let leaf = "/w/target/debug/build/leaf/2bc6/out/libleaf-2bc6.rmeta";
        let mac = "/w/target/debug/build/mac/0ede/out/libmac-0ede.dylib";
        assert_eq!(
            library.externs,
            [
                Extern { name: "leaf".into(), file: Some(leaf.into()) },
                Extern { name: "priv,noprelude:mac".into(), file: Some(mac.into()) },
                Extern { name: "proc_macro".into(), file: None },
            ]
        );
    }

    #[test]
    fn a_command_line_can_have_another_output_directory() {
        let words = |line: &str| line.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        let other = LIBRARY.replace("--out-dir /w/target", "--out-dir target");
        let out_dir = Path::new("target/debug/build/mid/09aa/out");
        assert_eq!(with_out_dir(&words(LIBRARY), out_dir).unwrap(), words(&other));
        let glued = LIBRARY.replace("--out-dir /", "--out-dir=/");
        assert_eq!(with_out_dir(&words(&glued), out_dir).unwrap(), words(&other));
    }

    #[test]
    fn the_same_options_can_compile_nothing() {
        let args: Vec<_> = LIBRARY.split_whitespace().map(str::to_owned).collect();
        let line = of_nothing(&args, Path::new("/tmp/asked")).unwrap().join(" ");
        for gone in ["mid/src/lib.rs", "--extern", "/w/"] {
            assert!(!line.contains(gone), "{gone} in {line}");
        }
        let ends = " - --out-dir /tmp/asked -C incremental=/tmp/asked -C linker=/usr/bin/true";
        for there in ["-C metadata=a30b", "--force-warn=unused_crate_dependencies", "--crate-type lib", ends] {
            assert!(line.contains(there), "{there} in {line}");
        }
    }

    #[test]
    fn what_goes_into_the_key_has_no_directory_of_the_worktree() {
        let settings = compile(LIBRARY).settings;
        assert_eq!(settings.iter().filter(|it| it.contains("/w/")).count(), 0, "{settings:#?}");
        for kept in ["-Cdebuginfo=2", "-Cmetadata=a30b", "--edition=2024", "--check-cfg=cfg(docsrs,test)"] {
            assert!(settings.iter().any(|it| it == kept), "{kept} in {settings:#?}");
        }
    }

    /// Cargo asks for `unpacked` on a Mac, because there it stays in the objects.
    #[test]
    fn debug_information_that_goes_to_other_files_is_not_shared() {
        let split = |how: &str| read(&format!("{LIBRARY} -C split-debuginfo={how}")).map(drop);
        assert!(split("packed").unwrap_err().contains("other files"));
        assert_eq!(split("unpacked").is_ok(), cfg!(target_os = "macos"), "{:?}", split("unpacked"));
        assert_eq!(split("off"), Ok(()));
    }

    #[test]
    fn two_ways_of_writing_an_option_are_one() {
        let base = "--crate-name a a.rs --crate-type lib --emit dep-info,metadata --out-dir /o --error-format json \
                    --json artifacts";
        let one = compile(&format!("{base} -C opt-level=3 --cfg x -A dead_code -C debug_assertions=on -lz"));
        let other =
            compile(&format!("{base} -Copt-level=3 --cfg=x --allow=dead_code --codegen debug-assertions=on -l z"));
        assert_eq!(one, other);
    }

    #[test]
    fn what_is_linked_is_known_from_the_type_and_from_what_is_emitted() {
        let of = |rest: &str| {
            compile(&format!("--crate-name a a.rs --out-dir /o --error-format=json --json=artifacts {rest}")).makes
        };
        assert_eq!(of("--crate-type bin --emit=dep-info,link"), Product::Program);
        assert_eq!(of("--test --emit=dep-info,link"), Product::Program);
        assert_eq!(of("--crate-type proc-macro --emit=dep-info,link"), Product::Macro);
        assert_eq!(of("--crate-type lib --crate-type rlib --emit=dep-info,metadata,link"), Product::Library);
        // `cargo check` links nothing, whatever the crate is.
        assert_eq!(of("--crate-type bin --emit=dep-info,metadata"), Product::Library);
        assert_eq!(of("--test --emit=dep-info,metadata"), Product::Library);
    }

    #[test]
    fn a_test_without_the_harness_is_a_program() {
        // Cargo says neither `--test` nor what it is.
        let own =
            "--crate-name own a/tests/own.rs --json=artifacts --emit=dep-info,link --cfg test --out-dir /t/debug/deps";
        assert_eq!(compile(own).makes, Product::Program);
    }

    #[test]
    fn the_width_of_the_terminal_is_kept_apart() {
        let wide = compile(&format!("{LIBRARY} --diagnostic-width=120"));
        assert_eq!(wide.width.as_deref(), Some("120"));
        assert_eq!(wide.settings, compile(LIBRARY).settings);
    }

    #[test]
    fn places_to_search_other_than_dependencies_are_inputs() {
        let native =
            compile(&format!("{LIBRARY} -L native=/w/target/debug/build/z/1/out -L /usr/local/lib -lstatic=z"));
        assert_eq!(native.searched, [PathBuf::from("/w/target/debug/build/z/1/out"), "/usr/local/lib".into()]);
        assert!(native.settings.contains(&"-lstatic=z".into()));
    }

    #[test]
    fn what_we_do_not_know_is_not_shared() {
        for (rest, why) in [
            ("--frobnicate", "--frobnicate"),
            ("-C frobnicate=yes", "-Cfrobnicate"),
            ("-Z frobnicate", "-Zfrobnicate"),
            ("-Q", "-Q"),
            ("@/tmp/arguments", "@/tmp/arguments"),
            ("--sysroot /elsewhere", "--sysroot"),
            ("--target /w/mine.json", "/w/mine.json"),
            ("-C target-cpu=native", "native"),
            ("-C profile-use=/w/profile", "-Cprofile-use"),
            ("-l static:+verbatim=x.a", "verbatim"),
            ("second.rs", "second.rs"),
            ("--crate-type cdylib", "cdylib"),
            ("--emit=asm", "asm"),
            ("--emit=metadata=/elsewhere", "/elsewhere"),
        ] {
            let said = refusal(&format!("{LIBRARY} {rest}"));
            assert!(said.contains(why), "{rest}: {said}");
        }
    }

    #[test]
    fn llvm_is_told_nothing_that_we_do_not_know() {
        let with = |told: &str| {
            let told = ["-C".to_owned(), format!("llvm-args={told}")];
            parse(&LIBRARY.split_whitespace().map(str::to_owned).chain(told).collect::<Vec<_>>())
        };
        let harmless = "-enable-dfa-jump-thread=false";
        let Ok(Request::Compile(compile)) = with(harmless) else { panic!("it is not shared") };
        assert!(compile.settings.contains(&format!("-Cllvm-args={harmless}")), "it counts");
        for (told, why) in [
            ("-enable-dfa-jump-thread=true", "-enable-dfa-jump-thread=true"),
            ("-enable-dfa-jump-thread=false -load=/w/mine.dylib", "-load=/w/mine.dylib"),
        ] {
            assert_eq!(with(told), Err(format!("unknown option {why} for LLVM")));
        }
    }

    #[test]
    fn a_compile_that_hides_what_it_reads_or_writes_is_not_shared() {
        for (line, why) in [
            ("--crate-name a a.rs --crate-type lib --emit=metadata --out-dir /o", "reads"),
            ("--crate-name a a.rs --crate-type lib --emit=dep-info,metadata --out-dir /o", "writes"),
            ("--crate-name a - --crate-type lib --emit=dep-info --out-dir /o", "standard input"),
            ("a.rs", "reads"),
        ] {
            let said = refusal(line);
            assert!(said.contains(why), "{line}: {said}");
        }
    }

    #[test]
    fn the_linker_is_told_nothing_we_do_not_understand() {
        let program = LIBRARY.replace("--crate-type lib", "--crate-type bin");
        assert!(refusal(&format!("{program} -C link-arg=-Wl,-map,/w/map")).contains("-Wl,-map,/w/map"));
        assert!(refusal(&format!("{program} -C linker=clang")).contains("clang"));
        // Nothing is linked here, so it is only a text.
        assert!(compile(&format!("{LIBRARY} -C linker=clang")).settings.contains(&"-Clinker=clang".into()));
    }

    #[test]
    fn questions_are_told_from_compiles() {
        let native = "aarch64-apple-darwin";
        for (line, target) in [
            ("-vV", None),
            ("--version", None),
            ("- --crate-name ___ --print=file-names --crate-type bin --print=sysroot --print=cfg -Wwarnings", None),
            ("--print cfg --target aarch64-apple-darwin -C target-feature=+neon", Some(native.into())),
        ] {
            assert_eq!(read(line), Ok(Request::Question { target }), "{line}");
        }
        for line in [
            "--print=cfg -C target-cpu=native",
            "--print=native-static-libs",
            "--print=cfg --target ./mine.json",
            "--print=cfg a.rs",
            "--explain E0308",
        ] {
            assert!(read(line).is_err(), "{line}");
        }
    }
}
