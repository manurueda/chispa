//! A page with what some runs say: every sample, and what follows from them.

use std::fmt::Write;

use crate::conclusions::Conclusions;
use crate::results::Run;
use crate::summary::Case;

mod markdown;
mod plot;
mod tables;

pub use markdown::markdown;

/// Writes the page, from some runs and their cases. It needs nothing from anywhere else.
pub fn html(runs: &[Run], cases: &[Case]) -> String {
    let question = runs.first().map_or("Nothing was asked", |run| &run.header.question);
    let mut page = format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{title}</title>\n\
         <style>\n{}</style>\n</head>\n<body>\n<main>\n<h1>{title}</h1>\n",
        include_str!("report/page.css"),
        title = escape(question),
    );
    page.extend(runs.iter().map(asked));
    page += &answer(&Conclusions::of(runs, cases));
    page += &plot::legend(cases);
    for case in cases {
        let (name, strips, table) = (escape(&case.name), plot::strips(case), tables::case(case));
        let _ = write!(page, "<section>\n<h2>{name}</h2>\n{strips}{table}</section>\n");
    }
    page += &plot::ratios(cases);
    page.extend(runs.iter().map(|run| tables::throughput(run, cases)));
    page.extend(runs.iter().map(tables::place));
    page += &tables::samples(cases);
    let _ = write!(page, "</main>\n<script>\n{}</script>\n</body>\n</html>\n", include_str!("report/page.js"));
    page
}

fn asked(run: &Run) -> String {
    let header = &run.header;
    let said = [&header.decision, &header.would_change_it].map(|text| escape(text.trim_end_matches('.')));
    let run = [&header.run, &header.workload, &header.mode.to_string(), &header.started].map(|text| escape(text));
    format!(
        "<p class=\"asked\">It decides: {}. It would change our mind: {}.<br>{}</p>\n",
        said[0],
        said[1],
        run.join(" · ")
    )
}

fn answer(conclusions: &Conclusions) -> String {
    let mut section = String::from("<section id=\"answer\">\n<h2>What it says</h2>\n");
    for warning in &conclusions.warnings {
        let _ = writeln!(section, "<p class=\"warning\"><span aria-hidden=\"true\">▲</span> {}</p>", escape(warning));
    }
    for comparison in &conclusions.comparisons {
        let _ = writeln!(section, "<p>{}</p>", escape(comparison));
    }
    section + "</section>\n"
}

/// Names come from people, and here they are only text.
fn escape(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => safe += "&amp;",
            '<' => safe += "&lt;",
            '>' => safe += "&gt;",
            '"' => safe += "&quot;",
            _ => safe.push(letter),
        }
    }
    safe
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::results::{Ended, Sample};
    use crate::scenario::Arrival;
    use crate::summary;
    use crate::summary::tests::run;

    fn html(run: Run) -> String {
        let runs = [run];
        super::html(&runs, &summary::cases(&runs))
    }

    /// The text of the page without its marks.
    fn text(page: &str) -> String {
        let (mut text, mut inside) = (String::new(), false);
        let body = page.split_once("<body>").unwrap().1;
        for letter in body.split("<script>").next().unwrap().chars() {
            match letter {
                '<' => inside = true,
                '>' => {
                    inside = false;
                    text.push(' ');
                }
                _ if !inside => text.push(letter),
                _ => {}
            }
        }
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn every_sample_is_drawn_and_every_sample_is_in_the_table() {
        let mut run = run(12, 0.5);
        run.samples[3].warmup = true;
        (run.samples[5].ended, run.samples[5].exit) = (Ended::TimedOut, None);
        run.samples[7].correct = Some(false);
        let page = html(run);
        assert_eq!(page.matches("data-sample").count(), 24);
        let table = page.split_once("id=\"samples\"").unwrap().1;
        assert_eq!(table.matches("<tr>").count(), 24 + 1);
    }

    #[test]
    fn what_goes_on_behind_an_answer_is_next_to_it() {
        let mut run = run(12, 0.5);
        assert!(!text(&html(run.clone())).contains("confirmed"), "it answers when stock Rust does");
        run.header.setups[1].confirm = Some(vec!["chispa".into(), "wait".into()]);
        for it in run.samples.iter_mut().filter(|it| it.setup == "S1") {
            // It answers in half of the time, and it is sure in twice as much, with three times the processors.
            (it.confirmed_s, it.user_s, it.machine_s) = (Some(4.0), 1.5, Some(6.0));
        }
        let said = text(&html(run));
        assert!(said.contains("S1 against S0, until stock Rust has confirmed it. Slower: E1."), "{said}");
        let titles = " Verdict Until stock Rust has confirmed it Processor time Processor time of everything Memory";
        assert!(said.contains(titles), "{said}");
        assert!(said.contains(" faster 4.00 s 1.50 s 6.00 s 1.05 MB"), "{said}");
    }

    #[test]
    fn what_does_not_count_is_said_under_the_table() {
        let mut run = run(12, 0.5);
        assert!(!text(&html(run.clone())).contains("Not counted"));
        run.samples[..2].iter_mut().for_each(|it| it.warmup = true);
        let said = text(&html(run.clone()));
        assert!(said.contains("Not counted of S0, S1: 1 to warm up. "), "{said}");
        (run.samples[5].ended, run.samples[5].exit) = (Ended::TimedOut, None);
        let said = text(&html(run));
        let s1 = "Not counted of S1: 1 that failed or took too long, 1 to warm up. ";
        assert!(said.contains("Not counted of S0: 1 to warm up. ") && said.contains(s1), "{said}");
    }

    #[test]
    fn names_are_text_and_never_code() {
        let mut run = run(12, 0.5);
        run.header.question = "<script>alert(1)</script> & \"why\"?".into();
        let page = html(run);
        assert!(page.contains("&lt;script&gt;alert(1)&lt;/script&gt; &amp; &quot;why&quot;?"));
        assert!(!page.contains("<script>alert"));
    }

    #[test]
    fn it_needs_nothing_from_the_network() {
        let page = html(run(12, 0.5));
        for outside in ["http://", "https://", "src=", "@import", "url("] {
            assert!(!page.contains(outside), "{outside}");
        }
        assert!(page.starts_with("<!DOCTYPE html>") && page.trim_end().ends_with("</html>"));
    }

    #[test]
    fn several_clients_show_their_throughput_and_their_rhythm() {
        let mut run = run(12, 0.5);
        run.header.think = crate::stats::spread(&[0.5, 0.5, 0.5]);
        for sample in &mut run.samples {
            (sample.clients, sample.arrival, sample.edit) = (4, Some(Arrival::Closed), None);
        }
        let second: Vec<Sample> =
            run.samples.iter().map(|it| Sample { started_s: it.wall_s + 0.5, ..it.clone() }).collect();
        run.samples.extend(second);
        let one = run.samples.iter().map(|it| Sample { clients: 1, ..it.clone() }).collect::<Vec<_>>();
        run.samples.extend(one);
        let text = text(&html(run));
        assert!(text.contains("Builds per minute Setup 1 client 4 clients S0 26."), "{text}");
        let rhythm = "between the builds of a client 0.500 s (0.500 s to 0.500 s) in the trace: 0.500 s (";
        assert!(text.contains(rhythm), "{text}");
    }

    #[test]
    fn what_forbids_a_claim_is_the_first_thing_that_it_says() {
        let mut run = run(12, 0.5);
        run.header.checked = false;
        let text = text(&html(run));
        assert!(text.contains("What it says ▲ Nobody checked"), "{text}");
        assert!(text.contains("S1 against S0. Faster: E1. Nothing got slower."), "{text}");
    }

    #[test]
    fn the_place_is_written_for_people() {
        let mut run = run(12, 0.5);
        for (name, value) in [
            ("cores", json!({"Performance": 12, "Efficiency": 4})),
            ("free_disk_bytes", json!(165_016_375_296_u64)),
            ("cargo_settings_outside", json!([])),
            ("low_power_mode", json!(false)),
        ] {
            run.header.environment.insert(name.into(), value);
        }
        let text = text(&html(run));
        for said in ["4 Efficiency, 12 Performance", "free disk 165 GB", "cargo settings outside none", "power mode no"]
        {
            assert!(text.contains(said), "{said}: {text}");
        }
    }

    #[test]
    fn a_run_without_samples_is_still_a_page() {
        assert!(text(&html(run(0, 1.0))).contains("0 of 10 blocks"));
    }
}
