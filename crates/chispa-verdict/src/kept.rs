//! How an answer is kept: as the same lines that an engine prints.
//!
//! So there is one description of an answer and not two, and reading it back goes through the same checks. It is only
//! for our own files. What programs read is [`Message`](crate::message::Message).

use chispa_engine::{Answer, Done, Event, Finish, Outcome, Unanswered};
use serde::{Deserialize, Serialize};

/// An answer that can be written down.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "Vec<Event>", into = "Vec<Event>")]
pub(crate) struct Kept(pub Answer);

impl From<Vec<Event>> for Kept {
    fn from(events: Vec<Event>) -> Self {
        Self(Answer::from_events(events.into_iter().map(Ok)))
    }
}

impl From<Kept> for Vec<Event> {
    fn from(Kept(answer): Kept) -> Self {
        let tests = answer.tests.len();
        let mut result = Finish::Failed;
        let mut events = Vec::with_capacity(tests + 3);
        events.extend(answer.engine.map(Event::Describe));
        match answer.outcome {
            Outcome::Passed => result = Finish::Passed,
            Outcome::Failed => {}
            Outcome::Unanswered(reason) => events.push(Event::Unanswered(Unanswered { reason, at: None })),
        }
        events.extend(answer.errors.into_iter().map(Event::Error));
        events.extend(answer.tests.into_iter().map(Event::Test));
        let Answer { cpu_seconds, exit_code, warnings, note, .. } = answer;
        events.push(Event::Done(Done { result, tests, cpu_seconds, exit_code, warnings, note }));
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::examples::says;

    #[test]
    fn an_answer_comes_back_as_it_was() {
        for words in ["", "a+ lib/b= c~", "a+ b-", "E0308@lib.rs:3 @", "a+ !", "?killed", "a+ ?killed"] {
            let answer = says("fast", words);
            let answer = Answer { exit_code: Some(101), warnings: 2, note: Some("It was the first.".into()), ..answer };
            let text = serde_json::to_string(&Kept(answer.clone())).unwrap();
            assert_eq!(serde_json::from_str::<Kept>(&text).unwrap().0, answer, "{words}: {text}");
        }
        let nobody = chispa_engine::read([""; 0]);
        let text = serde_json::to_string(&Kept(nobody.clone())).unwrap();
        assert_eq!(serde_json::from_str::<Kept>(&text).unwrap().0, nobody);
    }
}
