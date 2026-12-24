//! A secret of this user.

use std::fs::{self, DirBuilder, File};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::Error;

const LENGTH: usize = blake3::KEY_LEN;

/// A secret of this user. With it, the hash of a variable says nothing to whoever tries values.
#[derive(Clone)]
pub struct Key {
    secret: [u8; LENGTH],
    /// The private directory where it is.
    home: PathBuf,
}

impl Key {
    /// Reads the key kept in a private directory, or makes one.
    pub fn open(home: &Path) -> Result<Self, Error> {
        DirBuilder::new().recursive(true).mode(0o700).create(home).map_err(Error::io(home))?;
        let path = home.join("key");
        // Several may do this at the same time, but not for long.
        for _ in 0..3 {
            match fs::read(&path).map(<[u8; LENGTH]>::try_from) {
                Ok(Ok(secret)) => return Ok(Self { secret, home: home.into() }),
                // Somebody cut it. What was named with it is lost, and that only means doing it again.
                Ok(Err(_)) => gone(fs::remove_file(&path)).map_err(Error::io(&path))?,
                Err(error) if error.kind() == ErrorKind::NotFound => make(home, &path).map_err(Error::io(&path))?,
                Err(error) => return Err(Error::io(&path)(error)),
            }
        }
        Err(Error::io(&path)(ErrorKind::InvalidData.into()))
    }

    /// A key for somebody else, another one for each thing that it is for. They cannot find out this one with it.
    pub fn for_others(&self, what: &str) -> [u8; LENGTH] {
        self.hash(format!("for others: {what}").as_bytes()).into()
    }

    /// The hash of something for whoever has this key.
    pub(crate) fn hash(&self, value: &[u8]) -> blake3::Hash {
        blake3::keyed_hash(&self.secret, value)
    }

    /// Another file in the same private directory.
    pub(crate) fn beside(&self, name: &str) -> PathBuf {
        self.home.join(name)
    }
}

/// Makes a key, unless somebody else does it first. Nobody ever sees half of one.
fn make(home: &Path, path: &Path) -> io::Result<()> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let mut key = [0; LENGTH];
    File::open("/dev/urandom")?.read_exact(&mut key)?;
    let unfinished = home.join(format!("key.{}.{}", process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    File::options().write(true).create_new(true).mode(0o600).open(&unfinished)?.write_all(&key)?;
    let linked = fs::hard_link(&unfinished, path);
    fs::remove_file(unfinished)?;
    linked.or_else(|error| if error.kind() == ErrorKind::AlreadyExists { Ok(()) } else { Err(error) })
}

fn gone(result: io::Result<()>) -> io::Result<()> {
    result.or_else(|error| if error.kind() == ErrorKind::NotFound { Ok(()) } else { Err(error) })
}
