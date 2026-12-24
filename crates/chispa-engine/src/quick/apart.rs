//! The variables that only say something about the terminal, the session or the person.
//!
//! Each terminal has other ones, so a question has to be the same whatever there is in them. But a build can read them,
//! as any other. Whatever has done that remembers what it saw, and is only good while somebody would see the same.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;

use blake3::Hasher;

use super::asked;
use super::launch::Variables;
use super::reason::Reason;
use crate::{Around, Question};

/// What there was in some of them, by name. Nobody can find out from it what that was.
pub(super) type Seen = BTreeMap<String, String>;

/// Those that whoever asks has now.
pub(super) struct Apart {
    around: Around,
    ours: Variables,
}

impl Apart {
    pub fn new(question: &Question) -> Result<Self, Reason> {
        Ok(Self { around: question.around.ok_or(Reason::Unprepared)?, ours: asked::variables(question) })
    }

    /// What somebody sees who reads these variables, but for those that are in the name of what is around.
    pub fn seen(&self, names: &[impl AsRef<str>]) -> Seen {
        let names = names.iter().map(AsRef::as_ref).filter(|it| !(self.around.covers)(it));
        names.map(|it| (it.to_owned(), self.name(it))).collect()
    }

    /// The first one where there is something else now.
    pub fn changed<'a>(&self, then: &'a Seen) -> Option<&'a str> {
        then.iter().find(|(variable, name)| self.name(variable) != **name).map(|it| it.0.as_str())
    }

    /// A name for what there is in one.
    fn name(&self, variable: &str) -> String {
        let mut key = Hasher::new_keyed(&self.around.name);
        key.update(variable.as_bytes());
        // Nothing is not the same as nobody having set it.
        let value = self.ours.get(OsStr::new(variable));
        value.iter().for_each(|it| _ = key.update(b"=").update(it.as_bytes()));
        key.finalize().to_string()
    }
}

#[cfg(test)]
pub(super) mod testing {
    use super::*;

    /// Somebody with these variables. The name of what is around has all the variables that are not in lower case.
    pub fn apart(ours: &[(&str, &str)]) -> Apart {
        let around = Around { name: [7; 32], covers: |it| it.contains(|it: char| it.is_uppercase()) };
        Apart { around, ours: ours.iter().map(|(name, value)| (name.into(), value.into())).collect() }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::apart;
    use super::*;

    #[test]
    fn it_knows_when_somebody_would_see_something_else() {
        let names = ["TOKEN", "level", "nobody"];
        let ours = [("TOKEN", "1"), ("level", "salado"), ("term", "x")];
        let seen = apart(&ours).seen(&names);
        assert_eq!(seen.keys().collect::<Vec<_>>(), ["level", "nobody"], "the other one is in the name");
        assert!(!format!("{seen:?}").contains("salado"));
        for (now, changed) in [
            (&ours[..], None),
            (&[("TOKEN", "2"), ("level", "salado"), ("term", "y")], None),
            (&[("level", "another")], Some("level")),
            (&[("level", "")], Some("level")),
            (&[], Some("level")),
            (&[("level", "salado"), ("nobody", "")], Some("nobody")),
        ] {
            assert_eq!(apart(now).changed(&seen), changed, "{now:?}");
        }
    }

    #[test]
    fn nobody_can_try_values_until_one_fits() {
        let [mine, theirs] = [[7; 32], [8; 32]].map(|name| {
            let around = Around { name, ..apart(&[]).around };
            Apart { around, ..apart(&[("level", "9")]) }.name("level")
        });
        assert_ne!(mine, theirs);
    }
}
