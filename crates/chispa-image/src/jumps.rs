//! The short jumps that a linker writes, to reach other libraries and what is too far away.

use object::macho;

use crate::arm64::Operation;
use crate::image::Image;

/// Where one of those jumps goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Jump {
    /// Wherever the pointer at this address says.
    Through(u64),
    /// To this address, too far for a branch. Only LLVM's linker writes these. Apple's puts a plain branch
    /// halfway, which is like any other.
    Far(u64),
}

impl Jump {
    /// The one at an address, if there is one.
    pub fn read(image: &Image, address: u64) -> Option<Self> {
        let at = |place: u64| image.instruction(address.checked_add(place * 4)?);
        let (register, jump) = match (at(0)?, at(1)?) {
            (Operation::Page { register: base, address }, Operation::Load { register, from, offset })
                if base == from =>
            {
                (register, Self::Through(address.wrapping_add(offset)))
            }
            // Apple's older linkers put a `nop` first when the pointer is near.
            (Operation::Other, Operation::LoadNear { register, address }) => (register, Self::Through(address)),
            (Operation::Page { register: base, address }, Operation::Add { register, from, offset })
                if base == from =>
            {
                (register, Self::Far(address.wrapping_add(offset)))
            }
            _ => return None,
        };
        (at(2)? == Operation::JumpToRegister { register }).then_some(jump)
    }
}

/// Whether a jump to something of another library starts at an address.
pub(crate) fn is_stub(image: &Image, address: u64) -> bool {
    let section = image.section_at(address).filter(|it| it.kind() == macho::S_SYMBOL_STUBS);
    section.is_some_and(|it| (address - it.address.start).checked_rem(it.stub_size.into()) == Some(0))
}
