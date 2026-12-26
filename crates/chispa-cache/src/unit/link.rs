//! Links a program again without the compiler, when nothing that it looks at has changed.
//!
//! An edit that others do not see changes the code of a library and not its metadata (`relink`). For every program
//! above, the compiler would find out that there is nothing to do, and call the linker. After a small edit that is most
//! of what there is to do. So next to each program we write down what its object files were made from, with the
//! metadata of the libraries in the place of the libraries. While all of it is the same, only the linker runs.
//!
//! When a program goes to the store, its object files and the words for the linker go too. So a new worktree, where the
//! compiler has never run, does not need it either.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::iter;
use std::path::{Path, PathBuf};
use std::process::Command;

use chispa_link::Recipe;
use chispa_process::files::if_there;
use chispa_store::{Digest, Store};
use serde::{Deserialize, Serialize};

use super::Unit;
use crate::arguments::{Product, Reason};
use crate::inputs::Inputs;
use crate::key::Key;
use crate::record::Said;
use crate::{archive, beside, libraries, linking, lookup, program};

/// Has the compiler take the debug information out of a program after linking it. Cargo asks for this if a profile has
/// `debug = 0`.
const STRIP: &str = "-Cstrip=debuginfo";

/// What the compiler did for the object files of a program.
#[derive(Serialize, Deserialize)]
pub(super) struct Objects {
    /// The name of what they were made from, and what that is.
    name: Digest,
    inputs: Inputs,
    /// The libraries that the linker gets with them.
    libraries: Vec<String>,
    said: Said,
}

/// The same for other worktrees, and what they need to link the program. It is in the store under the name of what the
/// object files were made from.
#[derive(Serialize, Deserialize)]
struct Kit {
    objects: Objects,
    /// How it was linked, with the names that stand for the directories of a worktree.
    recipe: Recipe,
    /// The archive with its object files.
    archive: Digest,
    /// The other files that the linker reads, and what is in them.
    others: BTreeMap<String, Digest>,
}

impl Unit<'_> {
    /// Whether this is a program that we can link again without the compiler, now or after the next edit.
    pub fn can_link(&self) -> bool {
        self.wants_links() && self.needs_compiler().is_none()
    }

    /// Whether somebody only wants a quick answer from a program.
    fn wants_links(&self) -> bool {
        let is_program = self.compile.makes == Product::Program && self.compile.is_for_people();
        cfg!(target_os = "macos") && self.faces.is_some() && is_program
    }

    /// A setting that only the compiler can link with. It reads the code of the libraries too, or does something with
    /// the program afterwards that the linker cannot do.
    fn needs_compiler(&self) -> Option<&String> {
        let is_more = |it: &&String| {
            [("-Clto", &["-Clto=off"][..]), ("-Cstrip", &["-Cstrip=none", STRIP])]
                .iter()
                .any(|(more, fine)| it.starts_with(more) && !fine.contains(&it.as_str()))
        };
        self.compile.settings.iter().find(is_more)
    }

    /// Why the compiler runs, for whoever wonders why it does after every edit.
    pub fn explain(&self, why: Reason) -> Reason {
        match self.needs_compiler().filter(|_| self.wants_links() && self.is_edit()) {
            Some(setting) => format!("{why}, and only the compiler can link with {setting}"),
            None => why,
        }
    }

    /// Whether the compiler takes the debug information out of the program after linking it.
    fn is_stripped(&self) -> bool {
        self.compile.settings.iter().any(|it| it == STRIP)
    }

    /// Has the compiler start us in the place of the linker. Without that, it will link the program the next time too.
    pub(super) fn link_through_us(&self, command: &mut Command) {
        // The first program has to be as the compiler makes it. The others share a part that it does not know of, so it
        // would not take anything out of there. If it did not do it the last time either, it does all by itself.
        if self.is_stripped() && self.is_edit() {
            if !program::lacks_debug_info(&self.second_name(&self.compile.stem())) {
                return;
            }
            command.arg("-C").arg(format!("link-arg={}", chispa_link::WITHOUT_DEBUG_INFO));
        }
        if let Ok(linker) = linking::linker(&self.cache.root) {
            let mut option = OsString::from("linker=");
            option.push(linker);
            command.arg("-C").arg(option);
        }
    }

    /// Uses the program that is there, if it is the one that would come out of linking it again with its libraries as
    /// they are now. Gives the processor time that the compiler needed for it.
    pub fn reuse_linked(&self) -> Option<u64> {
        let objects = self.can_link().then(|| self.objects()).flatten()?;
        let name = self.compile.stem();
        let is_it = |linked| self.is_there(&name, linked) && self.renew([name.as_str()], false).is_ok();
        let is_done = self.linked(&objects).is_ok_and(is_it)
            && self.has_linked(&objects).is_ok()
            && self.leave_list(&objects.said).is_ok();
        is_done.then(|| {
            self.save_notes();
            self.say(&objects.said);
            objects.said.cost
        })
    }

    /// Links the program with its libraries as they are now, if the compiler would make the same object files again.
    /// False if the compiler has to do it. Nobody waits for their `turn` before there is something to link.
    pub fn link_again<T>(&self, turn: impl Fn() -> T) -> bool {
        if !self.can_link() {
            return false;
        }
        let program = self.output(&self.compile.stem());
        let link = |objects: Objects| {
            let _turn = turn();
            if linking::link_again(&program, &self.cache.root, &self.here, &self.worker).is_err() {
                return false;
            }
            // Without this it is linked again the next time, and nothing worse.
            let _ = self.has_linked(&objects);
            let is_done = self.leave_list(&objects.said).is_ok();
            if is_done {
                self.say(&objects.said);
            }
            is_done
        };
        let is_done = self.objects().is_some_and(link) || self.bring_objects().is_some_and(link);
        if is_done {
            self.save_notes();
        }
        is_done
    }

    /// Writes down that the program is what comes out of linking these object files with the libraries as they are now.
    fn has_linked(&self, objects: &Objects) -> Result<(), Reason> {
        let (name, linked) = (self.compile.stem(), self.linked(objects)?);
        self.name_twice([name.as_str()]);
        // What is written down under the first name is what is in it.
        let learned = self.here.digests.learn(&[(self.second_name(&name), linked)]);
        learned.map_err(|error| format!("{name} has no second name: {error}"))
    }

    /// The name of what comes out of linking these object files with the libraries as they are now.
    fn linked(&self, objects: &Objects) -> Result<Digest, Reason> {
        let mut name = Key::new("linked");
        name.add("objects", &objects.name.to_string());
        // Those that it uses by itself, which do not have to be in the folders of the dependencies.
        name.add("libraries", &self.libraries.to_string());
        for library in &objects.libraries {
            let digest = self.here.digests.of(&self.here.roots.path(library));
            name.add(library, &digest.map_err(|error| format!("{library} cannot be read: {error}"))?.to_string());
        }
        Ok(name.digest())
    }

    /// Writes down what the compiler did, for the next time. It has just linked the program.
    pub(super) fn leave_objects(&self, inputs: &Inputs, state: Digest, said: &Said) -> Result<Objects, Reason> {
        let libraries = inputs.files().filter(|it| self.is_linked(it)).map(str::to_owned).collect();
        let needed = self.with_metadata(inputs);
        let objects = Objects { name: self.name_of_objects(&needed)?, inputs: needed, libraries, said: said.clone() };
        if !self.is_still(inputs, state) {
            return Err("somebody has changed it since the compiler read it".into());
        }
        if self.is_stripped() {
            self.leave_out_debug_info()?;
        }
        self.write_objects(&objects)?;
        self.has_linked(&objects).map(|()| objects)
    }

    /// Has whoever links the program again leave out what the compiler has taken out of it.
    fn leave_out_debug_info(&self) -> Result<(), Reason> {
        let name = self.compile.stem();
        // The compiler has another program for this. If that one does not work, it only warns.
        if !program::lacks_debug_info(&self.output(&name)) {
            return Err("the compiler has left the debug information in it".into());
        }
        // If it has linked it all by itself we cannot do it again, but the next time it does it through us.
        self.name_twice([name.as_str()]);
        chispa_link::leave_out_debug_info(&self.output(&name), self.here.environment)
    }

    /// How a program that rustc has just linked can be linked in another worktree.
    pub(super) fn recipe(&self) -> Result<Recipe, Reason> {
        chispa_link::recipe(&self.output(&self.compile.stem()), self.here.environment)
    }

    /// Has the object files of a program ready for other worktrees. They are in an archive in the store already.
    pub(super) fn share_objects(&self, objects: Objects, recipe: &Recipe, archive: Digest) -> Result<(), Reason> {
        let roots = self.here.roots;
        // The compiler says where some of the libraries are without links.
        let neutral = |text: &str| roots.neutral(&roots.given(text));
        let others = recipe.others().map(|it| {
            let digest = Digest::of_file(it).map_err(|error| format!("{} cannot be read: {error}", it.display()));
            Ok((neutral(&it.to_string_lossy()), digest?))
        });
        let others = others.collect::<Result<_, Reason>>()?;
        let recipe = recipe.moved(&neutral);
        // Everybody would link the one of this worktree.
        let is_ours = |it: &&Path| it.is_absolute() && !libraries::comes_with_the_compiler(it);
        if let Some(library) = recipe.libraries().find(is_ours) {
            return Err(format!("we do not know what {} is called in other worktrees", library.display()));
        }
        let kit = Kit { recipe, objects, archive, others };
        let recorded = self.store().and_then(|it| it.record(&kit.objects.name, &kit, &[archive]));
        recorded.map_err(|error| format!("it cannot be stored: {error}"))
    }

    /// Brings the object files that the compiler made in another worktree, if it would make the same ones here.
    fn bring_objects(&self) -> Option<Objects> {
        let lists = self.cache.lists(&self.key).into_iter().map(|it| self.with_metadata(&it));
        let names: Vec<_> = lists.map(|it| self.name_of_objects(&it)).collect::<Result<_, _>>().ok()?;
        let kits = names.iter().flat_map(|name| self.stores().map(move |it| (it, it.records::<Kit>(name))));
        let mut kits = kits.flat_map(|(store, kits)| iter::repeat(store).zip(kits));
        kits.find(|(store, it)| self.unpack(store, it).is_ok()).map(|(_, it)| it.objects)
    }

    /// Puts everything where it would be if the compiler had made it here.
    fn unpack(&self, store: &Store, kit: &Kit) -> Result<(), Reason> {
        let (roots, archive) = (self.here.roots, self.output(&self.archive()));
        let unreadable = |error: io::Error| format!("the objects cannot be brought: {error}");
        for (name, digest) in &kit.others {
            if Digest::of_file(&roots.path(name)).map_err(unreadable)? != *digest {
                return Err(format!("{name} is not the same here"));
            }
        }
        if !beside::is_inside(&kit.objects.said.list.0) {
            return Err("its list is for another directory".into());
        }
        if !kit.objects.said.fits(self.compile) || !store.restore(&kit.archive, &archive).map_err(unreadable)? {
            return Err("its messages are for another terminal, or its objects are not in the store any more".into());
        }
        let recipe = kit.recipe.moved(&|it| roots.local(it));
        let places: Vec<_> = recipe.objects().map(Path::to_owned).collect();
        // What is somewhere else is not ours to write.
        let is_inside = |it: &Path| {
            it.strip_prefix(&self.compile.out_dir).is_ok_and(|it| it.to_str().is_some_and(beside::is_inside))
        };
        if let Some(other) = places.iter().find(|it| !is_inside(it)) {
            return Err(format!("{} is not an object of the compiler", other.display()));
        }
        archive::extract(&archive, &places).map_err(unreadable)?;
        chispa_link::adopt(&recipe)?;
        self.write_objects(&kit.objects)
    }

    /// Whether a file that counts is a library for the linker: one that is in the folders of the dependencies.
    fn is_linked(&self, name: &str) -> bool {
        let file = self.here.roots.path(name);
        self.compile.dependencies.iter().any(|folder| file.parent() == Some(folder))
    }

    /// The same list with the metadata of each library that the linker reads in the place of the library.
    fn with_metadata(&self, inputs: &Inputs) -> Inputs {
        let roots = self.here.roots;
        let metadata = |name: &str| roots.name(&libraries::metadata(&roots.path(name)).to_string_lossy());
        inputs.with_files(|name| if self.is_linked(name) { metadata(name) } else { name.into() })
    }

    /// The compiler is going to make others. If it does not link them through us, nobody else forgets those of before.
    pub(super) fn forget_objects(&self) -> io::Result<()> {
        if_there(fs::remove_file(self.objects_file()))?;
        chispa_link::forget(&self.output(&self.compile.stem()))
    }

    /// What the compiler did here, if it would do the same now. Whoever moves a worktree takes along all that was built
    /// in it, and there the object files can still have the place of before inside.
    fn objects(&self) -> Option<Objects> {
        let (place, objects): (Digest, Objects) = serde_json::from_slice(&fs::read(self.objects_file()).ok()?).ok()?;
        let is_same = || self.name_of_objects(&objects.inputs).is_ok_and(|it| it == objects.name);
        let is_good = place == self.here.roots.digest() && objects.said.fits(self.compile) && is_same();
        is_good.then_some(objects)
    }

    fn write_objects(&self, objects: &Objects) -> Result<(), Reason> {
        let place = self.here.roots.digest();
        let write = || beside::write(&self.objects_file(), serde_json::to_vec(&(place, objects))?);
        write().map_err(|error| format!("what it was made from cannot be written: {error}"))
    }

    fn objects_file(&self) -> PathBuf {
        self.output(&format!("{}.linked", self.compile.stem()))
    }

    /// The name of what the compiler makes the object files from, as it is now.
    fn name_of_objects(&self, inputs: &Inputs) -> Result<Digest, Reason> {
        let mut name = Key::new("objects");
        for (what, digest) in [
            ("compile", self.key),
            ("libraries", lookup::metadata(self.compile, &self.here)?),
            ("inputs", inputs.state(&self.here)),
        ] {
            name.add(what, &digest.to_string());
        }
        Ok(name.digest())
    }
}
