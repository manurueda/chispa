//! Compares machine code, written as text.

use std::collections::HashMap;

/// What is before the hash in the name of a function: how long the hash is, and its first letter.
const HASH: &str = "17h";

/// Whether two versions of a crate have the same code, whatever they call their own functions.
///
/// What a crate calls a function ends with a hash, and in the hash there is how many `impl` blocks are before. So a
/// crate that has its own copy of something can have another name for it. The names that it needs from others have
/// to be the same.
pub fn is_same(before: &str, after: &str) -> bool {
    before == after || with_numbers(before) == with_numbers(after)
}

/// The same text without the hash of each file of the source, which is there for debuggers.
pub fn without_sources(assembly: &str) -> String {
    let lines = assembly.lines().map(|it| match it.rsplit_once(" md5 0x") {
        Some((file, _)) if file.trim_start().starts_with(".file") => file,
        _ => it,
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// The same text with a number in the place of the hash of each function that it has, in order.
fn with_numbers(assembly: &str) -> String {
    let labels = assembly.lines().filter_map(|it| it.strip_suffix(':')?.rsplit_once(HASH));
    let own: HashMap<&str, usize> = labels.enumerate().map(|(number, (_, hash))| (hash, number)).collect();
    let is_in_name = |it: char| it.is_alphanumeric() || "_$.".contains(it);
    let words = assembly.split_inclusive(|it| !is_in_name(it)).map(|word| {
        let name = word.trim_end_matches(|it| !is_in_name(it));
        match name.rsplit_once(HASH).and_then(|(start, hash)| Some((start, own.get(hash)?))) {
            Some((start, number)) => format!("{start}{number}{}", &word[name.len()..]),
            None => word.to_owned(),
        }
    });
    words.collect()
}

#[test]
fn only_the_hash_of_a_source_can_change() {
    let code = |hash: &str| format!("\t.file\t1 \"a md5 0xb.rs\" md5 0x{hash}\n\t.ascii\t\"a md5 0x{hash}\"\n");
    assert_eq!(without_sources(&code("1")), "\t.file\t1 \"a md5 0xb.rs\"\n\t.ascii\t\"a md5 0x1\"");
}

#[test]
fn only_the_names_of_its_own_functions_can_change() {
    let code = |own: &str, other: &str| {
        // On Linux the name is also in the one of a section.
        let section = format!("\t.section .text._f17h{own}E,\"ax\"\n");
        format!("{section}_f17h{own}E:\n\tbl _g17h{other}E\n\tret\n_h17h33E:\n\tadrp x8, _f17h{own}E@PAGE\n\tret\n")
    };
    assert!(is_same(&code("11", "22"), &code("11", "22")));
    assert!(is_same(&code("11", "22"), &code("44", "22")));
    assert!(!is_same(&code("11", "22"), &code("11", "44")));
    assert!(!is_same(&code("11", "22"), &code("11", "22").replace("x8", "x9")));
    assert!(!is_same(&code("11", "22"), &code("11", "22").replace("_f17h", "_e17h")));
}
