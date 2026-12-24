//! A disk of our own, because the only way to see what happens on a full one is to fill it, and on an old one to have it.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

/// A disk image in a directory for as long as this lives. Its format is Mac OS Extended, which only writes whole
/// seconds.
#[derive(Debug)]
pub struct Disk {
    place: PathBuf,
    image: PathBuf,
}

/// What stays free when it is full, so that something small fits and something large is cut short.
const LEFT: u64 = 64 << 10;

impl Disk {
    /// Makes one with space for this many bytes, and some more. Only macOS lets anybody do it.
    pub fn small(place: &Path, bytes: u64) -> io::Result<Self> {
        // The file system needs some of it for itself, and more of it the more files there are. What is too much goes to
        // the ballast.
        let megabytes = format!("{}m", (bytes >> 20) * 5 / 4 + 64);
        Self::new(place, "dmg", &["-size", &megabytes])
    }

    /// Makes one with space for whatever comes, which it only takes when somebody uses it.
    pub fn large(place: &Path) -> io::Result<Self> {
        Self::new(place, "sparseimage", &["-type", "SPARSE", "-size", "16g"])
    }

    fn new(place: &Path, extension: &str, size: &[&str]) -> io::Result<Self> {
        let image = place.with_extension(extension);
        let _ = fs::remove_file(&image);
        fs::create_dir_all(place)?;
        hdiutil(Command::new("hdiutil").arg("create").args(size).args(["-fs", "HFS+"]).arg(&image))?;
        let options = ["attach", "-nobrowse", "-noautoopen", "-mountpoint"];
        hdiutil(Command::new("hdiutil").args(options).args([place, &image]))?;
        Ok(Self { place: place.into(), image })
    }

    /// Where its files are.
    pub fn place(&self) -> &Path {
        &self.place
    }

    /// Takes the space that is left with one file, which gives it back when somebody removes it.
    pub fn fill(&self) -> io::Result<PathBuf> {
        let path = self.place.join("ballast");
        let (mut ballast, mut size) = (File::create(&path)?, 0);
        for block in [1 << 20, 64 << 10, 4 << 10] {
            let block = vec![0; block];
            while ballast.write_all(&block).and_then(|()| ballast.sync_data()).is_ok() {
                size += block.len() as u64;
            }
            ballast.set_len(size)?;
            ballast = File::options().append(true).open(&path)?;
        }
        ballast.set_len(size.saturating_sub(LEFT))?;
        Ok(path)
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        let _ = hdiutil(Command::new("hdiutil").args(["detach", "-force"]).arg(&self.place));
        let _ = fs::remove_file(&self.image);
    }
}

fn hdiutil(command: &mut Command) -> io::Result<()> {
    let output = command.output().map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => io::Error::other("only macOS can make a disk, so leave full-disk out"),
        _ => error,
    })?;
    match output.status.success() {
        true => Ok(()),
        false => Err(io::Error::other(String::from_utf8_lossy(&output.stderr).trim())),
    }
}
