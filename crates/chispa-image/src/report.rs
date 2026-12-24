//! What a check concluded.

use std::fmt::Display;

use serde::Serialize;

/// The name of something that must hold. It never changes, so other tools can rely on it. The documentation
/// of each one says who requires it.
pub type Rule = &'static str;

/// Everything a check has to say about one file.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    /// What is wrong.
    pub broken: Vec<Finding>,
    /// What we could not look at, and why. It may be wrong.
    pub not_checked: Vec<Finding>,
}

/// A rule, and where it does not hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// Which one.
    pub rule: Rule,
    /// What happens, and where. The first place, if there are several.
    pub message: String,
    /// In how many other places it happens too.
    pub more: usize,
}

/// The conclusion of a [`Report`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Every rule holds.
    Valid,
    /// At least one does not.
    Broken,
    /// We found nothing wrong, but could not look at everything.
    NotChecked,
}

impl Report {
    /// Broken if anything is. Valid only if there is nothing we could not check.
    pub fn verdict(&self) -> Verdict {
        match (self.broken.is_empty(), self.not_checked.is_empty()) {
            (false, _) => Verdict::Broken,
            (true, false) => Verdict::NotChecked,
            (true, true) => Verdict::Valid,
        }
    }

    pub(crate) fn broken(&mut self, rule: Rule, message: impl Display) {
        add(&mut self.broken, rule, message);
    }

    pub(crate) fn not_checked(&mut self, rule: Rule, message: impl Display) {
        add(&mut self.not_checked, rule, message);
    }

    /// Adds what another one found.
    pub(crate) fn extend(&mut self, other: Self) {
        for Finding { rule, message, more } in other.broken {
            self.broken(rule, message);
            self.broken.iter_mut().filter(|it| it.rule == rule).for_each(|it| it.more += more);
        }
        for Finding { rule, message, more } in other.not_checked {
            self.not_checked(rule, message);
            self.not_checked.iter_mut().filter(|it| it.rule == rule).for_each(|it| it.more += more);
        }
    }
}

/// One finding for each rule: a damaged table is wrong in thousands of places, and the first says enough.
/// The rest are not even written down.
pub(crate) fn add(findings: &mut Vec<Finding>, rule: Rule, message: impl Display) {
    match findings.iter_mut().find(|it| it.rule == rule) {
        Some(known) => known.more += 1,
        None => findings.push(Finding { rule, message: message.to_string(), more: 0 }),
    }
}

/// The report of a reader that could not go on, because a rule does not hold.
pub(crate) fn broken(rule: Rule, message: impl Display) -> Report {
    let mut report = Report::default();
    report.broken(rule, message);
    report
}

/// The report of a reader that could not go on, because it does not understand something.
pub(crate) fn not_checked(rule: Rule, message: impl Display) -> Report {
    let mut report = Report::default();
    report.not_checked(rule, message);
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_not_checked_is_never_valid() {
        let mut report = Report::default();
        assert_eq!(report.verdict(), Verdict::Valid);
        report.not_checked("a/rule", "we do not know this format");
        assert_eq!(report.verdict(), Verdict::NotChecked);
        report.broken("another/rule", "page 3 is wrong");
        assert_eq!(report.verdict(), Verdict::Broken);
    }

    #[test]
    fn a_rule_is_reported_once_with_a_count() {
        let mut report = Report::default();
        for page in 3..6 {
            report.broken("a/rule", format!("page {page} is wrong"));
        }
        assert_eq!(report.broken, [Finding { rule: "a/rule", message: "page 3 is wrong".into(), more: 2 }]);
        report.extend(report.clone());
        assert_eq!(report.broken, [Finding { rule: "a/rule", message: "page 3 is wrong".into(), more: 5 }]);
    }
}
