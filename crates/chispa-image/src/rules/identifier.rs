//! What tells one build of a program from another.

use object::read::macho::LoadCommandVariant;

use crate::Rule;
use crate::image::Image;
use crate::report::Report;

/// It has an identifier, and not one of zeros, which every build would share. Debuggers and crash reports use it
/// to find the symbols of exactly this build. Whether it changed with the content only a comparison can tell.
///
/// Source:
/// [`UnsafeHeader::validSemanticsUUID`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/UnsafeHeader.cpp#L654),
/// which asks for one since the systems of 2021 in libraries, and of 2025 in programs.
pub const PRESENT: Rule = "identifier/present";

/// The one of a program.
pub(crate) fn read(image: &Image) -> Option<[u8; 16]> {
    image.commands.iter().find_map(|it| match it.variant() {
        Ok(LoadCommandVariant::Uuid(it)) => Some(it.uuid),
        _ => None,
    })
}

pub(super) fn check(image: &Image, report: &mut Report) {
    match read(image) {
        None => report.broken(PRESENT, "it has no identifier, so nobody can tell which build it is"),
        Some(it) if it == [0; 16] => report.broken(PRESENT, "its identifier is all zeros, like that of any other"),
        Some(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use object::macho;

    use super::*;
    use crate::samples::{MACOS_12, breaks};

    #[test]
    fn a_program_without_identifier_is_noticed() {
        breaks(MACOS_12, PRESENT, |it| {
            // There can be many commands of this other kind, and this one has a path that ends.
            let command = it.command(macho::LC_UUID);
            it.set(command, macho::LC_RPATH.0);
            it.set(command + 8, 12);
            it.set(command + 12, 0);
        });
    }

    #[test]
    fn an_identifier_of_zeros_is_noticed() {
        breaks(MACOS_12, PRESENT, |it| {
            let command = it.command(macho::LC_UUID);
            it.0[command + 8..command + 24].fill(0);
        });
    }
}
