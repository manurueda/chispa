//! Only to measure. As the linker of rustc, it links and then writes what each test of the program reaches in the
//! folder `REACH_OUT`, or why nobody can tell.

use std::path::{Path, PathBuf};
use std::process::{Command, exit};
use std::{env, fs};

use chispa_reach::{Part, content, groups};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let words = expand(&args);
    let status = Command::new("cc").args(&args).status().expect("cc runs");
    if let Some(out) = env::var_os("REACH_OUT")
        && status.success()
    {
        note(&words, Path::new(&out));
    }
    exit(status.code().unwrap_or(1));
}

fn with(paths: &[PathBuf]) -> Result<String, String> {
    let read = |it: &PathBuf| content(it).map_err(|error| format!("{}: {error}", it.display()));
    let files = paths.iter().map(read).collect::<Result<Vec<_>, _>>()?;
    let parts: Vec<_> = paths.iter().zip(&files).map(|(path, bytes)| Part { path, bytes }).collect();
    as_text(&parts)
}

fn as_text(parts: &[Part]) -> Result<String, String> {
    let one = |it: &chispa_reach::Group| {
        let key: String = it.key.iter().map(|it| format!("{it:02x}")).collect();
        format!("{{\"key\":\"{key}\",\"tests\":{:?}}}", it.tests)
    };
    Ok(format!("[{}]", groups(parts)?.iter().map(one).collect::<Vec<_>>().join(",\n")))
}

fn note(words: &[String], out: &Path) {
    let Some(output) = words.iter().skip_while(|it| *it != "-o").nth(1).map(Path::new) else { return };
    let is_part = |it: &&String| !it.starts_with('-') && [".o", ".rlib", ".a"].iter().any(|end| it.ends_with(end));
    let mut paths: Vec<_> = words.iter().filter(is_part).map(PathBuf::from).collect();
    let folders = words.iter().zip(words.iter().skip(1)).filter(|it| it.0 == "-L").map(|it| it.1);
    let folders: Vec<_> = folders.filter(|it| !it.starts_with("/usr") && !it.starts_with("/lib")).collect();
    for name in words.iter().filter_map(|it| it.strip_prefix("-l")) {
        paths.extend(folders.iter().map(|it| Path::new(it).join(format!("lib{name}.a"))).find(|it| it.exists()));
    }
    let name = output.file_name().unwrap_or_default().to_string_lossy().into_owned();
    fs::create_dir_all(out).expect("there is room");
    let started = std::time::Instant::now();
    let grouped = with(&paths);
    let took = format!("{:.1}\n", started.elapsed().as_secs_f64() * 1000.0);
    fs::write(out.join(format!("{name}.took")), took).expect("there is room");
    match grouped {
        Ok(text) => fs::write(out.join(format!("{name}.groups")), text).expect("there is room"),
        Err(reason) => {
            _ = fs::remove_file(out.join(format!("{name}.groups")));
            fs::write(out.join(format!("{name}.txt")), format!("{reason}\n")).expect("there is room");
        }
    }
}

/// The words of rustc, those in a file included.
fn expand(args: &[String]) -> Vec<String> {
    let mut words = Vec::new();
    for arg in args {
        let Some(file) = arg.strip_prefix('@') else {
            words.push(arg.clone());
            continue;
        };
        let text = fs::read_to_string(file).expect("rustc has written it");
        // On Linux each word is in quotes, with a backslash before some letters.
        words.extend(text.lines().map(|line| {
            let line = line.strip_prefix('"').and_then(|it| it.strip_suffix('"')).unwrap_or(line);
            let mut letters = line.chars();
            let mut word = String::new();
            while let Some(letter) = letters.next() {
                word.extend(if letter == '\\' { letters.next() } else { Some(letter) });
            }
            word
        }));
    }
    words
}
