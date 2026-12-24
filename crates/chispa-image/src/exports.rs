//! What a program or library offers to others, by name.

use object::macho;
use object::read::macho::{ExportData, LoadCommandVariant};

use crate::budget::Budget;
use crate::image::{ENDIAN, Image};
use crate::report::{Report, broken, not_checked};
use crate::rules::exports::TABLE;

/// One name, and what it stands for.
pub(crate) struct Export {
    pub name: Vec<u8>,
    pub is_replaceable: bool,
    /// Whether it is a variable, and each thread has its own.
    pub is_of_thread: bool,
    pub place: Place,
}

/// Where the thing with a name is.
pub(crate) enum Place {
    /// At an address of the program.
    Address(u64),
    /// Nowhere: the name is for a number.
    Number(u64),
    /// In another library, maybe with another name.
    Library(u64),
}

/// Reads all of them. The report says why it could not.
pub(crate) fn read(image: &Image) -> Result<Vec<Export>, Report> {
    let mut all = Vec::new();
    for command in &image.commands {
        let table = match command.variant() {
            Ok(LoadCommandVariant::DyldInfo(it)) => it.exports_trie(ENDIAN, image.bytes),
            Ok(LoadCommandVariant::LinkeditData(it)) if command.cmd() == macho::LC_DYLD_EXPORTS_TRIE => {
                it.exports_trie(ENDIAN, image.bytes)
            }
            _ => continue,
        };
        let wrong = |error| broken(TABLE, format_args!("the table of exports makes no sense: {error}"));
        let mut budget = Budget::new(image.bytes.len());
        for export in table.map_err(wrong)? {
            let export = export.map_err(wrong)?;
            if !budget.take(export.name().len()) {
                return Err(not_checked(TABLE, "the exported names overlap so much that we do not read them"));
            }
            all.push(Export {
                is_replaceable: export.flags().contains(macho::EXPORT_SYMBOL_FLAGS_WEAK_DEFINITION),
                is_of_thread: export.flags().kind() == macho::EXPORT_SYMBOL_FLAGS_KIND_THREAD_LOCAL,
                place: match export.data() {
                    ExportData::Regular { address }
                        if export.flags().kind() == macho::EXPORT_SYMBOL_FLAGS_KIND_ABSOLUTE =>
                    {
                        Place::Number(*address)
                    }
                    ExportData::Regular { address } => Place::Address(image.base().wrapping_add(*address)),
                    ExportData::StubAndResolver { stub_address, .. } => {
                        Place::Address(image.base().wrapping_add(*stub_address))
                    }
                    ExportData::Reexport { dylib_ordinal, .. } => Place::Library(*dylib_ordinal),
                },
                name: export.into_name(),
            });
        }
    }
    Ok(all)
}
