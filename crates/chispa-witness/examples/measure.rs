//! Only to measure what it costs to look into a compiler. As the wrapper of rustc, it compiles each crate some times
//! with our library inside and as many without it, in turns, and then once more for Cargo.
//!
//! For each crate it writes a line of JSON in the file that `MEASURED` says: how many milliseconds each time took, of
//! waiting and of the processor. When we are inside, to read what we have seen is part of the wait. The library stays
//! next to that file.

use std::env;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Stdio, exit, id};
use std::time::Instant;

use chispa_process::wait;
use chispa_witness::{Witness, read_compiler};

const TURNS: usize = 5;

fn main() -> io::Result<()> {
    let words: Vec<_> = env::args_os().skip(1).collect();
    let name = words.iter().skip_while(|it| *it != "--crate-name").nth(1);
    // Cargo also asks what the compiler can do, about a crate with this name.
    if let (Some(file), Some(name)) = (env::var_os("MEASURED"), name.filter(|it| *it != "___")) {
        measure(&words, &name.to_string_lossy(), Path::new(&file))?;
    }
    exit(compiler(&words).status()?.code().unwrap_or(1));
}

fn compiler(words: &[OsString]) -> Command {
    let mut compiler = Command::new(&words[0]);
    compiler.args(&words[1..]);
    compiler
}

fn measure(words: &[OsString], name: &str, file: &Path) -> io::Result<()> {
    let folder = file.parent().expect("it is a file");
    let witness = Witness::new(folder).expect("this is a Mac with an Apple processor");
    let log = folder.join(id().to_string());
    let (mut without, mut with) = (Vec::new(), Vec::new());
    for _ in 0..TURNS {
        without.push(time(words, None)?);
        with.push(time(words, Some((&witness, &log)))?);
    }
    let line = format!("{{\"crate\":\"{name}\",\"without\":[{}],\"with\":[{}]}}\n", without.join(","), with.join(","));
    OpenOptions::new().create(true).append(true).open(file)?.write_all(line.as_bytes())?;
    fs::remove_file(log)
}

/// What the compiler takes once, with somebody who looks into it and a place for what they see.
fn time(words: &[OsString], looks: Option<(&Witness, &Path)>) -> io::Result<String> {
    let mut compiler = compiler(words);
    compiler.stdout(Stdio::null()).stderr(Stdio::null());
    let started = Instant::now();
    if let Some((witness, log)) = looks {
        witness.enter_compiler(&mut compiler, log)?;
    }
    let ended = wait(compiler.spawn()?)?;
    if let Some((_, log)) = looks {
        assert!(!matches!(read_compiler(log, &|_| None), Ok(None)), "we are inside");
    }
    let waited = started.elapsed().as_secs_f64();
    assert!(ended.status.success(), "what Cargo asks for can be compiled");
    Ok(format!("[{:.1},{:.1}]", 1000.0 * waited, 1000.0 * ended.cpu_seconds()))
}
