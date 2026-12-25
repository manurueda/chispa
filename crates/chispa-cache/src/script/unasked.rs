//! Which variables nobody there could ask for.
//!
//! The crate `cc` copies all the variables, and gives them to Apple's tools, which do not let us in. Nobody says which
//! ones they looked at, so any that we do not know counts. But a project can have one with another value in each
//! worktree, and then its scripts would run in all of them. Whoever asks for a variable has its name somewhere. So we
//! look for the beginning of the name in the script and in those tools, up to the first `_`: the rest is often put
//! together while they run, as in `CFLAGS_aarch64_apple_darwin`.
//!
//! What we cannot tell counts, as if we had not looked:
//!
//! - What only the system asks for. Its libraries are in no file of their own.
//! - Beginnings that are so short that code can compare them letter by letter.
//! - All of them, if we do not find those tools, or what they load.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io;
use std::ops::Range;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

use chispa_store::Digest;
use memchr::memmem::Finder;
use serde::{Deserialize, Serialize};

use super::looked::counts_for_c;
use crate::arguments::Reason;
use crate::cache::Cache;
use crate::inputs::Environment;
use crate::key::Key;
use crate::stamp::{Moment, Stamp};
use crate::{linker, mach};

/// Beginnings with as many letters as this, or fewer, always count.
const SHORT: usize = 3;

/// Beginnings of what the libraries of the system ask for: those of macOS that have public sources (CF, dyld, Libc,
/// libdispatch, Libinfo, libmalloc, Libnotify, libplatform, libpthread, Libsystem and objc4), what is usual in any
/// Unix, and what the libraries that a clang of macOS 27 loads have among their texts and looks like the name of a
/// variable. What has small letters, as nearly all of libmalloc, always counts.
const OF_THE_SYSTEM: &[&str] = &[
    "ACTIVITY",
    "APPLE",
    "BLOCKSIZE",
    "CLASSIC",
    "COMMAND",
    "COPYFILE",
    "DEVELOPER",
    "DIRHELPER",
    "DISPATCH",
    "DNSSD",
    "DYLD",
    "FEATUREFLAGS",
    "GUARDMALLOC",
    "HOME",
    "IPHONE",
    "LANG",
    "LANGUAGE",
    "LIBDISPATCH",
    "LIBTRACE",
    "LOCALDOMAIN",
    "LOGNAME",
    "MALLOC",
    "MSGVERB",
    "NEXT",
    "NLSPATH",
    "OBJC",
    "PLATFORM",
    "POSIXLY",
    "PTHREAD",
    "SIMULATOR",
    "SWIFT",
    "SYSINFO",
    "SYSTEM",
    "TZDIR",
    "TZFILE",
    "TZNAME",
    "USER",
    "USERNAME",
];
/// The same for whole families. The last ones choose among Apple's tools, and no public source says how.
const FAMILIES_OF_THE_SYSTEM: &[&str] = &["CF", "NS", "SDK", "TOOLCHAIN", "XC"];

/// What Cargo says of which the crate `cc` and others make names.
const IN_NAMES: [&str; 4] = ["TARGET", "HOST", "CARGO_PKG_NAME", "CARGO_MANIFEST_LINKS"];

/// How much of a file we have in memory, and how much of that we see twice, so that nothing is cut in two. Both are
/// full instructions.
const PIECE: usize = 1 << 20;
const TWICE: usize = 256;
/// How much of a beginning we look for. To compare a long text, a compiler can cut it into pieces of eight letters or
/// more, and keep each one in another place.
const ENOUGH: usize = 8;

/// The variables that nobody could ask for. If we have not looked, there are none.
#[derive(Debug, Default)]
pub(super) struct Unasked {
    names: BTreeSet<String>,
    /// The tools into which we looked.
    tools: Option<Digest>,
}

/// Whether each word is in some programs.
#[derive(Default, Serialize, Deserialize)]
struct Words(BTreeMap<String, bool>);

impl Unasked {
    /// Looks into a script and into the tools of this machine.
    pub fn find(script: &Path, digest: Digest, environment: &Environment, cache: &Cache) -> Self {
        let names = environment.keys().filter(|it| counts_for_c(it));
        let names: Vec<_> = names.filter_map(|it| Some((it, beginning(it, environment)?))).collect();
        if names.is_empty() {
            return Self::default();
        }
        let words = names.iter().map(|it| it.1).collect();
        let look = || -> Result<Self, Reason> {
            let tools = linker::tools(environment)?;
            let mut found = in_tools(&linker::programs(environment)?, &words, cache)?;
            found.extend(in_script(script, digest, &words, cache)?);
            let unasked = names.iter().filter(|it| !found.contains(it.1)).map(|it| it.0.clone());
            Ok(Self { names: unasked.collect(), tools: Some(tools) })
        };
        look().unwrap_or_default()
    }

    /// Whether nobody could ask for a variable. `tools` are those of whoever started some.
    pub fn has(&self, name: &str, tools: Option<Digest>) -> bool {
        (tools.is_none() || tools == self.tools) && self.names.contains(name)
    }
}

/// The part of a name that somebody who asks for it has to have. Nothing if that does not say enough.
fn beginning<'a>(name: &'a str, environment: &Environment) -> Option<&'a str> {
    let is_usual = name.bytes().all(|it| it.is_ascii_uppercase() || it.is_ascii_digit() || it == b'_');
    let word = name.split('_').next().filter(|it| is_usual && it.len() > SHORT)?;
    let is_of_the_system =
        OF_THE_SYSTEM.contains(&word) || FAMILIES_OF_THE_SYSTEM.iter().any(|it| word.starts_with(it));
    let is_said = IN_NAMES.iter().filter_map(|it| environment.get(*it)).any(|it| has_word(it, word));
    (!is_of_the_system && !is_said).then_some(word)
}

/// Whether one of the words of a text is this one, with small letters or without.
fn has_word(text: &str, word: &str) -> bool {
    text.split(|it: char| !it.is_ascii_alphanumeric()).any(|it| it.eq_ignore_ascii_case(word))
}

/// Which of these words are in the script. It may have them with small letters, and change them before it asks.
fn in_script(script: &Path, digest: Digest, words: &BTreeSet<&str>, cache: &Cache) -> Result<BTreeSet<String>, Reason> {
    let mut whose = Key::new("words in a script");
    whose.add("script", &digest.to_string());
    known(whose.digest(), words, cache, |words| {
        let file = File::open(script)?;
        // The names of its symbols are not for itself, and some have the directory where it was compiled.
        search(&file, &mach::parts_that_run(&file)?, words, Case::Any)
    })
}

/// Which of them are in some of the tools. They are the same for all the scripts, and some are very large.
fn in_tools(tools: &[PathBuf], words: &BTreeSet<&str>, cache: &Cache) -> Result<BTreeSet<String>, Reason> {
    let whose = as_they_are(tools)?;
    let found = known(whose, words, cache, |words| {
        let mut found = BTreeSet::new();
        for tool in tools {
            let file = File::open(tool)?;
            let whole = 0..file.metadata()?.len();
            found.extend(search(&file, &[whole], words, Case::Same)?);
        }
        if as_they_are(tools).ok() == Some(whose) { Ok(found) } else { Err(io::Error::other("they have changed")) }
    })?;
    Ok(found)
}

/// The name of some tools, which others have after an update. It is an error if somebody is changing them.
fn as_they_are(tools: &[PathBuf]) -> Result<Digest, Reason> {
    let (mut key, now) = (Key::new("words in the tools"), Moment::now());
    for tool in tools {
        let stamp = Stamp::of(tool).ok().filter(|it| it.is_older_than(now));
        let stamp = stamp.ok_or_else(|| format!("{} is changing", tool.display()))?;
        key.add(&tool.to_string_lossy(), &format!("{stamp:?}"));
    }
    Ok(key.digest())
}

/// Which of these words are there, if somebody has written it down. It only searches for the others. What was not there
/// stays written down, so whoever changes how we search has to give both keys another name.
fn known(
    whose: Digest,
    words: &BTreeSet<&str>,
    cache: &Cache,
    search: impl FnOnce(&BTreeSet<&str>) -> io::Result<BTreeSet<String>>,
) -> Result<BTreeSet<String>, Reason> {
    let mut known: BTreeMap<_, _> = cache.records::<Words>(whose).flat_map(|it| it.1.0).collect();
    let others: BTreeSet<_> = words.iter().copied().filter(|it| !known.contains_key(*it)).collect();
    if !others.is_empty() {
        let found = search(&others).map_err(|error| format!("we cannot look into them: {error}"))?;
        known.extend(others.iter().map(|it| (it.to_string(), found.contains(*it))));
        let known = Words(known.clone());
        // Without this the next one searches again.
        let _ = cache.store.replace(&whose, &known, &[]);
    }
    Ok(words.iter().filter(|it| known.get(**it) != Some(&false)).map(|it| it.to_string()).collect())
}

/// How a program has a word.
#[derive(Clone, Copy, PartialEq)]
enum Case {
    Same,
    /// Large or small letters.
    Any,
}

impl Case {
    fn of(self, bytes: &[u8]) -> Vec<u8> {
        if self == Self::Any { bytes.to_ascii_lowercase() } else { bytes.to_vec() }
    }
}

/// Which of these words are in some parts of a file, as a text or inside of the code.
fn search(file: &File, parts: &[Range<u64>], words: &BTreeSet<&str>, case: Case) -> io::Result<BTreeSet<String>> {
    let texts: Vec<_> = words.iter().map(|it| (*it, case.of(&it.as_bytes()[..it.len().min(ENOUGH)]))).collect();
    let finders: Vec<_> = texts.iter().map(|(word, text)| (*word, Finder::new(text))).collect();
    let mut found = BTreeSet::new();
    for part in parts {
        // Where an instruction starts.
        let mut at = part.start & !3;
        while at < part.end {
            let mut piece = vec![0; PIECE.min((part.end - at) as usize)];
            file.read_exact_at(&mut piece, at)?;
            found.extend(texts.iter().filter(|it| is_in_code(&piece, &it.1, case)).map(|it| it.0.to_owned()));
            let piece = case.of(&piece);
            found.extend(finders.iter().filter(|it| it.1.find(&piece).is_some()).map(|it| it.0.to_owned()));
            at += if piece.len() == PIECE { PIECE - TWICE } else { piece.len() } as u64;
        }
    }
    Ok(found)
}

/// Whether some code for Apple's processors makes the first four letters of a word out of numbers. A compiler does that
/// with a short text, instead of keeping it somewhere: `movz` has the first two letters, and a `movk` soon after it has
/// the next two for the same register.
fn is_in_code(code: &[u8], word: &[u8], case: Case) -> bool {
    /// How far apart they can be, if others that have nothing to do with them come in between.
    const NEAR: usize = 8;
    let Some([a, b, c, d]) = word.first_chunk() else { return true };
    let code = code.as_chunks().0;
    let instruction = |at: usize| code.get(at).map(|it| u32::from_le_bytes(*it));
    let puts = |it: u32, kind: u32, letters: [u8; 2]| {
        it & 0x7fe0_0000 == kind && case.of(&((it >> 5) as u16).to_le_bytes()) == letters
    };
    let follows = |at: usize, first: u32| {
        let next = (at + 1..=at + NEAR).filter_map(instruction);
        next.into_iter().any(|it| it & 0x1f == first & 0x1f && puts(it, 0x72a0_0000, [*c, *d]))
    };
    let mut all = code.iter().map(|it| u32::from_le_bytes(*it)).enumerate();
    all.any(|(at, it)| puts(it, 0x5280_0000, [*a, *b]) && follows(at, it))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::thread::sleep;
    use std::time::Duration;

    use super::super::bench::Bench;
    use super::super::log::Acts;
    use super::super::looked::Looked;
    use super::*;
    use crate::linker::testing::program;

    /// Something with another value in each worktree.
    const MINE: &str = "MYAPP_WORKTREE";

    /// Those that nobody could ask for, of some that are there, given what the script and the compiler have inside.
    fn unasked(script: &[u8], clang: &[u8], names: &[&str]) -> Vec<String> {
        let bench = Bench::new();
        fs::write(bench.path("script"), script).unwrap();
        program(&bench.path("apple/usr/bin/clang"), "");
        let whole = [fs::read(bench.path("apple/usr/bin/clang")).unwrap(), clang.to_vec()].concat();
        fs::write(bench.path("apple/usr/bin/clang"), whole).unwrap();
        sleep(Duration::from_millis(20));
        // The name of that one is in every script that has the crate `cc`, and this is none.
        find(&bench, names).names.into_iter().filter(|it| it != "CARGO_HOME").collect()
    }

    fn find(bench: &Bench, names: &[&str]) -> Unasked {
        let cache = Cache::open(&bench.path("cache"), &bench.path("cache")).unwrap();
        let script = bench.path("script");
        Unasked::find(&script, Digest::of_file(&script).unwrap(), &environment(bench, names), &cache)
    }

    /// A Mac has tools of its own, and here they are always ours.
    fn environment(bench: &Bench, names: &[&str]) -> Environment {
        let tools = bench.text("apple");
        let names = names.iter().map(|it| (*it, "1"));
        let more: Vec<_> = names.chain([("DEVELOPER_DIR", &*tools), ("CARGO_PKG_NAME", "sound-sys")]).collect();
        bench.environment("one", &more)
    }

    #[test]
    fn a_variable_counts_if_its_beginning_is_somewhere() {
        let is_unasked = |script: &[u8], clang: &[u8]| !unasked(script, clang, &[MINE]).is_empty();
        assert!(is_unasked(b"CFLAGS", b"SDKROOT\0MYAP\0MY_APP"));
        // The rest of the name can come later, and the letters can be made large.
        for script in [&b"MYAPP_WORKTREE"[..], b"CCMYAPP", b"myapp", b"for MyApp"] {
            assert!(!is_unasked(script, b""), "{}", String::from_utf8_lossy(script));
        }
        assert!(!is_unasked(b"", b"\0MYAPP_\0"));
        // Apple's tools ask with the letters that they have.
        assert!(is_unasked(b"", b"\0myapp\0"));
    }

    #[test]
    fn a_long_beginning_can_be_in_pieces() {
        const LONG: &str = "MYAPPLICATION_WORKTREE";
        assert_eq!(unasked(b"ATION MYAPPLIC", b"", &[LONG]), [""; 0]);
        assert_eq!(unasked(b"ATION MYAPPLI", b"", &[LONG]), [LONG]);
    }

    #[test]
    fn what_we_cannot_tell_counts() {
        let names = [
            "ABC",
            "APP_PORT",
            "CFNEW",
            "DEVELOPER_NEW",
            "HOME",
            "LANG",
            "LIBDISPATCH_NEW",
            "MYAPP_Worktree",
            "MYAPP-X",
            "MallocNew",
            "NSNew",
            "OBJC_NEW",
            "SDKNEW",
            "TZ",
            "USER",
            "XCODE_NEW",
            "_MYAPP",
            "__MYAPP",
            "myapp",
            // The script can make them out of what Cargo says.
            "AARCH64_CC",
            "DARWIN_CC",
            "SOUND_NO_PKG_CONFIG",
        ];
        assert_eq!(unasked(b"", b"", &names), [""; 0]);
        // Nobody even looks for one that is so short: code can have it in ways that we would not see.
        let begins = |name: &str| beginning(name, &Environment::new()).map(str::len);
        assert_eq!([begins("APP_PORT"), begins("PORT_APP")], [None, Some(4)]);
        let others = ["ABCD", "MYAPP", "MYAPP_1", "SOUNDS_X"];
        assert_eq!(unasked(b"", b"", &others), others);
        // Those that everybody knows are not of the project, and do not count for another reason.
        assert_eq!(unasked(b"", b"", &["TERM", "SHLVL", "OPT_LEVEL"]), [""; 0]);
    }

    /// `mov w8, #0x594d; movk w8, #0x5041, lsl #16`, which is how clang compares a text with `MYAP`.
    const PUT: u32 = 0x5280_0000 | 0x594d << 5 | 8;
    const THEN: u32 = 0x72a0_0000 | 0x5041 << 5 | 8;
    const OTHER: u32 = 0xd503_201f;

    fn code(instructions: &[u32]) -> Vec<u8> {
        instructions.iter().flat_map(|it| it.to_le_bytes()).collect()
    }

    #[test]
    fn a_text_can_be_inside_of_the_code() {
        let has = |instructions: &[u32]| is_in_code(&code(instructions), b"MYAPP", Case::Same);
        assert!(has(&[PUT, THEN]) && has(&[OTHER, PUT, OTHER, OTHER, THEN]));
        // The same in a register with 64 bits, where more letters come later.
        assert!(has(&[PUT | 1 << 31, THEN | 1 << 31]));
        assert!(!has(&[PUT]) && !has(&[THEN]) && !has(&[THEN, PUT]) && !has(&[PUT, THEN + 1]) && !has(&[PUT, OTHER]));
        let small = [PUT | 0x2020 << 5, THEN | 0x2020 << 5];
        assert!(is_in_code(&code(&small), b"myapp", Case::Any) && !has(&small));
        assert!(is_in_code(&code(&[PUT, THEN]), b"myapp", Case::Any));

        assert_eq!(unasked(&code(&[PUT, THEN]), b"", &[MINE]), [""; 0]);
        assert_eq!(unasked(&code(&[PUT, OTHER]), b"", &[MINE]), [MINE]);
    }

    #[test]
    fn nothing_is_lost_between_two_pieces_of_a_file() {
        let dir = tempfile::tempdir().unwrap();
        for (text, word) in [(b"MYAPP".to_vec(), "MYAPP"), (code(&[PUT, OTHER, THEN]), "MYAPP")] {
            // Code is always at a multiple of four.
            for at in [0, PIECE - TWICE - 4, PIECE - TWICE, PIECE - 8, PIECE - 4, PIECE, PIECE + 4, 2 * PIECE] {
                let mut bytes = vec![b'.'; 2 * PIECE + 100];
                bytes[at..at + text.len()].copy_from_slice(&text);
                fs::write(dir.path().join("file"), &bytes).unwrap();
                let file = File::open(dir.path().join("file")).unwrap();
                let whole = 0..bytes.len() as u64;
                let found = search(&file, &[whole], &[word, "ANOTHER"].into(), Case::Same).unwrap();
                assert_eq!(found, [word.to_string()].into(), "{at}");
            }
        }
    }

    #[test]
    fn if_we_do_not_know_the_tools_everything_counts() {
        let bench = Bench::new();
        bench.write("script", "");
        assert!(find(&bench, &[MINE]).has(MINE, None));
        let clang = bench.path("apple/usr/bin/clang");
        fs::write(&clang, crate::mach::small::loading(&[&["@rpath/libnew.dylib"]])).unwrap();
        sleep(Duration::from_millis(20));
        assert!(!find(&bench, &[MINE]).has(MINE, None));
        fs::remove_file(clang).unwrap();
        assert!(!find(&bench, &[MINE]).has(MINE, None));
    }

    #[test]
    fn each_tool_is_read_once_and_again_when_it_is_another_one() {
        let bench = Bench::new();
        bench.write("script", "");
        let words = |list: &[&'static str]| -> BTreeSet<&'static str> { list.iter().copied().collect() };
        let cache = Cache::open(&bench.path("cache"), &bench.path("cache")).unwrap();
        let tools = || linker::programs(&environment(&bench, &[])).unwrap();
        let whose = as_they_are(&tools()).unwrap();
        let ask = |list: &[&'static str], expected: &[&'static str]| {
            let mut asked = Vec::new();
            let search = |it: &BTreeSet<&str>| {
                asked.extend(it.iter().map(|it| it.to_string()));
                Ok([String::from("MYAPP")].into())
            };
            let found = known(whose, &words(list), &cache, search).unwrap();
            assert_eq!(asked, expected);
            found.into_iter().collect::<Vec<_>>()
        };
        assert_eq!(ask(&["MYAPP", "OTHER"], &["MYAPP", "OTHER"]), ["MYAPP"]);
        assert_eq!(ask(&["MYAPP", "OTHER"], &[]), ["MYAPP"]);
        assert_eq!(ask(&["MORE", "OTHER"], &["MORE"]), [""; 0]);
        // Whoever cannot search does not know.
        let fails = |_: &BTreeSet<&str>| Err(io::Error::other("no"));
        assert!(known(whose, &words(&["NEVER"]), &cache, fails).is_err());

        program(&bench.path("apple/usr/bin/libtool"), "MYAPP");
        sleep(Duration::from_millis(20));
        assert_ne!(as_they_are(&tools()).unwrap(), whose);
    }

    /// What the result of a script goes by in a worktree with a variable of its own.
    #[test]
    fn a_variable_of_the_project_is_nothing_new_for_a_script_in_c() {
        let bench = Bench::new();
        bench.write("script", "CFLAGS");
        sleep(Duration::from_millis(20));
        let copied = |loaded: &[&str]| Acts {
            has_copied: true,
            loaded: loaded.iter().map(|it| bench.text(it)).collect(),
            ..Acts::default()
        };
        let state = |acts: &Acts, more: &[(&str, &str)]| {
            let tools = bench.text("apple");
            let more = [&[("DEVELOPER_DIR", &*tools)][..], more].concat();
            bench.at("one", &more, |places, here| {
                let names: Vec<_> = more.iter().map(|it| it.0).collect();
                places.unasked.set(find(&bench, &names)).unwrap();
                Looked::take(&super::super::bench::ran(Acts::default()), acts, places, here).unwrap().1
            })
        };
        let usual = state(&copied(&[]), &[]);
        assert_eq!(state(&copied(&[]), &[(MINE, "one")]), usual);
        assert_ne!(state(&copied(&[]), &[("CFLAGS", "one")]), state(&copied(&[]), &[("CFLAGS", "two")]));
        assert_ne!(state(&copied(&[]), &[("LANG", "one")]), usual);
        // If it asks for it, it knows the name.
        let mut asks = copied(&[]);
        asks.seen.variables.insert(MINE.into());
        assert_ne!(state(&asks, &[(MINE, "one")]), state(&asks, &[(MINE, "two")]));
        // The copy may be for something in a library, where we have not looked.
        let with_library = copied(&["script"]);
        assert_ne!(state(&with_library, &[(MINE, "one")]), state(&with_library, &[]));
    }

    #[test]
    fn what_we_know_of_other_tools_is_worth_nothing() {
        let bench = Bench::new();
        bench.write("script", "");
        let unasked = find(&bench, &[MINE]);
        let tools = linker::tools(&environment(&bench, &[])).unwrap();
        assert!(unasked.has(MINE, Some(tools)) && unasked.has(MINE, None));
        assert!(!unasked.has(MINE, Some(Digest::of(b"others"))) && !unasked.has("CFLAGS", None));
    }

    /// What clang, `ar` and `ranlib` read by their public sources. If one is not found in Apple's, looking says
    /// nothing.
    #[test]
    #[cfg(target_os = "macos")]
    fn the_tools_of_this_mac_have_the_names_that_they_are_known_to_read() {
        const READ: [&str; 11] = [
            "CLANG_CONFIG_PATH",
            "COMPILER_PATH",
            "CPATH",
            "CPLUS_INCLUDE_PATH",
            "FORCE_CLANG_DIAGNOSTICS_CRASH",
            "IPHONEOS_DEPLOYMENT_TARGET",
            "LIBRARY_PATH",
            "MACOSX_DEPLOYMENT_TARGET",
            "OBJCPLUS_INCLUDE_PATH",
            "SOURCE_DATE_EPOCH",
            "ZERO_AR_DATE",
        ];
        let bench = Bench::new();
        bench.write("script", "");
        let cache = Cache::open(&bench.path("cache"), &bench.path("cache")).unwrap();
        // Without the names that choose other tools, because these are the ones of this Mac.
        let names = READ.iter().filter(|it| !["CLANG_CONFIG_PATH", "COMPILER_PATH"].contains(it));
        let names: Vec<_> = names.chain(&[MINE]).map(|it| (*it, "1")).collect();
        let environment = bench.environment("one", &names);
        let look = || {
            let started = std::time::Instant::now();
            let words = READ.iter().chain(&[MINE]).filter_map(|it| beginning(it, &environment)).collect();
            let tools = linker::programs(&environment).unwrap();
            let found = in_tools(&tools, &words, &cache).unwrap();
            println!("{} words in {} programs: {:?}", words.len(), tools.len(), started.elapsed());
            found
        };
        let missing: Vec<_> =
            READ.iter().filter_map(|it| beginning(it, &environment)).filter(|it| !look().contains(*it)).collect();
        assert_eq!(missing, [""; 0]);
        assert!(!look().contains("MYAPP"));
        assert!(Unasked::find(&bench.path("script"), Digest::of(b""), &environment, &cache).has(MINE, None));
    }
}
