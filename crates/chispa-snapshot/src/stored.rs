//! Contents that Git keeps, for when they are not on disk.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::Path;

use crate::Error;
use crate::content::{Format, Oid};
use crate::git::Git;

/// Reads contents from a repository, in the same order. Some may not be there.
pub(crate) fn stored(git: &Git, root: &Path, names: &[Oid], format: Format) -> Result<Vec<Option<Vec<u8>>>, Error> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let list: String = names.iter().map(|it| it.to_hex(format) + "\n").collect();
    let said = git.ask_about(root, ["cat-file", "--batch"], list.as_bytes())?;
    let mut rest = &said[..];
    let contents: Option<Vec<_>> = names.iter().map(|_| next(&mut rest)).collect();
    contents.ok_or_else(|| Error::Git("git cat-file answers in a way that is new to us".into()))
}

/// Takes one answer: a line that says what it is and how long, the content and another end of line.
fn next(rest: &mut &[u8]) -> Option<Option<Vec<u8>>> {
    let (line, after) = rest.split_at_checked(rest.iter().position(|it| *it == b'\n')?)?;
    *rest = &after[1..];
    let line = std::str::from_utf8(line).ok()?;
    let [_name, kind, length] = line.split(' ').collect::<Vec<_>>()[..] else {
        return line.ends_with(" missing").then_some(None);
    };
    let (content, after) = rest.split_at_checked(length.parse().ok()?)?;
    *rest = after.strip_prefix(b"\n")?;
    Some((kind == "blob").then(|| content.into()))
}

/// What Git would write on disk for a file that it converts. The filter of Git LFS would ask a server for what it does
/// not have here, and for us it finds none.
pub(crate) fn converted(git: &Git, root: &Path, path: &[u8], name: Oid, format: Format) -> Result<Vec<u8>, Error> {
    let path = OsString::from_vec([b"--path=", path].concat());
    let words = ["-c", "lfs.url=file:///dev/null", "cat-file", "--filters"].map(OsString::from);
    git.ask(root, words.into_iter().chain([path, name.to_hex(format).into()]))
}

#[cfg(test)]
mod tests {
    use chispa_vandal::read_damaged;

    use super::*;
    use crate::tests::Repo;

    #[test]
    fn it_reads_what_is_there_and_says_what_is_not() {
        for (name, format) in [("sha1", Format::Sha1), ("sha256", Format::Sha256)] {
            let repo = Repo::with_format(name);
            let contents = ["one\n", "", "two\nlines and no end", "\0\n\n"];
            for (at, content) in contents.iter().enumerate() {
                repo.write(&at.to_string(), content);
            }
            repo.git(["add", "-A"]);
            let mut names: Vec<_> = contents.iter().map(|it| format.name_bytes(it.as_bytes())).collect();
            names.insert(2, format.name_bytes(b"never stored"));
            let read = |names: &[Oid]| stored(&repo.asked([]), &repo.dir, names, format).unwrap();
            let some = |it: &str| Some(it.as_bytes().to_vec());
            assert_eq!(read(&names), [some("one\n"), some(""), None, some("two\nlines and no end"), some("\0\n\n")]);
            assert_eq!(read(&[]), []);
        }
    }

    #[test]
    fn a_damaged_answer_breaks_nothing() {
        read_damaged(&["d670460 blob 4\none\n\n00000 missing\ne69de29 blob 0\n\n"], |mut bytes| {
            for _ in 0..3 {
                let _ = next(&mut bytes);
            }
        });
    }

    #[test]
    fn it_converts_as_git_does() {
        let repo = Repo::new();
        repo.write(".gitattributes", "*.bat text eol=crlf\n");
        repo.write("a b.bat", "x\r\ny\r\n");
        repo.git(["add", "-A"]);
        let name = Format::Sha1.name_bytes(b"x\ny\n");
        let read = |path: &[u8]| converted(&repo.asked([]), &repo.dir, path, name, Format::Sha1).unwrap();
        assert_eq!((read(b"a b.bat"), read(b"d/x")), (b"x\r\ny\r\n".to_vec(), b"x\ny\n".to_vec()));
    }

    #[test]
    fn a_filter_finds_no_server() {
        let repo = Repo::new();
        repo.write(".gitattributes", "*.big filter=lfs\n");
        repo.git(["config", "lfs.url", "https://example.invalid"]);
        repo.git(["config", "filter.lfs.smudge", "cat && git config lfs.url"]);
        repo.write("a.big", "here\n");
        repo.git(["add", "-A"]);
        let name = Format::Sha1.name_bytes(b"here\n");
        let read = converted(&repo.asked([]), &repo.dir, b"a.big", name, Format::Sha1).unwrap();
        assert_eq!(String::from_utf8(read).unwrap(), "here\nfile:///dev/null\n");
    }
}
