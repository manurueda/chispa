//! The format of before macOS 12: lists of small instructions that say where each pointer is.

use std::collections::BTreeMap;

use object::LittleEndian;
use object::macho::{self, DyldInfoCommand};
use object::read::macho::{Bind, BindOperation, LoadCommandVariant, RebaseOperation};

use super::{Fixup, Fixups, Import, SIZE, Target, Waiting, writable};
use crate::image::{ENDIAN, Image};
use crate::report::{Report, broken};
use crate::rules::fixups::{PLACE, TABLE};

/// How many bytes the loader forgives after the end of the list of those that move with the program. With more it takes
/// the list for one that has ended too early.
const PADDING: usize = 15;

pub(super) fn read<'a>(image: &Image<'a>, command: &DyldInfoCommand<LittleEndian>) -> Result<Fixups<'a>, Report> {
    let bytes = image.bytes;
    // Only the list of lazy ones has an end after each one.
    let operations = command.rebase_operations(ENDIAN, bytes).map_err(wrong)?;
    ends_once(operations.map(|it| it.map(|(_, it)| it == RebaseOperation::Done)), PADDING)?;
    for operations in [command.bind_operations(ENDIAN, bytes), command.weak_bind_operations(ENDIAN, bytes)] {
        ends_once(operations.map_err(wrong)?.map(|it| it.map(|(_, it)| it == BindOperation::Done)), usize::MAX)?;
    }

    let mut first = Vec::new();
    for rebase in bounded(image, command.rebases(ENDIAN, bytes, SIZE as u8).map_err(wrong)?) {
        let rebase = rebase?;
        if rebase.kind != macho::REBASE_TYPE_POINTER {
            return Err(broken(
                TABLE,
                format_args!("it asks to adjust something that is not a pointer: {:?}", rebase.kind),
            ));
        }
        let address = place(image, rebase.segment_index, rebase.segment_offset)?;
        let Some(content) = image.content(address, SIZE) else {
            return Err(broken(PLACE, format_args!("the pointer to adjust at {address:#x} is not in the file")));
        };
        let target = Target::Own(u64::from_le_bytes(content.try_into().expect("we asked for that many")));
        first.push(Fixup { address, target });
    }
    let read = |binds: object::Result<_>| -> Result<Vec<_>, Report> {
        bounded(image, binds.map_err(wrong)?).map(|bind| import(image, bind?)).collect()
    };
    first.extend(read(command.binds(ENDIAN, bytes, SIZE as u8))?);

    // Those of the other two lists are also in the first ones, for as long as nobody looks them up.
    let first = Fixups::new(first)?;
    let lazy = Fixups::new(read(command.lazy_binds(ENDIAN, bytes, SIZE as u8))?)?;
    let weak = Fixups::new(read(command.weak_binds(ENDIAN, bytes, SIZE as u8))?)?;
    let waiting =
        lazy.iter().map(|it| Waiting { address: it.address, first: first.at(it.address).map(|it| it.target) });
    let waiting = waiting.collect();
    let mut all = BTreeMap::new();
    for list in [first, lazy, weak] {
        all.extend(list.all.into_iter().map(|it| (it.address, it)));
    }
    Ok(Fixups { waiting, ..Fixups::new(all.into_values().collect())? })
}

/// The pointer that the loader adjusts when somebody asks for a place of the list of those that wait.
pub(crate) fn waiting_at(image: &Image, place: u32) -> Option<u64> {
    let mut command = image.commands.iter().find_map(|it| match it.variant() {
        Ok(LoadCommandVariant::DyldInfo(it)) => Some(*it),
        _ => None,
    })?;
    let size = command.lazy_bind_size.get(ENDIAN).checked_sub(place)?;
    command.lazy_bind_off.set(ENDIAN, command.lazy_bind_off.get(ENDIAN).checked_add(place)?);
    command.lazy_bind_size.set(ENDIAN, size);
    let first = command.lazy_binds(ENDIAN, image.bytes, SIZE as u8).ok()?.next().ok()??;
    Some(import(image, first).ok()?.address)
}

fn wrong(error: object::Error) -> Report {
    broken(TABLE, format_args!("the list of pointers to adjust makes no sense: {error}"))
}

/// A list ends where it says. If it said so too early, nobody would adjust the pointers of the rest. Each byte after
/// that is one more end, up to some number of them.
fn ends_once(ends: impl Iterator<Item = object::Result<bool>>, padding: usize) -> Result<(), Report> {
    let mut count = 0;
    for is_end in ends {
        let is_end = is_end.map_err(wrong)?;
        if count > 0 && !is_end || count > padding {
            return Err(broken(TABLE, "the list of pointers to adjust goes on after its end"));
        }
        count += usize::from(is_end);
    }
    Ok(())
}

/// Stops when there are more than fit in the file: one instruction can ask for as many as it likes.
fn bounded<T>(image: &Image, list: impl Iterator<Item = object::Result<T>>) -> impl Iterator<Item = Result<T, Report>> {
    let limit = image.bytes.len() / SIZE as usize;
    list.enumerate().map(move |(place, it)| {
        if place > limit {
            return Err(broken(
                TABLE,
                format_args!("it asks to adjust more than {limit} pointers, and no more fit in the file"),
            ));
        }
        it.map_err(wrong)
    })
}

fn import<'a>(image: &Image, bind: Bind<'a>) -> Result<Fixup<'a>, Report> {
    if bind.kind != macho::BIND_TYPE_POINTER {
        return Err(broken(TABLE, format_args!("it asks to adjust something that is not a pointer: {:?}", bind.kind)));
    }
    let target = Target::Import(Import {
        name: bind.symbol,
        library: bind.dylib,
        addend: bind.addend,
        is_optional: bind.flags.contains(macho::BIND_SYMBOL_FLAGS_WEAK_IMPORT),
    });
    Ok(Fixup { address: place(image, bind.segment_index, bind.segment_offset)?, target })
}

/// The address of a pointer.
fn place(image: &Image, segment: u8, offset: u64) -> Result<u64, Report> {
    let segment = writable(image, segment.into())?;
    let address = segment.address.start.checked_add(offset);
    address.filter(|it| it.checked_add(SIZE).is_some_and(|end| end <= segment.address.end)).ok_or_else(|| {
        let name = &segment.name;
        broken(PLACE, format_args!("there is a pointer to adjust at {offset:#x} of {name}, past its end"))
    })
}
