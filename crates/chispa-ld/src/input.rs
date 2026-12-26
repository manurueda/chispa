//! What a linker gets: object files, and libraries of them.

use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::sync::OnceLock;

use object::read::archive::ArchiveFile;

use crate::Reason;
use crate::file::{File, Text, lossy, unreadable};
use crate::number::{Map, number};

/// An object file, or a library of them, understood once for as many programs and threads as use it.
///
/// Of a library it reads only the list of names that it starts with. Each member waits until a program needs it.
pub struct Input {
    path: String,
    bytes: Vec<u8>,
    /// The members in order. An object file is the only one of its own.
    members: Vec<Member>,
    /// Nothing for an object file: nobody has to look for it.
    names: Option<Names>,
}

/// Who defines each name, by its number: where its letters are, and the place of the member in the list.
type Names = Map<u64, (Text, u32)>;

/// An object file, and where it is.
struct Member {
    /// What a message calls it.
    name: String,
    bytes: Range<usize>,
    file: OnceLock<Result<File, Reason>>,
}

/// An object file in use, with its bytes.
#[derive(Clone, Copy)]
pub(crate) struct Object<'a> {
    pub name: &'a str,
    pub bytes: &'a [u8],
    pub file: &'a File,
}

impl Input {
    /// Reads an object file, or the list of names of a library. The path is only for messages and for debuggers.
    pub fn read(path: String, bytes: Vec<u8>) -> Result<Self, Reason> {
        let wrong = |reason: Reason| format!("{path}: {reason}");
        if bytes.starts_with(&object::archive::MAGIC) {
            let (members, names) = library(&path, &bytes).map_err(wrong)?;
            return Ok(Self { path, bytes, members, names: Some(names) });
        }
        let file = File::read(&bytes).map_err(wrong)?;
        let member = Member { name: path.clone(), bytes: 0..bytes.len(), file: OnceLock::from(Ok(file)) };
        Ok(Self { path, bytes, members: vec![member], names: None })
    }

    /// The object file, if it is one by itself.
    pub(crate) fn object(&self) -> Result<Object<'_>, Reason> {
        if self.names.is_some() {
            return Err(format!("{} is a library, and should be an object file", self.path));
        }
        self.member(0)
    }

    /// Which member defines a name. If there are several, the first.
    pub(crate) fn who_has(&self, name: &[u8], number: u64) -> Option<u32> {
        let (text, member) = self.names.as_ref()?.get(&number)?;
        (text.of(&self.bytes) == name).then_some(*member)
    }

    /// A member. Whoever comes first reads it, and the others wait.
    pub(crate) fn member(&self, at: u32) -> Result<Object<'_>, Reason> {
        let member = &self.members[at as usize];
        let bytes = &self.bytes[member.bytes.clone()];
        match member.file.get_or_init(|| File::read(bytes)) {
            Ok(file) => Ok(Object { name: &member.name, bytes, file }),
            Err(reason) => Err(format!("{}: {reason}", member.name)),
        }
    }
}

impl fmt::Debug for Input {
    /// Without its bytes, which are some millions.
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        write!(to, "{} with {} object files", self.path, self.members.len())
    }
}

/// The members of a library, and which one defines each name. The first one that says so has it, as for Apple's linker.
fn library(path: &str, bytes: &[u8]) -> Result<(Vec<Member>, Names), Reason> {
    // The places of the names have 32 bits.
    if u32::try_from(bytes.len()).is_err() {
        return Err("it is too big".into());
    }
    let archive = ArchiveFile::parse(bytes).map_err(unreadable)?;
    let mut members = Vec::new();
    let mut by_start = HashMap::new();
    for member in archive.members() {
        let member = member.map_err(unreadable)?;
        let (start, size) = member.file_range();
        // The bytes are inside, and they are not in another file.
        if member.data(bytes).map_err(unreadable)?.len() as u64 != size {
            return Err(format!("{} is in another file", lossy(member.name())));
        }
        by_start.insert(start, members.len() as u32);
        members.push(Member {
            name: format!("{path}({})", lossy(member.name())),
            bytes: start as usize..(start + size) as usize,
            file: OnceLock::new(),
        });
    }
    let mut names = Names::default();
    for symbol in archive.symbols().map_err(unreadable)?.ok_or("it has no list of names")? {
        let symbol = symbol.map_err(unreadable)?;
        let member = archive.member(symbol.offset()).map_err(unreadable)?;
        let member = by_start.get(&member.file_range().0).ok_or("a name leads to no member")?;
        let text = text(symbol.name(), bytes);
        let (first, _) = names.entry(text.number).or_insert((text, *member));
        if first.of(bytes) != symbol.name() {
            return Err(same_number(first.of(bytes), symbol.name()));
        }
    }
    Ok((members, names))
}

/// Where a name is in the bytes that it comes from.
fn text(name: &[u8], bytes: &[u8]) -> Text {
    let start = name.as_ptr().addr() - bytes.as_ptr().addr();
    Text { start: start as u32, size: name.len() as u32, number: number(name) }
}

/// It would take some thousands of millions of names. But then one would be taken for the other.
pub(crate) fn same_number(one: &[u8], other: &[u8]) -> Reason {
    format!("we cannot tell {} from {}", lossy(one), lossy(other))
}

/// Many threads read the same ones.
const _: fn() = || {
    fn is_for_threads<T: Send + Sync>() {}
    is_for_threads::<Input>();
};
