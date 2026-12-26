//! See `chispa-referee --help`.

#![forbid(unsafe_code)]

use std::io;
use std::process::ExitCode;

use chispa_referee::{CannotJudge, cli, command};

fn main() -> ExitCode {
    let (command, options) = match cli::parse(std::env::args().skip(1)) {
        Ok(parsed) => parsed,
        Err(wrong) => {
            eprintln!("{wrong}\n\n{}", cli::USAGE);
            return ExitCode::from(2);
        }
    };
    let run = |stop| command::run(command, &options, stop, &mut io::stdout());
    match chispa_process::stop_when_asked().map_err(CannotJudge::from).and_then(run) {
        Ok(nothing_differs) => ExitCode::from(u8::from(!nothing_differs)),
        Err(why) => {
            if options.json {
                println!("{}", serde_json::json!({ "cannot_judge": why.to_string() }));
            }
            eprintln!("It could not judge: {why}");
            ExitCode::from(2)
        }
    }
}
