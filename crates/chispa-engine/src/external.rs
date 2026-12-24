//! An engine that is a program of its own.
//!
//! It is called as `adapter describe`, and as `adapter test --root DIR [--target-dir DIR] [--again] --
//! ARGS` from the directory where the person is; `check`, `clippy` and `build` work the same way. It prints one
//! [`Event`] per line on standard output, and what people should read on standard error.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::{Answer, Description, Engine, Event, Outcome, Question, read};

/// How long an engine may take to say who it is. Every question waits for that, whoever answers it.
const PATIENCE: Duration = Duration::from_secs(10);

/// An engine that is a program of its own.
pub struct External {
    adapter: PathBuf,
    patience: Duration,
}

impl External {
    /// The engine behind this program.
    pub fn new(adapter: PathBuf) -> Self {
        Self { adapter, patience: PATIENCE }
    }
}

impl Engine for External {
    fn describe(&self, dir: &Path) -> Result<Description, String> {
        let mut adapter = Command::new(&self.adapter);
        adapter.arg("describe").current_dir(dir);
        let mut lines = Vec::new();
        chispa_process::within(self.patience, &AtomicBool::new(false), |stop| {
            chispa_process::run_and_read(adapter, stop, &mut |line| lines.push(line.to_owned()))
        })
        .map_err(|error| format!("{} did not start: {error}", self.adapter.display()))?;
        match lines.iter().map(|line| serde_json::from_str(line)).next() {
            Some(Ok(Event::Describe(description))) => Ok(description),
            Some(Ok(Event::Unanswered(why))) => Err(why.to_string()),
            _ => Err(format!("{} did not say who it is", self.adapter.display())),
        }
    }

    fn answer(&self, question: &Question, stop: &AtomicBool, _: &mut dyn FnMut(&str)) -> Answer {
        let mut adapter = Command::new(&self.adapter);
        adapter.current_dir(&question.dir).arg(question.action.name()).arg("--root").arg(&question.root);
        if let Some(dir) = &question.target_dir {
            adapter.arg("--target-dir").arg(dir);
        }
        adapter.args(question.again.then_some("--again"));
        adapter.envs(question.environment());
        adapter.arg("--").args(&question.args);
        let mut lines = Vec::new();
        let ended = chispa_process::run_and_read(adapter, stop, &mut |line| lines.push(line.to_owned()));
        let mut answer = read(lines);
        match ended {
            Err(error) => answer.outcome = Outcome::Unanswered(format!("the engine did not start: {error}")),
            // It may have concluded something before it was killed, but not everything it started was done.
            Ok(ended) if ended.status.code().is_none() => {
                answer.outcome = Outcome::Unanswered(format!("the engine did not finish: {}", ended.status));
            }
            Ok(_) => {}
        }
        answer
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::Action;

    const WHO: &str =
        r#"{"describe":{"engine":"sh","version":"1","checks_borrows":true,"runs_tests":true,"targets":[]}}"#;

    fn ask(script: &str) -> (Result<Description, String>, Answer) {
        let dir = tempfile::tempdir().unwrap();
        let adapter = dir.path().join("adapter");
        std::fs::write(&adapter, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&adapter, std::fs::Permissions::from_mode(0o755)).unwrap();
        let engine = External::new(adapter);
        let question = Question {
            root: "/work".into(),
            dir: dir.path().into(),
            action: Action::Test,
            args: vec!["-p".into(), "leaf crate".into()],
            target_dir: Some("/work/other target".into()),
            again: false,
            doubtful: Vec::new(),
            color: false,
            rustc_wrapper: None,
            temporary: Some("/tmp/its own/".into()),
            variables: Vec::new(),
            around: None,
        };
        (engine.describe(dir.path()), engine.answer(&question, &AtomicBool::new(false), &mut |_| ()))
    }

    #[test]
    fn it_is_asked_with_words_and_answers_with_lines() {
        let (who, answer) = ask(&format!(
            r#"echo '{WHO}'
[ "$1" = describe ] && exit
echo "$#: $*" >&2
[ "$*" = "test --root /work --target-dir /work/other target -- -p leaf crate" ] && [ $# = 8 ] || exit 3
[ "$TMPDIR" = "/tmp/its own/" ] || exit 4
echo '{{"test":{{"name":"a","result":"passed"}}}}'
echo '{{"done":{{"result":"passed","tests":1,"cpu_seconds":0.1}}}}'"#
        ));
        assert_eq!(who.unwrap().engine, "sh");
        assert_eq!(answer.outcome, Outcome::Passed);
    }

    #[test]
    fn one_that_hangs_does_not_keep_the_others_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let adapter = dir.path().join("adapter");
        std::fs::write(&adapter, "#!/bin/sh\nsleep 60\n").unwrap();
        std::fs::set_permissions(&adapter, std::fs::Permissions::from_mode(0o755)).unwrap();
        let engine = External { adapter, patience: Duration::from_millis(100) };
        let started = std::time::Instant::now();
        assert!(engine.describe(dir.path()).unwrap_err().contains("did not say who it is"));
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn what_goes_wrong_is_not_an_answer() {
        let doubt = |script: &str| match ask(script).1.outcome {
            Outcome::Unanswered(why) => why,
            other => panic!("{script}: {other:?}"),
        };
        assert!(doubt("exit 0").contains("stopped before finishing"));
        assert!(doubt(&format!("echo '{WHO}'; echo hello")).contains("do not understand"));
        let done = r#"{"done":{"result":"passed","tests":0,"cpu_seconds":0}}"#;
        assert!(doubt(&format!("echo '{WHO}'; echo '{done}'; kill -9 $$")).contains("signal: 9"));
        assert!(ask("echo hello").0.unwrap_err().contains("did not say who it is"));
        assert!(External::new("/nowhere".into()).describe(Path::new("/")).unwrap_err().contains("did not start"));
    }
}
