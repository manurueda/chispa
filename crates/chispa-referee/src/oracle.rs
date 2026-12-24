//! Who is right: a clean build of the same files, in the same place, by somebody who remembers nothing.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::answer::{Answer, Site};
use crate::errand::Errand;
use crate::lab::{self, Lab};
use crate::layout::Place;
use crate::project::Project;
use crate::replay::CannotJudge;
use crate::system::System;
use crate::tree::{self, Times, Tree};

/// It does each thing once with each version in each place, and remembers.
pub struct Oracle<'a, P: Project> {
    project: &'a P,
    lab: &'a Lab,
    system: &'a System,
    known: HashMap<(PathBuf, P::Version, Option<Errand>), Answer>,
}

impl<'a, P: Project> Oracle<'a, P> {
    /// The stock tools are always right when they start from nothing. Any other system only knows what
    /// it would do if it had nothing in its store.
    pub fn new(project: &'a P, lab: &'a Lab, system: &'a System) -> Self {
        Self { project, lab, system, known: HashMap::new() }
    }

    /// What there should be in a place with this version, after a build or after another command.
    pub fn ask(&mut self, place: &Place, version: &P::Version, errand: Option<Errand>) -> Result<Answer, CannotJudge> {
        let question = (place.root.clone(), version.clone(), errand);
        if let Some(answer) = self.known.get(&question) {
            return Ok(answer.clone());
        }
        let answer = self.build(place, version, errand)?;
        if let Some(doubt) = answer.doubt {
            return Err(CannotJudge::Unclear(doubt));
        }
        self.known.insert(question, answer.clone());
        Ok(answer)
    }

    /// Whether another clean build gives the same bytes. If not, they are no reason to accuse anybody.
    pub fn is_steady(
        &mut self,
        place: &Place,
        version: &P::Version,
        errand: Option<Errand>,
    ) -> Result<bool, CannotJudge> {
        let again = self.build(place, version, errand)?;
        Ok(self.ask(place, version, errand)?.bytes == again.bytes)
    }

    /// The paths end up in what is built, so they have to be the same ones. What is there steps aside, and
    /// so does the store.
    fn build(&self, place: &Place, version: &P::Version, errand: Option<Errand>) -> Result<Answer, CannotJudge> {
        let build = || self.build_here(place, version, errand);
        aside(&place.root, || match place.target.starts_with(&place.root) {
            true => self.lab.with_an_empty_home(build),
            false => aside(&place.target, || self.lab.with_an_empty_home(build))?,
        })??
    }

    fn build_here(&self, place: &Place, version: &P::Version, errand: Option<Errand>) -> Result<Answer, CannotJudge> {
        tree::change(&place.root, &Tree::new(), &self.project.tree(version)?, Times::New)?;
        let given = self.project.given(version);
        let site = Site { lab: self.lab, system: self.system, place, given: &given };
        let work = match errand {
            None => Some(site.work(&|time| self.lab.is_too_long(time))?),
            Some(errand) => site.errand_twice(errand)?,
        };
        let work = work.ok_or_else(|| CannotJudge::Unclear(format!("{} cannot do that", self.system.name)))?;
        Ok(site.look(&work, self.project.is_safe_to_run())?)
    }
}

/// Does something while there is nothing of a directory but its place, its repository included if it has one, and then
/// puts back what there was.
fn aside<T>(directory: &Path, work: impl FnOnce() -> T) -> io::Result<T> {
    let aside = directory.with_extension("aside");
    let repository = [&aside, directory].map(|it| it.join(".git"));
    let (is_there, has_git) = (directory.exists(), directory.join(".git").exists());
    if is_there {
        fs::rename(directory, &aside)?;
        fs::create_dir(directory)?;
    }
    if has_git {
        fs::rename(&repository[0], &repository[1])?;
    }
    let done = work();
    if has_git {
        fs::rename(&repository[1], &repository[0])?;
    }
    lab::remove(directory)?;
    if is_there {
        fs::rename(&aside, directory)?;
    }
    Ok(done)
}
