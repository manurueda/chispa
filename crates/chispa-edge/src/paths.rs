//! Where the paths of a crate lead, as far as we can tell without rustc.

use std::collections::{HashMap, HashSet};

use crate::names::Name;
use crate::piece::{Kind, Piece};
use crate::tree::Room;

pub(crate) struct Paths<'a> {
    rooms: &'a [Room<'a>],
    /// The modules that have each name.
    modules: HashMap<Name, Vec<usize>>,
    /// The pieces that have each name, and the module that each one is in.
    pieces: HashMap<Name, Vec<(usize, &'a Piece)>>,
    /// The names of other crates.
    others: HashSet<Name>,
}

impl<'a> Paths<'a> {
    pub fn new(rooms: &'a [Room<'a>], externs: &[Name]) -> Self {
        let (mut modules, mut pieces): (HashMap<_, Vec<_>>, HashMap<_, Vec<_>>) = Default::default();
        for (number, room) in rooms.iter().enumerate() {
            modules.entry(Name::word(room.name)).or_default().push(number);
            for piece in &room.module.pieces {
                piece.names.iter().for_each(|it| pieces.entry(*it).or_default().push((number, piece)));
            }
        }
        let others = externs.iter().copied().chain(["alloc", "core", "std"].map(Name::word));
        let others = others.filter(|it| !pieces.contains_key(it)).collect();
        Self { rooms, modules, pieces, others }
    }

    /// The modules of this crate that a path of one of them can lead to, if we can tell.
    ///
    /// We look for the end of the path in the whole crate, because what is before can have been given another name.
    pub fn modules(&self, path: &[Name], from: usize) -> Option<Vec<usize>> {
        let last = match path {
            [only] if *only == Name::word("super") => return Some(vec![self.rooms[from].around]),
            [only] if *only == Name::word("crate") => return Some(vec![0]),
            [first, ..] if self.others.contains(first) => return Some(Vec::new()),
            _ => path.last()?,
        };
        let found: Vec<_> = self.pieces.get(last)?.iter().map(|(_, piece)| &piece.kind).collect();
        match found.as_slice() {
            _ if found.iter().all(|it| **it == Kind::AModule) => self.modules.get(last).cloned(),
            // An `enum`, which only brings its own names.
            [Kind::Code] => Some(Vec::new()),
            _ => None,
        }
    }

    /// What an import of a module brings besides its name: what a trait has. If we cannot tell, there is a name that
    /// everybody mentions.
    pub fn methods(&self, import: &Kind, from: usize) -> Vec<Name> {
        let mut names = Vec::new();
        let is_known = self.add_methods(import, from, &mut HashSet::new(), &mut names);
        if is_known { names } else { vec![Name::unknown()] }
    }

    /// Whether we can tell.
    fn add_methods(
        &self,
        import: &Kind,
        from: usize,
        seen: &mut HashSet<(usize, Name)>,
        names: &mut Vec<Name>,
    ) -> bool {
        match import {
            Kind::ATrait => false,
            Kind::OfStd(library) => self.others.contains(library),
            Kind::Ours(path) => self.follow(path, from, seen, names),
            _ => true,
        }
    }

    /// Finds what is at the end of a path, which can be another import.
    fn follow(&self, path: &[Name], from: usize, seen: &mut HashSet<(usize, Name)>, names: &mut Vec<Name>) -> bool {
        let Some((name, module)) = path.split_last() else { return false };
        let modules = self.modules(module, from).unwrap_or_default();
        let is_known = |module: &usize| {
            if !seen.insert((*module, *name)) {
                return true;
            }
            let found = self.pieces.get(name).into_iter().flatten().filter(|(room, _)| room == module);
            let found: Vec<_> = found.map(|(_, piece)| piece).collect();
            // If it is not there, a macro writes it or it comes with a `*`.
            !found.is_empty()
                && found.into_iter().all(|it| {
                    if !it.kind.is_import() {
                        names.extend(it.names.iter().skip(1));
                    }
                    self.add_methods(&it.kind, *module, seen, names)
                })
        };
        !modules.is_empty() && modules.iter().all(is_known)
    }
}
