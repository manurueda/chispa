//! What can be measured.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Takes one sample of each floor of a case. It gets the number of the block, so that what has to be new is new.
pub type Run = Box<dyn FnMut(usize) -> Result<Vec<Duration>, String>>;

/// Something that is measured in one go, such as the first launch of a program and then the second.
pub struct Case {
    /// The number of its task and its name, for each sample that it gives.
    pub floors: &'static [&'static str],
    /// Measures it.
    pub run: Run,
}

/// Everything that this machine can measure.
#[derive(Default)]
pub struct Cases {
    /// Those of one group will be compared, so they are measured next to each other.
    pub groups: Vec<Vec<Case>>,
    /// What this machine cannot measure, and why.
    pub left_out: Vec<String>,
}

impl Cases {
    /// Adds a group. What could not be prepared is left out, and the reason is kept.
    pub fn group(&mut self, cases: Vec<(&'static [&'static str], Result<Run, String>)>) {
        let mut group = Vec::new();
        for (floors, run) in cases {
            match run {
                Ok(run) => group.push(Case { floors, run }),
                Err(reason) => self.left_out.push(format!("{}: {reason}", floors.join(", "))),
            }
        }
        self.groups.push(group);
    }
}

/// Does something and says how long it took.
pub fn timed<T>(work: impl FnOnce() -> Result<T, String>) -> Result<Duration, String> {
    let started = Instant::now();
    let went = work();
    let took = started.elapsed();
    went.map(|_| took)
}

/// Runs a program to its end and says how long it took. What it says goes nowhere: a pipe would be measured too.
pub fn run(command: &mut Command) -> Result<Duration, String> {
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let started = Instant::now();
    let status = command.status();
    let took = started.elapsed();
    let name = command.get_program().to_string_lossy().into_owned();
    match status {
        Ok(status) if status.success() => Ok(took),
        Ok(status) => Err(format!("{name}: {status}. Once more, it says: {}", last_words(command))),
        Err(error) => Err(format!("{name}: {error}")),
    }
}

/// Runs a program for what it says on its standard output.
pub fn ask(command: &mut Command) -> Result<String, String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command.stdin(Stdio::null()).output().map_err(|error| format!("{name}: {error}"))?;
    if !output.status.success() {
        return Err(format!("{name}: {}: {}", output.status, String::from_utf8_lossy(&output.stderr)));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn last_words(command: &mut Command) -> String {
    let said = command.stderr(Stdio::piped()).output().map(|output| output.stderr).unwrap_or_default();
    String::from_utf8_lossy(&said).chars().take(1000).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_fails_is_no_sample_and_says_why() {
        let error = run(Command::new("sh").args(["-c", "echo because >&2; exit 3"])).unwrap_err();
        assert!(error.contains("because") && error.contains('3'), "{error}");
        assert!(run(&mut Command::new("no-such-program")).unwrap_err().contains("no-such-program"));
        assert!(run(Command::new("sh").args(["-c", "sleep 0.05"])).unwrap() >= Duration::from_millis(50));
    }

    #[test]
    fn what_cannot_be_prepared_is_left_out_with_its_reason() {
        let mut cases = Cases::default();
        cases.group(vec![(&["1 a"], Ok(Box::new(|_| Ok(vec![])))), (&["1 b"], Err("no such thing here".into()))]);
        assert_eq!(cases.groups[0].len(), 1);
        assert_eq!(cases.left_out, ["1 b: no such thing here"]);
    }
}
