//! What some files say about each step of a life, for whoever asks later why it took so long.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use chispa_process::files::if_there;

/// Copies of what some files gained in each step.
pub(super) struct Kept {
    directory: PathBuf,
    /// How much of each file belongs to earlier steps.
    before: BTreeMap<PathBuf, usize>,
}

impl Kept {
    /// They go next to the results, in a directory with the same name.
    pub fn next_to(results: &Path) -> Self {
        Self { directory: results.with_extension("kept"), before: BTreeMap::new() }
    }

    /// Writes down what a file has gained since the last time. A step in which nobody wrote there leaves nothing.
    pub fn keep(&mut self, step: &str, file: &Path) -> io::Result<()> {
        let Some(text) = if_there(fs::read(file))? else { return Ok(()) };
        let before = self.before.insert(file.into(), text.len()).unwrap_or(0);
        // If it is shorter now, somebody has started it again, and all of it is new.
        let gained = text.get(before..).unwrap_or(&text);
        if gained.is_empty() {
            return Ok(());
        }
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        fs::create_dir_all(&self.directory)?;
        fs::write(self.directory.join(format!("{step}-{name}")), gained)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_step_has_only_what_was_written_in_it() {
        let place = tempfile::tempdir().unwrap();
        let (file, results) = (place.path().join("journal"), place.path().join("0001.jsonl"));
        let mut kept = Kept::next_to(&results);
        kept.keep("1", &file).unwrap();
        for (step, text) in [("2", "one\n"), ("3", "one\ntwo\n"), ("4", "one\ntwo\n"), ("5", "new\n")] {
            fs::write(&file, text).unwrap();
            kept.keep(step, &file).unwrap();
        }
        let read = |step: &str| fs::read_to_string(place.path().join(format!("0001.kept/{step}-journal"))).ok();
        let said = ["1", "2", "3", "4", "5"].map(read);
        assert_eq!(said.each_ref().map(Option::as_deref), [None, Some("one\n"), Some("two\n"), None, Some("new\n")]);
    }
}
