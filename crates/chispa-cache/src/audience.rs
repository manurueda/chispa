//! Whoever listens to the compiler, which is Cargo.

use std::io::{self, Write};

use crate::message::lacks_an_object;

/// Passes on what the compiler says as it comes, because Cargo starts other crates as soon as it hears that the
/// metadata of this one are there.
///
/// A compiler may fail because of what it remembers, and then it starts again from nothing. Cargo does not hear of the
/// first time, and hears nothing twice.
#[derive(Default)]
pub(crate) struct Audience {
    /// Whether the compiler starts from what another one left. It may crash because of that.
    may_crash: bool,
    /// Whether it has started again.
    is_again: bool,
    /// What the audience has heard.
    heard: Vec<String>,
    /// What it has not heard yet: the first sign that this is about what the compiler remembers, and all that came
    /// after it.
    held: Vec<String>,
}

impl Audience {
    /// An audience for a compiler that starts from what another one left, or that does not.
    pub fn new(may_crash: bool) -> Self {
        Self { may_crash, ..Self::default() }
    }

    /// Passes on a line, if this is the time to do it.
    pub fn tell(&mut self, line: String) {
        self.pass(line).iter().for_each(|it| say(it));
    }

    /// The line, if the audience has to hear it now.
    fn pass(&mut self, line: String) -> Option<String> {
        if self.is_again {
            if let Some(at) = self.heard.iter().position(|it| *it == line) {
                self.heard.swap_remove(at);
                return None;
            }
        } else if !self.held.is_empty() || lacks_an_object(&line) || self.may_crash && may_be_a_crash(&line) {
            self.held.push(line);
            return None;
        } else {
            self.heard.push(line.clone());
        }
        Some(line)
    }

    /// The compiler has failed because of what it remembers, and it starts again from nothing.
    pub fn start_again(&mut self) {
        self.is_again = true;
        self.held.clear();
    }

    /// The compiler is over, so there is nothing to wait for.
    pub fn leave(self) {
        self.held.iter().for_each(|it| say(it));
    }
}

/// Whether a compiler that is crashing could say this. What it says in other cases is JSON, because Cargo wants it so.
fn may_be_a_crash(line: &str) -> bool {
    !line.starts_with('{') || line.contains(r#""level":"error: internal compiler error""#)
}

/// If Cargo is not there any more, there is nobody to tell. The compiler goes on, and so do we.
fn say(line: &str) {
    let _ = io::stderr().write_all(format!("{line}\n").as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    const READY: &str = r#"{"$message_type":"artifact","artifact":"/w/liba.rmeta","emit":"metadata"}"#;
    const WARNING: &str = r#"{"$message_type":"diagnostic","message":"unused","level":"warning"}"#;
    const BUG: &str = r#"{"$message_type":"diagnostic","message":"a bug","level":"error: internal compiler error"}"#;
    const LOST: &str =
        r#"{"message":"cached cgu 1bfg5oe09a should have an object file, but doesn't","level":"error","spans":[]}"#;

    /// Which of these lines go on at once.
    fn passed<'a>(audience: &mut Audience, lines: &[&'a str]) -> Vec<&'a str> {
        lines.iter().copied().filter(|it| audience.pass(it.to_string()).is_some()).collect()
    }

    #[test]
    fn a_compiler_that_starts_from_nothing_is_passed_on_as_it_is() {
        let mut audience = Audience::new(false);
        let lines = [WARNING, WARNING, "thread 'rustc' panicked", BUG, READY];
        assert_eq!(passed(&mut audience, &lines), lines);
        assert!(audience.held.is_empty());
    }

    #[test]
    fn what_may_be_a_crash_waits_with_all_that_comes_after_it() {
        for sign in ["", "thread 'rustc' panicked", BUG] {
            let mut audience = Audience::new(true);
            assert_eq!(passed(&mut audience, &[WARNING, sign, READY]), [WARNING]);
            assert_eq!(audience.held, [sign, READY], "it is said at the end, if there was no crash");
        }
    }

    #[test]
    fn nobody_hears_that_the_compiler_has_lost_an_object_whoever_left_what_it_remembers() {
        for may_crash in [false, true] {
            let mut audience = Audience::new(may_crash);
            assert_eq!(passed(&mut audience, &[WARNING, READY, LOST, "aborting"]), [WARNING, READY]);
            audience.start_again();
            assert_eq!(passed(&mut audience, &[WARNING, READY, LOST]), [LOST], "now that is what there is to say");
        }
    }

    #[test]
    fn nobody_hears_of_a_crash_nor_anything_twice() {
        let mut audience = Audience::new(true);
        assert_eq!(passed(&mut audience, &[WARNING, READY, BUG, "note"]), [WARNING, READY]);
        audience.start_again();
        // This time there are two of the same, and the first one had been heard.
        assert_eq!(
            passed(&mut audience, &[WARNING, WARNING, READY, "a macro says this"]),
            [WARNING, "a macro says this"]
        );
        assert!(audience.held.is_empty());
    }
}
