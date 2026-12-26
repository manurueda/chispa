//! A short way to write answers in tests.
//!
//! Words separated by spaces: `a+` passed, `a-` failed and `a~` was ignored. With `=` behind it was reused, and `a=` is
//! short for `a+=`. `lib/a+` lives in the program `lib`, and `lib/*-` is that whole program. `E0308@lib.rs:3` is an
//! error with its code and place. `!` is a failure without a reason, and `?killed` is no answer.

use std::collections::BTreeSet;
use std::time::Duration;

use chispa_engine::Answer;
use serde_json::{Value, json};

use crate::command::Command;
use crate::time::Time;
use crate::trial::{ROUNDS, Rerun, Ruling, judge};
use crate::verdict::{STOCK, Stock, Subject, Verdict};

/// What `engine` answers. It goes through the same door as the answer of a real one.
pub fn says(engine: &str, words: &str) -> Answer {
    let mut lines = vec![json!({"describe": {
        "engine": engine, "version": "1.0", "checks_borrows": true, "runs_tests": true, "targets": []
    }})];
    let (mut result, mut tests) = ("passed", 0);
    for word in words.split_whitespace() {
        if let Some(reason) = word.strip_prefix('?') {
            lines.push(json!({"unanswered": {"reason": reason}}));
        } else if word == "!" {
            result = "failed";
        } else if let Some((code, at)) = word.split_once('@') {
            result = "failed";
            lines.push(json!({"error": {
                "code": some(code), "at": some(at), "message": format!("{engine} refuses it")
            }}));
        } else {
            let (test, is_reused) = word.strip_suffix('=').map_or((word, false), |it| (it, true));
            let (name, ended) = match test.split_at(test.len() - 1) {
                (name, "+") => (name, "passed"),
                (name, "-") => (name, "failed"),
                (name, "~") => (name, "ignored"),
                _ if is_reused => (test, "passed"),
                _ => panic!("{word}: a test ends in +, -, ~ or ="),
            };
            let (program, name) = name.rsplit_once('/').map_or((None, name), |(program, name)| (Some(program), name));
            if ended == "failed" {
                result = "failed";
            }
            tests += 1;
            let name = some(name).filter(|it| *it != "*");
            lines.push(json!({"test": {"program": program, "name": name, "result": ended, "cached": is_reused}}));
        }
    }
    lines.push(json!({"done": {"result": result, "tests": tests, "cpu_seconds": 1.0}}));
    chispa_engine::read(lines.iter().map(Value::to_string))
}

fn some(text: &str) -> Option<&str> {
    Some(text).filter(|it| !it.is_empty())
}

/// Somebody asking `command` about a source that is always the same.
pub fn about(command: &str) -> Subject {
    Subject {
        snapshot: "a1".repeat(32).parse().unwrap(),
        environment: "e2".repeat(32).parse().unwrap(),
        left: None,
        command: Command { dir: String::new(), args: command.split_whitespace().map(Into::into).collect() },
    }
}

/// What comes of a verdict when stock Rust says this, and both say the same each time that they are asked.
pub fn settle(verdict: &Verdict, words: &str) -> Verdict {
    settle_with(verdict, says(STOCK, words))
}

/// The same with an answer of stock Rust that cannot be written in this way.
pub fn settle_with(verdict: &Verdict, stock: Answer) -> Verdict {
    let stock = Stock::new(verdict.subject().clone(), stock, "1.0").unwrap();
    let again = Rerun { engine: verdict.last().clone(), stock: stock.clone(), where_asked: None };
    match judge(verdict, &stock, &vec![again; ROUNDS], &BTreeSet::new(), at(2)).unwrap() {
        Ruling::Settled { verdict, .. } => verdict,
        other => panic!("{other:?}"),
    }
}

/// So many seconds after the beginning.
pub fn at(seconds: u64) -> Time {
    Time::default() + Duration::from_secs(seconds)
}
