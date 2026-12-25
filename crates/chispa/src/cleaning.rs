//! Takes away what nobody needs any more, once an hour. Whoever confirms does it, when there is nothing else to do.
//! Many people only have us in the place of rustc, and for them the shared cache [sends for it](chispa_cache::TIDY).
//!
//! What there is, and who takes it away, is in `docs/architecture/README.md`. Whoever writes something new adds it
//! there.

use std::io;
use std::time::Duration;

use chispa_cache::review;
use chispa_snapshot::{Claim, Shadow};
use chispa_verdict::book::Book;
use chispa_verdict::costs::Costs;
use chispa_verdict::journal;
use chispa_verdict::ledger::Ledger;

use crate::answers::Answers;
use crate::desk::{Desk, now};
use crate::home::Home;
use crate::voice::text;
use crate::{recorder, room, temporary};

pub(crate) const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// How long to keep an answer, and all that somebody has found out. Hardly anybody goes back to a source as old as
/// this, and then it is answered again.
const KEPT: Duration = DAY.saturating_mul(90);

/// Takes away what nobody needs any more, if nobody has done it for an hour.
pub fn clean(desk: &Desk) -> Result<(), String> {
    // The worktrees under review have homes of their own, and the limit is for all of them together.
    let home = desk.home.of_everybody();
    if chispa_cache::is_time_to_tidy(&home.state).map_err(text)? { tidy(home) } else { Ok(()) }
}

/// The same for whoever knows that it is time. `home` is the one of everybody. If it is not there any more, this does
/// not make it again.
pub fn tidy(home: &Home) -> Result<(), String> {
    let reviews = [&home.state, &home.cache].map(|it| it.join(review::FOLDER));
    let places = [home.worktrees(), home.copies(), home.quick()].into_iter().chain(reviews);
    // What cannot be done in one place does not matter to the others.
    let mut done: Vec<_> =
        places.map(|it| Shadow::clean_up(&it).map(drop).map_err(|error| error.to_string())).collect();
    done.extend([room::make(home, room::limit()), recorder::clean(home)]);
    temporary::clean_up();
    done.push(chispa_cache::targets::clean_up(&home.state).map_err(text));
    for home in home.all() {
        done.extend([chispa_cache::sweep(&home.cache).map_err(text), forget(&home)]);
    }
    done.into_iter().collect()
}

/// Forgets old answers, what they cost and all that nobody has added anything to for long. It has to look at all of it,
/// and nobody can write an answer meanwhile, so once a day is enough.
fn forget(home: &Home) -> Result<(), String> {
    let state = &home.state;
    if !state.is_dir() || !is_time(home, "forgotten", DAY)? {
        return Ok(());
    }
    let (book, before) = (state.join("book"), now() - KEPT);
    let mut done = vec![
        // To open it is to make it.
        if book.is_dir() { Book::open(book).and_then(|it| it.forget(before)).map(drop) } else { Ok(()) },
        Costs::open(state.join("costs")).forget(now()),
        Ledger::open(state.join("ledger")).forget(before),
        chispa_cache::sweep_unfinished(state),
    ];
    done.extend(
        ["flaky", "stale", "unconfirmed", "reports"].map(|it| journal::forget(&state.join(it), before, |_| true)),
    );
    for worktree in Claim::all(&home.worktrees()).map_err(|error| error.to_string())? {
        // An answer that nobody has read by now is about another source.
        done.push(Answers::open(worktree.dir.join("answers")).clear(DAY));
        done.push(chispa_cache::sweep_unfinished(&worktree.dir));
    }
    done.into_iter().collect::<io::Result<()>>().map_err(text)
}

/// Whether nobody has done something for so long. If so, it counts as done from now on, so that nobody else begins too.
pub(crate) fn is_time(home: &Home, what: &str, every: Duration) -> Result<bool, String> {
    chispa_cache::is_time(&home.state.join(what), every).map_err(text)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs::{self, File, Permissions};
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::slice;
    use std::sync::atomic::AtomicBool;
    use std::time::SystemTime;

    use chispa_verdict::compare::TestName;
    use serde_json::json;

    use super::*;
    use crate::answers::Turn;
    use crate::desk::of_a_new_repository as worktree;
    use crate::{confirm, guard, review};

    const HOUR: Duration = Duration::from_secs(60 * 60);

    #[test]
    fn what_is_about_a_worktree_goes_with_it_and_not_at_every_moment() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::new(dir.path().join("state"), dir.path().join("cache"));
        let [stays, goes] = ["stays", "goes"].map(|it| worktree(&dir.path().join(it), &home));
        for desk in [&stays, &goes] {
            fs::write(desk.worktree.place_in(&home.quick()).unwrap().join("program"), "large").unwrap();
        }
        let count = |place: &Path| fs::read_dir(place).unwrap().count();
        fs::remove_dir_all(goes.root()).unwrap();
        clean(&stays).unwrap();
        assert_eq!((count(&home.quick()), count(&home.worktrees())), (1, 1));

        let again = worktree(&dir.path().join("again"), &home);
        fs::remove_dir_all(again.root()).unwrap();
        clean(&stays).unwrap();
        assert_eq!(count(&home.worktrees()), 2, "it has just been done");
        // The second one is what a clock that was ahead leaves.
        for last in [SystemTime::now() - HOUR, SystemTime::now() + 1000 * DAY] {
            File::options().write(true).open(home.state.join("cleaned")).unwrap().set_modified(last).unwrap();
            clean(&stays).unwrap();
            assert_eq!(count(&home.worktrees()), 1);
            fs::remove_dir_all(worktree(&dir.path().join("later"), &home).root()).unwrap();
        }
    }

    #[test]
    fn a_worktree_under_review_takes_its_whole_home_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::new(dir.path().join("state"), dir.path().join("cache"));
        let [stays, goes] = ["stays", "goes"].map(|it| {
            let root = worktree(&dir.path().join(it), &home).root().to_owned();
            review::begin(&root, home.clone()).unwrap();
            Desk::open(&root, home.clone()).unwrap()
        });
        let is_there = |desk: &Desk| [&desk.home.state, &desk.home.cache].map(|it| it.is_dir());
        for own in [&goes.home.state, &goes.home.cache] {
            assert!(own.starts_with(dir.path().canonicalize().unwrap()), "{}", own.display());
        }
        fs::remove_dir_all(goes.root()).unwrap();
        // Nobody may be working in any other worktree.
        clean(&stays).unwrap();
        assert_eq!([is_there(&stays), is_there(&goes)], [[true; 2], [false; 2]]);
    }

    /// Leaves one of each thing that is forgotten, as whoever writes it does.
    fn leave_traces(desk: &Desk) {
        let test = TestName { program: Some("lib".into()), name: Some("a".into()) };
        [&desk.flaky, &desk.stale].iter().for_each(|it| it.remember(slice::from_ref(&test), now()).unwrap());
        let engine = json!({ "engine": "ohm", "version": "1.0", "package": desk.repository });
        desk.ledger.resolve(&serde_json::from_value(engine).unwrap(), now()).unwrap();
        journal::append(&guard::trace(desk), &"a commit").unwrap();
        fs::create_dir_all(confirm::reports(desk)).unwrap();
        fs::write(confirm::reports(desk).join(&desk.repository), "").unwrap();
        // Somebody was killed before they got to the end.
        let turn = desk.answers.take_turn("question", &AtomicBool::new(false), &mut |_| ()).unwrap();
        assert!(matches!(turn, Turn::Ours(_)));
        fs::write(desk.diary.log().with_file_name("surroundings.4711-0"), "").unwrap();
    }

    fn files(dir: &Path) -> BTreeSet<PathBuf> {
        let paths = fs::read_dir(dir).unwrap().map(|it| it.unwrap().path());
        paths.flat_map(|it| if it.is_dir() { files(&it) } else { [it].into() }).collect()
    }

    fn set_back(place: &Path, ago: Duration) {
        File::open(place).unwrap().set_modified(SystemTime::now() - ago).unwrap();
    }

    #[test]
    fn what_nobody_adds_to_any_more_is_forgotten_and_the_rest_stays() {
        for is_under_review in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let home = Home::new(dir.path().join("state"), dir.path().join("cache"));
            let [old, new] = ["old", "new"].map(|it| {
                let desk = worktree(&dir.path().join(it), &home);
                if is_under_review {
                    review::begin(desk.root(), home.clone()).unwrap();
                }
                Desk::open(desk.root(), home.clone()).unwrap()
            });
            let before = files(&home.state);
            leave_traces(&old);
            let traces = &files(&home.state) - &before;
            assert_eq!(traces.len(), 7, "{traces:?}");
            files(&home.state).iter().for_each(|it| set_back(it, 2 * KEPT));
            leave_traces(&new);
            let all = files(&home.state);
            tidy(&home).unwrap();
            assert_eq!(&all - &files(&home.state), traces);
        }
    }

    #[test]
    fn whoever_has_taken_us_away_does_not_get_us_back() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::new(dir.path().join("state"), dir.path().join("cache"));
        tidy(&home).unwrap();
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        fs::create_dir(&home.state).unwrap();
        tidy(&home).unwrap();
        assert!(!home.cache.exists() && !home.state.join("book").exists());
    }

    #[test]
    fn what_cannot_go_does_not_keep_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::new(dir.path().join("state"), dir.path().join("cache"));
        let desk = worktree(&dir.path().join("worktree"), &home);
        leave_traces(&desk);
        files(&home.state).iter().for_each(|it| set_back(it, 2 * KEPT));
        let [cleared, locked] = ["cleared-1-store", "cleared-1-store/locked"].map(|it| home.cache.join(it));
        fs::create_dir_all(&locked).unwrap();
        fs::write(locked.join("file"), "").unwrap();
        fs::set_permissions(&locked, Permissions::from_mode(0o500)).unwrap();
        set_back(&cleared, HOUR);
        let done = tidy(&home);
        fs::set_permissions(&locked, Permissions::from_mode(0o700)).unwrap();
        assert!(done.unwrap_err().contains("ermission denied"));
        assert!(!guard::trace(&desk).exists() && !desk.home.state.join("flaky").join(&desk.repository).exists());
    }
}
