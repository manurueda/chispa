//! What runs first in a program, and what runs before that.

use object::macho;
use object::read::macho::LoadCommandVariant;

use crate::fixups::{Fixups, Target};
use crate::image::{ENDIAN, Image, Section};

/// Where the program starts. Libraries have nowhere.
pub(crate) fn main(image: &Image) -> Option<u64> {
    image.commands.iter().find_map(|it| match it.variant() {
        Ok(LoadCommandVariant::EntryPoint(it)) => Some(image.base().wrapping_add(it.entryoff.get(ENDIAN))),
        _ => None,
    })
}

/// Something that the loader runs before the program starts, or at the very end. Constructors of C++, for example.
pub(crate) struct Initializer<'i, 'a> {
    /// Where the program says it.
    pub section: &'i Section<'a>,
    pub address: u64,
    /// What runs. `None` if it is not of the program itself.
    pub function: Option<u64>,
}

/// All of them, in order.
pub(crate) fn initializers<'i, 'a>(image: &'i Image<'a>, fixups: &Fixups) -> Vec<Initializer<'i, 'a>> {
    let mut all = Vec::new();
    for section in &image.sections {
        let size = match section.kind() {
            macho::S_MOD_INIT_FUNC_POINTERS | macho::S_MOD_TERM_FUNC_POINTERS => 8,
            macho::S_INIT_FUNC_OFFSETS => 4,
            _ => continue,
        };
        let content = image.content(section.address.start, section.address.end - section.address.start);
        for (place, entry) in content.unwrap_or_default().chunks(size).enumerate() {
            let address = section.address.start + (place * size) as u64;
            let function = match fixups.at(address).map(|it| it.target) {
                Some(Target::Own(function)) => Some(function),
                Some(Target::Import(_)) => None,
                // The short ones count from the start of the program, so nobody adjusts them.
                None => entry.try_into().ok().map(|it| image.base() + u64::from(u32::from_le_bytes(it))),
            };
            all.push(Initializer { section, address, function });
        }
    }
    all
}
