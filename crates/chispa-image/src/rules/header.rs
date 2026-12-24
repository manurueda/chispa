//! The first bytes of the file, and the commands that say where everything else is.

use std::collections::HashSet;

use object::LittleEndian;
use object::macho::{self, FileFlags, LcStr, LoadCommandType};
use object::read::macho::{LoadCommandData, LoadCommandVariant};

use crate::Rule;
use crate::image::{ENDIAN, Image};
use crate::report::Report;

/// The file starts as a 64-bit Mach-O or a universal file, and the part for arm64 is inside of it.
///
/// Source: [`UnsafeHeader::valid`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/UnsafeHeader.cpp#L409).
pub const MAGIC: Rule = "header/magic";

/// It has code for arm64, or for the arm64e of the system's own programs. Never broken, only not checked: we do not
/// understand any other.
pub const ARCHITECTURE: Rule = "header/architecture";

/// It is a program, a library or a bundle. Never broken: we do not check the rest.
pub const KIND: Rule = "header/kind";

/// The commands fit in the room that the header gives them, each one in its own. None contradicts another, and
/// none that the kernel or the loader needs is missing.
///
/// Sources: [`UnsafeHeader::validStructureLoadCommands`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/UnsafeHeader.cpp#L467)
/// and [`validSemanticsMain`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/UnsafeHeader.cpp#L992)
/// in the loader, and [`load_dylinker`](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/bsd/kern/mach_loader.c#L3239)
/// in the kernel.
pub const COMMANDS: Rule = "header/commands";

/// The header says what the program asks of whoever loads it: to look for its libraries, to put it anywhere in
/// memory, to give each thread its variables, and to join the names that other libraries have too.
///
/// Sources: [`parse_machfile`](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/bsd/kern/mach_loader.c#L1140)
/// in the kernel for the first two, and LLVM's linker, which [writes all of them](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/lld/MachO/SyntheticSections.cpp#L137).
pub const FLAGS: Rule = "header/flags";

/// It says which system it is for. We only know the rules of macOS: for any other, not checked.
///
/// Source: [`UnsafeHeader::validSemanticsPlatform`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/UnsafeHeader.cpp#L374).
pub const PLATFORM: Rule = "header/platform";

/// There can be only one of each of these, and every one has rules of its own or nothing to check.
const SINGLE: &[LoadCommandType] = &[
    macho::LC_CODE_SIGNATURE,
    macho::LC_DATA_IN_CODE,
    macho::LC_DYLD_CHAINED_FIXUPS,
    macho::LC_DYLD_EXPORTS_TRIE,
    macho::LC_DYLD_INFO,
    macho::LC_DYLD_INFO_ONLY,
    macho::LC_DYSYMTAB,
    macho::LC_FUNCTION_STARTS,
    macho::LC_ID_DYLIB,
    macho::LC_LOAD_DYLINKER,
    macho::LC_MAIN,
    macho::LC_SOURCE_VERSION,
    macho::LC_SYMTAB,
    macho::LC_TARGET_TRIPLE,
    macho::LC_UUID,
    macho::LC_VERSION_MIN_MACOSX,
];

/// There can be many of these.
const REPEATED: &[LoadCommandType] = &[
    macho::LC_BUILD_VERSION,
    macho::LC_LAZY_LOAD_DYLIB,
    macho::LC_LOAD_DYLIB,
    macho::LC_LOAD_UPWARD_DYLIB,
    macho::LC_LOAD_WEAK_DYLIB,
    macho::LC_REEXPORT_DYLIB,
    macho::LC_RPATH,
    macho::LC_SEGMENT_64,
    macho::LC_SUB_CLIENT,
    macho::LC_SUB_FRAMEWORK,
    macho::LC_SUB_LIBRARY,
    macho::LC_SUB_UMBRELLA,
];

/// The only loader that the kernel accepts.
const LOADER: &[u8] = b"/usr/lib/dyld";

type Command<'a> = LoadCommandData<'a, LittleEndian>;

pub(super) fn check(image: &Image, report: &mut Report) {
    commands(image, report);
    platform(image, report);
    let is_program = image.header.filetype.get(ENDIAN) == macho::MH_EXECUTE;
    if is_program {
        needs(image, macho::MH_DYLDLINK, "it needs the loader", report);
        needs(image, macho::MH_PIE, "it can be anywhere in memory", report);
    }
    if image.sections.iter().any(|it| it.kind() == macho::S_THREAD_LOCAL_VARIABLES) {
        needs(image, macho::MH_HAS_TLV_DESCRIPTORS, "each thread has variables of its own", report);
    }
}

/// Complains if the header does not have a flag, when something in the file needs it.
pub(super) fn needs(image: &Image, flag: FileFlags, what: &str, report: &mut Report) {
    if !image.header.flags.get(ENDIAN).contains(flag) {
        report.broken(FLAGS, format_args!("the header does not say that {what}"));
    }
}

/// Without any the loader takes it for macOS 11, because of the programs of Go.
fn platform(image: &Image, report: &mut Report) {
    let platform = |it: &Command| match it.variant() {
        Ok(LoadCommandVariant::BuildVersion(it, _)) => Some(it.platform.get(ENDIAN)),
        Ok(LoadCommandVariant::VersionMin(_)) if it.cmd() == macho::LC_VERSION_MIN_MACOSX => {
            Some(macho::PLATFORM_MACOS)
        }
        _ => None,
    };
    // A library can be for two at the same time.
    let all: Vec<_> = image.commands.iter().filter_map(platform).collect();
    let Some(other) = all.first().filter(|_| !all.contains(&macho::PLATFORM_MACOS)) else { return };
    if other.0 == 0 {
        report.broken(PLATFORM, "it is for system 0, and there is none with that number");
    } else {
        report.not_checked(PLATFORM, format_args!("it is for system {}, and we only know the rules of macOS", other.0));
    }
}

fn commands(image: &Image, report: &mut Report) {
    let mut seen = HashSet::new();
    for command in &image.commands {
        let kind = command.cmd();
        if !SINGLE.contains(&kind) && !REPEATED.contains(&kind) {
            report.not_checked(COMMANDS, format_args!("we do not check what {kind:?} asks for"));
        } else if !seen.insert(kind) && SINGLE.contains(&kind) {
            report.broken(COMMANDS, format_args!("{kind:?} comes twice"));
        } else if let Err(error) = string(command) {
            report.broken(COMMANDS, format_args!("{kind:?} makes no sense: {error}"));
        }
    }
    let needed: &[LoadCommandType] = match image.header.filetype.get(ENDIAN) {
        macho::MH_EXECUTE => &[macho::LC_LOAD_DYLINKER, macho::LC_MAIN],
        macho::MH_DYLIB => &[macho::LC_ID_DYLIB],
        _ => &[],
    };
    for missing in needed.iter().filter(|it| !seen.contains(it)) {
        report.broken(COMMANDS, format_args!("there is no {missing:?}"));
    }
    for command in image.commands.iter().filter(|it| it.cmd() == macho::LC_LOAD_DYLINKER) {
        if let Ok(Some(path)) = string(command)
            && path != LOADER
        {
            let (path, loader) = (String::from_utf8_lossy(path), String::from_utf8_lossy(LOADER));
            report
                .broken(COMMANDS, format_args!("it asks for the loader {path}, and the kernel only accepts {loader}"));
        }
    }
}

/// The name or path that a command carries, if its kind has one. Fails if the command is too short for it.
fn string<'a>(command: &Command<'a>) -> object::Result<Option<&'a [u8]>> {
    let place: LcStr<LittleEndian> = match command.variant()? {
        LoadCommandVariant::Dylib(it) | LoadCommandVariant::IdDylib(it) => it.dylib.name,
        LoadCommandVariant::LoadDylinker(it) => it.name,
        LoadCommandVariant::Rpath(it) => it.path,
        LoadCommandVariant::SubClient(it) => it.client,
        LoadCommandVariant::SubFramework(it) => it.umbrella,
        LoadCommandVariant::SubLibrary(it) => it.sub_library,
        LoadCommandVariant::SubUmbrella(it) => it.sub_umbrella,
        LoadCommandVariant::TargetTriple(it) => it.triple,
        _ => return Ok(None),
    };
    command.string(ENDIAN, place).map(Some)
}

#[cfg(test)]
mod tests {
    use object::macho;

    use super::*;
    use crate::Verdict;
    use crate::samples::{MACOS_11, MACOS_12, Sample, breaks, check};

    const X86_64: u32 = macho::CPU_TYPE_X86_64.0;
    const ARM64: u32 = macho::CPU_TYPE_ARM64.0;

    /// A universal file with one part for each processor.
    fn universal(parts: &[(u32, u32, &[u8])]) -> Vec<u8> {
        let mut file = Vec::new();
        file.extend([macho::FAT_MAGIC, parts.len() as u32].map(u32::to_be_bytes).concat());
        let mut start = 0x4000;
        for (cpu, subtype, bytes) in parts {
            file.extend([*cpu, *subtype, start as u32, bytes.len() as u32, 14].map(u32::to_be_bytes).concat());
            start += bytes.len().next_multiple_of(0x4000);
        }
        for (_, _, bytes) in parts {
            file.resize(file.len().next_multiple_of(0x4000), 0);
            file.extend(*bytes);
        }
        file
    }

    #[test]
    fn both_samples_are_valid() {
        for sample in [MACOS_11, MACOS_12] {
            assert_eq!(check(sample), Default::default());
        }
    }

    #[test]
    fn something_else_is_not_a_program() {
        for file in [&b""[..], b"\xcf\xfa", b"#!/bin/sh\necho hello, this is a script\n", &[0; 4096]] {
            assert_eq!(Sample::new(file).broken(), [MAGIC]);
        }
        breaks(MACOS_12, MAGIC, |it| it.flip(0));
        breaks(MACOS_12, MAGIC, |it| it.0.truncate(20));
    }

    #[test]
    fn the_part_for_arm64_is_found() {
        assert_eq!(check(&universal(&[(X86_64, 3, b"anything"), (ARM64, 0, MACOS_12)])), Default::default());
    }

    #[test]
    fn plain_arm64_is_preferred() {
        let arm64e = 0x8000_0002;
        assert_eq!(check(&universal(&[(ARM64, arm64e, b"nonsense"), (ARM64, 0, MACOS_12)])), Default::default());
        assert_eq!(Sample::new(&universal(&[(ARM64, arm64e, b"nonsense")])).broken(), [MAGIC]);
        // The system has parts for a newer variant too, and we do not know what it is.
        let newer = 0x8000_000c;
        assert_eq!(check(&universal(&[(ARM64, newer, b"nonsense"), (ARM64, arm64e, MACOS_12)])), Default::default());
    }

    #[test]
    fn without_arm64_it_says_so() {
        let report = check(&universal(&[(X86_64, 3, b"anything")]));
        assert_eq!(report.verdict(), Verdict::NotChecked);
        assert_eq!(report.not_checked[0].message, "it has code for x86_64, and none for arm64");
        let mut sample = Sample::new(MACOS_12);
        sample.set(4, X86_64);
        assert_eq!((sample.broken(), sample.not_checked()), (vec![], vec![ARCHITECTURE]));
    }

    #[test]
    fn a_part_outside_the_file_is_broken() {
        let mut file = universal(&[(ARM64, 0, MACOS_12)]);
        file.truncate(0x5000);
        assert_eq!(Sample::new(&file).broken(), [MAGIC]);
    }

    #[test]
    fn an_object_file_is_not_for_us() {
        let mut sample = Sample::new(MACOS_12);
        sample.set(12, macho::MH_OBJECT.0);
        assert_eq!((sample.broken(), sample.not_checked()), (vec![], vec![KIND]));
    }

    #[test]
    fn commands_have_to_fit() {
        breaks(MACOS_12, COMMANDS, |it| it.set(16, 5000));
        breaks(MACOS_12, COMMANDS, |it| it.set(20, u32::MAX));
        breaks(MACOS_12, COMMANDS, |it| it.set(it.command(macho::LC_UUID) + 4, 4));
        breaks(MACOS_12, COMMANDS, |it| it.set(it.command(macho::LC_UUID) + 4, 0x1000_0000));
    }

    #[test]
    fn a_command_that_comes_twice_is_broken() {
        breaks(MACOS_12, COMMANDS, |it| {
            let source = it.command(macho::LC_SOURCE_VERSION);
            it.set(source, macho::LC_UUID.0);
        });
    }

    #[test]
    fn a_command_too_short_for_its_kind_is_broken() {
        // LC_RPATH has 12 bytes and LC_SOURCE_VERSION 16, so this one lacks the end.
        breaks(MACOS_12, COMMANDS, |it| {
            let source = it.command(macho::LC_SOURCE_VERSION);
            it.set(source, macho::LC_MAIN.0);
        });
    }

    #[test]
    fn the_name_of_a_library_has_to_end() {
        breaks(MACOS_12, COMMANDS, |it| {
            let library = it.command(macho::LC_LOAD_DYLIB);
            let end = library + it.get(library + 4) as usize;
            it.0[library + 24..end].fill(b'x');
        });
        breaks(MACOS_12, COMMANDS, |it| it.set(it.command(macho::LC_LOAD_DYLIB) + 8, 5000));
    }

    #[test]
    fn a_program_needs_the_loader_and_somewhere_to_start() {
        breaks(MACOS_12, COMMANDS, |it| it.flip(it.command(macho::LC_LOAD_DYLINKER) + 12));
        for needed in [macho::LC_LOAD_DYLINKER, macho::LC_MAIN] {
            breaks(MACOS_12, COMMANDS, |it| it.set(it.command(needed), macho::LC_RPATH.0));
        }
    }

    #[test]
    fn a_library_needs_its_own_name() {
        breaks(MACOS_12, COMMANDS, |it| it.set(12, macho::MH_DYLIB.0));
    }

    #[test]
    fn an_unknown_command_is_not_ignored() {
        let mut sample = Sample::new(MACOS_12);
        sample.set(sample.command(macho::LC_SOURCE_VERSION), 0x7777);
        assert_eq!((sample.broken(), sample.not_checked()), (vec![], vec![COMMANDS]));
    }
    #[test]
    fn more_sections_than_a_symbol_can_name_are_too_many() {
        // One segment with 256 sections, and nothing else.
        let size =
            size_of::<macho::SegmentCommand64<LittleEndian>>() + 256 * size_of::<macho::Section64<LittleEndian>>();
        let mut sample = Sample::new(&MACOS_12[..32]);
        sample.0.resize(32 + size, 0);
        for (place, value) in [(16, 1), (20, size), (32, macho::LC_SEGMENT_64.0 as usize), (36, size), (32 + 64, 256)] {
            sample.set(place, value as u32);
        }
        assert_eq!((sample.broken(), sample.not_checked()), (vec![], vec![COMMANDS]));
    }

    #[test]
    fn a_header_without_what_the_program_needs_is_noticed() {
        let needed = [
            macho::MH_DYLDLINK,
            macho::MH_PIE,
            macho::MH_HAS_TLV_DESCRIPTORS,
            macho::MH_WEAK_DEFINES,
            macho::MH_BINDS_TO_WEAK,
        ];
        for flag in needed {
            for program in [MACOS_11, MACOS_12] {
                breaks(program, FLAGS, |it| it.set(24, it.get(24) & !flag.0));
            }
        }
    }

    #[test]
    fn a_program_for_another_system_is_not_for_us() {
        let mut sample = Sample::new(MACOS_12);
        let system = sample.command(macho::LC_BUILD_VERSION) + 8;
        sample.set(system, macho::PLATFORM_IOS.0);
        assert_eq!((sample.broken(), sample.not_checked()), (vec![], vec![PLATFORM]));
        // The loader knows none with this number.
        breaks(MACOS_12, PLATFORM, |it| it.set(system, 0));
        // If nothing says it, the loader decides that it is macOS.
        let mut sample = Sample::new(MACOS_12);
        sample.set(system - 8, macho::LC_SUB_LIBRARY.0);
        assert_eq!((sample.broken(), sample.not_checked()), (vec![], vec![]));
    }

    #[test]
    fn an_unknown_variant_of_arm64_is_not_for_us() {
        // Version 8 is any of them. The upper bits are not part of the number.
        for (variant, expected) in [(1, vec![]), (1 << 30, vec![]), (3, vec![ARCHITECTURE]), (12, vec![ARCHITECTURE])] {
            let mut sample = Sample::new(MACOS_12);
            sample.set(8, variant);
            assert_eq!((sample.broken(), sample.not_checked()), (vec![], expected));
        }
    }
}
