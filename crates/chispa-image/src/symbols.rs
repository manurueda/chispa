//! The table of symbols, with the name of each one.

use object::LittleEndian;
use object::macho::{self, IndirectSymbol, SymbolDesc, SymbolFlags};
use object::read::macho::LoadCommandVariant;

use crate::budget::Budget;
use crate::image::{ENDIAN, Image};

/// The symbols of a program. The rules on tables have to hold before reading them.
#[derive(Default)]
pub(crate) struct Symbols<'a> {
    /// In the order of the table, notes for the debugger included.
    pub all: Vec<Symbol<'a>>,
    /// Which symbol each pointer to something external is for, and each jump to one.
    pub indirect: &'a [object::U32<LittleEndian, IndirectSymbol>],
}

/// A name, and what it stands for.
pub(crate) struct Symbol<'a> {
    /// Empty if it has none. [`Symbol::NO_END`] if it cannot be read.
    pub name: &'a [u8],
    pub flags: SymbolFlags,
    /// Its place among the sections of the image, from 1.
    pub section: u8,
    pub description: SymbolDesc,
    pub value: u64,
}

impl Symbol<'_> {
    /// The name of a symbol whose real one is damaged. No real one has a zero inside.
    pub const NO_END: &'static [u8] = b"\0";

    /// Whether it stands for something of another library.
    pub fn is_from_others(&self) -> bool {
        !self.flags.is_stab() && matches!(self.flags.typ(), macho::N_UNDF | macho::N_PBUD)
    }

    /// Its name, for a message.
    pub fn display(&self) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(self.name)
    }
}

impl<'a> Symbols<'a> {
    pub fn read(image: &Image<'a>) -> Self {
        let mut symbols = Self::default();
        for command in &image.commands {
            match command.variant() {
                Ok(LoadCommandVariant::Symtab(it)) => {
                    let Ok(table) = it.symbols::<macho::MachHeader64<LittleEndian>, _>(ENDIAN, image.bytes) else {
                        continue;
                    };
                    let size = it.strsize.get(ENDIAN);
                    let mut budget = Budget::new(size as usize);
                    let mut name = |at| {
                        let name = match at {
                            // No name, whatever is there: linkers write a space.
                            0 => Some(&b""[..]),
                            _ if budget.is_over() => None,
                            _ => table.strings().get(at).ok(),
                        };
                        // Whoever looks for an end that is not there has read all the rest.
                        let read = name.map_or(size.saturating_sub(at) as usize, <[u8]>::len);
                        let is_enough = budget.take(read);
                        name.filter(|_| is_enough).unwrap_or(Symbol::NO_END)
                    };
                    symbols.all = table
                        .iter()
                        .map(|it| Symbol {
                            name: name(it.n_strx.get(ENDIAN)),
                            flags: it.n_type,
                            section: it.n_sect,
                            description: it.n_desc.get(ENDIAN),
                            value: it.n_value.get(ENDIAN),
                        })
                        .collect();
                }
                Ok(LoadCommandVariant::Dysymtab(it)) => {
                    symbols.indirect = it.indirect_symbols(ENDIAN, image.bytes).unwrap_or_default();
                }
                _ => {}
            }
        }
        symbols
    }
}
