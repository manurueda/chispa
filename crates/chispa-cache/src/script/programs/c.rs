//! Apple's compiler for C and the tools around it.
//!
//! They belong to the system and do not let us in. Which ones they are, and with which SDK, is in `linker`. What a
//! script gives them to compile is in their words, and the compiler itself writes down every header that it reads.
//! Nobody says where it looked for a header before it found it, so the names of all that is in those folders count too.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use super::super::log::Start;
use super::super::looked::Looks;
use crate::arguments::Reason;
use crate::linker;

#[path = "../../../watcher/silent.rs"]
mod silent;

use silent::silent;

/// The names of the compiler.
pub(super) const COMPILERS: [&str; 6] = ["c++", "cc", "clang", "clang++", "g++", "gcc"];

/// Where it looks for headers before it looks in the SDK.
const USUAL: &str = "/usr/local/include";

/// Variables that make these tools read other files or say other things. We do not follow them. All the others count by
/// their values.
const ELSEWHERE: &[&str] = &[
    "CCC_OVERRIDE_OPTIONS",
    "CC_PRINT_HEADERS_FILTERING",
    "CC_PRINT_HEADERS_FORMAT",
    "CLANG_CONFIG_PATH",
    "COMPILER_PATH",
    "CPATH",
    "CPLUS_INCLUDE_PATH",
    "C_INCLUDE_PATH",
    "GCC_EXEC_PREFIX",
    "NCC_CPLUS_INCLUDE_PATH",
    "NCC_C_INCLUDE_PATH",
    "OBJCPLUS_INCLUDE_PATH",
    "OBJC_INCLUDE_PATH",
    "TOOLCHAINS",
    "XCC_CPLUS_INCLUDE_PATH",
    "XCC_C_INCLUDE_PATH",
];

/// The only ones that a script may give them. They change what comes out, and not what goes in.
const FROM_A_SCRIPT: &[&str] =
    &["LANG", "LC_ALL", "LC_CTYPE", "MACOSX_DEPLOYMENT_TARGET", "SOURCE_DATE_EPOCH", "ZERO_AR_DATE"];

/// What makes it do anything but link a program. Linking reads libraries that nobody names.
const ASKED: &[&str] = &["--version", "-?", "-E", "-c"];

/// Options with a folder where it looks.
const WITH_FOLDER: &[&str] = &["-I", "-iquote", "-isystem"];
/// The two ways of writing the option with a header that comes before a source. With a sign at the end, the header is
/// always in the same word.
const BEFORE: &[&str] = &["-include", "--include="];
/// If one of these is next to that header, the compiler takes it in its place and does not say so.
const PREPARED: [&str; 2] = ["pch", "gch"];
/// Options with something else in the next word.
const WITH_WORD: &[&str] = &["--param", "-D", "-U", "-arch", "-target", "-x"];

/// Options that only say how to compile.
const HOW: &[&str] = &[
    "-ansi",
    "-fPIC",
    "-fPIE",
    "-fasm",
    "-fcolor-diagnostics",
    "-fcommon",
    "-fdata-sections",
    "-fexceptions",
    "-ffast-math",
    "-ffunction-sections",
    "-fmerge-all-constants",
    "-fomit-frame-pointer",
    "-fpic",
    "-fpie",
    "-frtti",
    "-fshort-enums",
    "-fsigned-char",
    "-fstrict-aliasing",
    "-funsigned-char",
    "-fwrapv",
    "-g",
    "-g0",
    "-g1",
    "-g2",
    "-g3",
    "-gfull",
    "-gline-tables-only",
    "-m64",
    "-mstackrealign",
    "-pedantic",
    "-pthread",
    "-w",
];
/// The beginnings of others. The directories in some of them only change what it writes, and we look for ours there.
const HOW_WITH: &[&str] = &[
    "--target=",
    "-D",
    "-O",
    "-U",
    "-fdebug-prefix-map=",
    "-ffile-prefix-map=",
    "-ffp-contract=",
    "-fmacro-prefix-map=",
    "-fno-",
    "-fsanitize-undefined-strip-path-components=",
    "-fstack-protector",
    "-ftls-model=",
    "-fvisibility",
    "-gdwarf",
    "-maes",
    "-march=",
    "-mavx",
    "-mbmi",
    "-mbranch-protection=",
    "-mcmodel=",
    "-mcpu=",
    "-mf16c",
    "-mfma",
    "-mlzcnt",
    "-mmacos-version-min=",
    "-mmacosx-version-min=",
    "-mno-",
    "-mpclmul",
    "-mpopcnt",
    "-mrdrnd",
    "-mrdseed",
    "-msha",
    "-msse",
    "-mssse3",
    "-mtune=",
    "-std=",
    "-stdlib=",
    "-x",
];

/// The letters of `ar` for adding files to an archive and making its list.
const ADDS: &str = "DSVcqrsuv";

/// What a script can ask about the SDK.
const ABOUT_THE_SDK: &[&str] =
    &["--sdk", "--show-sdk-path", "--show-sdk-platform-path", "--show-sdk-version", "macosx"];

/// Adds what a compiler reads, except for the headers.
pub(super) fn compiles(start: &Start, folder: &Path, looks: &mut Looks) -> Result<(), Reason> {
    uses_tools(start, looks)?;
    // What a definition says ends up in the source.
    start.words.iter().try_for_each(|it| is_plain(it.as_bytes(), it))?;
    looks.searches(USUAL, folder)?;
    let (mut words, mut output) = (start.words.iter().map(String::as_str), None);
    while let Some(word) = words.next() {
        if let Some(header) = with_path(BEFORE, word, &mut words) {
            comes_before(header, folder, looks)?;
        } else if let Some(place) = with_path(WITH_FOLDER, word, &mut words) {
            looks.searches(place, folder)?;
        } else {
            match word {
                "-o" => output = words.next(),
                _ if WITH_WORD.contains(&word) => _ = words.next(),
                _ if ASKED.contains(&word) || only_says_how(word) => {}
                _ if word.starts_with(['-', '@']) => return Err(format!("it compiles C with {word}")),
                _ => compiles_file(word, start, folder, looks)?,
            }
        }
    }
    let is_asked = |word: &str| start.words.iter().any(|it| it == word);
    if !ASKED.iter().any(|it| is_asked(it)) {
        return Err(format!("it links something with {}", start.program));
    }
    match output {
        Some(output) => looks.writes(output, folder),
        // It goes where the compiler works.
        None if is_asked("-c") => looks.writes(".", folder),
        None => Ok(()),
    }
}

/// The path that comes with one of these options, in the same word or in the next one. There are other options that
/// start like them and go on with a dash, and we do not know those.
fn with_path<'a>(options: &[&str], word: &'a str, next: &mut impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let (option, path) = options.iter().find_map(|it| Some((it, word.strip_prefix(it)?)))?;
    let path = match path {
        "" if option.ends_with('=') => return None,
        "" => next.next()?,
        path => path,
    };
    (!path.starts_with('-')).then_some(path)
}

/// Adds a header that comes before a source. The compiler writes it down with the others.
fn comes_before(header: &str, folder: &Path, looks: &mut Looks) -> Result<(), Reason> {
    PREPARED.iter().try_for_each(|it| looks.misses(&folder.join(format!("{header}.{it}"))))?;
    looks.searches(around(header), folder)
}

/// Adds a source. Our library looked into it when the compiler started.
fn compiles_file(file: &str, start: &Start, folder: &Path, looks: &mut Looks) -> Result<(), Reason> {
    if !start.plain.iter().any(|it| it == file) {
        return Err(format!("nobody knows what was in {file}"));
    }
    reads(file, folder, looks)
}

/// Adds a header, and looks into it.
fn includes(file: &str, folder: &Path, looks: &mut Looks) -> Result<(), Reason> {
    reads(file, folder, looks)?;
    let text = fs::read(folder.join(file)).map_err(|error| format!("{file} cannot be read any more: {error}"))?;
    is_plain(&text, file)
}

/// Makes sure that the compiler writes down all that a text brings in.
fn is_plain(text: &[u8], place: &str) -> Result<(), Reason> {
    silent(text).map_or(Ok(()), |it| Err(format!("it {}: {place}", it.to_string_lossy())))
}

/// Adds something in C. The compiler also looks next to it for what it includes.
fn reads(file: &str, folder: &Path, looks: &mut Looks) -> Result<(), Reason> {
    looks.searches(around(file), folder)?;
    looks.reads(file, folder)
}

/// The folder of a file.
fn around(file: &str) -> &str {
    Path::new(file).parent().and_then(Path::to_str).unwrap_or_default()
}

fn only_says_how(word: &str) -> bool {
    // This one means something else on every machine.
    let is_native = word.starts_with("-m") && word.contains("=native");
    // With a comma it is for another program.
    let warns = word.starts_with("-W") && !word.contains(',');
    warns || HOW.contains(&word) || (!is_native && HOW_WITH.iter().any(|it| word.starts_with(it)))
}

/// Adds the headers that compilers read, as they wrote them down.
pub(super) fn included(report: &str, starts: &[Start], looks: &mut Looks) -> Result<(), Reason> {
    let xcode = linker::xcode(looks.environment);
    let package = looks.places.package.clone();
    // Most of them are there many times.
    for header in report.lines().collect::<BTreeSet<_>>() {
        // Which tools there are says that already.
        if xcode.as_ref().is_some_and(|it| Path::new(header).starts_with(it)) {
            continue;
        }
        let is_elsewhere = |it: &Start| it.folder(&package) != package && names_something_near(it);
        if Path::new(header).is_relative() && starts.iter().any(is_elsewhere) {
            return Err(format!("it compiles in several folders, and {header} can be in any of them"));
        }
        includes(header, &package, looks)?;
    }
    Ok(())
}

/// Whether a compiler gets a path from where it works, and then what it writes down is from there too.
fn names_something_near(start: &Start) -> bool {
    let is_near = |word: &String| {
        let path = WITH_FOLDER.iter().chain(BEFORE).find_map(|it| word.strip_prefix(it)).unwrap_or(word);
        !path.is_empty() && !path.starts_with(['-', '/'])
    };
    COMPILERS.iter().any(|it| start.program.ends_with(it)) && start.words.iter().any(is_near)
}

/// Adds what goes into an archive.
pub(super) fn archives(start: &Start, folder: &Path, looks: &mut Looks) -> Result<(), Reason> {
    uses_tools(start, looks)?;
    let is_known = |how: &str, files: &[String]| {
        how.chars().all(|it| ADDS.contains(it)) && !files.iter().any(|it| it.starts_with(['-', '@']))
    };
    match start.words.as_slice() {
        [how, archive, files @ ..] if is_known(how, files) => {
            looks.writes(archive, folder)?;
            files.iter().try_for_each(|it| looks.reads(it, folder))
        }
        words => Err(format!("it runs ar {}", words.join(" "))),
    }
}

/// Adds what a question about the SDK depends on.
pub(super) fn asks(start: &Start, looks: &mut Looks) -> Result<(), Reason> {
    uses_tools(start, looks)?;
    match start.words.iter().find(|it| !ABOUT_THE_SDK.contains(&it.as_str())) {
        Some(word) => Err(format!("it asks xcrun for {word}")),
        None => Ok(()),
    }
}

/// Adds which tools they are. It is an error if some variable has them do what we do not follow.
fn uses_tools(start: &Start, looks: &mut Looks) -> Result<(), Reason> {
    looks.uses_tools();
    let is_new = |name: &&str| !FROM_A_SCRIPT.contains(name);
    // Apple's programs give that one to all that they start, as `git` to a hook. We always look at what is in that
    // folder, and whether the variable is there counts as with all the others.
    let says_nothing = |name: &str, value: &str| (name, value) == ("CPATH", USUAL);
    let is_there = |name: &&str| looks.environment.get(*name).is_some_and(|it| !says_nothing(name, it));
    // It also changes something if the script keeps for itself what we have looked at.
    let others = ELSEWHERE.iter().copied().chain(start.without.iter().map(String::as_str));
    match start.names_given().find(is_new).or_else(|| others.into_iter().find(is_there)) {
        Some(name) => Err(format!("the variable {name} changes what {} does", start.program)),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::bench::{Bench, OTHER, OUT, PACKAGE, ran, start};
    use super::super::super::log::Acts;
    use super::super::super::looked::Looked;
    use super::*;

    /// Whether we answer for what the script of the first worktree starts, if its compilers say that they included
    /// this.
    fn follow(bench: &Bench, starts: &[Start], report: &str, more: &[(&str, &str)]) -> Result<Looked, Reason> {
        bench.at("one", more, |places, here| {
            let acts = Acts { starts: starts.to_vec(), ..Acts::default() };
            let mut ran = ran(Acts::default());
            (ran.tools, ran.included) = (linker::tools(here.environment).ok(), report.into());
            Looked::take(&ran, &acts, places, here).map(|it| it.0)
        })
    }

    /// The same for one command line, with other names for the directories.
    fn one(bench: &Bench, program: &str, words: &str) -> Result<Looked, Reason> {
        let (own, other) = (bench.text(&format!("one/{OUT}")), bench.text(&format!("one/{OTHER}")));
        follow(bench, &[start(program, &words.replace("OUT", &own).replace("OTHER", &other))], "", &[])
    }

    /// Only a Mac has `xcrun`, and a program that is not there does nothing.
    fn is_there(program: &str) -> bool {
        program != "xcrun" || cfg!(target_os = "macos")
    }

    #[test]
    fn what_scripts_usually_say_is_understood() {
        let bench = Bench::new();
        bench.write(&format!("one/{OUT}/b.c"), "");
        for (program, words) in [
            (
                "cc",
                "-O0 -ffunction-sections -fdata-sections -fPIC -gdwarf-2 -fno-omit-frame-pointer -arch arm64 \
                    -mmacosx-version-min=11.0 -I include -Wall -Wextra -DA=1 -o OUT/a.o -c src/a.c",
            ),
            (
                "c++",
                "-std=c++17 -isystem OTHER/include -IOTHER/include -include OTHER/include/b.h -c OUT/b.c -o OUT/b.o",
            ),
            // As `aws-lc-sys` 0.48.0 and 0.47.0 do.
            ("cc", "-IOTHER/include -includeOTHER/include/b.h -c src/a.c -o OUT/a.o"),
            ("cc", "-IOTHER/include --include=OTHER/include/b.h -c src/a.c -o OUT/a.o"),
            // As `zstd-sys` does.
            ("cc", "-fmerge-all-constants -c src/a.c -o OUT/a.o"),
            ("clang", "--version"),
            ("cc", "-E OUT/b.c"),
            // Some scripts take away what they have compiled.
            ("cc", "-E OUT/gone.c"),
            ("cc", "-target arm64-apple-macosx -x c -c src/a.c -o /dev/null"),
            ("ar", "cq OUT/liba.a OUT/b.c"),
            ("ar", "s OUT/liba.a"),
            ("xcrun", "--show-sdk-version --sdk macosx"),
        ] {
            assert!(one(&bench, program, words).is_ok(), "{program} {words}: {:?}", one(&bench, program, words));
        }
    }

    #[test]
    fn nobody_answers_for_the_rest() {
        let bench = Bench::new();
        bench.write("one/Cargo.toml", "");
        for (program, words, reason) in [
            ("cc", "src/a.c -o OUT/a", "it links something"),
            ("cc", "-c src/a.c -o OTHER/a.o", "it writes in"),
            ("cc", "-c src/a.c", "it writes in"),
            ("cc", "-c src/a.c -o OUT/a.o -fmodules", "-fmodules"),
            ("cc", "-c src/a.c -o OUT/a.o -mllvm -x", "-mllvm"),
            ("cc", "-c src/a.c -o OUT/a.o -mllvm=-x", "-mllvm=-x"),
            ("cc", "-c src/a.c -o OUT/a.o -mcpu=native+crypto", "-mcpu=native"),
            ("cc", "-c src/a.c -o OUT/a.o -multi-lib-config=/x", "-multi-lib-config=/x"),
            ("cc", "-c src/a.c -o OUT/a.o -DWHEN=__TIME__", "asks for the time"),
            ("cc", "-c src/a.c -o OUT/a.o -D WHEN=__DATE__", "asks for the time"),
            ("cc", "-DWHEN=__TIME__ -c src/a.c -o OUT/a.o", "asks for the time"),
            ("cc", "-c src/a.c -o OUT/a.o -Wl,-rpath,x", "-Wl"),
            ("cc", "-c src/a.c -o OUT/a.o -MF OTHER/a.d", "-MF"),
            ("cc", "-c src/a.c -o OUT/a.o -isysroot /x", "-isysroot"),
            ("cc", "-c src/a.c -o OUT/a.o -include-pch src/a.pch", "-include-pch"),
            ("cc", "-c src/a.c -o OUT/a.o --include= include/a.h", "with --include="),
            ("cc", "-c src/a.c -o OUT/a.o --include-directory=/x", "--include-directory=/x"),
            ("cc", "-c src/a.c -o OUT/a.o -isystem-after/x", "-isystem-after/x"),
            ("cc", "-c src/a.c -o OUT/a.o -I- -Iinclude", "-I-"),
            ("cc", "-c src/a.c -o OUT/a.o -I", "with -I"),
            ("cc", "-c - -o OUT/a.o", "with -"),
            ("cc", "@words", "@words"),
            ("cc", "-c gone.c -o OUT/a.o", "gone.c went away"),
            ("cc", "-I OTHER/../../../../../.. -c src/a.c -o OUT/a.o", "it looks at all"),
            ("ar", "x OUT/liba.a", "it runs ar x"),
            ("ar", "cq OTHER/liba.a src/a.c", "it writes in"),
            ("ar", "cq OUT/liba.a @files", "it runs ar"),
            ("ar", "", "it runs ar"),
            ("xcrun", "--find clang", "xcrun"),
            ("make", "all", "it runs make"),
        ]
        .into_iter()
        .filter(|it| is_there(it.0))
        {
            let why = one(&bench, program, words).unwrap_err();
            assert!(why.contains(reason), "{program} {words}: {why}");
        }
    }

    #[test]
    fn what_is_next_to_a_header_that_comes_before_counts() {
        let bench = Bench::new();
        let looked = one(&bench, "cc", "-include OTHER/include/b.h -c src/a.c -o OUT/a.o").unwrap();
        let state = || bench.at("two", &[], |places, here| looked.state(places, here));
        let before = state();
        bench.write(&format!("two/{OTHER}/include/c.h"), "");
        assert_ne!(state(), before);
    }

    #[test]
    fn what_goes_into_an_archive_counts() {
        let bench = Bench::new();
        let looked = one(&bench, "ar", "cq OUT/liba.a OTHER/include/b.h").unwrap();
        let state = || bench.at("two", &[], |places, here| looked.state(places, here));
        let before = state();
        bench.write(&format!("two/{OTHER}/include/b.h"), "2");
        assert_ne!(state(), before);
    }

    #[test]
    fn where_it_looks_without_being_told_counts() {
        let looked = one(&Bench::new(), "cc", "-c src/a.c -o OUT/a.o").unwrap();
        let list = serde_json::to_string(&looked).unwrap();
        assert!(list.contains(USUAL), "{list}");
    }

    #[test]
    fn variables_that_lead_somewhere_else_are_not_followed() {
        let bench = Bench::new();
        let cc = start("cc", "--version");
        let with = |name: &str| Start { given: vec!["LANG=C".into(), format!("{name}=1")], ..cc.clone() };
        for name in ["CCC_OVERRIDE_OPTIONS", "CPATH", "TOOLCHAINS", "CC_PRINT_HEADERS_FORMAT", "XCC_C_INCLUDE_PATH"] {
            assert!(follow(&bench, std::slice::from_ref(&cc), "", &[(name, "1")]).unwrap_err().contains(name));
        }
        let by_apple = [("CPATH", USUAL), ("LIBRARY_PATH", "/usr/local/lib")];
        assert!(follow(&bench, std::slice::from_ref(&cc), "", &by_apple).is_ok(), "`cc` adds them too");
        for name in ["CPATH", "SDKROOT", "DEVELOPER_DIR", "PATH", "SOMETHING_NEW"] {
            assert!(follow(&bench, &[with(name)], "", &[]).is_err(), "{name}");
        }
        // If somebody has chosen the tools and the compiler does not hear of it, it takes others.
        let without = Start { without: vec!["DEVELOPER_DIR".into()], ..cc.clone() };
        let tools = linker::xcode(&bench.environment("one", &[])).unwrap();
        let chosen = [("DEVELOPER_DIR", tools.to_str().unwrap())];
        // Where there are no others, the bench has chosen them already.
        assert_eq!(follow(&bench, std::slice::from_ref(&without), "", &[]).is_ok(), cfg!(target_os = "macos"));
        assert!(follow(&bench, std::slice::from_ref(&cc), "", &chosen).is_ok());
        assert!(follow(&bench, &[without], "", &chosen).unwrap_err().contains("DEVELOPER_DIR"));
        assert!(follow(&bench, &[with("LC_ALL"), with("ZERO_AR_DATE")], "", &[]).is_ok());
    }

    #[test]
    fn another_version_of_the_tools_makes_something_else() {
        let bench = Bench::new();
        for file in ["usr/bin/clang", "usr/bin/ld", "SDKs/MacOSX.sdk/SDKSettings.json"] {
            bench.write(&format!("tools/{file}"), "1");
        }
        let tools = bench.text("tools");
        let more = [("DEVELOPER_DIR", &*tools)];
        let programs = [("cc", "--version"), ("ar", "s /dev/null"), ("xcrun", "--show-sdk-path")];
        for (program, words) in programs.into_iter().filter(|it| is_there(it.0)) {
            let looked = follow(&bench, &[start(program, words)], "", &more).unwrap();
            let state = || bench.at("two", &more, |places, here| looked.state(places, here));
            let before = state();
            assert_eq!(state(), before);
            bench.write("tools/usr/bin/clang", program);
            assert_ne!(state(), before, "{program}");
        }
    }

    #[test]
    fn headers_count_and_what_is_next_to_them_too() {
        let bench = Bench::new();
        bench.write("system/a.h", "");
        let tools = linker::xcode(&bench.environment("one", &[])).unwrap().join("x.h");
        let header = bench.text("system/a.h");
        let report = format!("{}\ninclude/a.h\n{header}\n", tools.display());
        // It has just been written.
        std::thread::sleep(std::time::Duration::from_millis(20));
        let looked = follow(&bench, &[start("cc", "-c src/a.c -o /dev/null")], &report, &[]).unwrap();
        let state = || bench.at("two", &[], |places, here| looked.state(places, here));
        let before = state();
        let change = |file: &str, text: &str| {
            bench.write(file, text);
            state()
        };
        assert_ne!(change("system/a.h", "2"), before);
        assert_eq!(change("system/a.h", ""), before);
        assert_ne!(change(&format!("{PACKAGE}/include/a.h"), "2"), before);
        assert_eq!(change(&format!("{PACKAGE}/include/a.h"), "int a;\n"), before);
        assert_ne!(change("system/new.h", ""), before);
        assert!(follow(&bench, &[], &bench.text("system/gone.h"), &[]).unwrap_err().contains("gone.h"));
    }

    #[test]
    fn a_header_that_is_prepared_is_not_followed() {
        let bench = Bench::new();
        for header in ["-include include/a.h", "-includeinclude/a.h", "--include=include/a.h"] {
            let words = &format!("{header} -c src/a.c -o OUT/a.o");
            let looked = one(&bench, "cc", words).unwrap();
            let state = || bench.at("two", &[], |places, here| looked.state(places, here));
            let before = state();
            for prepared in ["a.h.pch", "a.h.gch"] {
                let prepared = format!("{PACKAGE}/include/{prepared}");
                bench.write(&prepared, "");
                assert_ne!(state(), before, "{prepared}");
                assert!(one(&bench, "cc", words).unwrap_err().contains(&prepared));
                fs::remove_file(bench.path(&prepared)).unwrap();
            }
        }
        // It can have made one itself, and nobody knows of what.
        ["made.h", "made.h.gch"].iter().for_each(|it| bench.write(&format!("one/{OUT}/{it}"), ""));
        let why = one(&bench, "cc", "-include OUT/made.h -c src/a.c -o OUT/a.o").unwrap_err();
        assert!(why.contains("there is") && why.contains("made.h.gch"), "{why}");
    }

    #[test]
    fn a_header_that_can_be_in_two_places_is_not_followed() {
        let bench = Bench::new();
        let (own, here) = (bench.text(&format!("one/{OUT}")), start("cc", "-I include -c src/a.c -o /dev/null"));
        let there = |words: &str| Start { folder: Some(own.clone()), ..start("cc", words) };
        bench.write(&format!("one/{OUT}/a.c"), "");
        assert!(follow(&bench, std::slice::from_ref(&here), "include/a.h\n", &[]).is_ok());
        let whole = format!("-c {own}/a.c -o {own}/a.o");
        let near = ["-includea.h", "--include=a.h", "-I.", "-iquote.", "-isystem."].map(|it| format!("{it} {whole}"));
        for words in near.into_iter().chain(["-c a.c -o a.o".into()]) {
            for starts in [[here.clone(), there(&words)], [there(&words), here.clone()]] {
                let why = follow(&bench, &starts, "include/a.h\n", &[]).unwrap_err();
                assert!(why.contains("several folders"), "{words}: {why}");
            }
        }
        // With whole paths there is no doubt.
        assert!(follow(&bench, &[here, there(&whole)], "include/a.h\n", &[]).is_ok());
    }

    #[test]
    fn what_has_more_in_it_than_its_headers_is_not_followed() {
        let bench = Bench::new();
        for (text, reason) in
            [("__asm__(\".incbin \\\"a\\\"\");", "brings in files"), ("puts(__TIME__);", "asks for the time")]
        {
            bench.write(&format!("{PACKAGE}/include/a.h"), text);
            let why = follow(&bench, &[], "include/a.h\n", &[]).unwrap_err();
            assert!(why.contains(reason) && why.contains("include/a.h"), "{why}");
        }
        // Our library would have said that there is nothing like that in the source.
        let silent = Start { plain: Vec::new(), ..start("cc", "-c src/a.c -o /dev/null") };
        assert!(follow(&bench, &[silent], "", &[]).unwrap_err().contains("nobody knows what was in src/a.c"));
    }
}
