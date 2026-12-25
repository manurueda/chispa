//! An empty command for the graphics processor. Only a Mac has it, and a small program of its own sends it.

use std::path::Path;

use crate::case::Cases;

/// Adds it, or says why not.
pub fn add(cases: &mut Cases, work: &Path) {
    cases.group(vec![(&["005.13 An empty GPU command, asleep", "005.13 An empty GPU command, awake"], prepare(work))]);
}

#[cfg(not(target_os = "macos"))]
fn prepare(_: &Path) -> Result<crate::case::Run, String> {
    Err("it is Metal, which only a Mac has".into())
}

#[cfg(target_os = "macos")]
fn prepare(work: &Path) -> Result<crate::case::Run, String> {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};
    use std::time::Duration;

    let program =
        crate::programs::helper(work, "gpu.m", include_str!("../mac/gpu.m"), &["Metal", "Foundation", "CoreGraphics"])?;
    let mut process = Command::new(program)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    let (mut ask, answers) =
        (process.stdin.take().expect("it is a pipe"), process.stdout.take().expect("it is a pipe"));
    let mut answers = BufReader::new(answers).lines();
    let mut line = move || answers.next().and_then(Result::ok).ok_or("the program for the GPU has ended");
    if line()? != "ready" {
        return Err("there is no GPU that Metal can use".into());
    }
    // It takes the time itself, so that the pipe does not count.
    let mut send = move || {
        ask.write_all(b"x").map_err(|error| error.to_string())?;
        let said = line()?;
        said.parse().map(Duration::from_nanos).map_err(|_| format!("the GPU says: {said}"))
    };
    Ok(Box::new(move |_| Ok(vec![send()?, send()?])))
}
