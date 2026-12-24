//! Takes away what nobody needs any more, once an hour. Whoever confirms does it, when there is nothing else to do.

use std::fs::{self, File};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::time::Duration;

use chispa_cache::review;
use chispa_snapshot::Shadow;
use chispa_verdict::time::Time;

use crate::desk::{Desk, now};
use crate::home::Home;
use crate::room;

const HOUR: Duration = Duration::from_secs(60 * 60);
pub(crate) const DAY: Duration = HOUR.saturating_mul(24);

/// How long to keep an answer. Hardly anybody goes back to a source as old as this, and then it is answered again.
const KEPT: Duration = DAY.saturating_mul(90);

/// Removes everything about worktrees that do not exist any more, makes room, and forgets old answers.
pub fn clean(desk: &Desk) -> Result<(), String> {
    // The worktrees under review have homes of their own, and the limit is for all of them together.
    let home = desk.home.of_everybody();
    if !is_time(home, "cleaned", HOUR)? {
        return Ok(());
    }
    // What cannot be done in one place does not matter to the others.
    let reviews = [&home.state, &home.cache].map(|it| it.join(review::FOLDER));
    let places = [home.worktrees(), home.copies(), home.quick()].into_iter().chain(reviews);
    let cleaned: Vec<_> = places.map(|it| Shadow::clean_up(&it).map(drop).map_err(|error| error.to_string())).collect();
    let has_room = room::make(home, room::limit());
    let forgotten = forget(desk);
    cleaned.into_iter().chain([has_room, forgotten]).collect()
}

/// Forgets old answers, and what they cost. It has to look at all of them, and nobody can write one meanwhile, so once
/// a day is enough.
fn forget(desk: &Desk) -> Result<(), String> {
    if !is_time(&desk.home, "forgotten", DAY)? {
        return Ok(());
    }
    desk.book.forget(now() - KEPT).and_then(|_| desk.costs.forget(now())).map_err(|error| error.to_string())
}

/// Whether nobody has done something for so long. If so, it counts as done from now on, so that nobody else begins too.
pub(crate) fn is_time(home: &Home, what: &str, every: Duration) -> Result<bool, String> {
    let last = home.state.join(what);
    let is_recent = |it: Time| now().since(it) < every;
    if fs::metadata(&last).and_then(|it| it.modified()).is_ok_and(|it| is_recent(it.into())) {
        return Ok(false);
    }
    let done = File::options().write(true).create(true).truncate(false).mode(0o600).open(&last);
    done.and_then(|it| it.set_modified(now().into())).map(|()| true).map_err(|error: io::Error| error.to_string())
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;
    use std::time::SystemTime;

    use super::*;
    use crate::review;

    fn worktree(dir: &Path, home: &Home) -> Desk {
        fs::create_dir(dir).unwrap();
        let git = Command::new("git").args(["init", "-q"]).current_dir(dir).status();
        assert!(git.unwrap().success());
        Desk::open(dir, home.clone()).unwrap()
    }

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
        let before = SystemTime::now() - HOUR;
        File::options().write(true).open(home.state.join("cleaned")).unwrap().set_modified(before).unwrap();
        clean(&stays).unwrap();
        assert_eq!(count(&home.worktrees()), 1);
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
}
