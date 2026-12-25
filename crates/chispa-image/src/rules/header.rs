//! The first bytes of the file, and the commands that say where everything else is.

use std::collections::HashSet;

use object::LittleEndian;
use object::macho::{self, FileFlags, LcStr, LoadCommandType, Platform};
use object::read::macho::{LoadCommandData, LoadCommandVariant};

use crate::Rule;
use crate::image::{ENDIAN, Image};
use crate::report::Report;
use crate::rules::segments;

/// The file starts as a 64-bit Mach-O or a universal file, and the part for arm64 is inside of it.
///
/// Source:
/// [`UnsafeHeader::valid`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/UnsafeHeader.cpp#L409).
pub const MAGIC: Rule = "header/magic";

/// It has code for arm64, or for the arm64e of the system's own programs. Never broken, only not checked: we do not
/// understand any other.
pub const ARCHITECTURE: Rule = "header/architecture";

/// It is a program, a library or a bundle. Never broken: we do not check the rest.
pub const KIND: Rule = "header/kind";

/// The commands fit in the room that the header gives them, each one in its own, and those of a fixed length have it.
/// None contradicts another, and none that the kernel or the loader needs is missing.
///
/// Sources:
/// [`UnsafeHeader::validStructureLoadCommands`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/UnsafeHeader.cpp#L467)
/// and
/// [`validSemanticsMain`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/UnsafeHeader.cpp#L992)
/// in the loader, and
/// [`load_dylinker`](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/bsd/kern/mach_loader.c#L3239)
/// and
/// [`load_code_signature`](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/bsd/kern/mach_loader.c#L3624)
/// in the kernel.
pub const COMMANDS: Rule = "header/commands";

/// The header says what the program asks of whoever loads it: to look for its libraries, to put it anywhere in memory,
/// to give each thread its variables, and to join the names that other libraries have too. That last one is also for a
/// program with its own `operator new` of C++. Without it the loader leaves the libraries of the system with theirs,
/// and one of them can free what the other gave. It does not say that the program is one of the system's libraries,
/// which have their tables elsewhere.
///
/// Sources:
/// [`parse_machfile`](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/bsd/kern/mach_loader.c#L1140)
/// in the kernel for the first two, and LLVM's linker, which [writes all of
/// them](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/lld/MachO/SyntheticSections.cpp#L137).
/// For the operators,
/// [`handleStrongWeakDefOverrides`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/dyld/JustInTimeLoader.cpp#L714)
/// in the loader. For the last one,
/// [`validSemanticsMain`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/UnsafeHeader.cpp#L994)
/// there too.
pub const FLAGS: Rule = "header/flags";

/// It says which system it is for. We only know the rules of macOS: for any other, not checked. A library can be for
/// macOS and for the programs of iPad that run on it, and a program only for one.
///
/// Sources:
/// [`PlatformAndVersions::zip`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/Platform.cpp#L819)
/// in the loader, and
/// [`parse_machfile`](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/bsd/kern/mach_loader.c#L1713)
/// in the kernel for programs.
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

/// Each of these loads a library when the program starts.
const LOADED: &[LoadCommandType] =
    &[macho::LC_LOAD_DYLIB, macho::LC_LOAD_UPWARD_DYLIB, macho::LC_LOAD_WEAK_DYLIB, macho::LC_REEXPORT_DYLIB];

/// The first SDK whose programs cannot load a library twice, look for libraries twice in one place, or have two
/// segments with one name: 26.0. The loader forgives older ones.
///
/// Sources:
/// [`validSemanticsLinkedDylibs`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/UnsafeHeader.cpp#L713),
/// [`validSemanticsRPath`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/UnsafeHeader.cpp#L761)
/// and
/// [`validSemanticsSegments`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/UnsafeHeader.cpp#L965).
const NOTHING_TWICE: u32 = 0x001a_0000;

/// The first SDK whose programs and libraries have to load some library: 15.4. The loader forgives older ones, and
/// always the parts of the system's own library, which have nothing below them.
///
/// Source:
/// [`validSemanticsLinkedDylibs`](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/UnsafeHeader.cpp#L751).
const SOMETHING_LOADED: u32 = 0x000f_0400;
const NOTHING_BELOW: &[u8] = b"/usr/lib/system/";

/// The only loader that the kernel accepts.
const LOADER: &[u8] = b"/usr/lib/dyld";

type Command<'a> = LoadCommandData<'a, LittleEndian>;

pub(super) fn check(image: &Image, report: &mut Report) {
    commands(image, report);
    if segments::sdk(image) >= NOTHING_TWICE {
        repeated(image, report);
    }
    if segments::sdk(image) >= SOMETHING_LOADED {
        loads_something(image, report);
    }
    platform(image, report);
    if is_program(image) {
        if image.header.flags.get(ENDIAN).contains(macho::MH_DYLIB_IN_CACHE) {
            report.broken(
                FLAGS,
                "the header says that it is one of the system's libraries, in the memory that all share",
            );
        }
        needs(image, macho::MH_DYLDLINK, "it needs the loader", report);
        needs(image, macho::MH_PIE, "it can be anywhere in memory", report);
    }
    if image.sections.iter().any(|it| it.kind() == macho::S_THREAD_LOCAL_VARIABLES) {
        needs(image, macho::MH_HAS_TLV_DESCRIPTORS, "each thread has variables of its own", report);
    }
}

pub(super) fn is_program(image: &Image) -> bool {
    image.header.filetype.get(ENDIAN) == macho::MH_EXECUTE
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
    let all: Vec<_> = image.commands.iter().filter_map(platform).collect();
    let goes_with_macos = |it: &Platform| [macho::PLATFORM_MACOS, macho::PLATFORM_MACCATALYST].contains(it);
    let Some(first) = all.first() else { return };
    if first.0 == 0 {
        report.broken(PLATFORM, "it is for system 0, and there is none with that number");
    } else if !all.contains(&macho::PLATFORM_MACOS) {
        report.not_checked(PLATFORM, format_args!("it is for system {}, and we only know the rules of macOS", first.0));
    } else if all.len() > 1 && is_program(image) {
        report.broken(PLATFORM, "it says twice which system it is for, and the kernel does not start such a program");
    } else if let Some(other) = all.iter().find(|it| !goes_with_macos(it)) {
        report.broken(PLATFORM, format_args!("it is for macOS and for system {}, and nothing is for both", other.0));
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
        } else if let Some(length) = length(image, command).filter(|it| *it != command.raw_data().len()) {
            let is = command.raw_data().len();
            report.broken(COMMANDS, format_args!("{kind:?} has {is} bytes, and the system wants {length}"));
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
    if seen.contains(&macho::LC_ID_DYLIB) && image.header.filetype.get(ENDIAN) != macho::MH_DYLIB {
        report.broken(COMMANDS, "it says which library it is, and it is none");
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

/// How many bytes a command has to take, if the system wants its kind to end where it has said everything.
fn length(image: &Image, command: &Command) -> Option<usize> {
    Some(match command.variant().ok()? {
        LoadCommandVariant::BuildVersion(it, _) => {
            size_of_val(it) + it.ntools.get(ENDIAN) as usize * size_of::<macho::BuildToolVersion<LittleEndian>>()
        }
        LoadCommandVariant::DyldInfo(it) => size_of_val(it),
        LoadCommandVariant::Dysymtab(it) => size_of_val(it),
        LoadCommandVariant::EntryPoint(it) => size_of_val(it),
        LoadCommandVariant::LinkeditData(it) => match command.cmd() {
            macho::LC_DATA_IN_CODE => return None,
            // Only the kernel looks at this one, and it does not load the libraries.
            macho::LC_CODE_SIGNATURE if !is_program(image) => return None,
            _ => size_of_val(it),
        },
        LoadCommandVariant::Segment64(it, _) => {
            size_of_val(it) + it.nsects.get(ENDIAN) as usize * size_of::<macho::Section64<LittleEndian>>()
        }
        LoadCommandVariant::Symtab(it) => size_of_val(it),
        LoadCommandVariant::Uuid(it) => size_of_val(it),
        LoadCommandVariant::VersionMin(it) => size_of_val(it),
        _ => return None,
    })
}

/// Complains if it loads nothing at all.
fn loads_something(image: &Image, report: &mut Report) {
    let mut names =
        image.commands.iter().filter(|it| it.cmd() == macho::LC_ID_DYLIB).filter_map(|it| string(it).ok()?);
    let is_below = names.any(|it| it.starts_with(NOTHING_BELOW));
    if !is_below && !image.commands.iter().any(|it| LOADED.contains(&it.cmd())) {
        report.broken(COMMANDS, "it loads no library, and the loader wants at least that of the system");
    }
}

/// Complains about what the loader takes only once.
fn repeated(image: &Image, report: &mut Report) {
    let paths = image.commands.iter().filter_map(|it| {
        let what = match it.cmd() {
            macho::LC_RPATH => "looks for libraries in",
            kind if LOADED.contains(&kind) => "loads",
            _ => return None,
        };
        Some((what, string(it).ok()??))
    });
    let names = image.segments.iter().map(|it| ("has a segment", it.name.as_bytes()));
    let mut seen = HashSet::new();
    for (what, name) in paths.chain(names).filter(|it| !seen.insert(*it)) {
        let name = String::from_utf8_lossy(name);
        report.broken(COMMANDS, format_args!("it {what} {name} twice, and the loader does not take that"));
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
    fn a_program_for_a_newer_sdk_asks_for_nothing_twice() {
        let known = |it: &mut Sample, sdk: u32| it.set(it.command(macho::LC_BUILD_VERSION) + 16, sdk);
        let looks_in = |sdk: u32, paths: [&[u8; 4]; 2]| {
            let mut sample = Sample::new(MACOS_12);
            known(&mut sample, sdk);
            for path in paths {
                sample.add(&[macho::LC_RPATH.0, 16, 12, u32::from_le_bytes(*path)]);
            }
            sample.broken()
        };
        assert_eq!(looks_in(NOTHING_TWICE, [b"/a\0\0", b"/a\0\0"]), [COMMANDS]);
        assert!(looks_in(NOTHING_TWICE, [b"/a\0\0", b"/b\0\0"]).is_empty());
        assert!(looks_in(0x000f_0500, [b"/a\0\0", b"/a\0\0"]).is_empty(), "the loader forgives older ones");

        breaks(MACOS_12, COMMANDS, |it| {
            known(it, NOTHING_TWICE);
            let (library, other) = (it.command(macho::LC_LOAD_DYLIB), it.command(macho::LC_DYSYMTAB));
            let size = it.get(library + 4) as usize;
            it.0.copy_within(library + 8..library + size, other + 8);
            it.set(other, macho::LC_LOAD_WEAK_DYLIB.0);
        });
        breaks(MACOS_12, COMMANDS, |it| {
            known(it, NOTHING_TWICE);
            let first = it.segment("__PAGEZERO");
            it.0[first + 8..first + 18].copy_from_slice(b"__LINKEDIT");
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
    fn a_command_longer_than_its_kind_is_broken() {
        let longer = |mut sample: Sample, kind: LoadCommandType| {
            let (command, end) = (sample.command(kind), 32 + sample.get(20) as usize);
            let next = command + sample.get(command + 4) as usize;
            // The ones that follow move, so that nothing else is wrong.
            sample.0.copy_within(next..end, next + 8);
            sample.set(command + 4, sample.get(command + 4) + 8);
            sample.set(20, sample.get(20) + 8);
            sample.broken()
        };
        for kind in [
            macho::LC_BUILD_VERSION,
            macho::LC_CODE_SIGNATURE,
            macho::LC_DYLD_CHAINED_FIXUPS,
            macho::LC_DYLD_EXPORTS_TRIE,
            macho::LC_DYSYMTAB,
            macho::LC_FUNCTION_STARTS,
            macho::LC_MAIN,
            macho::LC_SEGMENT_64,
            macho::LC_SYMTAB,
            macho::LC_UUID,
        ] {
            assert_eq!(longer(Sample::new(MACOS_12), kind), [COMMANDS], "{kind:?}");
        }
        // Nobody looks at the length of the first one, and a path can have room after it.
        for kind in [macho::LC_DATA_IN_CODE, macho::LC_LOAD_DYLIB, macho::LC_LOAD_DYLINKER] {
            assert_eq!(longer(Sample::new(MACOS_12), kind), [""; 0], "{kind:?}");
        }
        assert_eq!(longer(Sample::library(), macho::LC_CODE_SIGNATURE), [""; 0], "the kernel does not load a library");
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
    fn a_program_has_no_name_of_a_library() {
        let path = u32::from_le_bytes(*b"/a\0\0");
        breaks(MACOS_12, COMMANDS, |it| it.add(&[macho::LC_ID_DYLIB.0, 32, 24, 2, 0, 0, path, 0]));
    }

    #[test]
    fn a_program_for_a_newer_sdk_loads_some_library() {
        let loads_nothing = |sdk: u32| {
            let mut sample = Sample::new(MACOS_12);
            sample.set(sample.command(macho::LC_BUILD_VERSION) + 16, sdk);
            // It only looks for others in a folder now, which has the name of the library.
            sample.set(sample.command(macho::LC_LOAD_DYLIB), macho::LC_RPATH.0);
            sample.broken()
        };
        assert_eq!(loads_nothing(SOMETHING_LOADED), [COMMANDS]);
        assert!(!loads_nothing(0x000f_0300).contains(&COMMANDS), "the loader forgives older ones");
    }

    #[test]
    fn a_library_can_load_nothing_if_there_is_nothing_below_it() {
        let named = |name: &[u8]| {
            let mut sample = Sample::library();
            let path = sample.command(macho::LC_ID_DYLIB) + 12;
            sample.0[path..path + name.len()].copy_from_slice(name);
            sample.set(sample.command(macho::LC_LOAD_DYLIB), macho::LC_RPATH.0);
            sample.broken()
        };
        assert_eq!(named(b"/usr/lib/libsome.a\0"), [COMMANDS]);
        assert!(!named(b"/usr/lib/system/a\0").contains(&COMMANDS));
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
    fn a_program_is_not_a_library_of_the_system() {
        breaks(MACOS_12, FLAGS, |it| it.set(24, it.get(24) | macho::MH_DYLIB_IN_CACHE.0));
    }

    #[test]
    fn only_a_library_can_be_for_two_systems() {
        let with = |mut sample: Sample, other: Platform| {
            sample.add(&[macho::LC_BUILD_VERSION.0, 24, other.0, 0x000c_0000, 0x000c_0000, 0]);
            sample.broken()
        };
        assert_eq!(with(Sample::new(MACOS_12), macho::PLATFORM_MACCATALYST), [PLATFORM]);
        assert_eq!(with(Sample::new(MACOS_12), macho::PLATFORM_MACOS), [PLATFORM]);
        assert_eq!(with(Sample::library(), macho::PLATFORM_IOS), [PLATFORM]);
        assert!(!with(Sample::library(), macho::PLATFORM_MACCATALYST).contains(&PLATFORM));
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
