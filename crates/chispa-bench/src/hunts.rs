//! How many answers the hunts for wrong results compared in a night, and how many of them were wrong.
//!
//! `.github/workflows/referee.yml` runs them, on several machines. Each hunt says it in lines such as `38 comparisons`
//! or `12 comparisons, 1 wrong.`, whatever comes after that, in a text file with its name.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::history::Point;

/// A line for each hunt, with what all the machines say of it together. What they share with the rest of the `night`
/// comes from there: without the same date, `news` would not take both for the last night.
pub fn of(night: &[Point], reports: &Path) -> Result<Vec<Point>, String> {
    let blank = night.first().ok_or("nobody has measured anything that night")?;
    let hunts = read(reports).map_err(|error| format!("{}: {error}", reports.display()))?;
    if hunts.is_empty() {
        return Err(format!("no hunt says in {} that it has compared anything", reports.display()));
    }
    let point = |(name, [compared, wrong]): (String, [u64; 2])| Point {
        machine: "several".into(),
        rust: "the one of referee.yml".into(),
        project: "the hunts".into(),
        question: name,
        counts: [("wrong answers".into(), wrong)].into(),
        compared: Some(compared),
        seconds: BTreeMap::new(),
        ratios: BTreeMap::new(),
        ..blank.clone()
    };
    Ok(hunts.into_iter().map(point).collect())
}

/// What each hunt says, by its name. One that says nothing is not there, so that nobody thinks that it went well.
fn read(reports: &Path) -> io::Result<BTreeMap<String, [u64; 2]>> {
    let mut hunts = BTreeMap::<String, [u64; 2]>::new();
    for file in
        inside(reports)?.iter().filter(|it| it.is_dir()).map(|it| inside(it)).collect::<io::Result<Vec<_>>>()?.concat()
    {
        if file.extension().is_none_or(|it| it != "txt") {
            continue;
        }
        let text = String::from_utf8_lossy(&fs::read(&file)?).into_owned();
        let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        for [compared, wrong] in text.lines().filter_map(numbers) {
            let hunt = hunts.entry(name.clone()).or_default();
            *hunt = [hunt[0] + compared, hunt[1] + wrong];
        }
    }
    Ok(hunts)
}

fn inside(folder: &Path) -> io::Result<Vec<PathBuf>> {
    fs::read_dir(folder)?.map(|it| Ok(it?.path())).collect()
}

/// How many comparisons a line tells of, and how many went wrong. Without the second number, none did.
fn numbers(line: &str) -> Option<[u64; 2]> {
    let (compared, rest) = line.split_once(" comparisons")?;
    let wrong = rest.strip_prefix(", ").and_then(|it| it.strip_suffix(" wrong."));
    Some([compared.parse().ok()?, wrong.map_or(Some(0), |it| it.parse().ok())?])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{VERSION, news};

    fn night(date: &str) -> Vec<Point> {
        let seconds = [("processor".into(), 1.0)].into();
        vec![Point { version: VERSION, night: date.into(), who: "chispa".into(), seconds, ..Point::default() }]
    }

    /// What two machines have left: the text of each hunt, by where it is.
    fn reports(texts: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in texts {
            let path = dir.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        dir
    }

    #[test]
    fn what_several_machines_say_of_a_hunt_goes_together() {
        let dir = reports(&[
            (
                "reports-0/usual.txt",
                "cache: nothing differs.\n38 comparisons of behaviour. 6 s.\n40 comparisons of it.\n",
            ),
            ("reports-1/usual.txt", "cache is wrong after 1 step.\n12 comparisons, 1 wrong.\n"),
            ("reports-1/usual.log", "7 comparisons, 7 wrong.\n"),
            // It could not judge.
            ("reports-1/incremental.txt", ""),
            ("reports-answers/answers.txt", "   300 test: confirmed_pass\n300 comparisons, 0 wrong.\nwrong: nothing\n"),
            ("reports-answers/answers/finding-1.txt", "9 comparisons, 9 wrong.\n"),
        ]);
        let points = of(&night("2027-01-02"), dir.path()).unwrap();
        let said: Vec<_> = points.iter().map(|it| (&*it.question, it.compared, it.counts["wrong answers"])).collect();
        assert_eq!(said, [("answers", Some(300), 0), ("usual", Some(90), 1)]);
        assert!(points.iter().all(|it| it.night == "2027-01-02" && it.who == "chispa" && it.seconds.is_empty()));
    }

    #[test]
    fn when_no_hunt_says_anything_it_is_not_that_nothing_was_wrong() {
        let dir = reports(&[("reports-0/usual.txt", "")]);
        assert!(of(&night("2027-01-02"), dir.path()).unwrap_err().contains("no hunt"));
        assert!(of(&[], dir.path()).is_err() && of(&night("2027-01-02"), &dir.path().join("none")).is_err());
    }

    #[test]
    fn the_first_night_with_something_wrong_is_news_and_more_comparisons_are_not() {
        let mut points = Vec::new();
        for (date, said) in [("1", "9000 comparisons."), ("2", "20 comparisons."), ("3", "50 comparisons, 1 wrong.")] {
            let dir = reports(&[("reports-0/usual.txt", said)]);
            points.extend(night(date));
            points.extend(of(&night(date), dir.path()).unwrap());
        }
        assert_eq!(news(&points[..4]), []);
        let found = news(&points);
        assert!(found.len() == 1 && found[0].is_new && found[0].change.is_worse(), "{found:?}");
        assert!(
            found[0].to_string().starts_with("worse: chispa, wrong answers, after \"usual\" in the hunts: from 0 to 1")
        );
    }
}
