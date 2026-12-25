//! What rustc asks of the linker for a program of macOS.
//!
//! Only the words that rustc writes are known here. With any other, we do not know what the program has to be, and
//! whoever asked gets exactly the link that they asked for.

use std::ffi::OsString;
use std::fs;
use std::path::{self, Path, PathBuf};

use crate::Reason;

/// A command line that we understand, word by word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Line {
    pub words: Vec<Word>,
    pub output: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Word {
    /// An object file of the program itself.
    Object(PathBuf),
    /// A library of Rust.
    Library(PathBuf),
    /// Another library, by its name.
    Native(String),
    /// A framework of the system, by its name.
    Framework(String),
    /// Where to look for the libraries that have a name.
    Folder(PathBuf),
    /// Where the program will look for libraries when it starts.
    RunPath(String),
    /// Something that is the same for the program and for a library that it uses.
    Same(Vec<String>),
}

impl Word {
    /// The word as it was in the command line.
    pub fn args(&self) -> Vec<String> {
        let path = |it: &PathBuf| it.to_string_lossy().into_owned();
        match self {
            Word::Object(it) | Word::Library(it) => vec![path(it)],
            Word::Native(name) => vec![format!("-l{name}")],
            Word::Framework(name) => vec!["-framework".into(), name.clone()],
            Word::Folder(it) => vec!["-L".into(), path(it)],
            Word::RunPath(it) => vec![format!("{RUN_PATH}{it}")],
            Word::Same(words) => words.clone(),
        }
    }
}

/// Has the linker leave out what is only for debuggers: "Do not put debug information (STABS or DWARF) in the output
/// file", says `man ld`.
pub const WITHOUT_DEBUG_INFO: &str = "-Wl,-S";

/// How the word starts that says where the program looks for libraries.
const RUN_PATH: &str = "-Wl,-rpath,";

/// What rustc always asks for, and we take for granted.
const ALWAYS: [&str; 3] = ["-arch", "-nodefaultlibs", "-Wl,-dead_strip"];

impl Line {
    /// Understands every word, or says which one it does not.
    pub fn parse(args: &[OsString]) -> Result<Self, Reason> {
        let args = expand(args)?;
        let (mut words, mut output) = (Vec::new(), None);
        let mut rest = args.iter();
        // Somebody else can do it again, from another folder.
        let path = |it: &str| path::absolute(it).map_err(|error| format!("{it:?} is not a path: {error}"));
        while let Some(word) = rest.next() {
            let mut value = || rest.next().cloned().ok_or(format!("nothing comes after {word}"));
            words.push(match word.as_str() {
                "-o" => {
                    output = Some(path(&value()?)?);
                    continue;
                }
                "-arch" => match value()?.as_str() {
                    "arm64" => Word::Same(vec![word.clone(), "arm64".into()]),
                    other => return Err(format!("the program is for {other}")),
                },
                "-framework" => Word::Framework(value()?),
                "-L" => match value()? {
                    // With an SDK, not all versions of the linker look for this one in the same place.
                    it if it.starts_with("//") => return Err(format!("we do not know where {it} is")),
                    it => Word::Folder(path(&it)?),
                },
                "-nodefaultlibs" | "-Wl,-dead_strip" | WITHOUT_DEBUG_INFO => Word::Same(vec![word.clone()]),
                it if it.starts_with("-mmacosx-version-min=") => Word::Same(vec![word.clone()]),
                it if it.starts_with("-l") => Word::Native(it[2..].into()),
                it if !it.starts_with('-') && it.ends_with(".o") => Word::Object(path(it)?),
                it if !it.starts_with('-') && it.ends_with(".rlib") => Word::Library(path(it)?),
                it => match it.strip_prefix(RUN_PATH) {
                    Some(path) if !path.contains(',') => Word::RunPath(path.into()),
                    _ => return Err(format!("we do not know what {it} asks for")),
                },
            });
        }
        if let Some(missing) = ALWAYS.iter().find(|it| !args.iter().any(|arg| arg == *it)) {
            return Err(format!("it does not say {missing}"));
        }
        let output = output.ok_or("it does not say where the program goes")?;
        Ok(Self { words, output })
    }

    /// The same for a program without debug information. The word is where rustc puts those that somebody adds, because
    /// with another order the shared part would be another one.
    pub fn without_debug_info(mut self) -> Self {
        let word = Word::Same(vec![WITHOUT_DEBUG_INFO.into()]);
        if !self.words.contains(&word) {
            self.words.push(word);
        }
        self
    }

    /// The command line again, for a program in another place.
    pub fn args(&self, output: &Path) -> Vec<String> {
        let output = ["-o".into(), output.to_string_lossy().into_owned()];
        self.words.iter().flat_map(Word::args).chain(output).collect()
    }
}

/// Where the program goes. It has to be known even if the rest is not understood.
pub(crate) fn output(args: &[OsString]) -> Option<PathBuf> {
    expand(args).ok()?.iter().skip_while(|it| *it != "-o").nth(1).map(PathBuf::from)
}

/// The words, those in files included. rustc writes them in a file if they are too many for the system.
fn expand(args: &[OsString]) -> Result<Vec<String>, Reason> {
    let mut words = Vec::new();
    for arg in args {
        let arg = arg.to_str().ok_or_else(|| format!("{} is not text", arg.display()))?;
        match arg.strip_prefix('@') {
            Some(file) => {
                let text = fs::read_to_string(file).map_err(|error| format!("we cannot read {file}: {error}"))?;
                words.extend(text.lines().map(unescape));
            }
            None => words.push(arg.into()),
        }
    }
    Ok(words)
}

/// A word as it was before rustc put a backslash before each space and each backslash.
fn unescape(line: &str) -> String {
    let mut word = String::new();
    let mut letters = line.chars();
    while let Some(letter) = letters.next() {
        word.extend(if letter == '\\' { letters.next() } else { Some(letter) });
    }
    word
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    use chispa_vandal::read_damaged;

    use super::*;

    /// What rustc 1.100 writes for a test program, but for the many object files and libraries.
    const TEST: &str = "/t/out/rustcyzErkg/symbols.o /t/out/one-8c7e.0.rcgu.o -lnative /t/libnet-6a35.rlib \
        /s/libstd-3bb7.rlib -framework Security -liconv -lSystem -lc -lm -arch arm64 -mmacosx-version-min=11.0.0 \
        -L /t/native/out -o /t/out/one-8c7e -Wl,-dead_strip -nodefaultlibs";

    fn args(line: &str) -> Vec<OsString> {
        line.split_whitespace().map(OsString::from).collect()
    }

    #[test]
    fn what_rustc_writes_for_a_program_is_understood() {
        let line = Line::parse(&args(TEST)).unwrap();
        let same = |words: &[&str]| Word::Same(words.iter().map(|it| it.to_string()).collect());
        assert_eq!(line.output, PathBuf::from("/t/out/one-8c7e"));
        assert_eq!(
            line.words,
            [
                Word::Object("/t/out/rustcyzErkg/symbols.o".into()),
                Word::Object("/t/out/one-8c7e.0.rcgu.o".into()),
                Word::Native("native".into()),
                Word::Library("/t/libnet-6a35.rlib".into()),
                Word::Library("/s/libstd-3bb7.rlib".into()),
                Word::Framework("Security".into()),
                Word::Native("iconv".into()),
                Word::Native("System".into()),
                Word::Native("c".into()),
                Word::Native("m".into()),
                same(&["-arch", "arm64"]),
                same(&["-mmacosx-version-min=11.0.0"]),
                Word::Folder("/t/native/out".into()),
                same(&["-Wl,-dead_strip"]),
                same(&["-nodefaultlibs"]),
            ]
        );
    }

    #[test]
    fn what_we_understand_of_a_damaged_line_can_be_written_again() {
        read_damaged(&[TEST.split_whitespace().collect::<Vec<_>>().join("\n")], |text| {
            let args: Vec<_> = text.split(|it| *it == b'\n').map(|it| OsStr::from_bytes(it).to_owned()).collect();
            _ = output(&args);
            if let Ok(line) = Line::parse(&args) {
                let again: Vec<_> = line.args(&line.output).into_iter().map(OsString::from).collect();
                assert_eq!(Line::parse(&again), Ok(line));
            }
        });
    }

    #[test]
    fn every_word_can_be_written_again() {
        let line = format!("{TEST} -Wl,-rpath,@loader_path/lib");
        let words = Line::parse(&args(&line)).unwrap().args(Path::new("/t/two"));
        let line = line.replace(" -o /t/out/one-8c7e", "") + " -o /t/two";
        assert_eq!(words, line.split_whitespace().collect::<Vec<_>>());
    }

    #[test]
    fn the_debug_information_can_be_left_out() {
        let line = Line::parse(&args(TEST)).unwrap();
        let without = line.clone().without_debug_info();
        assert_eq!(without.words, [&line.words[..], &[Word::Same(vec!["-Wl,-S".into()])]].concat());
        assert_eq!(Line::parse(&args(&format!("{TEST} -Wl,-S"))), Ok(without.clone()), "rustc can ask for it too");
        assert_eq!(without.clone().without_debug_info(), without, "once is enough");
    }

    #[test]
    fn a_word_that_is_not_known_is_named() {
        for word in [
            "-dynamiclib",
            "-bundle",
            "-fuse-ld=lld",
            "-Wl,-exported_symbols_list",
            "-Wl,-force_load,/t/libnative.a",
            "-Wl,-rpath,/a,-order_file,/b",
            "/t/libnative.a",
            "/t/libstd.dylib",
            "-fsanitize=address",
            // Another SDK, and other folders for the frameworks.
            "-isysroot",
            "--sysroot=/x.sdk",
            "-Wl,-syslibroot,/x.sdk",
            "-F",
            "-F/x",
            "-odd.o",
        ] {
            let refused = Line::parse(&args(&format!("{TEST} {word}"))).unwrap_err();
            assert!(refused.contains(word), "{refused}");
        }
    }

    #[test]
    fn it_has_to_ask_for_what_rustc_always_asks() {
        for missing in ["-arch arm64", "-nodefaultlibs", "-Wl,-dead_strip", "-o /t/out/one-8c7e"] {
            assert!(Line::parse(&args(&TEST.replace(missing, ""))).is_err(), "{missing}");
        }
        assert!(Line::parse(&args(&TEST.replace("arm64", "x86_64"))).unwrap_err().contains("x86_64"));
        assert!(Line::parse(&args("-arch")).unwrap_err().contains("-arch"));
    }

    #[test]
    fn the_words_can_be_in_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("linker-arguments");
        fs::write(&file, TEST.split_whitespace().collect::<Vec<_>>().join("\n")).unwrap();
        let line = Line::parse(&args(&format!("@{}", file.display()))).unwrap();
        assert_eq!(line, Line::parse(&args(TEST)).unwrap());

        assert!(Line::parse(&args("@/nowhere")).unwrap_err().contains("/nowhere"));
    }

    #[test]
    fn every_path_can_be_used_from_anywhere() {
        let line = Line::parse(&args(&TEST.replace(" /", " ").replace("/t/out/rustc", "rustc"))).unwrap();
        let here = std::env::current_dir().unwrap();
        assert_eq!(line.output, here.join("t/out/one-8c7e"));
        let expected = [
            Word::Object(here.join("rustcyzErkg/symbols.o")),
            Word::Library(here.join("t/libnet-6a35.rlib")),
            Word::Folder(here.join("t/native/out")),
        ];
        assert!(expected.iter().all(|it| line.words.contains(it)), "{line:?}");
        assert!(Line::parse(&["-L".into(), "".into()]).unwrap_err().contains("path"));
        assert!(Line::parse(&["-L".into(), "//usr/lib".into()]).unwrap_err().contains("//usr/lib"));
    }

    #[test]
    fn where_the_program_goes_is_known_even_if_the_rest_is_not() {
        let expected = Some(PathBuf::from("/t/out/one-8c7e"));
        assert_eq!(output(&args(&format!("{TEST} -odd.o"))), expected);
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("linker-arguments");
        fs::write(&file, "-odd.o\n-o\n/t/out/one-8c7e\n").unwrap();
        assert_eq!(output(&args(&format!("@{}", file.display()))), expected);
        assert_eq!((output(&args("-la")), output(&args("-o")), output(&args("@/nowhere"))), (None, None, None));
    }

    #[test]
    fn a_word_in_a_file_can_have_spaces() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("linker-arguments");
        fs::write(&file, "/my\\ work/a.o\n/b.o").unwrap();
        assert_eq!(expand(&args(&format!("@{}", file.display()))).unwrap(), ["/my work/a.o", "/b.o"]);
        assert_eq!(unescape(r"/my\ work/a\\b.o"), r"/my work/a\b.o");
        assert_eq!(unescape("/t/a.o"), "/t/a.o");
    }
}
