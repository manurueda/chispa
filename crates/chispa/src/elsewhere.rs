//! Somebody asks in one terminal and waits in another, or an agent has another `PATH`. An answer is about the source
//! and about all that there is around it, so where that is not the same nobody has asked anything. Then they need to
//! know what it is.
//!
//! So each worktree remembers what there was around its last question: the name of each thing, with a version or the
//! start of a hash. The values of variables may be secrets, and they are not here.

use std::collections::BTreeSet;
use std::io;
use std::path::Path;

use chispa_verdict::verdict::Digest;
use serde::{Deserialize, Serialize};

use crate::notes;

/// A question that somebody asked, as far as somebody in another place needs to know it.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Asked {
    /// The source.
    pub snapshot: Digest,
    /// The name of all that there was around it.
    pub tools: Digest,
    /// What that was, by name. There can be several with the same one.
    pub notes: Vec<(String, String)>,
    /// Why plain Cargo ran in our place, if it did. Then nobody has anything to confirm.
    pub plain: Option<String>,
}

impl Asked {
    /// The last one, if this file has it. If it cannot be read, nobody can say what is not the same, and that is all.
    pub fn read(file: &Path) -> Option<Self> {
        notes::read(file)
    }

    /// Remembers this one in the place of the one before.
    pub fn write(&self, file: &Path) -> io::Result<()> {
        if Self::read(file).as_ref() == Some(self) {
            return Ok(());
        }
        notes::write(file, self)
    }

    /// Why nobody knows anything about the source as it is now, when this was the last question.
    pub fn why_not(&self, now: &Self) -> Option<String> {
        if self.snapshot != now.snapshot {
            return None;
        }
        if let Some(why) = &self.plain {
            return Some(format!("the last time that was plain Cargo, and nobody confirms it: {why}"));
        }
        if self.tools == now.tools {
            return None;
        }
        let names = self.unlike(now).into_iter().collect::<Vec<_>>().join(", ");
        // The name of all of it can say more than these, which are for people.
        let these = if names.is_empty() { String::new() } else { format!(" Not the same here: {names}.") };
        let asked = "somebody asked about this source with something else around it.";
        Some(format!("{asked}{these} Ask again, or wait where they asked"))
    }

    /// The names of what is not the same now, or was there only one of the two times.
    fn unlike<'a>(&'a self, now: &'a Self) -> BTreeSet<&'a str> {
        let [then, now] = [self, now].map(|it| it.notes.iter().collect::<BTreeSet<_>>());
        then.symmetric_difference(&now).map(|it| it.0.as_str()).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn asked(snapshot: &str, tools: &str, notes: &[(&str, &str)]) -> Asked {
        let name = |digit: &str| digit.repeat(64).parse().unwrap();
        let notes = notes.iter().map(|it| (it.0.into(), it.1.into())).collect();
        Asked { snapshot: name(snapshot), tools: name(tools), notes, plain: None }
    }

    #[test]
    fn only_what_is_not_the_same_has_its_name_there() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("around");
        assert_eq!(Asked::read(&file), None);
        let notes = [("PORT", "1"), ("cc", "1"), ("configuration of Cargo", "1"), ("configuration of Cargo", "2")];
        asked("1", "a", &notes).write(&file).unwrap();
        let why = |now: &Asked| Asked::read(&file).unwrap().why_not(now).unwrap_or_default();

        assert_eq!(why(&asked("2", "b", &[])), "", "nobody has asked about this one");
        assert_eq!(why(&asked("1", "a", &notes)), "", "what somebody answered is gone");
        let said = why(&asked("1", "b", &[("cc", "1"), ("configuration of Cargo", "1"), ("HOST", "1")]));
        assert!(said.contains(". Not the same here: HOST, PORT, configuration of Cargo. Ask"), "{said}");
        let said = why(&asked("1", "b", &notes));
        assert!(said.contains("something else around it. Ask again"), "nobody knows what: {said}");

        Asked { plain: Some("no room".into()), ..asked("1", "a", &notes) }.write(&file).unwrap();
        assert_eq!(why(&asked("2", "a", &notes)), "", "that was another source");
        for tools in ["a", "b"] {
            assert!(why(&asked("1", tools, &notes)).ends_with("plain Cargo, and nobody confirms it: no room"));
        }
        fs::write(&file, "{").unwrap();
        assert_eq!(Asked::read(&file), None);
    }
}
