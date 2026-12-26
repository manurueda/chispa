//! What every night has found out, a line of JSON for each question, and since when something is not as it was.
//!
//! The file only grows, and nobody needs this program to read it. It has the history of `main` in order, whenever each
//! commit was measured. So whoever wants to know between which two commits something changed measures one in the
//! middle.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::changes::{Change, changes};

/// The version of a line. We read no other.
pub const VERSION: u32 = 1;

/// A count is the same every time, so one night is enough to see that it has changed.
const COUNTED: usize = 1;
/// A clock says something else each night, however often we ask it.
const TIMED: usize = 4;

/// What a question cost one night.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    /// See [`VERSION`].
    pub version: u32,
    /// The commit of Chispa that answered, in full.
    pub commit: String,
    /// How many commits `main` had with it, by which we know the order.
    pub number: u64,
    /// When the night began. All that was measured together says the same.
    pub night: String,
    /// The model of the processor. Whoever measures next may have another one.
    pub machine: String,
    /// The version of rustc.
    pub rust: String,
    /// The project in which it was asked.
    pub project: String,
    /// What had just happened there.
    pub question: String,
    /// Who answered: Chispa, or Cargo with one of the versions of Rust.
    pub who: String,
    /// What does not depend on the machine.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub counts: BTreeMap<String, u64>,
    /// The middle of several times, in seconds. They are for whoever wants to know more, and nobody compares them with
    /// those of another night.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub seconds: BTreeMap<String, f64>,
    /// Those of whoever answered, divided by those of stock Cargo on the same machine and in the same hour.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ratios: BTreeMap<String, f64>,
    /// How many answers somebody compared with the right one, if this is about a hunt. On a fast machine there are
    /// more, so nobody compares this with another night.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compared: Option<u64>,
}

/// Reads the whole file. Says which line is wrong, and why.
pub fn read(text: &str) -> Result<Vec<Point>, String> {
    let point = |line| match serde_json::from_str::<Point>(line) {
        Ok(point) if point.version == VERSION => Ok(point),
        Ok(point) => Err(format!("it is version {}, and we read version {VERSION}", point.version)),
        Err(error) => Err(error.to_string()),
    };
    let lines = text.lines().enumerate();
    lines.map(|(at, line)| point(line).map_err(|error| format!("line {}: {error}", at + 1))).collect()
}

/// Something that is not as it was.
#[derive(Debug, Clone, PartialEq)]
pub struct News<'a> {
    /// What it was about: the project, the question, who answered, and which of its numbers.
    pub about: [&'a str; 4],
    /// The last commit with the numbers of before, and the first one with the others.
    pub between: [&'a Point; 2],
    /// How it changed.
    pub change: Change,
    /// Whether it was the last night that made it certain.
    pub is_new: bool,
}

/// All that has changed, with what was found last before the rest.
pub fn news(points: &[Point]) -> Vec<News<'_>> {
    let last = points.iter().map(|it| &it.night).max();
    let mut found = Vec::new();
    for (about, (few, mut series)) in series(points) {
        series.sort_by(|one, other| (one.0.number, &one.0.night).cmp(&(other.0.number, &other.0.night)));
        let numbers: Vec<f64> = series.iter().map(|it| it.1).collect();
        found.extend(changes(&numbers, few).into_iter().map(|change| News {
            about,
            between: [series[change.at - 1].0, series[change.at].0],
            change,
            is_new: Some(&series[change.seen].0.night) == last,
        }));
    }
    found.sort_by_key(|it| std::cmp::Reverse(it.between[1].number));
    found
}

/// The numbers that are followed, each with the points that have it.
type Series<'a> = BTreeMap<[&'a str; 4], (usize, Vec<(&'a Point, f64)>)>;

fn series(points: &[Point]) -> Series<'_> {
    let mut series = Series::new();
    for point in points {
        let counts = point.counts.iter().map(|(name, count)| (name, *count as f64, COUNTED));
        let ratios = point.ratios.iter().map(|(name, ratio)| (name, *ratio, TIMED));
        for (name, number, few) in counts.chain(ratios) {
            let about = [&point.project, &point.question, &point.who, name].map(String::as_str);
            series.entry(about).or_insert_with(|| (few, Vec::new())).1.push((point, number));
        }
    }
    series
}

impl fmt::Display for News<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [project, question, who, number] = self.about;
        let Change { before, after, .. } = self.change;
        let [good, bad] = self.between;
        let page = env!("CARGO_PKG_REPOSITORY");
        let commits = format!("{}...{}", short(&good.commit), short(&bad.commit));
        let word = if self.change.is_worse() { "worse" } else { "better" };
        write!(
            f,
            "{word}: {who}, {number}, after \"{question}\" in {project}: from {} to {}",
            tidy(before),
            tidy(after)
        )?;
        write!(f, ", between [{commits}]({page}/compare/{commits})")?;
        if good.rust == bad.rust { Ok(()) } else { write!(f, ", and from {} to {}", good.rust, bad.rust) }
    }
}

fn short(commit: &str) -> &str {
    commit.get(..10).unwrap_or(commit)
}

/// Counts have no decimals, and of a ratio two are enough.
fn tidy(number: f64) -> String {
    if number.fract() == 0.0 { number.to_string() } else { format!("{number:.2}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the night before the commit with this `number` found out.
    fn point(number: u64, opened: u64, time: f64) -> Point {
        Point {
            version: VERSION,
            commit: format!("{number:040}"),
            number,
            night: format!("2027-01-{number:02}T01:41:00Z"),
            machine: "a processor".into(),
            rust: "rustc 1.100.1".into(),
            project: "10 crates".into(),
            question: "nothing has changed".into(),
            who: "chispa".into(),
            counts: [("files opened".into(), opened)].into(),
            seconds: BTreeMap::new(),
            ratios: [("time".into(), time)].into(),
            compared: None,
        }
    }

    fn write(points: &[Point]) -> String {
        points.iter().map(|it| serde_json::to_string(it).unwrap() + "\n").collect()
    }

    #[test]
    fn it_says_between_which_commits_something_changed_and_only_once_that_it_is_new() {
        let mut points: Vec<_> = (1..=9).map(|it| point(it, if it < 8 { 40 } else { 80 }, 0.5)).collect();
        assert!(!news(&points)[0].is_new);
        points.pop();
        let found = news(&points);
        assert_eq!((found.len(), found[0].is_new), (1, true));
        assert_eq!(
            found[0].to_string(),
            "worse: chispa, files opened, after \"nothing has changed\" in 10 crates: from 40 to 80, between \
             [0000000000...0000000000](https://github.com/manurueda/chispa/compare/0000000000...0000000000)"
        );
        assert_eq!(found[0].between.map(|it| it.number), [7, 8]);
    }

    #[test]
    fn a_commit_that_is_measured_later_goes_where_it_belongs() {
        let mut points = vec![point(1, 40, 0.5), point(2, 40, 0.5), point(9, 80, 0.5)];
        points.push(Point { night: "2027-01-10".into(), ..point(5, 80, 0.5) });
        let found = news(&points);
        assert_eq!(found[0].between.map(|it| it.number), [2, 5]);
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn a_ratio_has_to_go_on_like_that_for_some_nights() {
        let times = |last: usize| {
            let points: Vec<_> =
                (1..=10 + last as u64).map(|it| point(it, 40, if it < 11 { 0.5 } else { 0.6 })).collect();
            news(&points).len()
        };
        assert_eq!([1, 2, 4].map(times), [0, 0, 1]);
    }

    #[test]
    fn what_is_written_is_read_and_whatever_is_wrong_is_named() {
        let points = vec![point(1, 40, 0.5), Point { ratios: BTreeMap::new(), ..point(2, 41, 0.5) }];
        let text = write(&points);
        assert!(!text.contains("seconds") && text.lines().count() == 2, "{text}");
        assert_eq!(read(&text), Ok(points));
        assert!(read(&text.replace("\"version\":1", "\"version\":2")).unwrap_err().contains("version 2"));
        assert!(read(&format!("{text}{{\n")).unwrap_err().starts_with("line 3: "));
    }
}
