//! Numbers among the code, as in a table of jumps. They are not instructions, whatever they look like.

use std::ops::Range;

use object::macho;
use object::read::macho::LoadCommandVariant;

use crate::image::{ENDIAN, Image};

/// Where they are, in order, as far as the authors of the code say.
#[derive(Default)]
pub(crate) struct Numbers(Vec<Range<u64>>);

impl Numbers {
    pub fn read(image: &Image) -> Self {
        let mut all = Vec::new();
        for command in image.commands.iter().filter(|it| it.cmd() == macho::LC_DATA_IN_CODE) {
            let Ok(LoadCommandVariant::LinkeditData(table)) = command.variant() else { continue };
            let (entries, _) = table.data(ENDIAN, image.bytes).unwrap_or_default().as_chunks();
            for [a, b, c, d, low, high, _, _] in entries {
                let start = image.base() + u64::from(u32::from_le_bytes([*a, *b, *c, *d]));
                all.push(start..start + u64::from(u16::from_le_bytes([*low, *high])));
            }
        }
        all.sort_by_key(|it| it.start);
        Self(all)
    }

    /// Whether there is a number at an address.
    pub fn has(&self, address: u64) -> bool {
        let after = self.0.partition_point(|it| it.start <= address);
        self.0[..after].last().is_some_and(|it| it.contains(&address))
    }
}
