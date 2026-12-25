//! The object files that end up in a program, and who defines what the others want.
//!
//! The files of the program itself always do. Of a library, only the members that define a name that somebody there
//! wants, and whatever those want in turn. As for Apple's linker it does not matter whether the code that wants it will
//! be in the program: a member can also have something that runs by itself.

use crate::file::{Name, Piece, Point, To};
use crate::input::{Object, same_number};
use crate::number::Map;
use crate::{Program, Reason, file};

/// The object files of a program.
#[derive(Default)]
pub(crate) struct Files<'a> {
    /// As somebody needed them.
    pub all: Vec<Member<'a>>,
    /// Places in the list above, in the order of the program: first its own files, and then those of each library.
    pub order: Vec<u32>,
    /// The names that several files know.
    pub names: Vec<Global<'a>>,
    /// Places in the list above, by their number.
    by_number: Map<u64, u32>,
    /// What each name that a file wants stands for. First those of the first file, then those of the second.
    targets: Vec<Thing>,
}

/// One of the files.
pub(crate) struct Member<'a> {
    pub object: Object<'a>,
    /// Its library and its place there. The files of the program itself are in none.
    from: (u32, u32),
    /// How many pieces and how many names that somebody wants there are in the files before this one.
    pub first_piece: u32,
    first_wanted: u32,
}

/// A name that several files know.
pub(crate) struct Global<'a> {
    pub text: &'a [u8],
    number: u64,
    /// Who defines it: a file, and one of its names. If nobody does, another image should.
    pub owner: Option<(u32, u32)>,
    is_looked_for: bool,
}

/// What a reference leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Thing {
    /// A point of one of the files.
    Own(u32, Point),
    /// A name that no file defines.
    Outside(u32),
}

impl<'a> Files<'a> {
    /// Finds all of them.
    pub fn gather(program: &Program<'a>) -> Result<Self, Reason> {
        let mut files = Self::default();
        for (at, input) in program.objects.iter().enumerate() {
            files.add(input.object()?, (0, at as u32))?;
        }
        let mut wanted = Vec::new();
        let mut next = 0;
        while next < files.all.len() {
            files.all[next].first_wanted = wanted.len() as u32;
            let object = files.all[next].object;
            for text in object.file.wanted.iter().map(|it| it.text) {
                let name = files.name(text, object.bytes)?;
                wanted.push(name);
                files.look_for(name, program)?;
            }
            next += 1;
        }
        for object in files.all.iter().map(|it| it.object).filter(|_| program.is_for_debuggers) {
            if let Some(Err(reason)) = &object.file.source {
                return Err(format!("{}: {reason}", object.name));
            }
        }
        files.targets = wanted.into_iter().map(|it| files.target(it)).collect();
        files.order = (0..files.all.len() as u32).collect();
        files.order.sort_by_key(|it| files.all[*it as usize].from);
        Ok(files)
    }

    /// Puts a file in the program, with the names that it defines.
    fn add(&mut self, object: Object<'a>, from: (u32, u32)) -> Result<(), Reason> {
        let file = self.all.len() as u32;
        let first_piece = self.all.last().map_or(0, |it| it.first_piece + it.object.file.pieces.len() as u32);
        self.all.push(Member { object, from, first_piece, first_wanted: 0 });
        for (at, name) in object.file.names.iter().enumerate().filter(|it| it.1.reach != file::Reach::File) {
            let global = self.name(name.text, object.bytes)?;
            if let Some((other, _)) = self.names[global as usize].owner.replace((file, at as u32)) {
                let (name, other) = (file::lossy(name.text.of(object.bytes)), self.all[other as usize].object.name);
                return Err(format!("both {other} and {} define {name}", object.name));
            }
        }
        Ok(())
    }

    /// The number of a name in the list. New ones go at the end.
    fn name(&mut self, text: file::Text, bytes: &'a [u8]) -> Result<u32, Reason> {
        let letters = text.of(bytes);
        let next = self.names.len() as u32;
        let at = *self.by_number.entry(text.number).or_insert(next);
        if at == next {
            self.names.push(Global { text: letters, number: text.number, owner: None, is_looked_for: false });
        } else if self.names[at as usize].text != letters {
            return Err(same_number(self.names[at as usize].text, letters));
        }
        Ok(at)
    }

    /// Looks in the libraries for a name that nobody defines yet, and puts the member that does in the program.
    fn look_for(&mut self, name: u32, program: &Program<'a>) -> Result<(), Reason> {
        let global = &mut self.names[name as usize];
        if global.owner.is_some() || std::mem::replace(&mut global.is_looked_for, true) {
            return Ok(());
        }
        let (text, number) = (global.text, global.number);
        for (at, library) in program.libraries.iter().enumerate() {
            if let Some(member) = library.who_has(text, number) {
                return self.add(library.member(member)?, (at as u32 + 1, member));
            }
        }
        Ok(())
    }

    fn target(&self, name: u32) -> Thing {
        match self.names[name as usize].owner {
            Some((file, name)) => Thing::Own(file, self.name_at(file, name).at),
            None => Thing::Outside(name),
        }
    }

    /// A name that a file defines.
    pub fn name_at(&self, file: u32, name: u32) -> &'a Name {
        &self.all[file as usize].object.file.names[name as usize]
    }

    /// The letters of a name that a file defines.
    pub fn text(&self, file: u32, name: u32) -> &'a [u8] {
        self.name_at(file, name).text.of(self.all[file as usize].object.bytes)
    }

    /// What something in a file leads to.
    pub fn thing(&self, file: u32, to: To) -> Thing {
        match to {
            To::Here(point) => Thing::Own(file, point),
            To::Wanted(at) => self.targets[(self.all[file as usize].first_wanted + at) as usize],
        }
    }

    /// Finds a name that some file defines.
    pub fn owner(&self, name: &str) -> Option<(u32, u32)> {
        let at = self.by_number.get(&crate::number::number(name.as_bytes()))?;
        let global = &self.names[*at as usize];
        global.owner.filter(|_| global.text == name.as_bytes())
    }

    /// A piece of a file.
    pub fn piece(&self, file: u32, piece: u32) -> &'a Piece {
        &self.all[file as usize].object.file.pieces[piece as usize]
    }

    /// The bytes of a piece.
    pub fn bytes(&self, (file, piece): (u32, u32)) -> &'a [u8] {
        self.piece(file, piece).bytes(self.all[file as usize].object.bytes)
    }

    /// The number of a piece among those of all the files.
    pub fn number(&self, file: u32, piece: u32) -> usize {
        (self.all[file as usize].first_piece + piece) as usize
    }

    /// How many pieces all of them have.
    pub fn pieces(&self) -> usize {
        self.all.last().map_or(0, |it| it.first_piece as usize + it.object.file.pieces.len())
    }
}
