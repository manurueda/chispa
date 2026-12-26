//! On Linux the loader of the system says it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{fs, io};

use super::unknown;

/// Asks the loader of the system.
pub fn find(compiler: &Path, own: &Path) -> io::Result<BTreeSet<PathBuf>> {
    let said = Command::new("ldd").arg(compiler).output()?;
    if !said.status.success() {
        let why = String::from_utf8_lossy(&said.stderr);
        return Err(unknown(why.lines().last().unwrap_or_default().trim()));
    }
    read(&String::from_utf8_lossy(&said.stdout), own)
}

/// Understands what the loader says.
fn read(said: &str, own: &Path) -> io::Result<BTreeSet<PathBuf>> {
    let mut loaded = BTreeSet::new();
    for line in said.lines() {
        let library = place(line).ok_or_else(|| unknown(line.trim()))?;
        let folder = library.parent().and_then(|it| fs::canonicalize(it).ok());
        // There is one that comes from the kernel, and it is no file.
        if library.is_absolute() && folder.as_deref() != Some(own) {
            loaded.insert(library.into());
        }
    }
    // Everybody needs the one of C.
    if loaded.is_empty() { Err(unknown("nothing")) } else { Ok(loaded) }
}

/// What a line of the loader names: `libz.so.1 => /lib/libz.so.1 (0x00007f1c5a200000)`.
fn place(line: &str) -> Option<&Path> {
    let (library, _) = line.trim().rsplit_once(" (0x")?;
    library.rsplit(" => ").next().map(Path::new)
}

#[cfg(test)]
mod tests {
    use super::super::by;
    use super::*;

    #[test]
    fn the_loader_says_where_everything_is() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        ["bin", "lib"].iter().for_each(|it| fs::create_dir(root.join(it)).unwrap());
        let said = format!(
            "\tlinux-vdso.so.1 (0x00007ffe5a3f2000)\n\
             \tlibdriver.so => {}/bin/../lib/libdriver.so (0x00007f1c5a200000)\n\
             \tlibLLVM.so.21.1 => /usr/lib/llvm-21/lib/libLLVM.so.21.1 (0x00007f1c51000000)\n\
             \t/lib64/ld-linux-x86-64.so.2 (0x00007f1c5a600000)\n",
            root.display()
        );
        let from_elsewhere = ["/lib64/ld-linux-x86-64.so.2", "/usr/lib/llvm-21/lib/libLLVM.so.21.1"];
        assert_eq!(read(&said, &root.join("lib")).unwrap(), from_elsewhere.map(PathBuf::from).into());
        for line in ["libz3.so.4 => not found", "statically linked"] {
            let why = read(&format!("{said}\t{line}\n"), &root.join("lib")).unwrap_err().to_string();
            assert_eq!(why, format!("we cannot tell what it loads: {line}"));
        }
        assert!(read("", &root).is_err());
    }

    #[test]
    fn a_program_loads_at_least_the_library_of_c() {
        let loaded = by(Path::new("/bin/sh"), Path::new("/nowhere")).unwrap();
        assert!(loaded.iter().any(|it| it.to_string_lossy().contains("libc.")), "{loaded:?}");
        assert!(loaded.iter().all(|it| it.is_file()), "{loaded:?}");
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("rustc"), "neither a program nor a script").unwrap();
        let why = by(&dir.path().join("rustc"), dir.path()).unwrap_err().to_string();
        assert!(why.starts_with("we cannot tell what it loads: "), "{why}");
    }
}
