//! What people ask all the time costs what `costs.md` says. Nobody makes it cost more without anybody noticing.

#![cfg(target_os = "linux")]

use std::io::{Write, stderr};

use chispa_bench::questions::{self, Size};
use chispa_bench::table;

/// The table that everybody can read.
const TABLE: &str = include_str!("costs.md");

const HELP: &str = "If this has to cost more, because people get something for it, put this table in \
crates/chispa/tests/costs.md and say in the commit what they get. If it costs less now, put it there too, so that nobody \
can give it back without noticing.";

/// On a machine that others keep busy it sometimes costs more, as if somebody looked at the source once or twice more.
/// So the numbers have to be others every time that somebody asks.
const TIMES: usize = 3;

#[test]
fn what_people_ask_all_the_time_costs_what_the_table_says() {
    if !questions::can_count() {
        // `tests.yml` installs it.
        return say("There is no strace here, so nobody counts what people ask all the time.");
    }
    let ask = || questions::ask(env!("CARGO_BIN_EXE_chispa").as_ref(), Size::SMALL).unwrap();
    let mut answers = ask();
    if std::env::var_os("GITHUB_ACTIONS").is_none() {
        // The libraries of the system count too, and each Linux has others.
        return say(&format!("This is only compared on GitHub. Here it costs:\n\n{}", table::write(&answers)));
    }
    for _ in 1..TIMES {
        if table::compare(TABLE, &answers).is_empty() {
            return;
        }
        answers = ask();
    }
    let moved = table::compare(TABLE, &answers);
    assert!(moved.is_empty(), "\n{}\n\n{HELP}\n\n{}", moved.join("\n"), table::write(&answers));
}

/// Says something also if the test passes. What `eprintln!` says would be lost.
fn say(text: &str) {
    let _ = writeln!(stderr(), "{text}");
}
