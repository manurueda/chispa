//! Small files in which we remember something for the next time. If one is not there or cannot be read, nobody
//! remembers anything, and that is all.

use std::path::Path;
use std::{fs, io};

use chispa_process::files::write_whole;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// What a file says. Nothing, if it is not there or cannot be read.
pub fn read<T: DeserializeOwned>(file: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

/// Writes something that can be read again, [whole](write_whole) and in the place of what was there.
pub fn write<T: Serialize>(file: &Path, what: &T) -> io::Result<()> {
    write_whole(file, &serde_json::to_vec(what)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_can_be_read_and_nothing_else_stays() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("note");
        assert_eq!(read::<Vec<u8>>(&file), None);
        write(&file, &[1, 2, 3]).unwrap();
        write(&file, &[4]).unwrap();
        assert_eq!(read(&file), Some(vec![4]));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        fs::write(&file, "[4").unwrap();
        assert_eq!(read::<Vec<u8>>(&file), None, "somebody has damaged it");
    }
}
