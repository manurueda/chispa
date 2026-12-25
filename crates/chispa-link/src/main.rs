//! `chispa-link`: does what the library does for one command line, to try it with Cargo and without Chispa.
//!
//! Cargo runs it with `-C linker=…`. What it needs to know is in variables:
//!
//! - `CHISPA_LINK_SHARED`: the folder of the parts that programs share.
//! - `CHISPA_LINK_CHANGING`: the names of the crates that people edit, with commas. Every other library is stable, and
//!   its path, size and date tell its content from any other.
//! - `CHISPA_LINK_REPEAT`: a program to link again. Then there are no arguments.
//! - `CHISPA_LINK_LOG`: a file where it adds how each program was linked.
//!
//! If something is missing to link it in two parts, it makes that and links again, to see at once what comes out.

use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use chispa_link::{Environment, How, Shelf, Stable, link, prepare, repeat};

/// The linker that rustc runs if nobody says anything.
const LINKER: &str = "/usr/bin/cc";

fn main() -> ExitCode {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("chispa-link: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[OsString]) -> io::Result<ExitCode> {
    let missing = |name: &str| io::Error::other(format!("{name} is not there"));
    let variable = |name: &str| env::var_os(name).ok_or_else(|| missing(name));
    let shared = variable("CHISPA_LINK_SHARED")?;
    let changing = variable("CHISPA_LINK_CHANGING")?.into_string().map_err(|_| missing("text in the names"))?;
    let changing: Vec<&str> = changing.split(',').collect();
    let identity = |library: &Path| {
        let name = library.file_stem()?.to_str()?.strip_prefix("lib")?.rsplit_once('-')?.0;
        let file = fs::metadata(library).ok().filter(|_| !changing.contains(&name))?;
        Some(format!("{} {} {:?}", library.display(), file.len(), file.modified().ok()?))
    };
    let variables = env::vars_os().filter_map(|(name, value)| name.into_string().ok().zip(value.into_string().ok()));
    let (environment, shelf) = (&variables.collect::<Environment>(), &Shelf::default());
    let shared = Path::new(&shared);
    let stable = Stable { shared, identity: &identity, environment, shelf, run: &|mut it| it.output() };
    let repeated = env::var_os("CHISPA_LINK_REPEAT");
    let (code, mut how) = match &repeated {
        Some(program) => (0, repeat(Path::new(program), stable).map_err(io::Error::other)?),
        None => {
            let (status, how) = link(Path::new(LINKER), args, stable)?;
            (status.code().unwrap_or(1), how)
        }
    };
    let program = repeated.or_else(|| args.iter().skip_while(|it| *it != "-o").nth(1).cloned()).unwrap_or_default();
    let program = Path::new(&program);
    if code == 0 && how == How::NotReady {
        // If it cannot be made, linking again says why.
        let _ = prepare(program, stable);
        how = repeat(program, stable).unwrap_or(how);
    }
    if let Some(log) = env::var_os("CHISPA_LINK_LOG") {
        let how = match how {
            How::Shared(library) => format!("shared {}", library.display()),
            How::NotReady => "not ready".into(),
            How::Normally(reason) => format!("normally {}", reason.replace('\n', " ")),
        };
        let line = format!("{} {how}\n", program.display());
        File::options().append(true).create(true).open(log)?.write_all(line.as_bytes())?;
    }
    Ok(ExitCode::from(code as u8))
}
