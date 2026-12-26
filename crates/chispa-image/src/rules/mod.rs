//! What must hold, one file for each family of rules.
//!
//! Most of them are written down only in the source of what reads the file: Apple's kernel and loader, the
//! unwinder, the debugger. Each rule links to the place that enforces it.

pub mod branches;
pub mod debug_map;
pub mod exports;
pub mod fixups;
pub mod functions;
pub mod header;
pub mod identifier;
pub mod linkedit;
pub mod segments;
pub mod signature;
pub mod start;
pub mod symbols;
pub mod unwind;

use crate::Rule;
use crate::fixups::Fixups;
use crate::functions::Functions;
use crate::image::Image;
use crate::objects::Objects;
use crate::report::Report;
use crate::symbols::Symbols;

/// What needs something that is broken. Never broken itself: only not checked.
pub const REST: Rule = "rest";

/// Checks the arm64 part of a program or library. Its debug map has to match some object files: to look for them
/// on disk, pass an [`ObjectFiles`](crate::ObjectFiles).
pub fn check(file: &[u8], objects: &mut dyn Objects) -> Report {
    let image = match Image::read(file) {
        Ok(image) => image,
        Err(report) => return report,
    };
    let mut report = Report::default();
    if check_in_order(&image, objects, &mut report).is_none() {
        report.not_checked(REST, "nothing that depends on what is broken was checked");
    }
    report
}

/// Each family trusts what the ones before have checked. `None` if one of them is broken: what follows would be
/// nonsense.
fn check_in_order(image: &Image, objects: &mut dyn Objects, report: &mut Report) -> Option<()> {
    layout(image, report)?;
    identifier::check(image, report);
    signature::check(image, report);
    let (symbols, functions) = names(image, report)?;
    debug_map::check(&symbols, functions.as_ref(), objects, report);
    let fixups = pointers(image, &symbols, report)?;
    exports::check(image, &symbols, report);
    match functions.zip(fixups) {
        Some((functions, fixups)) => {
            start::check(image, &functions, &fixups, report);
            let unwind = unwind::check(image, &functions, &fixups, report);
            branches::check(image, &symbols, &functions, &fixups, unwind.as_ref(), report);
        }
        None => report.not_checked(REST, "nothing that depends on what was not checked was checked either"),
    }
    Some(())
}

/// Where each thing is in the file and in memory. Nobody can read the rest if this is broken.
pub(crate) fn layout(image: &Image, report: &mut Report) -> Option<()> {
    first(report, |it| header::check(image, it))?;
    first(report, |it| segments::check(image, it))?;
    first(report, |it| linkedit::check(image, it))
}

/// What there is, by name, and where each function starts if something says it.
pub(crate) fn names<'a>(image: &Image<'a>, report: &mut Report) -> Option<(Symbols<'a>, Option<Functions>)> {
    let symbols = Symbols::read(image);
    first(report, |it| symbols::check(image, &symbols, it))?;
    let functions = first(report, |it| functions::check(image, &symbols, it))?;
    Some((symbols, functions))
}

/// The pointers that the loader adjusts, if we know their format.
pub(crate) fn pointers<'a>(image: &Image<'a>, symbols: &Symbols, report: &mut Report) -> Option<Option<Fixups<'a>>> {
    first(report, |it| fixups::check(image, symbols, it))
}

/// Checks something that the rest depends on. `None` if it is broken.
fn first<T>(report: &mut Report, check: impl FnOnce(&mut Report) -> T) -> Option<T> {
    let broken = report.broken.len();
    let checked = check(report);
    (report.broken.len() == broken).then_some(checked)
}
