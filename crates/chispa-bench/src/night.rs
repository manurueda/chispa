//! What is measured every night: what people ask all the time, with more of everything than for each change.
//!
//! What is counted is the same on any machine. What is timed is compared with stock Cargo, which answers the same on
//! the same machine and in the same hour.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::history::{Point, VERSION};
use crate::machine;
use crate::measure::{self, Cost};
use crate::questions::{self, Desk, OURS, Size};
use crate::random::Random;
use crate::stats;

/// How many times to count in a new project, and to look at the memory. Now and then somebody has to look again for
/// something.
const LIVES: usize = 3;

/// How often each of them is asked everything. The first time does not count.
const DAYS: usize = 11;

/// Nothing that we ask takes this long.
const PATIENCE: Duration = Duration::from_secs(600);

/// Which version of Chispa it is about.
pub struct Subject<'a> {
    /// The program.
    pub chispa: &'a Path,
    /// Its commit, in full.
    pub commit: &'a str,
    /// How many commits `main` had with it.
    pub number: u64,
}

/// Measures everything. `others` are versions of Rust that rustup knows, whose Cargo answers the same questions.
pub fn measure(subject: &Subject, others: &[String], say: &dyn Fn(&str)) -> Result<Vec<Point>, String> {
    let blank = blank(subject)?;
    let mut points = Vec::new();
    for size in [Size::SMALL, Size::LARGE] {
        say(&format!("counting in {size}"));
        let mut counted = count(subject, size, &blank)?;
        for (point, most) in counted.iter_mut().zip(memory(subject, size)?) {
            point.counts.insert("KB of memory".into(), most);
        }
        points.extend(counted);
    }
    say("timing");
    points.extend(time(subject, others, &blank)?);
    Ok(points)
}

/// What is the same in all the lines of a night.
fn blank(subject: &Subject) -> Result<Point, String> {
    let processors = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let model = processors.lines().find_map(|it| it.strip_prefix("model name")).unwrap_or("nobody knows which one");
    Ok(Point {
        version: VERSION,
        commit: subject.commit.into(),
        number: subject.number,
        night: said(&["date", "-u", "+%Y-%m-%dT%H:%M:%SZ"])?,
        machine: model.trim_start_matches([' ', '\t', ':']).into(),
        rust: said(&["rustc", "-V"])?,
        who: OURS.into(),
        ..Point::default()
    })
}

fn said(command: &[&str]) -> Result<String, String> {
    machine::ask(command).ok_or_else(|| format!("`{}` does not work", command.join(" ")))
}

/// Counts what every question takes, in several projects that begin alike, and keeps the middle of each number.
fn count(subject: &Subject, size: Size, blank: &Point) -> Result<Vec<Point>, String> {
    let lives = (0..LIVES).map(|_| questions::ask(subject.chispa, size)).collect::<Result<Vec<_>, _>>()?;
    let point = |at: usize| {
        let numbers: Vec<_> = lives.iter().map(|it| it[at].counts.numbers()).collect();
        let count =
            |which: usize| (numbers[0][which].0.to_owned(), middle(numbers.iter().map(|it| it[which].1).collect()));
        let counts = (0..numbers[0].len()).map(count).collect();
        Point { project: size.to_string(), question: lives[0][at].question.into(), counts, ..blank.clone() }
    };
    Ok((0..lives[0].len()).map(point).collect())
}

/// The most memory that one of our processes has for each question, in their order. It is not counted at the same time,
/// because here everything ends a little later.
fn memory(subject: &Subject, size: Size) -> Result<Vec<u64>, String> {
    let desk = Desk::new("memory", subject.chispa, size)?;
    let mut days = Vec::new();
    for day in 0..=LIVES {
        let mut seen = Vec::new();
        desk.day(day + 1, |_, at| {
            seen.push(desk.memory(at)?);
            desk.run(&["wait"], at)
        })?;
        days.push(seen);
    }
    // Whoever asks for the first time finds less than anybody later.
    Ok((0..days[0].len()).map(|at| middle(days[1..].iter().map(|it| it[at]).collect())).collect())
}

fn middle(mut numbers: Vec<u64>) -> u64 {
    numbers.sort_unstable();
    numbers[numbers.len() / 2]
}

/// Somebody who answers, in a project of their own.
struct Person {
    name: String,
    /// What they type, one after another. After the first one they know as much as they are going to, and after the
    /// last one stock Rust has said it too.
    commands: Vec<Vec<String>>,
    desk: Desk,
}

impl Person {
    fn new(name: &str, commands: &[&[&str]], subject: &Subject) -> Result<Self, String> {
        let words = |it: &&[&str]| it.iter().map(|it| (*it).to_owned()).collect();
        let commands = commands.iter().map(words).collect();
        Ok(Self { name: name.into(), commands, desk: Desk::new(name, subject.chispa, Size::SMALL)? })
    }

    /// Answers once, and says how long each thing took, in seconds.
    fn answer(&self, at: &Path) -> Result<[(&'static str, f64); 3], String> {
        let costs = self.commands.iter().map(|it| self.run(it, at)).collect::<Result<Vec<_>, _>>()?;
        let all = |of: fn(&Cost) -> Duration| costs.iter().map(of).sum::<Duration>().as_secs_f64();
        Ok([
            ("until it answers", costs[0].wall.as_secs_f64()),
            ("until it is certain", all(|it| it.wall)),
            ("processor", all(|it| it.user + it.system)),
        ])
    }

    fn run(&self, words: &[String], at: &Path) -> Result<Cost, String> {
        let mut command = self.desk.command(&words[0], at);
        command.args(&words[1..]);
        let cost = measure::measure(command, PATIENCE, &AtomicBool::new(false))?;
        if cost.succeeded() { Ok(cost) } else { Err(format!("{} fails with {words:?}:\n{}", self.name, cost.said)) }
    }
}

/// What each number was each day, by the question, who answered, and what it is.
type Samples = BTreeMap<(&'static str, usize, &'static str), Vec<f64>>;

/// Asks everybody the same, each day in another order.
fn time(subject: &Subject, others: &[String], blank: &Point) -> Result<Vec<Point>, String> {
    let mut people = vec![
        Person::new("stock", &[&["cargo", "test"]], subject)?,
        Person::new(OURS, &[&[OURS, "test"], &[OURS, "wait"]], subject)?,
    ];
    for other in others {
        people.push(Person::new(other, &[&["cargo", &format!("+{other}"), "test"]], subject)?);
    }
    let (mut samples, mut random) = (Samples::new(), Random::new(subject.number));
    for day in 0..DAYS {
        let mut order: Vec<usize> = (0..people.len()).collect();
        random.shuffle(&mut order);
        for who in order {
            let person = &people[who];
            person.desk.day(day + 1, |question, at| {
                for (what, seconds) in person.answer(at)?.into_iter().filter(|_| day > 0) {
                    samples.entry((question, who, what)).or_default().push(seconds);
                }
                Ok(())
            })?;
        }
    }
    let mut points =
        people.iter().enumerate().map(|(who, it)| lines(who, it, &samples, blank)).collect::<Result<Vec<_>, _>>()?;
    points.push(vec![sizes(subject, &people[1].desk, blank)?]);
    Ok(points.concat())
}

/// What one of them needed for each question, and how that compares with the first one.
fn lines(who: usize, person: &Person, samples: &Samples, blank: &Point) -> Result<Vec<Point>, String> {
    let rust = if who < 2 { blank.rust.clone() } else { said(&["rustc", &format!("+{}", person.name), "-V"])? };
    let mut points = BTreeMap::<&str, Point>::new();
    for ((question, _, what), seconds) in samples.iter().filter(|it| it.0.1 == who) {
        let point = points.entry(question).or_insert_with(|| Point {
            project: Size::SMALL.to_string(),
            question: (*question).into(),
            who: person.name.clone(),
            rust: rust.clone(),
            ..blank.clone()
        });
        let blocks: Vec<_> = seconds
            .iter()
            .zip(&samples[&(*question, 0, *what)])
            .map(|(ours, stock)| (vec![*ours], vec![*stock]))
            .collect();
        let ratio = stats::ratio_of_medians(&blocks, &mut Random::new(1)).filter(|_| who > 0);
        point.ratios.extend(ratio.map(|it| ((*what).to_owned(), it.value)));
        point.seconds.extend(stats::quantile(seconds, 0.5).map(|it| ((*what).to_owned(), it)));
    }
    Ok(points.into_values().collect())
}

/// How large the program is, and what it keeps after all those days.
fn sizes(subject: &Subject, desk: &Desk, blank: &Point) -> Result<Point, String> {
    let program = fs::metadata(subject.chispa).map_err(|error| error.to_string())?.len() / 1024;
    let home = said(&["du", "-sk", &desk.home().to_string_lossy()])?;
    let home = home.split_whitespace().next().and_then(|it| it.parse().ok()).ok_or("`du` says no number")?;
    let counts = [("KB of the program".into(), program), ("KB that it keeps".into(), home)].into();
    Ok(Point { project: Size::SMALL.to_string(), question: "all of that, for days".into(), counts, ..blank.clone() })
}
