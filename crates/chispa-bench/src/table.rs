//! What the questions cost, as a table that a person reads and a test compares with.

use crate::counts::Tally;
use crate::questions::Answer;

/// The first numbers of a row are programs that start. Each of them takes a thousandth of a second or more, so one more
/// matters.
const EXACT: usize = 2;

/// Which part of any other number can come or go without anybody having to say why.
const PART: u64 = 20;

/// And how many, if there are few.
const FEW: u64 = 5;

/// Where a number comes from is more than anybody wants to read.
const KINDS: usize = 6;

/// The table, in Markdown.
pub fn write(answers: &[Answer]) -> String {
    let Some(first) = answers.first() else { return String::new() };
    let head = first.counts.numbers().map(|it| it.0.to_owned());
    let lines = head.each_ref().map(|_| "---:".to_owned());
    let rows = answers.iter().map(|it| row(it.question, &it.counts.numbers().map(|it| it.1.to_string())));
    [row("What has just happened", &head), row("---", &lines)].into_iter().chain(rows).collect()
}

fn row(name: &str, cells: &[String]) -> String {
    format!("| {name} | {} |\n", cells.join(" | "))
}

/// A sentence for each number that is not as in a table that somebody wrote down.
pub fn compare(table: &str, answers: &[Answer]) -> Vec<String> {
    answers.iter().flat_map(|it| compare_row(&numbers(table, it.question), it)).collect()
}

fn compare_row(before: &[u64], answer: &Answer) -> Vec<String> {
    let numbers = answer.counts.numbers();
    if before.len() != numbers.len() {
        return vec![format!("{}: this is not in the table, or something is missing there", answer.question)];
    }
    let numbers = before.iter().zip(numbers).enumerate();
    let moved = numbers.filter(|(at, (before, now))| before.abs_diff(now.1) > allowed(*at, **before));
    let say = |(_, (before, (name, now, tally)))| {
        format!("{}: {name}, from {before} to {now}. Now it is {}", answer.question, details(name, tally))
    };
    moved.map(say).collect()
}

fn allowed(at: usize, before: u64) -> u64 {
    if at < EXACT { 0 } else { FEW.max(before / PART) }
}

fn details(name: &str, tally: &Tally) -> String {
    // They are added up in bytes.
    let unit = if name.starts_with("KB") { 1024 } else { 1 };
    let most: Vec<_> = tally.most(KINDS).iter().map(|(what, count)| format!("{} of {what}", count / unit)).collect();
    most.join(", ")
}

/// The numbers of a row of the table. None, if it has no such row.
fn numbers(table: &str, name: &str) -> Vec<u64> {
    let cells = |line: &str| line.split('|').map(|it| it.trim().to_owned()).collect::<Vec<_>>();
    let row = table.lines().map(cells).find(|it| it.get(1).is_some_and(|it| it == name)).unwrap_or_default();
    row.iter().skip(2).filter_map(|it| it.parse().ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::counts::Counts;
    use crate::counts::tests::counts;

    fn answers(counts: Counts) -> [Answer; 2] {
        ["nothing", "an edit"].map(|question| Answer { question, counts: counts.clone() })
    }

    #[test]
    fn what_has_been_written_down_is_what_it_costs() {
        let answers = answers(counts());
        let table = write(&answers);
        assert_eq!(table.lines().nth(3), Some("| an edit | 4 | 1 | 3 | 4 | 4 | 2 | 4 |"));
        assert_eq!(compare(&format!("# A title\n\nWords.\n\n{table}"), &answers), [""; 0]);
    }

    #[test]
    fn whatever_moves_is_named_with_what_it_was_and_what_it_is() {
        let answers = answers(counts());
        let table =
            write(&answers).replace("| an edit | 4 | 1 | 3 | 4 | 4 | 2 |", "| an edit | 3 | 1 | 30 | 4 | 4 | 20 |");
        let said = compare(&table, &answers);
        assert_eq!(said[0], "an edit: programs started, from 3 to 4. Now it is 2 of ours, 1 of git, 1 of rustc");
        assert!(said[1].starts_with("an edit: files opened, from 30 to 3. Now it is 1 of "), "{said:?}");
        assert_eq!(said[2], "an edit: KB read, from 20 to 2. Now it is 2 of /w/, 0 of /lib/");
        assert_eq!(said.len(), 3);
    }

    #[test]
    fn a_few_more_are_nothing_and_one_more_program_is_something() {
        assert_eq!([0, 1].map(|at| allowed(at, 1000)), [0, 0]);
        assert_eq!([10, 100, 1000].map(|before| allowed(2, before)), [5, 5, 50]);
    }

    #[test]
    fn a_question_that_is_not_in_the_table_is_named() {
        let [nothing, edit] = answers(counts());
        let said = compare(&write(&[nothing]), &[edit]);
        assert_eq!(said, ["an edit: this is not in the table, or something is missing there"]);
    }
}
