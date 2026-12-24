//! The signature of a program, with the hash of each page of its file. The system stops a program that reads a page
//! with another one.

use std::ops::Range;

use object::macho::{self, LinkeditDataCommand, MachHeader64};
use object::read::macho::MachHeader;
use object::{BigEndian, LittleEndian};
use sha2::{Digest, Sha256};

use crate::Reason;

/// Makes the signature right again, after some bytes of the file have changed. It has to be the one of the linker,
/// which vouches for nobody.
pub(crate) fn renew(file: &mut [u8], changed: Range<usize>) -> Result<(), Reason> {
    let place = place(file).map_err(unreadable)?.ok_or("the program is not signed")?;
    let signature = place.code_signature(LittleEndian, &*file).map_err(unreadable)?;
    let mut parts = signature.blobs();
    let (Some(part), None) = (parts.next().map_err(unreadable)?, parts.next().map_err(unreadable)?) else {
        return Err("the signature says more than the one of the linker".into());
    };
    let list = part.code_directory().map_err(unreadable)?.ok_or("the signature has no hashes")?;
    let header = list.header();
    if (header.hash_type, header.hash_size) != (macho::CS_HASHTYPE_SHA256, 32) || !matches!(header.page_size, 12 | 14) {
        return Err("we do not know the hashes of the signature".into());
    }
    let page = 1 << header.page_size;
    let first = place.dataoff.get(LittleEndian) as usize + part.offset() as usize;
    let first = first + header.hash_offset.get(BigEndian) as usize;
    let hash = |at: usize| {
        // This says whether there is a place for it.
        let before = list.code_hash(at as u32).map_err(unreadable)?;
        let end = ((at + 1) * page).min(list.code_limit() as usize);
        let content = file.get(at * page..end).ok_or("the signature is of a longer file")?;
        Ok((first + at * before.len(), Sha256::digest(content)))
    };
    let hashes: Result<Vec<_>, Reason> = (changed.start / page..changed.end.div_ceil(page)).map(hash).collect();
    for (at, hash) in hashes? {
        file[at..][..hash.len()].copy_from_slice(&hash);
    }
    Ok(())
}

fn unreadable(error: object::Error) -> Reason {
    format!("the signature makes no sense: {error}")
}

/// Where the signature of a file is.
fn place(file: &[u8]) -> object::Result<Option<LinkeditDataCommand<LittleEndian>>> {
    let header = MachHeader64::<LittleEndian>::parse(file, 0)?;
    let mut commands = header.load_commands(LittleEndian, file, 0)?;
    while let Some(command) = commands.next()? {
        if command.cmd() == macho::LC_CODE_SIGNATURE {
            return Ok(Some(*command.data::<LinkeditDataCommand<LittleEndian>>()?));
        }
    }
    Ok(None)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::fs;
    use std::process::Command;

    use super::*;
    use crate::linker::CC;
    use crate::testing::{object, run};

    #[test]
    fn a_program_that_changes_can_be_signed_again() {
        let dir = tempfile::tempdir().unwrap();
        object(dir.path(), "main", "#include <stdio.h>\nint main(void) { return puts(\"before\") < 0; }");
        run(dir.path(), CC, &["main.o", "-o", "main"]);
        let mut file = fs::read(dir.path().join("main")).unwrap();
        let at = file.windows(7).position(|it| it == b"before\0").unwrap();
        file[at..at + 6].copy_from_slice(b"after!");
        // macOS stops a program whose signature is wrong, but not everywhere: it can be told not to, as on the machines
        // of GitHub. So we ask what it thinks of it.
        let is_right = |name: &str, file: &[u8]| {
            let path = dir.path().join(name);
            fs::copy(dir.path().join("main"), &path).unwrap();
            fs::write(&path, file).unwrap();
            Command::new("/usr/bin/codesign").arg("-v").arg(&path).status().unwrap().success()
        };
        assert!(!is_right("wrong", &file));
        renew(&mut file, at..at + 6).unwrap();
        assert!(is_right("right", &file));
        assert_eq!(Command::new(dir.path().join("right")).output().unwrap().stdout, b"after!\n");
    }

    #[test]
    fn a_signature_that_is_not_of_the_linker_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        object(dir.path(), "main", "int main(void) { return 0; }");
        run(dir.path(), CC, &["main.o", "-o", "main", "-Xlinker", "-no_adhoc_codesign"]);
        let renewed = |file: &str| renew(&mut fs::read(dir.path().join(file)).unwrap(), 0..1);
        assert!(renewed("main").unwrap_err().contains("not signed"));
        run(dir.path(), "/usr/bin/codesign", &["-s", "-", "main"]);
        assert!(renewed("main").unwrap_err().contains("more than the one of the linker"));
        assert!(renewed("main.c").is_err());
    }
}
