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
    Question(Question),
    /// To compile a crate.
    Compile(Box<Compile>),
}

/// What the answer to a question depends on, besides the compiler and the words.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Question {
    /// The kind of machine it is about, if somebody said it.
    pub target: Option<String>,
    /// Whether it is about the processor of this machine too.
    pub is_native: bool,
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
    /// Something with all its libraries inside, for whoever links it with a program that is not in Rust. The compiler
    /// writes it without the linker. Other crates may use it too, as they use a library.
    Bundle,
    /// The same, for whoever loads it when they run, so the linker makes it. A static library can come with it.
    Dynamic,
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

/// What somebody can tell LLVM. Some of its options read files, write them or load a library, so each one has to be
/// here with its value.
const FOR_LLVM: &[&str] = &[
    // Leaves out a pass that compiles some correct code wrongly since Rust 1.99:
    // https://github.com/rust-lang/rust/issues/165528
    "-enable-dfa-jump-thread=false",
];

/// Codegen options that say what the linker does. For a library they are only words, or say what its objects are for.
const LINKING: &[&str] =
    &["link-arg", "link-args", "link-dead-code", "link-self-contained", "linker", "linker-flavor", "linker-plugin-lto"];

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

/// Why nobody else gets a result without its debug information.
const ELSEWHERE: &str = "its debug information goes to other files";

/// The option that leaves only a stub of the metadata in a library, with the name and the hash of the crate. The rest
/// is in the `.rmeta`, and whoever is linked gets both files. Cargo says it for every library from 1.103 on, with `-C`.
/// Before, a nightly says it with `-Z`.
const APART: &str = "embed-metadata=no";

/// How the codegen option starts that says where to remember things.
const INCREMENTAL: &str = "incremental=";

/// What somebody can want rustc to look for in a folder.
const SEARCHES: &[&str] = &["all", "crate", "dependency", "framework", "native"];

/// Unstable options that change nothing but the code, or not even that.
const UNSTABLE: &[&str] = &["share-generics", "threads", "unstable-options"];

impl Product {
    /// What it is called if it is large, because all that it uses is inside.
    pub fn name_if_large(self) -> Option<&'static str> {
        match self {
            Self::Program => Some("a program"),
            Self::Bundle => Some("a static library"),
            Self::Dynamic => Some("a dynamic library"),
            Self::Library | Self::Macro => None,
        }
    }

    /// Whether the linker makes it.
    pub fn is_linked(self) -> bool {
        matches!(self, Self::Dynamic | Self::Macro | Self::Program)
    }
}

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

    /// Whether the machine code of its libraries is made with its own, all in one go.
    pub fn has_lto(&self) -> bool {
        self.makes != Product::Library && self.settings.iter().any(|it| it.starts_with("-Clto") && it != "-Clto=off")
    }

    /// Whether a library may have bitcode, for a program with `lto`. Cargo says so if nobody will need it.
    pub fn may_have_bitcode(&self) -> bool {
        let has = |is_one: fn(&str) -> bool| self.settings.iter().any(|it| is_one(it));
        !has(|it| it == "-Cembed-bitcode=no")
            || has(|it| it.starts_with("-Cembed-bitcode") && it != "-Cembed-bitcode=no")
            || has(|it| it.starts_with("-Clinker-plugin-lto"))
    }

    /// Whether it is for the processor of this machine, whatever that is.
    pub fn is_native(&self) -> bool {
        self.settings.iter().any(|it| it.strip_prefix("-C").is_some_and(is_native))
    }

    /// Whether somebody will run or load what this makes, and may want to know where it failed. The programs that only
    /// Cargo runs, and the libraries that only the compiler loads, keep the names that they had.
    pub fn is_for_people(&self) -> bool {
        match self.makes {
            Product::Program => !self.crate_name.starts_with("build_script_"),
            Product::Dynamic => true,
            Product::Library | Product::Bundle | Product::Macro => false,
        }
    }

    /// Whether rustc leaves debug information in other files, which it does not announce. A check makes no code, so it
    /// has none.
    ///
    /// For Apple's systems it stays in the objects if somebody says `unpacked`, and Cargo does so for a profile that
    /// wants debug information. If only rustc hears of it (`RUSTFLAGS="-C debuginfo=2"`), it leaves a folder with all
    /// of it next to what it links. For other systems nothing goes anywhere until somebody says so, and then each
    /// object has a second file.
    fn hides_debug_info(&self) -> bool {
        let last = |name: &str| self.settings.iter().rev().find_map(|it| it.strip_prefix(name));
        let is_for_apple = self.target.as_ref().map_or(cfg!(target_os = "macos"), |it| it.contains("-apple-"));
        let goes_elsewhere = match last("-Csplit-debuginfo=") {
            Some(how) => how == "packed" || how == "unpacked" && !is_for_apple,
            None => {
                let has_some = !matches!(last("-Cdebuginfo="), None | Some("0" | "none"));
                has_some && is_for_apple && self.is_for_people()
            }
        };
        goes_elsewhere && self.emits().any(|it| it == "link")
    }

    /// Whether what its libraries show is not inside of them ([`APART`]). Then it gets their `.rmeta` too. A library
    /// only gets those, whatever is inside of the others.
    pub fn gets_metadata_apart(&self) -> bool {
        self.makes != Product::Library && self.externs.iter().any(Extern::is_metadata)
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
        return question(&options).map(Request::Question);
    }
    let mut reading = Reading::default();
    options.iter().try_for_each(|it| reading.add(it))?;
    reading.end().map(|it| Request::Compile(it.into()))
}

/// What is known of a compile after some of its options.
#[derive(Default)]
struct Reading<'a> {
    compile: Compile,
    types: Vec<&'a str>,
    emitted: Vec<&'a str>,
    /// Whether it says what it writes as soon as it is there.
    is_announced: bool,
    /// Whether its metadata are only in their own file.
    is_apart: bool,
    for_the_linker: Vec<&'a str>,
}

impl<'a> Reading<'a> {
    fn add(&mut self, option: &Written<'a>) -> Result<(), Reason> {
        let (compile, value) = (&mut self.compile, option.value);
        match option.name {
            "" if value == "-" => return Err("the source comes from standard input".into()),
            "" if compile.source.is_empty() => value.clone_into(&mut compile.source),
            "" => return Err(format!("two sources, {} and {value}", compile.source)),
            "--out-dir" => compile.out_dir = value.into(),
            "--extern" => compile.externs.push(Extern::parse(value)),
            "--diagnostic-width" => compile.width = Some(value.into()),
            "-L" => match value.split_once('=').filter(|it| SEARCHES.contains(&it.0)).unwrap_or(("all", value)) {
                ("dependency", place) => compile.dependencies.push(place.into()),
                (what, place) => {
                    compile.searched.push(place.into());
                    compile.settings.push(format!("-L{what}"));
                }
            },
            "-C" if value.starts_with(INCREMENTAL) => compile.incremental = Some(value[INCREMENTAL.len()..].into()),
            _ => {
                self.add_setting(option)?;
                self.compile.settings.push(option.to_string());
            }
        }
        Ok(())
    }

    /// Looks at one of those that stay as they are.
    fn add_setting(&mut self, option: &Written<'a>) -> Result<(), Reason> {
        let value = option.value;
        match option.name {
            "--crate-name" => value.clone_into(&mut self.compile.crate_name),
            "--crate-type" => self.types.extend(value.split(',')),
            "--test" => self.types.push("bin"),
            "--emit" => self.emitted.extend(value.split(',')),
            "--json" => self.is_announced |= value.split(',').any(|it| it == "artifacts"),
            "--target" => self.compile.target = Some(built_in(value)?.into()),
            // The compiler says which processor that is (`question::processor`).
            "-C" if is_native(value) => {}
            // Nobody says it twice, so then we do not know who it is.
            "-C" | "-Z" if value == APART && !self.is_apart => self.is_apart = true,
            "-C" => self.for_the_linker.extend(codegen(value)?),
            "-Z" => unstable(value)?,
            "-l" if value.contains("verbatim") => return Err(format!("a library with a verbatim name, {value}")),
            // For a nightly that is no library but any word, and it can be the path of a file.
            "-l" if value.starts_with("link-arg") => self.for_the_linker.push(value),
            _ => {}
        }
        Ok(())
    }

    fn end(self) -> Result<Compile, Reason> {
        if let Some(other) = self.emitted.iter().find(|it| !["dep-info", "metadata", "link"].contains(it)) {
            return Err(format!("it emits {other}"));
        }
        if !self.emitted.contains(&"dep-info") {
            return Err("it does not say what it reads".into());
        }
        if !self.is_announced || self.compile.out_dir.as_os_str().is_empty() {
            return Err("it does not say what it writes".into());
        }
        let makes = self.makes()?;
        // Cargo never says it for macros or programs, and nobody has looked at what those leave with it.
        let may_be_apart = !matches!(makes, Product::Macro | Product::Program) && self.emitted.contains(&"metadata");
        if self.is_apart && !may_be_apart {
            return Err(format!("nobody would find its metadata, with {APART}"));
        }
        if let Some(option) = self.for_the_linker.first().filter(|_| makes != Product::Library) {
            return Err(format!("the linker gets {option}"));
        }
        let compile = Compile { makes, ..self.compile };
        if compile.hides_debug_info() { Err(ELSEWHERE.into()) } else { Ok(compile) }
    }

    fn makes(&self) -> Result<Product, Reason> {
        match self.types.as_slice() {
            _ if !self.emitted.contains(&"link") => Ok(Product::Library),
            // A test or a benchmark without the harness comes with no type, and then rustc makes a program.
            ["bin"] | [] => Ok(Product::Program),
            ["proc-macro"] => Ok(Product::Macro),
            types if types.iter().all(|it| ["lib", "rlib"].contains(it)) => Ok(Product::Library),
            types if types.iter().all(|it| ["lib", "rlib", "staticlib"].contains(it)) => Ok(Product::Bundle),
            types if types.iter().all(|it| ["lib", "rlib", "staticlib", "cdylib"].contains(it)) => Ok(Product::Dynamic),
            types => Err(format!("it makes {}", types.join(" and "))),
        }
    }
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

/// Checks that the answer depends on nothing but the compiler, the words of the question and what it says there.
fn question(options: &[Written]) -> Result<Question, Reason> {
    let mut question = Question::default();
    for option in options {
        match option.name {
            "" if option.value != "-" => return Err(format!("a question about {}", option.value)),
            "--extern" | "--out-dir" | "--emit" | "-L" => return Err(format!("a question with {}", option.name)),
            "--print" if !ABOUT_ITSELF.contains(&option.value) => {
                return Err(format!("unknown question {}", option.value));
            }
            // That list says which one of them this machine has.
            "--print" if option.value == "target-cpus" => question.is_native = true,
            "--target" => question.target = Some(built_in(option.value)?.into()),
            "-C" if is_native(option.value) => question.is_native = true,
            "-C" => drop(codegen(option.value)?),
            "-Z" => unstable(option.value)?,
            _ => {}
        }
    }
    Ok(question)
}

/// The name of a target, unless it is a file. Behind a name there [can be one too](crate::toolchain::has).
pub(crate) fn built_in(target: &str) -> Result<&str, Reason> {
    let is_file = target.contains(['/', '.']);
    if is_file { Err(format!("the target is a file, {target}")) } else { Ok(target) }
}

/// Whether a codegen option says to use all that the processor of this machine can do.
pub(crate) fn is_native(option: &str) -> bool {
    option.split_once('=').is_some_and(|(name, value)| name.replace('_', "-") == "target-cpu" && value == "native")
}

/// Checks a codegen option, and gives it back if it is for the linker.
pub(crate) fn codegen(option: &str) -> Result<Option<&str>, Reason> {
    let (name, value) = option.split_once('=').unwrap_or((option, ""));
    let name = name.replace('_', "-");
    match name.as_str() {
        _ if is_native(option) => Err("target-cpu=native depends on the machine".into()),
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

    /// Whether it is only what the crate shows, without its code.
    pub fn is_metadata(&self) -> bool {
        self.file.as_ref().is_some_and(|it| it.extension().is_some_and(|it| it == "rmeta"))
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

    /// Cargo asks for `unpacked` on a Mac, because there it stays in the objects. It is so for what the crate is for,
    /// and not for the machine where rustc runs.
    #[test]
    fn debug_information_that_goes_to_other_files_is_not_shared() {
        let split = |more: &str| read(&format!("{LIBRARY} -C split-debuginfo={more}")).map(drop);
        for (more, is_shared) in [
            ("off", true),
            ("packed", false),
            ("unpacked", cfg!(target_os = "macos")),
            ("unpacked --target aarch64-apple-darwin", true),
            ("unpacked --target x86_64-unknown-linux-gnu", false),
        ] {
            assert_eq!(split(more), if is_shared { Ok(()) } else { Err(ELSEWHERE.into()) }, "{more}");
            let check = LIBRARY.replace("metadata,link", "metadata");
            assert!(read(&format!("{check} -C split-debuginfo={more}")).is_ok(), "a check has none: {more}");
        }
    }

    /// Then rustc leaves a folder next to it and announces only the program.
    #[test]
    fn a_program_for_a_mac_is_not_shared_if_nobody_says_where_its_debug_information_goes() {
        let is_shared = |kind: &str, target: &str, more: &str| {
            let line = LIBRARY.replace("--crate-type lib", kind).replace("-C debuginfo=2", more);
            let said = read(&format!("{line} --target {target}")).map(drop);
            assert!(said.as_ref().err().is_none_or(|it| it == ELSEWHERE), "{said:?}");
            said.is_ok()
        };
        let (mac, linux) = ("aarch64-apple-darwin", "x86_64-unknown-linux-gnu");
        for more in ["-C debuginfo=2", "-Cdebuginfo=line-tables-only", "-C debuginfo=0 -C debuginfo=1"] {
            for kind in ["--crate-type bin", "--test", "--crate-type cdylib"] {
                assert!(!is_shared(kind, mac, more), "{kind} {more}");
                assert!(is_shared(kind, mac, &format!("{more} -C split-debuginfo=unpacked")), "{kind} {more}");
                assert!(is_shared(kind, linux, more), "{kind} {more}");
            }
            // For a library nothing is linked, and nobody looks for that of a macro.
            assert!(
                ["lib", "proc-macro"].iter().all(|it| is_shared(&format!("--crate-type {it}"), mac, more)),
                "{more}"
            );
        }
        for more in ["", "-C debuginfo=0", "-C debuginfo=2 -C debuginfo=none"] {
            assert!(is_shared("--crate-type bin", mac, more), "{more}");
        }
    }

    #[test]
    fn two_ways_of_writing_an_option_are_one() {
        let base = "--crate-name a a.rs --crate-type lib --emit dep-info,metadata --out-dir /o --error-format json \
                    --json artifacts";
        let one = compile(&format!("{base} -C opt-level=3 --cfg x -A dead_code -C debug_assertions=on -lz"));
        let other =
            compile(&format!("{base} -Copt-level=3 --cfg=x --allow=dead_code --codegen debug-assertions=on -l z"));
        assert_eq!(one, other);
        let written = |value: &str| split(&[format!("-Cmetadata={value}")]).unwrap()[0].to_string();
        assert_ne!(written("a_b"), written("a-b"), "only in the name of an option they are the same");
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
        assert_eq!(of("--crate-type staticlib --crate-type rlib --emit=dep-info,metadata,link"), Product::Bundle);
        assert_eq!(of("--crate-type staticlib --emit=dep-info,link"), Product::Bundle);
        assert_eq!(of("--crate-type cdylib --emit=dep-info,link"), Product::Dynamic);
        assert_eq!(of("--crate-type staticlib,cdylib,rlib --emit=dep-info,metadata,link"), Product::Dynamic);
        assert_eq!(
            of("--crate-type staticlib,cdylib,rlib --emit=dep-info,metadata"),
            Product::Library,
            "a check makes nothing"
        );
        // `cargo check` links nothing, whatever the crate is.
        assert_eq!(of("--crate-type bin --emit=dep-info,metadata"), Product::Library);
        assert_eq!(of("--test --emit=dep-info,metadata"), Product::Library);
    }

    #[test]
    fn what_a_library_shows_can_be_in_another_file() {
        for (option, written) in
            [("-C embed-metadata=no", "-Cembed-metadata=no"), ("-Zembed-metadata=no", "-Zembed-metadata=no")]
        {
            let library = compile(&format!("{LIBRARY} {option}"));
            assert!(library.settings.contains(&written.into()), "it is another library: {library:?}");
            assert!(!library.gets_metadata_apart(), "it only gets metadata, as always");
            let both = LIBRARY.replace("--crate-type lib", "--crate-type cdylib --crate-type rlib");
            assert_eq!(compile(&format!("{both} {option} -C split-debuginfo=off")).makes, Product::Dynamic);
            for (from, to) in [
                ("--crate-type lib", "--crate-type proc-macro"),
                ("--crate-type lib", "--crate-type bin -C split-debuginfo=off"),
                ("dep-info,metadata,link", "dep-info,link"),
            ] {
                let said = refusal(&format!("{} {option}", LIBRARY.replace(from, to)));
                assert!(said.contains("nobody would find its metadata"), "{to}: {said}");
            }
        }
        let program = "--crate-name a a.rs --crate-type bin --json=artifacts --emit=dep-info,link --out-dir /o \
            --extern leaf=/w/libleaf-1.rlib";
        assert!(!compile(program).gets_metadata_apart());
        assert!(compile(&format!("{program} --extern leaf=/w/libleaf-1.rmeta")).gets_metadata_apart());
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
        // What it looks for there counts too: a library of another kind would not be found.
        assert!(native.settings.ends_with(&["-Lnative", "-Lall", "-lstatic=z"].map(String::from)), "{native:?}");
        assert_eq!(compile(&format!("{LIBRARY} -L /w/a=b")).searched, [PathBuf::from("/w/a=b")]);
    }

    #[test]
    fn what_we_do_not_know_is_not_shared() {
        for (rest, why) in [
            ("--frobnicate", "--frobnicate"),
            ("-C frobnicate=yes", "-Cfrobnicate"),
            ("-Z frobnicate", "-Zfrobnicate"),
            // It can compile what a macro made of a file that is no longer so (`docs/architecture/front-end.md`).
            ("-Z cache-proc-macros", "-Zcache-proc-macros"),
            ("-Q", "-Q"),
            ("@/tmp/arguments", "@/tmp/arguments"),
            ("--sysroot /elsewhere", "--sysroot"),
            // From Cargo: if a profile has `trim-paths`, and one day for every library (`docs/new-rust.md`).
            ("--remap-path-scope=object", "--remap-path-scope"),
            ("-C embed-metadata=yes", "-Cembed-metadata"),
            ("-C embed-metadata", "-Cembed-metadata"),
            ("-Z embed-metadata=yes", "-Zembed-metadata"),
            ("-C embed-metadata=no -C embed-metadata=no", "-Cembed-metadata"),
            ("-Z embed-metadata=no -C embed-metadata=yes", "-Cembed-metadata"),
            ("--target /w/mine.json", "/w/mine.json"),
            ("-C profile-use=/w/profile", "-Cprofile-use"),
            ("-l static:+verbatim=x.a", "verbatim"),
            ("second.rs", "second.rs"),
            ("+nightly", "+nightly"),
            ("--crate-type dylib", "dylib"),
            ("--crate-type cdylib,dylib", "cdylib and dylib"),
            ("--emit=asm", "asm"),
            ("--emit=metadata=/elsewhere", "/elsewhere"),
        ] {
            let said = refusal(&format!("{LIBRARY} {rest}"));
            assert!(said.contains(why), "{rest}: {said}");
        }
    }

    #[test]
    fn what_is_for_the_processor_of_this_machine_says_so() {
        for native in
            ["-C target-cpu=native", "--codegen target_cpu=native", "-Ctarget-cpu=native -Ctarget-cpu=apple-m1"]
        {
            assert!(compile(&format!("{LIBRARY} {native}")).is_native(), "{native}");
        }
        assert!(!compile(LIBRARY).is_native() && !compile(&format!("{LIBRARY} -C target-cpu=apple-m1")).is_native());
    }

    #[test]
    fn whatever_it_makes_besides_a_library_is_not_shared_in_any_order() {
        let of = |rest: &str| refusal(&format!("--crate-name a a.rs --out-dir /o --error-format=json {rest}"));
        for (rest, why) in [
            ("--json=artifacts --crate-type dylib --crate-type rlib --emit=dep-info,link", "it makes dylib and rlib"),
            ("--json=artifacts --crate-type lib --emit=asm,dep-info,link", "it emits asm"),
            // Then Cargo would not hear of what we put back.
            ("--json=unused-externs --crate-type lib --emit=dep-info,link", "what it writes"),
        ] {
            assert!(of(rest).contains(why), "{rest}: {}", of(rest));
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
        let program = LIBRARY.replace("--crate-type lib", "--crate-type bin -C split-debuginfo=off");
        assert!(refusal(&format!("{program} -C link-arg=-Wl,-map,/w/map")).contains("-Wl,-map,/w/map"));
        // On Linux nothing in the program tells that somebody has said this.
        assert!(refusal(&format!("{program} -C link-arg=-Wl,-rpath-link,/w")).contains("-rpath-link"));
        assert!(refusal(&format!("{program} -C linker=clang")).contains("clang"));
        assert!(refusal(&format!("{program} -Z unstable-options -l link-arg=/w/native")).contains("/w/native"));
        for (option, has_lto) in [("", false), ("-C lto=off", false), ("-C lto", true), ("--codegen lto=thin", true)] {
            assert_eq!(compile(&format!("{program} {option}")).has_lto(), has_lto, "{option}");
            assert!(!compile(&format!("{LIBRARY} {option}")).has_lto(), "a library with {option}");
        }
        assert!(refusal(&format!("{program} -C linker-plugin-lto")).contains("linker-plugin-lto"));
        // Nothing is linked here, so it is only a text.
        assert!(compile(&format!("{LIBRARY} -C linker=clang")).settings.contains(&"-Clinker=clang".into()));
        // Here it says that the objects are for a program that is optimized as a whole.
        let optimized = compile(&format!("{LIBRARY} -C linker-plugin-lto"));
        assert!(optimized.settings.contains(&"-Clinker-plugin-lto".into()));
    }

    #[test]
    fn a_library_has_no_bitcode_only_if_nothing_says_otherwise() {
        let may_have = |more: &str| compile(&format!("{LIBRARY} {more}")).may_have_bitcode();
        assert!(!may_have(""), "Cargo has said so");
        assert!(!may_have("-C embed_bitcode=no"), "twice");
        for more in ["-C linker-plugin-lto", "-C embed-bitcode=yes", "-Cembed-bitcode"] {
            assert!(may_have(more), "{more}");
        }
        assert!(compile(&LIBRARY.replace("-C embed-bitcode=no ", "")).may_have_bitcode());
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
            assert_eq!(read(line), Ok(Request::Question(Question { target, is_native: false })), "{line}");
        }
        for line in ["--print=cfg -C target-cpu=native", "--print target-cpus"] {
            assert_eq!(read(line), Ok(Request::Question(Question { target: None, is_native: true })), "{line}");
        }
        for line in [
            "--print=native-static-libs",
            "--print=cfg --target ./mine.json",
            "--print=cfg a.rs",
            "--explain E0308",
            // rustup would ask another toolchain.
            "+nightly -vV",
        ] {
            assert!(read(line).is_err(), "{line}");
        }
    }
}
