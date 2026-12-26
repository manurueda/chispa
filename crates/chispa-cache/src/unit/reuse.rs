//! Does as if the compiler had run.

use std::io;
use std::iter;

use chispa_store::{Digest, Store};

use super::Unit;
use crate::arguments::Reason;
use crate::beside;
use crate::inputs::Inputs;
use crate::program;
use crate::record::{Record, Said};
use crate::relink::{Kind, kind};
use crate::roots::PROFILE;

/// Why there is nothing to use.
pub(crate) struct Miss {
    pub why: Reason,
    /// The name of the result that is missing. Whoever is making it now says so under that name.
    pub result: Digest,
}

impl Unit<'_> {
    /// Uses what somebody compiled from the same inputs. Whoever asks [says](Self::say) what the compiler said.
    pub fn reuse(&self) -> Result<Record, Miss> {
        let mut miss = None;
        for inputs in self.cache.lists(&self.key) {
            let state = inputs.state(&self.here);
            let result = self.result(state);
            match self.reuse_one(&result, || self.is_still(&inputs, state)) {
                Ok(record) => {
                    // Without this the next one would only be slower.
                    let _ = inputs.renewed(&self.here.notes).map(|it| self.cache.store.record(&self.key, &it, &[]));
                    self.save_notes();
                    return Ok(record);
                }
                // The newest list is the most like this.
                Err(obstacle) => miss = miss.or(Some((obstacle, result))),
            }
        }
        let source = || Inputs::only(&self.compile.source, self.here.roots);
        // Whoever has lists knows the crate with these options, so what it looks at is not the same here.
        let otherwise = match miss {
            Some(_) => "it had only been compiled from other files or libraries",
            None => "nobody had compiled this yet",
        };
        let (obstacle, result) = miss.unwrap_or_else(|| (None, self.result(source().state(&self.here))));
        let changed = || self.here.notes.difference().map(|it| format!("{it} changed"));
        let why = obstacle.or_else(changed).unwrap_or_else(|| otherwise.into());
        Err(Miss { why, result })
    }

    /// Uses one of the results with a name. Otherwise says what was wrong with the first one, if there is any.
    /// `is_still` says whether what they were made from is still what is here.
    fn reuse_one(&self, result: &Digest, is_still: impl Fn() -> bool) -> Result<Record, Option<Reason>> {
        let mut obstacle = None;
        for (store, record) in self.results(*result) {
            let record = self.named(record, &is_still);
            // Whoever wants to be sure gets what rustc made of this very text.
            let placed = record.placed.filter(|_| self.faces.is_some());
            if let Some(first) = placed.and_then(|it| self.reuse_first(&it)) {
                return Ok(first);
            }
            match self.take(store, &record) {
                Ok(()) => return Ok(record),
                Err(why) => obstacle = obstacle.or(Some(why)),
            }
        }
        Err(obstacle)
    }

    /// The results with a name, and where each of them is.
    pub(super) fn results(&self, name: Digest) -> impl Iterator<Item = (&Store, Record)> {
        self.stores().flat_map(move |store| store.records(&name).into_iter().map(move |it| (store, it)))
    }

    /// Uses a result, if it is good here.
    pub(super) fn take(&self, store: &Store, record: &Record) -> Result<(), Reason> {
        self.obstacle(record).map_or_else(|| self.restore(store, record), Err)
    }

    /// Where a result can be. Nobody edits what Cargo downloads.
    pub(super) fn stores(&self) -> impl Iterator<Item = &Store> {
        self.cache.all().flat_map(|cache| {
            let edits = || if self.here.roots.is_download { None } else { cache.edits() };
            iter::once(&*cache.store).chain(iter::once_with(edits).flatten())
        })
    }

    /// Why a result from the same inputs is not good here, or nothing if it is.
    pub(super) fn obstacle(&self, record: &Record) -> Option<Reason> {
        if let Some(tie) = &record.tie
            && tie.to != self.here.roots.digest()
        {
            return Some(tie.why.clone());
        }
        if !record.names().all(beside::is_inside) {
            return Some("some of it is for another directory".into());
        }
        let is_drawn_for_another = !record.said.fits(self.compile);
        is_drawn_for_another.then(|| "its messages were drawn for a terminal of another width".into())
    }

    /// Puts everything in its place, and the list of what was read last.
    fn restore(&self, store: &Store, record: &Record) -> Result<(), Reason> {
        match self.put_back(store, record) {
            Ok(true) => Ok(()),
            Ok(false) => Err("part of the result is not in the store any more".into()),
            Err(error) => Err(format!("the result cannot be put in its place: {error}")),
        }
    }

    fn put_back(&self, store: &Store, record: &Record) -> io::Result<bool> {
        let made = record.outputs.iter().find(|(name, _)| kind(name) == Some(Kind::Metadata));
        let lender = record.shows.zip(made).and_then(|(shows, (_, made))| self.lender(shows, *made));
        let (mut outputs, mut is_new) = (Vec::new(), false);
        for (name, blob) in &record.outputs {
            let (file, wanted) = (self.output(name), lender.as_ref().map_or(*blob, |it| it.digest(name, *blob)));
            let is_there = self.is_there(name, wanted);
            if is_there {
                // Only its date can be wrong.
            } else if !store.restore(blob, &file)? {
                return Ok(false);
            } else if let Some(lender) = lender.as_ref().filter(|_| wanted != *blob) {
                match kind(name) {
                    Some(Kind::Metadata) => self.lend_metadata(lender, name)?,
                    _ if self.prepare(lender) => self.lend_to_library(lender, name, None)?,
                    _ => return Ok(false),
                }
            } else if let (from @ [_, ..], here) = (&record.made_in[..], self.here.roots.local(PROFILE))
                && !program::settle(&file, &self.output(&self.archive()), from, &here)?
            {
                return Err(io::Error::other("it cannot be moved to another directory"));
            }
            // Cargo deletes a library before it asks for it. For those above, the same one is not new when it comes
            // back.
            is_new |= !is_there && self.here.digests.last(&file) != Some(wanted);
            outputs.push((file, wanted));
        }
        self.renew(record.outputs.iter().map(|(name, _)| name.as_str()), is_new)?;
        self.here.digests.learn(&outputs)?;
        self.name_twice(record.outputs.iter().map(|(name, _)| name.as_str()));
        self.remember(record, lender.as_ref());
        self.leave_list(&record.said)?;
        Ok(true)
    }

    /// Writes the list of what the compiler read, for Cargo.
    pub(super) fn leave_list(&self, said: &Said) -> io::Result<()> {
        let (list, read) = &said.list;
        let read = read.with_paths(|it| self.here.roots.local(it));
        beside::write(&self.output(list), read.write(self.here.environment))
    }

    /// Says what the compiler said. Everything has to be in its place, because then Cargo goes on.
    pub fn say(&self, said: &Said) {
        let messages = said.messages.iter().map(|it| it.line(&self.compile.out_dir, self.here.roots) + "\n");
        (self.worker.say)(&said.stdout, &messages.collect::<String>());
    }
}
