//! All that goes into a program, and what each name means in it.

use std::borrow::Cow;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::ffi::OsStr;
use std::path::Path;

use object::read::archive::ArchiveFile;

use crate::Reason;
use crate::pieces::{self, Kind, Link, Object, Piece, To, unreadable};

/// Functions of the system that find others by their name, or that load more of them.
const FINDERS: [&str; 4] = ["dlsym", "dlvsym", "dlopen", "dlmopen"];

/// A file that the linker of a program reads, in the order in which it gets them.
#[derive(Debug, Clone, Copy)]
pub struct Part<'a> {
    /// Where it is, for the reasons that we give.
    pub path: &'a Path,
    /// What is in it: an object file, or a library of them.
    pub bytes: &'a [u8],
}

/// Something that a piece can name.
#[derive(Debug)]
pub(crate) enum Node<'a> {
    /// A piece of an object file: the number of the file, and that of the piece in it.
    Piece(u32, u32),
    /// Nobody here defines this name, so it is something of the system or of the linker.
    Outside(&'a str),
    /// Several files define this name.
    OneOf(&'a str, Vec<Target>),
}

/// A node, and how far from its start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Target {
    pub node: u32,
    pub plus: u64,
}

pub(crate) struct Program<'a> {
    members: Vec<Member<'a>>,
    /// Who defines each name. The most have only one, and those that have more are in `others` too.
    definers: HashMap<&'a str, u32>,
    others: HashMap<&'a str, Vec<u32>>,
    pub nodes: Vec<Node<'a>>,
    /// The names that somebody has asked for.
    known: HashMap<&'a str, Target>,
    /// Those of `FINDERS`, with all that they can find.
    finders: HashMap<&'a str, Target>,
}

/// One object file, by itself or inside of a library.
struct Member<'a> {
    file: File<'a>,
    /// Which one of that library it is.
    number: u32,
    bytes: &'a [u8],
    /// What is in it, and the node of its first piece, once somebody has needed it.
    read: Option<(Object<'a>, u32)>,
}

/// What the linker gets, by itself or as a library.
#[derive(Clone, Copy)]
struct File<'a> {
    path: &'a Path,
    /// How many of those before it have the same name in another folder.
    same: u32,
    /// Whether it comes with Rust.
    is_of_rust: bool,
}

impl<'a> Program<'a> {
    pub fn new(parts: &[Part<'a>]) -> Result<Self, Reason> {
        let mut program = Self {
            members: Vec::new(),
            definers: HashMap::new(),
            others: HashMap::new(),
            nodes: Vec::new(),
            known: HashMap::new(),
            finders: HashMap::new(),
        };
        let mut names = HashMap::<Option<&OsStr>, u32>::new();
        for part in parts {
            let Part { path, bytes } = *part;
            let same = names.entry(path.file_name()).or_default();
            let file = File { path, same: *same, is_of_rust: is_of_rust(path) };
            *same += 1;
            let is_library = bytes.starts_with(&object::archive::MAGIC);
            let added = if is_library { program.add_library(file, bytes) } else { program.add_object(file, bytes) };
            added.map_err(|reason| format!("{}: {reason}", path.display()))?;
        }
        Ok(program)
    }

    fn add_object(&mut self, file: File<'a>, bytes: &'a [u8]) -> Result<(), Reason> {
        let number = self.add_member(file, 0, bytes)?;
        self.add_names(number)
    }

    /// Reads a file to know the names that it has.
    fn add_names(&mut self, number: u32) -> Result<(), Reason> {
        self.read(number)?;
        let names: Vec<_> = self.object(number).names.iter().map(|it| it.0).collect();
        names.into_iter().for_each(|it| self.define(it, number));
        Ok(())
    }

    /// The members of a library are only read when somebody needs them, as linkers do. Its index has their names.
    fn add_library(&mut self, file: File<'a>, bytes: &'a [u8]) -> Result<(), Reason> {
        let library = ArchiveFile::parse(bytes).map_err(unreadable)?;
        if library.is_thin() {
            return Err("its members are somewhere else".into());
        }
        let (mut by_place, first) = (HashMap::new(), self.members.len() as u32);
        for (number, member) in (0..).zip(library.members()) {
            let member = member.map_err(unreadable)?;
            let data = member.data(bytes).map_err(unreadable)?;
            by_place.insert(member.file_range().0, self.add_member(file, number, data)?);
        }
        let Some(symbols) = library.symbols().map_err(unreadable)? else {
            return (first..self.members.len() as u32).try_for_each(|it| self.add_names(it));
        };
        for symbol in symbols {
            let symbol = symbol.map_err(unreadable)?;
            let member = library.member(symbol.offset()).map_err(unreadable)?;
            let number = *by_place.get(&member.file_range().0).ok_or("its index names a member that is not there")?;
            let name = std::str::from_utf8(symbol.name()).map_err(|_| "a name is not text")?;
            // In a file for macOS every name of C has a line in front.
            let is_elf = self.members[number as usize].bytes.starts_with(b"\x7fELF");
            self.define(name.strip_prefix('_').filter(|_| !is_elf).unwrap_or(name), number);
        }
        Ok(())
    }

    fn add_member(&mut self, file: File<'a>, number: u32, bytes: &'a [u8]) -> Result<u32, Reason> {
        self.members.push(Member { file, number, bytes, read: None });
        u32::try_from(self.members.len() - 1).map_err(|_| "there are too many files".into())
    }

    fn define(&mut self, name: &'a str, member: u32) {
        match self.definers.entry(name) {
            Entry::Vacant(entry) => _ = entry.insert(member),
            Entry::Occupied(entry) if *entry.get() == member => {}
            Entry::Occupied(entry) => {
                let others = self.others.entry(name).or_insert_with(|| vec![*entry.get()]);
                if !others.contains(&member) {
                    others.push(member);
                }
            }
        }
    }

    /// Reads a file, if nobody has done it yet.
    fn read(&mut self, number: u32) -> Result<(), Reason> {
        let member = &mut self.members[number as usize];
        if member.read.is_some() {
            return Ok(());
        }
        let object = pieces::read(member.bytes).map_err(|it| format!("{}: {it}", member.file.path.display()))?;
        let first = u32::try_from(self.nodes.len()).map_err(|_| "the program is too large")?;
        self.nodes.extend((0..object.pieces.len() as u32).map(|it| Node::Piece(number, it)));
        member.read = Some((object, first));
        Ok(())
    }

    /// One that somebody has read.
    fn object(&self, number: u32) -> &Object<'a> {
        static NOTHING: Object =
            Object { pieces: vec![], links: vec![], names: vec![], wanted: vec![], found: vec![], is_x86: false };
        self.members[number as usize].read.as_ref().map_or(&NOTHING, |it| &it.0)
    }

    pub fn piece(&self, node: u32) -> Option<&Piece<'a>> {
        match self.nodes[node as usize] {
            Node::Piece(member, piece) => self.object(member).pieces.get(piece as usize),
            _ => None,
        }
    }

    /// What a node is called that is not here.
    pub fn outside(&self, node: u32) -> Option<&'a str> {
        match self.nodes[node as usize] {
            Node::Outside(name) => Some(name),
            _ => None,
        }
    }

    /// The links that are in a piece, in order.
    pub fn links(&self, node: u32) -> &[Link] {
        let Node::Piece(member, piece) = self.nodes[node as usize] else { return &[] };
        let object = self.object(member);
        &object.links
            [object.pieces[piece as usize].links.start as usize..object.pieces[piece as usize].links.end as usize]
    }

    /// Where a file is that has a piece.
    pub fn path(&self, node: u32) -> Option<&'a Path> {
        let Node::Piece(member, _) = self.nodes[node as usize] else { return None };
        Some(self.members[member as usize].file.path)
    }

    /// What makes a piece another one than one with the same in it: its name, without what LLVM adds to those that it
    /// had to show to other units. For data that can change and has no name, where it is.
    pub fn identity(&self, node: u32) -> Cow<'a, str> {
        let Node::Piece(member, number) = self.nodes[node as usize] else { return "".into() };
        let (member, piece) = (&self.members[member as usize], &self.object(member).pieces[number as usize]);
        if piece.kind != Kind::State || !piece.name.is_empty() {
            return piece.name.split_once(".llvm.").map_or(piece.name, |it| it.0).into();
        }
        let file = member.file.path.file_name().unwrap_or_default().to_string_lossy();
        format!("{file} {} {} {} {number}", member.file.same, member.number, piece.section).into()
    }

    /// Whether a piece is of a library that comes with Rust.
    pub fn is_of_rust(&self, node: u32) -> bool {
        let Node::Piece(member, _) = self.nodes[node as usize] else { return false };
        self.members[member as usize].file.is_of_rust
    }

    /// Whether a piece calls the system by itself.
    pub fn has_system_call(&self, node: u32) -> bool {
        let Node::Piece(member, piece) = self.nodes[node as usize] else { return false };
        let object = self.object(member);
        let piece = &object.pieces[piece as usize];
        piece.kind == Kind::Code && pieces::has_system_call(piece.bytes, object.is_x86)
    }

    /// Where a link of a node leads. Nothing if it is only a number.
    pub fn follow(&mut self, node: u32, link: &Link) -> Result<Option<Target>, Reason> {
        let Node::Piece(member, _) = self.nodes[node as usize] else { return Ok(None) };
        let first = self.members[member as usize].read.as_ref().map_or(0, |it| it.1);
        match link.to {
            To::Nowhere => Ok(None),
            To::Piece(piece) => Ok(Some(Target { node: first + piece, plus: 0 })),
            To::Name(name) => {
                let name = self.object(member).wanted[name as usize];
                // The standard library only looks for functions of the system in this way.
                let is_finder = FINDERS.contains(&name) && !self.is_of_rust(node);
                if is_finder { self.finder(name).map(Some) } else { self.called(name).map(Some) }
            }
        }
    }

    /// What a function leads to that finds others by their name: all those that have one in C. `main` is not among
    /// them, because it counts for all the tests in any case.
    fn finder(&mut self, name: &'a str) -> Result<Target, Reason> {
        if let Some(known) = self.finders.get(name) {
            return Ok(*known);
        }
        let is_of_c = |it: &&str| !it.starts_with("_R") && !it.starts_with("_ZN") && *it != "main";
        let is_own = |it: &(&&str, &u32)| !self.members[*it.1 as usize].file.is_of_rust;
        let mut names: Vec<_> = self.definers.iter().filter(is_own).map(|it| *it.0).filter(is_of_c).collect();
        names.sort_unstable();
        let mut all = vec![self.called(name)?];
        for it in names {
            all.push(self.called(it)?);
        }
        let target = self.add(Node::OneOf(name, all))?;
        self.finders.insert(name, target);
        Ok(target)
    }

    /// What a name means in the program.
    pub fn called(&mut self, name: &'a str) -> Result<Target, Reason> {
        if let Some(known) = self.known.get(name) {
            return Ok(*known);
        }
        let one = self.definers.get(name).copied().into_iter().collect();
        let mut all = Vec::new();
        for member in self.others.get(name).cloned().unwrap_or(one) {
            self.read(member)?;
            all.extend(self.defined(member, name));
        }
        let target = match all[..] {
            [] => self.add(Node::Outside(name))?,
            [one] => one,
            _ => self.add(Node::OneOf(name, all))?,
        };
        self.known.insert(name, target);
        Ok(target)
    }

    fn add(&mut self, node: Node<'a>) -> Result<Target, Reason> {
        let number = u32::try_from(self.nodes.len()).map_err(|_| "the program is too large")?;
        self.nodes.push(node);
        Ok(Target { node: number, plus: 0 })
    }

    fn defined(&self, member: u32, name: &str) -> Option<Target> {
        let (object, first) = self.members[member as usize].read.as_ref()?;
        let place = object.names[object.names.binary_search_by_key(&name, |it| it.0).ok()?].1;
        Some(Target { node: first + place.piece, plus: place.plus })
    }

    /// The pieces that count without anybody naming them. A library can have some in a file that the linker leaves out,
    /// and then they count for nothing, but to know that we would have to do what the linker does.
    pub fn found(&mut self) -> Result<Vec<u32>, Reason> {
        let mut found = Vec::new();
        for number in 0..self.members.len() as u32 {
            let member = &self.members[number as usize];
            let is_there =
                pieces::has_found(member.bytes).map_err(|it| format!("{}: {it}", member.file.path.display()))?;
            if is_there {
                self.read(number)?;
                let (object, first) = self.members[number as usize].read.as_ref().expect("we have just read it");
                found.extend(object.found.iter().map(|it| first + it));
            }
        }
        Ok(found)
    }
}

/// Whether a file is in `lib/rustlib/<machine>/lib`, where the libraries are that come with Rust.
fn is_of_rust(path: &Path) -> bool {
    let folder = || path.parent()?.parent()?.parent()?.file_name();
    folder().is_some_and(|it| it == "rustlib")
}

#[cfg(test)]
impl<'a> Program<'a> {
    /// One that only has names of the system.
    pub fn of_names(names: &'a [String]) -> Self {
        let mut program = Self::new(&[]).expect("nothing is easy to read");
        program.nodes = names.iter().map(|it| Node::Outside(it)).collect();
        program
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::object;

    #[test]
    fn what_runs_by_itself_counts_in_whatever_file_it_is() {
        let runs = object("int it; __attribute__((constructor)) static void first(void) { it = 1; }");
        let other = object("int a(void) { return 1; }");
        for files in [[&runs, &other], [&other, &runs]] {
            let parts = files.map(|bytes| Part { path: Path::new("it.o"), bytes });
            assert!(!Program::new(&parts).unwrap().found().unwrap().is_empty());
        }
    }
}
