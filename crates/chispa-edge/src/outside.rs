//! What other crates can need of a crate.
//!
//! We start with what they need for sure and follow the names. What something needed mentions is needed too, and
//! so on until there is nothing new.

use std::collections::HashSet;

use blake3::Hasher;
use chispa_store::Digest;

use crate::edge::Source;
use crate::names::Name;
use crate::paths::Paths;
use crate::piece::{Kind, Module, Reach};
use crate::tree::Room;

pub(crate) fn digest(source: &Source<'_>, externs: &[&str]) -> Digest {
    let externs: Vec<_> = externs.iter().map(|it| Name::word(it)).collect();
    let mut search = Search::new(source, &externs);
    let loud = source.loud();
    // We do not see what those macros write, and it can mention anything.
    search.anywhere.extend((!loud.is_empty()).then(Name::everything));
    while search.step() {}
    let mut parts = vec![format!("{} crate", source.tree.rooms[0].address)];
    parts.extend(search.found());
    let written = source.written.iter().map(|it| &source.files[*it]);
    parts.extend(written.map(|it| format!("{} {}", it.summary.written, it.name)));
    parts.extend(loud.iter().map(|(name, all)| format!("{all} {name} whole")));
    parts.extend(source.tree.missing.iter().map(|it| format!("{it} missing")));
    // The program is linked with the crates that this one used when its `.rmeta` was written.
    let used = externs.iter().filter(|it| source.rust.iter().any(|rust| rust.heads.contains(it)));
    parts.extend(used.map(|it| format!("{:?} used", it.bytes())));
    parts.sort_unstable();
    Digest::of(parts.join("\n").as_bytes())
}

struct Search<'a> {
    rooms: Vec<Inside<'a>>,
    paths: Paths<'a>,
    /// What macros mention, and code that can be in any module.
    anywhere: HashSet<Name>,
    /// The macros of this crate, as they are called.
    macros: HashSet<Name>,
}

struct Inside<'a> {
    room: &'a Room<'a>,
    /// What others need of this module and of those inside mentions these.
    mentioned: HashSet<Name>,
    /// Others can get to what is public in it.
    is_open: bool,
    /// A macro got its name, and can get to everything in it.
    is_handed: bool,
    traits: Traits,
    /// If its traits are used, each piece that has to do with them is needed by whoever mentions one of these.
    methods: Vec<Vec<Name>>,
    needed: Vec<bool>,
}

/// Whether some code that others need calls the methods of the traits that a module imports. It does not mention them.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Traits {
    NotUsed,
    Used,
    /// Together with those of another module. A name of one can hide a trait of the other.
    UsedWithOthers,
}

impl<'a> Search<'a> {
    fn new(source: &'a Source<'a>, externs: &[Name]) -> Self {
        let rooms = source.tree.rooms.iter().enumerate().map(|(number, room)| Inside {
            room,
            mentioned: HashSet::new(),
            is_open: number == 0,
            is_handed: false,
            traits: Traits::NotUsed,
            methods: vec![Vec::new(); room.module.pieces.len()],
            needed: vec![false; room.module.pieces.len()],
        });
        let is_included = |it: &usize| !source.tree.files.contains(it);
        let included =
            (0..source.files.len()).filter(is_included).filter_map(|it| source.files[it].summary.rust.as_ref().ok());
        let mut anywhere = HashSet::from([Name::unknown()]);
        included.for_each(|it| mention_all(&it.module, &mut anywhere));
        Self {
            rooms: rooms.collect(),
            paths: Paths::new(&source.tree.rooms, externs),
            anywhere,
            macros: source.macros.iter().map(|it| it.name).collect(),
        }
    }

    /// Looks once at everything. Returns whether it found something new.
    fn step(&mut self) -> bool {
        let mut is_new = false;
        for number in 0..self.rooms.len() {
            is_new |= self.enter(number);
            if self.is_mentioned(0, Name::imports()) {
                self.use_traits(number, Traits::UsedWithOthers);
            }
            for piece in 0..self.rooms[number].needed.len() {
                if !self.rooms[number].needed[piece] && self.is_needed(number, piece) {
                    self.take(number, piece);
                    is_new = true;
                }
            }
        }
        is_new
    }

    /// Whether others can get into a module that they could not get into before.
    fn enter(&mut self, number: usize) -> bool {
        let (inside, around) = (&self.rooms[number], &self.rooms[self.rooms[number].room.around]);
        let is_open = inside.is_open
            || inside.room.is_public && around.is_open
            || self.is_mentioned(0, Name::public_in(inside.room.name));
        let is_handed = inside.is_handed || self.is_mentioned(0, Name::all_in(inside.room.name));
        let is_new = (is_open, is_handed) != (inside.is_open, inside.is_handed);
        let inside = &mut self.rooms[number];
        (inside.is_open, inside.is_handed) = (is_open, is_handed);
        is_new
    }

    /// Whether something that others need, of a module or of those inside, mentions a name.
    fn is_mentioned(&self, number: usize, name: Name) -> bool {
        self.rooms[number].mentioned.contains(&name) || self.anywhere.contains(&name)
    }

    fn is_needed(&self, number: usize, piece: usize) -> bool {
        let inside = &self.rooms[number];
        let (piece, methods) = (&inside.room.module.pieces[piece], &inside.methods[piece]);
        let is_reached = match piece.reach {
            Reach::Always => true,
            Reach::WithModule => inside.is_open || piece.names.iter().any(|it| self.is_mentioned(0, *it)),
            Reach::ByName => piece.names.iter().any(|it| self.is_mentioned(0, *it)),
            Reach::FromInside => piece.names.iter().any(|it| self.is_mentioned(number, *it)),
        };
        let is_reached = is_reached || inside.is_handed || methods.iter().any(|it| self.is_mentioned(0, *it));
        let is_possible = piece.needs.iter().all(|it| self.is_mentioned(0, *it));
        is_reached && is_possible || self.is_mentioned(0, Name::everything())
    }

    fn take(&mut self, number: usize, piece: usize) {
        self.rooms[number].needed[piece] = true;
        let piece = &self.rooms[number].room.module.pieces[piece];
        if piece.kind == Kind::UsesTraits || piece.mentions.iter().any(|it| self.macros.contains(it)) {
            self.use_traits(number, Traits::Used);
        }
        if piece.kind == Kind::Macro {
            self.anywhere.extend(&piece.mentions);
            return;
        }
        let mut number = number;
        loop {
            self.rooms[number].mentioned.extend(&piece.mentions);
            if number == 0 {
                return;
            }
            number = self.rooms[number].room.around;
        }
    }

    /// Some code uses the traits that a module imports, and those that a `*` brings from another one.
    fn use_traits(&mut self, number: usize, how: Traits) {
        if self.rooms[number].traits >= how {
            return;
        }
        self.rooms[number].traits = how;
        let module = self.rooms[number].room.module;
        // What has a name in the module goes before what comes with a `*`.
        let can_hide = how == Traits::UsedWithOthers || !module.stars.is_empty();
        let methods = module.pieces.iter().map(|it| match it.kind {
            Kind::Names if can_hide => vec![Name::unknown()],
            _ => self.paths.methods(&it.kind, number),
        });
        self.rooms[number].methods = methods.collect();
        let how = if module.stars.len() > 1 { Traits::UsedWithOthers } else { how };
        for star in &module.stars {
            match self.paths.modules(star, number) {
                Some(modules) => modules.into_iter().for_each(|it| self.use_traits(it, how)),
                None => _ = self.anywhere.insert(Name::imports()),
            }
        }
    }

    /// One line for each module that has something needed.
    fn found(&self) -> impl Iterator<Item = String> {
        self.rooms.iter().filter(|it| it.needed.contains(&true)).map(|it| {
            let needed = it.room.module.pieces.iter().zip(&it.needed).filter(|(_, is_needed)| **is_needed);
            let mut hasher = Hasher::new();
            needed.for_each(|(piece, _)| _ = hasher.update(&piece.digest.to_le_bytes()));
            format!("{} {}", it.room.address, Digest::from(hasher))
        })
    }
}

/// The code of a file that is not a module can be anywhere, so all of it can be needed, and can use any trait.
fn mention_all(module: &Module, mentioned: &mut HashSet<Name>) {
    mentioned.insert(Name::imports());
    mentioned.extend(module.pieces.iter().flat_map(|it| &it.mentions));
    module.modules.iter().for_each(|it| mention_all(it, mentioned));
}
