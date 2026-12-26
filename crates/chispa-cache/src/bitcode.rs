//! Texts in the bitcode of LLVM.
//!
//! A program with `lto` is optimized in one go with all that it uses. So its libraries have bitcode for it, where every
//! value takes no more bits than it needs. A text can start in the middle of a byte there, and whoever looks for its
//! bytes does not find them.

use std::fs::File;
use std::{io, iter};

use crate::roots::is_in_file;
use crate::ties;

/// How a letter is written: in how many bits, which, and those of them that can be others.
type Way = (usize, fn(u16) -> u16, u16);

/// The letters are as they are (`CST_CODE_STRING`).
const PLAIN: Way = (8, |it| it, 0);

/// The text ends as they do in C, and is ASCII. So the highest bit is not there (`CST_CODE_CSTRING`).
const OF_C: Way = (7, |it| it, 0);

/// What is for the assembler goes in a list of numbers, so each letter is two groups of six bits. The highest bit of a
/// group says whether there is another one (`EmitVBR`). The lowest one of the second group tells small letters from
/// capitals, and the assembler takes both.
const FOR_THE_ASSEMBLER: Way = (12, |it| (it >> 5) << 6 | 1 << 5 | it & 31, 1 << 6);

/// Whether a library may have the assembler read a file, once somebody makes the machine code of a program with it.
pub(crate) fn assembles_files(library: &File) -> io::Result<bool> {
    has(library, &ties::READ_BY_THE_ASSEMBLER, &[FOR_THE_ASSEMBLER])
}

/// Whether one of these texts is in the bitcode of a library, whatever it is for.
pub(crate) fn has_any(library: &File, texts: &[&str]) -> io::Result<bool> {
    let parts: Vec<_> = texts.iter().map(|it| longest_ascii(it)).collect();
    has(library, &parts, &[PLAIN, OF_C, FOR_THE_ASSEMBLER])
}

/// The longest part of a text that is ASCII. For some parts of LLVM any other letter is a negative number, which takes
/// more bits than we want to know. Whoever looks for a part finds the text too.
fn longest_ascii(text: &str) -> &str {
    text.split(|it: char| !it.is_ascii()).max_by_key(|it| it.len()).unwrap_or_default()
}

/// Whether one of these texts is in the bitcode of a file, written in one of these ways.
fn has(file: &File, texts: &[&str], ways: &[Way]) -> io::Result<bool> {
    let traces: Vec<_> = texts.iter().flat_map(|text| ways.iter().flat_map(move |way| traces(text, *way))).collect();
    let longest = traces.iter().map(Vec::len).max().unwrap_or_default().max(1);
    let whole = 0..file.metadata()?.len();
    is_in_file(file, &[whole], longest, |piece| traces.iter().any(|it| is_in(piece, it)))
}

/// Whether a piece of a file has a trace. It looks around each byte that is like the first one that we know whole.
fn is_in(piece: &[u8], trace: &[(u8, u8)]) -> bool {
    // A very short text may have none, and then nobody can say that it is not there.
    let Some(at) = trace.iter().position(|it| it.1 == u8::MAX) else { return true };
    let starts_at = |start: usize| {
        let mut bytes = piece[start..].iter();
        trace.iter().all(|(byte, known)| bytes.next().is_some_and(|it| it & known == *byte))
    };
    memchr::memchr_iter(trace[at].0, piece.get(at..).unwrap_or_default()).any(starts_at)
}

/// What there is in bitcode if it has a text, for each bit of a byte where it can start: some bytes, and which bits of
/// them have to be so. The lowest bit of a byte comes first.
fn traces(text: &str, (size, way, others): Way) -> impl Iterator<Item = Vec<(u8, u8)>> {
    let bits = text.bytes().flat_map(|letter| {
        let (letter, known) = (way(letter.into()) & !others, !others);
        (0..size).map(move |at| [letter, known].map(|it| it >> at & 1 == 1))
    });
    let bits: Vec<_> = bits.collect();
    (0..8).map(move |start| {
        let bits: Vec<_> = iter::repeat_n([false; 2], start).chain(bits.iter().copied()).collect();
        bits.chunks(8).map(byte).collect()
    })
}

/// A byte, and which bits of it have to be so, given both for each bit from the lowest one on.
fn byte(bits: &[[bool; 2]]) -> (u8, u8) {
    let all = |which: usize| bits.iter().rev().fold(0, |byte, it| byte << 1 | u8::from(it[which]));
    (all(0), all(1))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::process::Command;

    use super::*;
    use crate::roots::PIECE;

    /// Compiles a library with the real compiler.
    fn library(dir: &Path, source: &str, option: &str) -> File {
        fs::write(dir.join("leaf.rs"), source).unwrap();
        let mut rustc = Command::new("rustc");
        let rustc = rustc.args(["leaf.rs", "--crate-type=lib", "--edition=2021", option]);
        assert!(rustc.current_dir(dir).status().unwrap().success());
        File::open(dir.join("libleaf.rlib")).unwrap()
    }

    /// Whoever updates Rust finds out here whether LLVM still writes this as we think.
    #[test]
    fn a_library_says_whether_the_assembler_will_read_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let assembles = |source: &str, option: &str| assembles_files(&library(dir.path(), source, option)).unwrap();
        for option in ["-Clinker-plugin-lto", "-Cembed-bitcode=yes"] {
            for directive in [".incbin", ".include", ".IncBin"] {
                // Each one starts at another bit.
                for before in ["a", "ab", "abc"].map(|it| format!("pub fn {it}() {{}}\n")) {
                    let of_all = format!("{before}core::arch::global_asm!(\"/* {directive} */\");\n");
                    assert!(assembles(&of_all, option), "{of_all} with {option}");
                    let of_one =
                        format!("pub fn one() {{\n    unsafe {{ core::arch::asm!(\"/* {directive} */\") }}\n}}\n");
                    assert!(assembles(&format!("{before}{of_one}"), option), "{before}{of_one} with {option}");
                }
            }
            let other =
                "pub fn one() -> &'static str {\n    unsafe { core::arch::asm!(\"nop\") };\n    \".include\"\n}\n";
            assert!(!assembles(other, option), "with {option}");
        }
    }

    /// The place of each one has another length, so that the next one starts at another bit.
    #[test]
    fn a_library_has_the_places_that_its_code_says() {
        const MANY: usize = 60;
        let dir = tempfile::tempdir().unwrap();
        let place = |way: &str, number: usize| format!("/home/{way}/w{number}/leaf");
        let functions = (0..MANY).map(|it| {
            let rest = "x".repeat(it);
            let [plain, of_c, code] = ["plain", "of-c", "code"].map(|way| place(way, it) + &rest);
            format!(
                "pub fn plain_{it}() -> &'static str {{ \"{plain}\" }}\n\
                 pub fn of_c_{it}() -> &'static core::ffi::CStr {{ c\"{of_c}\" }}\n\
                 core::arch::global_asm!(\"/* {code} */\");\n"
            )
        });
        let library = library(dir.path(), &functions.collect::<String>(), "-Clinker-plugin-lto");
        let bytes = fs::read(dir.path().join("libleaf.rlib")).unwrap();
        for way in ["plain", "of-c", "code"] {
            let is_hidden = |place: &String| memchr::memmem::find(&bytes, place.as_bytes()).is_none();
            let places: Vec<_> = (0..MANY).map(|it| place(way, it)).collect();
            let unseen: Vec<_> = places.iter().filter(|it| !has_any(&library, &[it.as_str()]).unwrap()).collect();
            assert_eq!(unseen, [""; 0]);
            assert!(places.iter().any(is_hidden), "{way}: all of them are there byte by byte, so nobody needs this");
        }
        assert!(!has_any(&library, &["/home/plain/v1/leaf", "/home/plains"]).unwrap());
        assert!(has_any(&library, &["/home/plain/v1/leaf", "/home/plain/w1/leaf"]).unwrap());
        assert!(has_any(&library, &["/ñ"]).unwrap(), "of so little nobody can say that it is not there");
    }

    #[test]
    fn letters_that_are_not_ascii_are_left_out() {
        assert_eq!(longest_ascii("/home/josé/work/one"), "/work/one");
        assert_eq!(longest_ascii("/home/one"), "/home/one");
        assert_eq!(longest_ascii("ñ"), "");
    }

    #[test]
    fn it_can_start_at_any_bit_and_have_capitals() {
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("library");
        let assembles = |text: &str, start: usize| {
            let groups = text.bytes().flat_map(|it| [it & 31 | 32, it >> 5]);
            let bits = groups.flat_map(|group| (0..6).map(move |at| group >> at & 1));
            let bits: Vec<_> = iter::repeat_n(1, start).chain(bits).chain([1; 3]).collect();
            let byte = |bits: &[u8]| bits.iter().rev().fold(0, |byte, bit| byte << 1 | bit);
            fs::write(&library, bits.chunks(8).map(byte).collect::<Vec<_>>()).unwrap();
            assembles_files(&File::open(&library).unwrap()).unwrap()
        };
        for start in 0..8 {
            for text in [".incbin", ".INCBIN", "a .Include \"b\""] {
                assert!(assembles(text, start), "{text} from bit {start} on");
            }
            for text in ["", ".incbi", ".incbix", "include"] {
                assert!(!assembles(text, start), "{text} from bit {start} on");
            }
        }
    }

    /// A file is read in pieces, and a text can start in one of them and end in the next.
    #[test]
    fn a_long_text_is_found_wherever_it_is_next_to_a_short_one() {
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("library");
        let long = "/home/of/somebody/with/a/long/name";
        let has = |bytes: &[u8]| {
            fs::write(&library, bytes).unwrap();
            has_any(&File::open(&library).unwrap(), &["/home/w", long]).unwrap()
        };
        let nothing = vec![0; 3 * PIECE];
        assert!(!has(&nothing));
        for at in [0, PIECE - 1, PIECE + 1 - long.len(), 2 * PIECE + 1 - long.len(), 3 * PIECE - long.len()] {
            let mut bytes = nothing.clone();
            bytes[at..at + long.len()].copy_from_slice(long.as_bytes());
            assert!(has(&bytes), "{at}");
        }
    }
}
