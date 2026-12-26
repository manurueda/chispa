//! What a program takes from other images: the libraries of the system and the shared part.

use crate::alive::{Alive, Uses};
use crate::file::lossy;
use crate::files::{Files, Thing};
use crate::first::can_be_replaced;
use crate::{NEW_NAME, Place, Program, Reason};

/// The names that a program takes from others.
pub(crate) struct Outside<'a> {
    /// By name. The table of names has them in this order, and so do the stubs and the slots.
    pub imports: Vec<Import<'a>>,
    /// The place in the list above of each name that several files know. Those that nobody uses have none.
    places: Vec<Option<u32>>,
    /// Who knows how to clean up always has a slot. Here are those of the program itself, each one with its own.
    pub own: Vec<(Thing, u32)>,
    /// How many of them have a stub, and how many a slot.
    pub stubs: u32,
    pub slots: u32,
}

/// Something of another image.
pub(crate) struct Import<'a> {
    /// What the program calls it.
    pub name: &'a [u8],
    /// Where it is: the number of its library, from 1, a name that this one offers, and how far it is from there.
    pub library: u8,
    pub offered: &'a str,
    pub distance: i32,
    /// Which stub and which slot it has.
    pub stub: Option<u32>,
    pub slot: Option<u32>,
}

/// The numbers after these mean something else than a library.
const LAST_LIBRARY: usize = 0xef;

impl<'a> Outside<'a> {
    /// Finds who has each name that the program uses and does not define.
    pub fn find(program: &Program<'a>, files: &Files<'a>, alive: &Alive) -> Result<Self, Reason> {
        if program.first.libraries.len() + 1 > LAST_LIBRARY {
            return Err("it loads too many libraries".into());
        }
        let used = alive.uses.iter().enumerate().filter(|it| it.1.is_some());
        let mut names: Vec<_> = used.map(|(at, uses)| (files.names[at].text, at, *uses)).collect();
        names.sort_unstable_by_key(|it| it.0);
        let places = vec![None; files.names.len()];
        let mut outside = Self { imports: Vec::new(), places, own: Vec::new(), stubs: 0, slots: 0 };
        for (name, at, uses) in names {
            let mut import = import(program, name, uses)?;
            import.stub = uses.stub.then(|| next(&mut outside.stubs));
            // A stub jumps to what is in the slot.
            import.slot = (uses.slot || uses.stub).then(|| next(&mut outside.slots));
            outside.places[at] = Some(outside.imports.len() as u32);
            outside.imports.push(import);
        }
        for personality in alive.personalities.iter().filter(|it| matches!(it, Thing::Own(..))) {
            outside.own.push((*personality, next(&mut outside.slots)));
        }
        Ok(outside)
    }

    /// The slot of who knows how to clean up.
    pub fn slot_of(&self, personality: Thing) -> u32 {
        let slot = match personality {
            Thing::Own(..) => self.own.iter().find(|it| it.0 == personality).map(|it| it.1),
            Thing::Outside(name) => self.import(name).1.slot,
        };
        slot.expect("whatever is alive has asked for it")
    }

    /// The import for one of the names that several files know, with its place in the list.
    pub fn import(&self, name: u32) -> (u32, &Import<'a>) {
        let at = self.places[name as usize].expect("whatever is alive has looked for it");
        (at, &self.imports[at as usize])
    }
}

/// Takes the next number.
fn next(count: &mut u32) -> u32 {
    *count += 1;
    *count - 1
}

/// Who has a name: the shared part, or a library of the system.
fn import<'a>(program: &Program<'a>, name: &'a [u8], uses: Uses) -> Result<Import<'a>, Reason> {
    let name_of = std::str::from_utf8(name).map_err(|_| format!("{} is not text", lossy(name)))?;
    if uses.is_plain && uses.is_of_thread {
        return Err(format!("some code takes {name_of} for a variable of its thread, and some does not"));
    }
    let mut import = Import { name, library: 1, offered: name_of, distance: 0, stub: None, slot: None };
    if let Some(shared) = program.shared
        && let Some(Place { distance, is_of_thread }) = (shared.place)(name_of)?
    {
        if is_of_thread != uses.is_of_thread {
            return Err(format!("the shared part has {name_of}, and it is of another kind"));
        }
        (import.offered, import.distance) = (shared.anchor, distance);
        return Ok(import);
    }
    if uses.is_optional {
        return Err(format!("the program can start without {name_of}"));
    }
    if can_be_replaced(name) {
        return Err(format!("other images can replace {name_of}"));
    }
    let library = program.first.library(name_of);
    let library = library.ok_or_else(|| format!("{NEW_NAME}{name_of}"))?;
    import.library = (library + 1 + usize::from(program.shared.is_some())) as u8;
    Ok(import)
}
