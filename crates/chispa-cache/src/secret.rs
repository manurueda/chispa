//! A key that never leaves this cache, so that what we write about a variable does not help to guess it.

use std::cell::OnceCell;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use chispa_store::Digest;

/// Reads the key when it is first needed. Most crates ask for no variables.
pub(crate) struct Secret {
    file: PathBuf,
    key: OnceCell<[u8; 32]>,
}

impl Secret {
    /// The secret in a file, which is written the first time.
    pub fn new(file: PathBuf) -> Self {
        Self { file, key: OnceCell::new() }
    }

    /// The digest of a text for whoever has the key. For the rest it is noise.
    pub fn digest(&self, text: &str) -> io::Result<Digest> {
        let key = match self.key.get() {
            Some(key) => key,
            None => {
                let key = self.read().or_else(|_| self.create())?;
                self.key.get_or_init(|| key)
            }
        };
        let mut hasher = blake3::Hasher::new_keyed(key);
        hasher.update(text.as_bytes());
        Ok(hasher.into())
    }

    fn read(&self) -> io::Result<[u8; 32]> {
        fs::read(&self.file)?.try_into().map_err(|_| io::Error::other("the secret of the cache is damaged"))
    }

    /// Writes a new one, or takes the one that somebody else wrote first.
    fn create(&self) -> io::Result<[u8; 32]> {
        let mut key = [0; 32];
        File::open("/dev/urandom")?.read_exact(&mut key)?;
        let mine = self.file.with_extension(Digest::of(&key).to_string());
        OpenOptions::new().write(true).create_new(true).mode(0o600).open(&mine)?.write_all(&key)?;
        // A link appears whole and never takes the place of another file.
        let linked = fs::hard_link(&mine, &self.file);
        fs::remove_file(&mine)?;
        match linked {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error),
            _ => self.read(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn it_lasts_and_each_cache_has_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let digest = |name: &str| Secret::new(dir.path().join(name)).digest("token").unwrap();
        assert_eq!(digest("one"), digest("one"));
        assert_ne!(digest("one"), digest("two"));
        assert_ne!(digest("one"), Digest::of(b"token"));
        let mode = fs::metadata(dir.path().join("one")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn many_can_create_it_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let digests: Vec<_> = std::thread::scope(|scope| {
            let started: Vec<_> =
                (0..16).map(|_| scope.spawn(|| Secret::new(dir.path().join("secret")).digest("x").unwrap())).collect();
            started.into_iter().map(|it| it.join().unwrap()).collect()
        });
        assert!(digests.iter().all(|it| *it == digests[0]));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_damaged_one_is_not_used() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("secret"), "short").unwrap();
        assert!(Secret::new(dir.path().join("secret")).digest("x").is_err());
    }
}
