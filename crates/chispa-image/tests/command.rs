//! The command, as somebody would run it.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};
use tempfile::TempDir;

/// One of the small real programs that come with the tests.
fn sample(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files").join(name)
}

/// Runs the command. Gives its exit code, and what it wrote on each side.
fn run<A: AsRef<std::ffi::OsStr>>(arguments: &[A]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_chispa-image")).args(arguments).output().unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (output.status.code().unwrap(), text(output.stdout), text(output.stderr))
}

fn json(output: &str) -> Value {
    serde_json::from_str(output).unwrap_or_else(|error| panic!("{error}: {output}"))
}

/// The sample with its first bytes damaged.
fn broken(directory: &TempDir) -> PathBuf {
    let mut bytes = std::fs::read(sample("macos-12")).unwrap();
    bytes[0] ^= 1;
    let path = directory.path().join("broken");
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn a_broken_file_ends_with_1_and_says_what_is_wrong() {
    let directory = tempfile::tempdir().unwrap();
    let path = broken(&directory);
    let (code, output, _) = run(&[Path::new("check"), &path]);
    assert_eq!(code, 1);
    assert_eq!(
        output,
        format!("{}: broken\n  broken  header/magic  the file does not start like a 64-bit Mach-O\n", path.display())
    );
    let (code, output, _) = run(&[Path::new("check"), Path::new("--json"), &path]);
    assert_eq!(code, 1);
    assert_eq!(
        json(&output),
        json!({
            "file": path,
            "verdict": "broken",
            "broken": [
                {"rule": "header/magic", "message": "the file does not start like a 64-bit Mach-O", "more": 0}
            ],
            "not_checked": [],
        })
    );
}

#[test]
fn what_it_cannot_check_ends_with_2() {
    let (code, output, errors) = run(&["check", "/no/such/file"]);
    assert_eq!((code, output.as_str()), (2, ""));
    assert!(errors.contains("/no/such/file"), "{errors}");
}

#[test]
fn two_programs_that_do_the_same_end_with_0() {
    let (one, other) = (sample("macos-12"), sample("macos-12-lld"));
    let (code, output, _) = run(&[Path::new("compare"), &one, &other]);
    assert_eq!(code, 0);
    let first = format!("{} and {}: equivalent", one.display(), other.display());
    let lines: Vec<_> = output.lines().collect();
    assert_eq!((lines[0], lines.len()), (&first[..], 2), "{output}");
    assert!(lines[1].starts_with("  explained  compare/addresses  at _"), "{output}");
}

#[test]
fn two_programs_that_are_not_the_same_end_with_1() {
    let directory = tempfile::tempdir().unwrap();
    let (one, other) = (sample("macos-12"), directory.path().join("other"));
    let mut bytes = std::fs::read(&one).unwrap();
    // The first instruction of `add`.
    bytes[0x730..0x734].copy_from_slice(&0x4b00_0020_u32.to_le_bytes());
    std::fs::write(&other, bytes).unwrap();
    let message = "_add is 0b000020 in the first file, and 4b000020 in the second";

    let (code, output, _) = run(&[Path::new("compare"), &one, &other]);
    assert_eq!(code, 1);
    let first = format!("{} and {}: different", one.display(), other.display());
    let same = "they are not the same, and both have the same identifier";
    let lines =
        [&first, &format!("  different  compare/code  {message}"), &format!("  different  compare/identifier  {same}")];
    assert_eq!(output.lines().collect::<Vec<_>>(), lines);

    let (code, output, _) = run(&[Path::new("compare"), &one, &other, Path::new("--json")]);
    assert_eq!(code, 1);
    assert_eq!(
        json(&output),
        json!({
            "files": [one, other],
            "conclusion": "different",
            "different": [
                {"rule": "compare/code", "message": message, "more": 0},
                {"rule": "compare/identifier", "message": same, "more": 0},
            ],
            "explained": [],
            "not_compared": [],
        })
    );
}

#[test]
fn two_programs_that_it_cannot_compare_end_with_2() {
    let directory = tempfile::tempdir().unwrap();
    let (one, other) = (sample("macos-12"), broken(&directory));
    let (code, output, _) = run(&[Path::new("compare"), &one, &other]);
    assert_eq!(code, 2);
    let first = format!("{} and {}: nothing different in what we compared", one.display(), other.display());
    let reason = "not compared  header/magic  the second file: the file does not start like a 64-bit Mach-O";
    assert_eq!(output, format!("{first}\n  {reason}\n"));
}

#[test]
fn a_mistake_in_the_arguments_explains_itself() {
    for arguments in [
        &[][..],
        &["check"],
        &["chekc", "a"],
        &["check", "a", "b"],
        &["check", "--jsno", "a"],
        &["compare", "a"],
        &["compare", "a", "b", "c"],
    ] {
        let (code, output, errors) = run(arguments);
        assert_eq!((code, output.as_str()), (2, ""), "{arguments:?}");
        assert!(errors.contains("chispa-image check [--json] <file>"), "{errors}");
        assert!(errors.contains("chispa-image compare [--json] <first> <second>"), "{errors}");
    }
}

#[test]
fn whoever_reads_the_output_can_leave_before_its_end() {
    // As `head` does. Here nobody reads any of it.
    for json in [None, Some("--json")] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let mut command = Command::new(env!("CARGO_BIN_EXE_chispa-image"));
        command.arg("compare").args(json).args([sample("macos-12"), sample("macos-12-lld")]);
        let output = command.stdout(writer).output().unwrap();
        assert_eq!((output.status.code(), String::from_utf8_lossy(&output.stderr)), (Some(0), "".into()));
    }
}
