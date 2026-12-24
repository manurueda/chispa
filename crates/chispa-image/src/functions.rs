//! Where each function starts and ends.

use std::ops::Range;

use object::macho;
use object::read::macho::LoadCommandVariant;

use crate::image::{ENDIAN, Image};
use crate::report::{Report, broken, not_checked};
use crate::rules::functions::LIST;

/// The functions of a program, by address.
pub(crate) struct Functions(Vec<Range<u64>>);

impl Functions {
    /// Reads the list that the linker leaves for debuggers and crash reports.
    pub fn read(image: &Image) -> Result<Self, Report> {
        let command = image.commands.iter().find(|it| it.cmd() == macho::LC_FUNCTION_STARTS).map(|it| it.variant());
        let Some(Ok(LoadCommandVariant::LinkeditData(command))) = command else {
            return Err(not_checked(LIST, "there is no list of functions, so we do not know where each one starts"));
        };
        let wrong = |error| broken(LIST, format_args!("the list of functions makes no sense: {error}"));
        // What follows the end of the list has to be zero too, so the last byte always is.
        if command.data(ENDIAN, image.bytes).map_err(wrong)?.last().is_some_and(|it| *it != 0) {
            return Err(broken(LIST, "the list of functions does not end"));
        }
        let list = command.function_starts(ENDIAN, image.bytes, image.base()).map_err(wrong)?;
        Self::from_starts(image, &list.collect::<Result<Vec<_>, _>>().map_err(wrong)?)
    }

    fn from_starts(image: &Image, starts: &[u64]) -> Result<Self, Report> {
        let mut functions = Vec::with_capacity(starts.len());
        for (place, start) in starts.iter().copied().enumerate() {
            let Some(section) = image.section_at(start).filter(|it| it.is_code()) else {
                let message = format_args!("the list of functions has one at {start:#x}, where there is no code");
                return Err(broken(LIST, message));
            };
            if !start.is_multiple_of(4) {
                let message = format_args!("the list of functions has one at {start:#x}, inside an instruction");
                return Err(broken(LIST, message));
            }
            let next = starts.get(place + 1).copied().unwrap_or(u64::MAX);
            functions.push(start..next.min(section.address.end));
        }
        Ok(Self(functions))
    }

    /// The function that has an address inside.
    pub fn at(&self, address: u64) -> Option<&Range<u64>> {
        let after = self.0.partition_point(|it| it.start <= address);
        self.0[..after].last().filter(|it| it.contains(&address))
    }

    pub fn starts_at(&self, address: u64) -> bool {
        self.at(address).is_some_and(|it| it.start == address)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Range<u64>> {
        self.0.iter()
    }
}
