//! What a program needs of its files. The rest stays out.
//!
//! It starts at what somebody outside of the program calls or looks for, and follows every reference from there. On the
//! way it learns how the program uses the names of other images, which decides what goes into it for them.

use crate::file::{Point, Reach, To, lossy};
use crate::files::{Files, Thing};
use crate::first::replaces;
use crate::references::{Form, check};
use crate::unwinding::PERSONALITIES;
use crate::{Program, Reason};

/// What a program needs.
pub(crate) struct Alive {
    /// Whether each piece is in the program, by its number among those of all the files.
    pub pieces: Vec<bool>,
    /// What each name of another image is used for, by its place in the list of names.
    pub uses: Vec<Uses>,
    /// Where the program starts.
    pub main: Thing,
    /// The names that others look for in the program, besides those that everybody can see. Each one is a file and one
    /// of its names.
    pub shown: Vec<(u32, u32)>,
    /// Those who know how to clean up after a function that ends too soon.
    pub personalities: Vec<Thing>,
    /// Pieces that are alive, and whose references nobody has followed yet.
    waiting: Vec<(u32, u32)>,
}

/// What a program needs to use a name of another image.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Uses {
    /// Some code to jump to, that jumps there.
    pub stub: bool,
    /// A place with its address.
    pub slot: bool,
    /// Its address in the middle of some data.
    pub address: bool,
    /// Whether the program takes it for a variable of a thread, and whether it takes it for anything else.
    pub is_of_thread: bool,
    pub is_plain: bool,
    /// Whether some code can do without it.
    pub is_optional: bool,
}

/// Where the system starts a program, for a compiler of C.
const MAIN: &str = "_main";

impl Alive {
    /// Finds everything that is alive.
    pub fn mark(program: &Program, files: &Files) -> Result<Self, Reason> {
        let (file, name) = files.owner(MAIN).ok_or("nobody defines where the program starts")?;
        let mut alive = Self {
            pieces: vec![false; files.pieces()],
            uses: vec![Uses::default(); files.names.len()],
            main: Thing::Own(file, files.name_at(file, name).at),
            shown: Vec::new(),
            personalities: Vec::new(),
            waiting: Vec::new(),
        };
        alive.reach(files, file, files.name_at(file, name).at);
        for name in program.shared.map_or(&[][..], |it| it.wants) {
            let owner = files.owner(name);
            let (file, name) =
                owner.ok_or_else(|| format!("the shared part looks for {name}, and nobody defines it"))?;
            alive.reach(files, file, files.name_at(file, name).at);
            alive.shown.push((file, name));
        }
        for (file, member) in files.all.iter().enumerate() {
            for (at, _) in member.object.file.pieces.iter().enumerate().filter(|it| it.1.is_kept) {
                alive.reach(files, file as u32, Point { piece: at as u32, distance: 0 });
            }
        }
        while let Some((file, piece)) = alive.waiting.pop() {
            alive.follow(files, file, piece)?;
        }
        alive.check_names(files)?;
        Ok(alive)
    }

    /// Whoever uses something that other images can replace has to ask the loader for it, and we do not know how. Nor
    /// do we know how to replace something of the system for other images. If nobody needs it, it is not in the
    /// program: the standard library has two of them for compilers of C.
    fn check_names(&self, files: &Files) -> Result<(), Reason> {
        for (at, member) in files.all.iter().enumerate() {
            let shown = member.object.file.names.iter().enumerate().filter(|it| it.1.reach == Reach::Everybody);
            for (number, name) in shown {
                let text = files.text(at as u32, number as u32);
                let what = match name.is_replaceable {
                    true => "other images can replace",
                    false if replaces(text) => "it replaces for all images",
                    false => continue,
                };
                if self.pieces[files.number(at as u32, name.at.piece)] {
                    return Err(format!("{}: {what} {}", member.object.name, lossy(text)));
                }
            }
        }
        Ok(())
    }

    fn reach(&mut self, files: &Files, file: u32, point: Point) {
        let is_alive = &mut self.pieces[files.number(file, point.piece)];
        if !std::mem::replace(is_alive, true) {
            self.waiting.push((file, point.piece));
        }
    }

    /// Follows what a piece refers to, and what it takes to leave it.
    fn follow(&mut self, files: &Files, file: u32, piece: u32) -> Result<(), Reason> {
        let own = files.all[file as usize].object.file;
        let piece = &own.pieces[piece as usize];
        for reference in own.references_of(piece) {
            self.follow_one(files, file, reference.to, (reference.form, reference.more))?;
        }
        for exit in own.exits_of(piece) {
            if let Some(list) = exit.cleanup {
                self.reach(files, file, list);
            }
            if let Some(personality) = exit.personality {
                // The unwinder reads its address from a slot.
                self.follow_one(files, file, personality, (Form::SlotPage, 0))?;
                self.clean_up(files.thing(file, personality))?;
            }
        }
        Ok(())
    }

    fn follow_one(&mut self, files: &Files, file: u32, to: To, (form, more): (Form, i32)) -> Result<(), Reason> {
        let own = files.all[file as usize].object;
        let wanted = if let To::Wanted(at) = to { Some(&own.file.wanted[at as usize]) } else { None };
        let name = match files.thing(file, to) {
            Thing::Own(file, point) => {
                if let Some(it) = wanted {
                    let checked = check((form, more), point, files.all[file as usize].object.file);
                    checked.map_err(|why| format!("{} {why}: {}", own.name, lossy(it.text.of(own.bytes))))?;
                }
                self.reach(files, file, point);
                return Ok(());
            }
            Thing::Outside(name) => name as usize,
        };
        self.uses[name].is_optional |= wanted.is_some_and(|it| it.is_optional);
        if self.uses[name].add(form, more) {
            return Ok(());
        }
        Err(format!("{} uses {} as if it were in the program", own.name, lossy(files.names[name].text)))
    }

    /// Remembers somebody who knows how to clean up.
    fn clean_up(&mut self, personality: Thing) -> Result<(), Reason> {
        if !self.personalities.contains(&personality) {
            self.personalities.push(personality);
        }
        if self.personalities.len() > PERSONALITIES {
            return Err("there are too many ways to clean up after its functions".into());
        }
        Ok(())
    }
}

impl Uses {
    /// Adds one more use of the name, and says whether another image can be used like that.
    fn add(&mut self, form: Form, more: i32) -> bool {
        match form {
            Form::Jump => self.stub = true,
            Form::SlotPage | Form::SlotOffset | Form::ThreadPage | Form::ThreadOffset => self.slot = true,
            Form::Address => self.address = true,
            Form::Page | Form::Offset | Form::ThreadDistance => return false,
        }
        let is_of_thread = matches!(form, Form::ThreadPage | Form::ThreadOffset);
        self.is_of_thread |= is_of_thread;
        self.is_plain |= !is_of_thread;
        // Whoever jumps goes to the start of something.
        form != Form::Jump || more == 0
    }

    /// Whether the program uses it at all.
    pub fn is_some(self) -> bool {
        self != Self::default()
    }
}
