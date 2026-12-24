//! What Cargo asks the compiler before it compiles anything: its version, its targets and its settings.
//!
//! It asks half a dozen times in every new target directory. The answers only depend on the compiler, and
//! starting it takes longer than everything we do.

use std::fs::{self, File};
use std::io::{self, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::MetadataExt;
use std::process::Stdio;

use chispa_store::Store;
use serde::{Deserialize, Serialize};

use crate::arguments::Reason;
use crate::clippy;
use crate::compiler::Compiler;
use crate::inputs::Environment;
use crate::key::Key;
use crate::lookup::RUSTC_READS;
use crate::toolchain;

#[derive(Serialize, Deserialize)]
struct Answer {
    stdout: String,
    stderr: String,
}

/// Gives the answer to a question. It is an error if there is none that we can keep, and then nothing has
/// been said.
pub(crate) fn answer(
    compiler: &Compiler,
    args: &[String],
    target: Option<&str>,
    environment: &Environment,
    store: &Store,
) -> Result<(), Reason> {
    if args.iter().any(|it| it == "-") && !is_input_empty().unwrap_or(false) {
        return Err("the question comes with a source".into());
    }
    let mut key = Key::new("question");
    key.add("compiler", &toolchain::of(&compiler.program, target, store)?.identity.to_string());
    // Some answers have the directory of the compiler in them.
    key.add("path", &compiler.program.to_string_lossy());
    args.iter().for_each(|it| key.add("argument", it));
    for name in RUSTC_READS.iter().chain(clippy::READS.iter().filter(|_| compiler.is_clippy())) {
        if let Some(value) = environment.get(*name) {
            key.add(name, value);
        }
    }
    let key = key.digest();
    let answer = match store.records(&key).into_iter().next() {
        Some(answer) => answer,
        None => {
            let answer = ask(compiler, args)?;
            let _ = store.record(&key, &answer, &[]);
            answer
        }
    };
    let _ = io::stderr().write_all(answer.stderr.as_bytes());
    io::stdout().write_all(answer.stdout.as_bytes()).map_err(|error| format!("nobody listens: {error}"))
}

fn ask(compiler: &Compiler, args: &[String]) -> Result<Answer, Reason> {
    let output = compiler.command().args(args).stdin(Stdio::null()).output();
    let output = output.map_err(|error| format!("the compiler did not start: {error}"))?;
    if !output.status.success() {
        return Err("the compiler has no answer".into());
    }
    let text = |bytes| String::from_utf8(bytes).map_err(|_| "the answer is not text");
    Ok(Answer { stdout: text(output.stdout)?, stderr: text(output.stderr)? })
}

/// Whether our input is the one that is always empty, which is what Cargo gives.
fn is_input_empty() -> io::Result<bool> {
    let input = File::from(io::stdin().as_fd().try_clone_to_owned()?).metadata()?;
    Ok(input.rdev() == fs::metadata("/dev/null")?.rdev())
}
