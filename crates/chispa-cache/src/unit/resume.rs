//! What rustc remembers of a crate, for whoever compiles it for the first time in another worktree.
//!
//! What a new worktree gets from the store is what came out of a compile, and not what rustc would remember for the
//! next one. So the first edit there would compile the whole crate again. If that takes long, we keep what rustc
//! remembers too (`session`), and whoever has nothing starts from it.
//!
//! rustc starts only from what was left with the same options, and one of ours says where the worktree is. That one
//! leaves no trace in what it remembers, because there it is already a dot, but it does count in the name of the
//! options. So we write the name that they have here, and it is rustc that tells us: we have it compile nothing with
//! them. The same goes for where the outputs were, if the target directory has another name (`filenames`). The rest it
//! finds out by itself. A source or a library that is not the same is an edit for it, like any other.

use std::ffi::OsString;
use std::fs::{self, DirBuilder};
use std::io::{self, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{self, Child, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use chispa_store::Digest;
use serde::{Deserialize, Serialize};

use super::Unit;
use crate::arguments::{Reason, of_nothing};
use crate::beside;
use crate::cache::Cache;
use crate::dep_info::DepInfo;
use crate::filenames::fingerprint;
use crate::inputs::Inputs;
use crate::key::Key;
use crate::room;
use crate::session::{self, Start};
use crate::stamp::Moment;
use crate::watched::Watched;

/// The processor time, in milliseconds, from which on we keep what rustc remembers. To bring it takes some fifty.
const WORTH: u64 = 500;

/// The same for whoever only checks. That is short, an editor asks for it each time that somebody saves, and what rustc
/// remembers of it is small. For a build this would cost the first one more than it gives the others (experiment 0006).
const WORTH_OF_A_CHECK: u64 = 100;

/// Another one for the tests, whose crates are small.
const WORTH_VARIABLE: &str = "CHISPA_SESSION_COST";

/// How many seconds it is good for. Most of a crate stays as it is in that time, however much somebody works on it.
const GOOD_FOR: u64 = 60 * 60;

/// How Cargo tells its threads to rustc. Nothing needs none.
const THREADS: [&str; 3] = ["CARGO_MAKEFLAGS", "MAKEFLAGS", "MFLAGS"];

/// What rustc remembers of a crate, as it is in the store.
#[derive(Default, Serialize, Deserialize)]
struct Kept {
    /// What rustc calls the crate.
    folder: String,
    /// What it calls the session.
    name: String,
    /// Where its outputs went, as rustc heard of it.
    out_dir: PathBuf,
    /// None if rustc crashed because of them.
    files: Vec<(String, Digest)>,
    /// When it was kept, in seconds since 1970.
    at: u64,
}

impl Unit<'_> {
    /// Whether somebody should keep what rustc remembers now, after a compile that cost so many milliseconds.
    pub fn wants_session(&self, cost: u64) -> bool {
        let chosen = || self.here.environment.get(WORTH_VARIABLE).and_then(|it| it.parse().ok());
        self.sessions().is_some()
            && match self.kept_session() {
                Some(kept) => now().saturating_sub(kept.at) >= GOOD_FOR,
                None => cost >= chosen().unwrap_or(if self.is_for_others_to_use() { WORTH } else { WORTH_OF_A_CHECK }),
            }
    }

    /// Keeps what rustc remembers now for other worktrees. `since` is when the compile started that made us come.
    pub fn keep_session(&self, args: &[String], since: Moment) -> Result<(), Reason> {
        // Another process may have been faster.
        if !self.wants_session(u64::MAX) {
            return Ok(());
        }
        self.put_session(args, since).map_err(|error| error.to_string())
    }

    fn put_session(&self, args: &[String], since: Moment) -> io::Result<()> {
        let missing = || io::Error::other("rustc remembers nothing");
        let list = fs::read_to_string(self.output(&format!("{}.d", self.compile.stem())))?;
        let read = DepInfo::read(&list, self.here.environment).map_err(io::Error::other)?;
        // rustc would go on using an object with what the assembler read here.
        if self.assembles_files(&read).is_some() {
            return Err(io::Error::other("the assembler may read a file that nobody names"));
        }
        let (folder, start) = self.ask(args)?.answer()?;
        let place = self.sessions().ok_or_else(missing)?.join(&folder);
        let session = session::newest(&place).ok_or_else(missing)?;
        if Start::read(&session)? != start {
            return Err(io::Error::other("somebody else has compiled this here, or rustc does it in another way now"));
        }
        // We come later than rustc, and have looked for the assembler in the sources that are there now. If somebody
        // has changed one since it started, nobody knows what it remembers.
        Inputs::take(Watched::new(&read, self.here.roots), &self.here, since).map_err(io::Error::other)?;
        let store = self.cache.edits().ok_or_else(missing)?;
        let text = |name: OsString| name.into_string().map_err(|_| io::Error::other("odd name"));
        let (mut files, mut size) = (Vec::new(), 0);
        for file in fs::read_dir(&session)? {
            let file = file?;
            files.push((text(file.file_name())?, store.put(&file.path())?));
            size += file.metadata()?.len();
        }
        let blobs: Vec<_> = files.iter().map(|it| it.1).collect();
        let name = text(session.file_name().unwrap_or_default().into())?;
        let kept = Kept { folder, name, out_dir: self.out_dir().into(), files, at: now() };
        store.replace(&self.session_key(), &kept, &blobs)?;
        room::grew(self.cache.place(), size)
    }

    /// Brings what rustc remembers in another worktree, if it remembers nothing here. Says which folder it is in.
    pub(super) fn bring_session(&self, args: &[String]) -> Option<PathBuf> {
        let is_for_here =
            |it: &Kept| it.files.iter().map(|it| &it.0).chain([&it.folder, &it.name]).all(|it| beside::is_inside(it));
        let kept = self.kept_session().filter(|it| !it.files.is_empty() && is_for_here(it))?;
        let folder = self.sessions()?.join(&kept.folder);
        if session::newest(&folder).is_some() {
            return None;
        }
        // rustc does not look at what is called like this.
        let coming = folder.join("coming");
        let brought = self.restore_session(&kept, &coming, args);
        let brought = brought.and_then(|()| session::publish(&coming, &folder, &kept.name));
        if brought.is_err() {
            let _ = fs::remove_dir_all(&coming);
        }
        brought.ok().map(|()| folder)
    }

    fn restore_session(&self, kept: &Kept, to: &Path, args: &[String]) -> io::Result<()> {
        let mut asked = self.ask(args)?;
        // Somebody may have been killed here.
        let _ = fs::remove_dir_all(to);
        // If somebody has just deleted what is above it, that comes back, but rustc starts now and makes it again by
        // itself.
        fs::create_dir_all(to)?;
        for (name, blob) in &kept.files {
            let mut stores = self.cache.all().filter_map(Cache::edits);
            if !stores.any(|it| it.restore(blob, &to.join(name)).unwrap_or(false)) {
                return Err(io::Error::other("part of it is not in the store any more"));
            }
        }
        let (folder, start) = asked.answer()?;
        if folder != kept.folder {
            return Err(io::Error::other("it is of another crate"));
        }
        start.rename(to)?;
        let [there, here] =
            [&kept.out_dir, self.out_dir()].map(|it| fingerprint(self.compile, it, self.toolchain.version));
        if there == here { Ok(()) } else { session::replace(to, there, here) }
    }

    /// The folder where rustc remembers this crate.
    pub(super) fn own_session(&self, args: &[String]) -> Option<PathBuf> {
        let folder = self.compile.incremental.as_deref()?;
        let (name, _) = self.ask(args).and_then(|mut it| it.session()).ok()?;
        Some(folder.join(name))
    }

    /// Forgets what made rustc fail, here and for everybody. After a while, somebody will keep it again.
    pub(super) fn forget_session(&self, folder: &Path) {
        let _ = fs::remove_dir_all(folder);
        let nothing = Kept { at: now(), ..Kept::default() };
        let _ = self.cache.edits().map(|it| it.replace(&self.session_key(), &nothing, &[]));
    }

    /// Whether rustc remembers something of a crate with this name here. That can be another one, such as its tests.
    pub(super) fn is_remembered(&self) -> bool {
        let start = format!("{}-", self.compile.crate_name);
        self.compile.incremental.as_deref().is_some_and(|it| session::is_there(it, &start))
    }

    /// Where rustc remembers things, if it does and we know how.
    fn sessions(&self) -> Option<&Path> {
        self.compile.incremental.as_deref().filter(|_| self.toolchain.version >= session::OLDEST)
    }

    fn kept_session(&self) -> Option<Kept> {
        let name = self.session_key();
        self.cache.all().filter_map(Cache::edits).find_map(|it| it.records(&name).into_iter().next())
    }

    /// What has to be the same for a session to be good here. The linker does not: rustc remembers objects, and has it
    /// link them every time. Before Cargo 1.100, what is in `deps` counts for the one of Linux, so there it is seldom
    /// the same.
    fn session_key(&self) -> Digest {
        let mut key = Key::new("session");
        key.add("compile", &self.told.to_string());
        key.digest()
    }

    /// Asks rustc what it calls this crate and these options. Its answer is not for the target directory: Cargo may be
    /// over, and somebody may be deleting that.
    fn ask(&self, args: &[String]) -> io::Result<Asked> {
        let folder = self.cache.root.join(format!("{}asked-{}", room::CLEARED, process::id()));
        let args = of_nothing(args, &folder).map_err(io::Error::other)?;
        // rustc would make it for everybody, and with it a cache that somebody has just deleted.
        DirBuilder::new().mode(0o700).create(&folder)?;
        let mut command = self.compiler.command();
        command.args(self.here.roots.neutral_options()).args(args);
        for variable in THREADS {
            command.env_remove(variable);
        }
        let mut rustc = command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
        let source = rustc.stdin.take();
        let asked = Asked { folder, rustc };
        // A program has to start somewhere. In a library nobody would use that, and the project may forbid it.
        let is_library =
            self.compile.settings.iter().any(|it| it.starts_with("--crate-type=") && it != "--crate-type=bin");
        let nothing = if is_library { "//! Nothing.\n" } else { "//! Nothing.\nfn main() {}\n" };
        source.map_or(Ok(()), |mut it| it.write_all(nothing.as_bytes()))?;
        Ok(asked)
    }
}

/// rustc while it compiles nothing. When this goes, so does all that it left.
struct Asked {
    folder: PathBuf,
    rustc: Child,
}

impl Asked {
    /// What it calls the crate, and how the sessions of these options start.
    fn answer(&mut self) -> io::Result<(String, Start)> {
        let (name, session) = self.session()?;
        Ok((name, Start::read(&session)?))
    }

    /// What it calls the crate, and where its session is. It does not matter how it ends, because it leaves that before
    /// it links.
    fn session(&mut self) -> io::Result<(String, PathBuf)> {
        self.rustc.wait()?;
        for entry in fs::read_dir(&self.folder)? {
            let entry = entry?;
            if let (Some(session), Ok(name)) = (session::newest(&entry.path()), entry.file_name().into_string()) {
                return Ok((name, session));
            }
        }
        Err(io::Error::other("rustc did not say what it calls this"))
    }
}

impl Drop for Asked {
    fn drop(&mut self) {
        let _ = self.rustc.kill().and_then(|()| self.rustc.wait());
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

#[cfg(test)]
mod tests {
    use super::super::tests::{in_each_layout, with_unit};
    use super::*;
    use crate::arguments::Compile;

    /// An editor checks a crate in a fraction of what it takes to build it, and it is what somebody waits for.
    #[test]
    fn what_rustc_remembers_of_a_quick_check_is_worth_keeping() {
        for (emits, wanted) in [("dep-info,metadata", [false, true, true]), ("dep-info,link", [false, false, true])] {
            let dir = tempfile::tempdir().unwrap();
            let compile = Compile {
                out_dir: dir.path().join("target/debug/deps"),
                incremental: Some(dir.path().join("target/debug/incremental")),
                settings: vec![format!("--emit={emits}")],
                ..Compile::default()
            };
            with_unit(dir.path(), &compile, &[], |unit| {
                assert_eq!([99, 100, 500].map(|cost| unit.wants_session(cost)), wanted, "{emits}");
            });
        }
    }

    /// Somebody leaves while we are still behind, and keep what rustc remembers.
    #[test]
    fn whoever_asks_rustc_does_not_bring_back_a_cache_that_somebody_has_deleted() {
        in_each_layout(|unit, _| {
            fs::remove_dir_all(&unit.cache.root).unwrap();
            assert!(unit.ask(&[]).is_err() && !unit.cache.root.exists());
        });
    }
}
