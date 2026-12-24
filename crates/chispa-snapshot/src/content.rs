//! Names of contents, the same ones that Git gives.

use std::fmt;
use std::io::{self, Read};

use sha1::{Digest, Sha1};
use sha2::Sha256;

/// How much of a large file is in memory at once.
const PIECE: u64 = 128 * 1024;

/// The hash function of a repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Sha1,
    Sha256,
}

/// The name that Git gives to a content. The short ones end in zeros here.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Oid(pub [u8; 32]);

impl Format {
    /// How many bytes its names have.
    pub fn len(self) -> usize {
        match self {
            Self::Sha1 => 20,
            Self::Sha256 => 32,
        }
    }

    /// Names what a file says, if it is as long as it should be.
    pub fn name(self, length: u64, content: impl Read) -> io::Result<Option<Oid>> {
        match self {
            Self::Sha1 => name::<Sha1>(length, content),
            Self::Sha256 => name::<Sha256>(length, content),
        }
    }

    /// Names some bytes.
    pub fn name_bytes(self, bytes: &[u8]) -> Oid {
        self.sum(&[format!("blob {}\0", bytes.len()).as_bytes(), bytes].concat())
    }

    /// Adds up a file of Git's own, which ends with the result.
    pub fn sum(self, bytes: &[u8]) -> Oid {
        match self {
            Self::Sha1 => Oid::from_bytes(&Sha1::digest(bytes)),
            Self::Sha256 => Oid::from_bytes(&Sha256::digest(bytes)),
        }
    }
}

fn name<H: Digest>(length: u64, mut content: impl Read) -> io::Result<Option<Oid>> {
    let mut hash = H::new();
    hash.update(format!("blob {length}\0"));
    let mut piece = vec![0; length.min(PIECE) as usize];
    let mut left = length;
    while left > 0 {
        let wanted = left.min(PIECE) as usize;
        match content.read(&mut piece[..wanted]) {
            Ok(0) => return Ok(None),
            Ok(read) => {
                hash.update(&piece[..read]);
                left -= read as u64;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(Some(Oid::from_bytes(&hash.finalize())))
}

impl Oid {
    /// Reads one as Git keeps it in its files.
    pub fn from_bytes(bytes: &[u8]) -> Self {
        let mut oid = [0; 32];
        oid[..bytes.len()].copy_from_slice(bytes);
        Self(oid)
    }

    /// Reads one as Git prints it.
    pub fn from_hex(text: &[u8]) -> Option<Self> {
        let digit = |it: u8| char::from(it).to_digit(16);
        let byte = |two: &[u8; 2]| Some((digit(two[0])? << 4 | digit(two[1])?) as u8);
        let bytes: Vec<_> = text.as_chunks().0.iter().map(byte).collect::<Option<_>>()?;
        matches!(text.len(), 40 | 64).then(|| Self::from_bytes(&bytes))
    }

    /// Writes one as Git prints it.
    pub fn to_hex(self, format: Format) -> String {
        self.0[..format.len()].iter().map(|it| format!("{it:02x}")).collect()
    }
}

impl fmt::Debug for Oid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contents_have_the_names_that_git_gives_them() {
        // What `git hash-object` says of nothing and of "hello\n", with each format.
        let cases: [(Format, &[u8], &[u8]); 4] = [
            (Format::Sha1, b"", b"e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"),
            (Format::Sha1, b"hello\n", b"ce013625030ba8dba906f756967f9e9ca394464a"),
            (Format::Sha256, b"", b"473a0f4c3be8a93681a267e3b1e9a7dcda1185436fe141f7749120a303721813"),
            (Format::Sha256, b"hello\n", b"2cf8d83d9ee29543b34a87727421fdecb7e3f3a183d337639025de576db9ebb4"),
        ];
        for (format, content, name) in cases {
            let name = Oid::from_hex(name);
            assert_eq!(Some(format.name_bytes(content)), name);
            assert_eq!(format.name(content.len() as u64, content).unwrap(), name);
        }
    }

    #[test]
    fn a_large_file_is_read_in_pieces() {
        let content = vec![7; PIECE as usize * 2 + 3];
        let name = Format::Sha1.name(content.len() as u64, &content[..]).unwrap();
        assert_eq!(name, Some(Format::Sha1.name_bytes(&content)));
    }

    #[test]
    fn a_file_that_got_shorter_has_no_name() {
        assert_eq!(Format::Sha1.name(7, &b"hello\n"[..]).unwrap(), None);
    }

    #[test]
    fn what_is_not_a_name_is_not_read_as_one() {
        assert_eq!(Oid::from_hex(b"e69de29"), None);
        assert_eq!(Oid::from_hex(b"z69de29bb2d1d6434b8b29ae775ad8c2e48c5391"), None);
    }
}
