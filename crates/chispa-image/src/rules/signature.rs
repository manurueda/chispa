//! The signature, which the kernel looks at before running anything.

use object::BigEndian;
use object::macho::{self, CsSlot};

use crate::Rule;
use crate::image::Image;
use crate::report::Report;
use crate::signature::Signature;

/// It is signed. On Apple silicon the kernel runs nothing without a signature, though it can be one of nobody.
///
/// Source: [`parse_machfile`](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/bsd/kern/mach_loader.c#L1745).
pub const PRESENT: Rule = "signature/present";

/// Each part of the signature is inside of it and is what it says, and one of them has the hashes.
///
/// Source: [`cs_validate_csblob`](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/bsd/kern/ubc_subr.c#L504).
pub const FORMAT: Rule = "signature/format";

/// It covers everything before itself, with one hash for each page.
///
/// Source: [`hashes`](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/bsd/kern/ubc_subr.c#L252).
/// The kernel finds no hash for a page beyond that, so it was not signed.
pub const LIMIT: Rule = "signature/limit";

/// Each page has the hash that the signature says. The kernel ends a program as soon as it touches one that does
/// not.
///
/// Source: [`cs_validate_hash`](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/bsd/kern/ubc_subr.c#L5773).
pub const PAGES: Rule = "signature/pages";

/// What was signed with the pages, such as permissions, has the hash that the signature says.
///
/// Source: [`csblob_find_special_slot_blob`](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/bsd/kern/ubc_subr.c#L751).
pub const PARTS: Rule = "signature/parts";

/// Who signed it. Never broken: only the system knows whom it trusts.
pub const AUTHOR: Rule = "signature/author";

/// The slots for parts that have a hash. The next ones, up to those for lists of hashes, do not exist.
const LAST_SLOT: u32 = macho::CSSLOT_LIBRARY_CONSTRAINT.0;

pub(super) fn check(image: &Image, report: &mut Report) {
    let signature = match Signature::read(image) {
        Ok(signature) => signature,
        Err(problem) => return report.extend(problem),
    };
    pages(image, &signature, report);
    parts(image, &signature, report);
    if !signature.hashes.header().flags.get(BigEndian).contains(macho::CS_ADHOC) {
        report.not_checked(AUTHOR, "it says that somebody signed it, and only the system knows whom it trusts");
    }
}

fn pages(image: &Image, signature: &Signature, report: &mut Report) {
    let (list, start) = (&signature.hashes, signature.start);
    if list.code_limit() != start {
        let message =
            format_args!("it covers {:#x} bytes, and there are {start:#x} before the signature", list.code_limit());
        return report.broken(LIMIT, message);
    }
    let pages = image.bytes[..start as usize].chunks(signature.page_size());
    let hashes = list.header().n_code_slots.get(BigEndian);
    if pages.len() != hashes as usize {
        return report.broken(LIMIT, format_args!("there are {} pages, and {hashes} hashes", pages.len()));
    }
    if list.scatter_offset().is_some_and(|it| it != 0) {
        return report.not_checked(PAGES, "the hashes are for pages in another order");
    }
    for (place, page) in pages.enumerate() {
        let Some(hash) = signature.hash(page) else {
            let kind = list.header().hash_type;
            return report.not_checked(PAGES, format_args!("we do not compute hashes of the kind {kind:?}"));
        };
        if list.code_hash(place as u32).ok() != Some(&hash) {
            let first = place * signature.page_size();
            let end = first + page.len();
            report.broken(PAGES, format_args!("the page at bytes {first:#x} to {end:#x} changed after signing"));
        }
    }
}

fn parts(image: &Image, signature: &Signature, report: &mut Report) {
    // Programs without a folder of their own carry this one inside.
    let information = image.section("__TEXT", "__info_plist");
    let information = information.and_then(|it| image.content(it.address.start, it.address.end - it.address.start));
    for slot in (1..=LAST_SLOT).map(CsSlot) {
        let signed = signature.hashes.special_hash(slot).ok().filter(|it| it.iter().any(|it| *it != 0));
        let part = signature.parts.get(&slot.0).copied();
        let part = part.or(information.filter(|_| slot == macho::CSSLOT_INFOSLOT));
        match (signed, part) {
            (None, None) => {}
            (Some(signed), Some(part)) => match signature.hash(part) {
                Some(hash) if hash == signed => {}
                Some(_) => report.broken(PARTS, format_args!("{slot:?} changed after signing")),
                // Of that kind the pages have already complained.
                None => {}
            },
            // It is in another file, next to this one.
            (Some(_), None) if matches!(slot, macho::CSSLOT_INFOSLOT | macho::CSSLOT_RESOURCEDIR) => {
                report.not_checked(PARTS, format_args!("{slot:?} is in another file"));
            }
            (Some(_), None) => report.broken(PARTS, format_args!("{slot:?} was signed, and is missing")),
            (None, Some(_)) if slot == macho::CSSLOT_INFOSLOT => {}
            (None, Some(_)) => report.broken(PARTS, format_args!("{slot:?} was not signed")),
        }
    }
}

#[cfg(test)]
mod tests {
    use object::macho::*;
    use sha2::{Digest, Sha256, Sha384};

    use super::*;
    use crate::Verdict;
    use crate::samples::{MACOS_11, MACOS_12, Sample, check};

    /// Where the signature of the samples has its only part, which is its list of hashes.
    const HASHES: usize = 0x14;

    /// Damages a program without signing it again, and expects exactly one rule to complain.
    #[track_caller]
    fn breaks(program: &[u8], rule: Rule, damage: impl FnOnce(&mut Sample, usize)) {
        let mut sample = Sample::new(program);
        let signature = sample.get(sample.command(LC_CODE_SIGNATURE) + 8) as usize;
        damage(&mut sample, signature);
        let report = check(&sample.0);
        assert_eq!(report.broken.iter().map(|it| it.rule).collect::<Vec<_>>(), [rule], "{report:?}");
    }

    /// Sets a number with the big end first, as all of them are here.
    fn set(sample: &mut Sample, at: usize, value: u32) {
        sample.set(at, value.swap_bytes());
    }

    /// Signs a program again, with some lists of hashes and other parts.
    fn sign(lists: &[(CsHashType, u32)], parts: &[(CsSlot, u32, &[u8])]) -> Sample {
        let mut sample = Sample::new(MACOS_12);
        let start = sample.get(sample.command(LC_CODE_SIGNATURE) + 8) as usize;
        let parts: Vec<_> = parts.iter().map(|(slot, magic, content)| (*slot, blob(*magic, content))).collect();
        // The header has the size of the signature, so the first time it is only to know that.
        for _ in 0..2 {
            sample.0.truncate(start);
            let mut all = parts.clone();
            all.extend(lists.iter().map(|(kind, flags)| {
                let slot = if *kind == lists[0].0 { 0 } else { CSSLOT_ALTERNATE_CODEDIRECTORIES + u32::from(kind.0) };
                (CsSlot(slot), blob(CSMAGIC_CODEDIRECTORY, &hashes(&sample.0, *kind, *flags, &parts)))
            }));
            let mut index = (all.len() as u32).to_be_bytes().to_vec();
            let mut place = 12 + all.len() * 8;
            for (slot, content) in &all {
                index.extend([slot.0, place as u32].map(u32::to_be_bytes).concat());
                place += content.len();
            }
            index.extend(all.into_iter().flat_map(|it| it.1));
            sample.0.extend(blob(CSMAGIC_EMBEDDED_SIGNATURE, &index));
            let size = sample.0.len() - start;
            let (command, segment) = (sample.command(LC_CODE_SIGNATURE), sample.segment("__LINKEDIT"));
            sample.set(command + 12, size as u32);
            sample.set(segment + 48, (sample.0.len() - sample.get(segment + 40) as usize) as u32);
        }
        sample
    }

    fn blob(magic: u32, content: &[u8]) -> Vec<u8> {
        [&magic.to_be_bytes()[..], &(content.len() as u32 + 8).to_be_bytes(), content].concat()
    }

    /// A list of hashes, without its first two numbers.
    fn hashes(file: &[u8], kind: CsHashType, flags: u32, parts: &[(CsSlot, Vec<u8>)]) -> Vec<u8> {
        let hash = |content: &[u8]| match kind {
            CS_HASHTYPE_SHA256 => Sha256::digest(content).to_vec(),
            CS_HASHTYPE_SHA256_TRUNCATED => Sha256::digest(content)[..20].to_vec(),
            CS_HASHTYPE_SHA384 => Sha384::digest(content).to_vec(),
            // Nobody will compare it.
            _ => vec![0; 20],
        };
        let special = parts.iter().map(|it| it.0.0).filter(|it| *it < 12).max().unwrap_or(0);
        let mut slots = Vec::new();
        for slot in (1..=special).rev() {
            let part = parts.iter().find(|it| it.0.0 == slot);
            slots.extend(part.map_or_else(|| vec![0; hash(b"").len()], |it| hash(&it.1)));
        }
        let pages: Vec<_> = file.chunks(0x4000).map(hash).collect();
        let place = 48 + 2 + slots.len() as u32;
        let numbers = [CS_SUPPORTSSCATTER.0, flags, place, 48, special, pages.len() as u32, file.len() as u32];
        let mut list = numbers.map(u32::to_be_bytes).concat();
        list.extend([pages[0].len() as u8, kind.0, 0, 14]);
        list.extend([0; 8]);
        list.extend(b"a\0");
        list.extend(slots);
        list.extend(pages.concat());
        list
    }

    const ADHOC: u32 = CS_ADHOC.0;

    #[test]
    fn a_page_that_changed_is_noticed() {
        for program in [MACOS_11, MACOS_12] {
            // A number inside the data, that no other rule looks at.
            breaks(program, PAGES, |it, _| it.flip(it.section_content("__DATA", "__data")));
            breaks(program, PAGES, |it, signature| it.flip(signature + HASHES + 0x61));
        }
        let mut sample = Sample::new(MACOS_12);
        sample.0[0x8001] = 7;
        let message = "the page at bytes 0x8000 to 0x9000 changed after signing";
        assert_eq!(check(&sample.0).broken[0].message, message);
    }

    #[test]
    fn a_program_without_signature_is_noticed() {
        breaks(MACOS_12, PRESENT, |it, _| {
            let command = it.command(LC_CODE_SIGNATURE);
            it.set(command, LC_RPATH.0);
            it.set(command + 8, 12);
            it.set(command + 12, 0);
        });
    }

    #[test]
    fn a_damaged_signature_is_noticed() {
        for (place, value) in [
            // Itself: what it is, its length, how many parts, and where the only one is.
            (0, CSMAGIC_DETACHED_SIGNATURE),
            (4, 537),
            (8, 0),
            (8, 67),
            (12, 77),
            (16, 0x1000),
            // The list of hashes: what it is, its length, where the hashes and the name are, and how many.
            (HASHES, CSMAGIC_REQUIREMENT),
            (HASHES + 4, 0x1000),
            (HASHES + 4, 40),
            (HASHES + 16, 0x62),
            (HASHES + 20, 0x1000),
            (HASHES + 24, 4),
            (HASHES + 28, 14),
            // Kinds of hash and of page that do not exist.
            (HASHES + 36, 0x2009_000c),
            (HASHES + 36, 0x1402_000c),
            (HASHES + 36, 0x2002_000d),
        ] {
            breaks(MACOS_12, FORMAT, |it, signature| set(it, signature + place, value));
        }
    }

    #[test]
    fn pages_that_were_not_signed_are_noticed() {
        // The limit, and how many hashes there are.
        breaks(MACOS_12, LIMIT, |it, signature| set(it, signature + HASHES + 32, 0xb780));
        breaks(MACOS_12, LIMIT, |it, signature| set(it, signature + HASHES + 28, 12));
    }

    #[test]
    fn every_kind_of_hash_is_read_as_the_kernel_does() {
        for kind in [CS_HASHTYPE_SHA256, CS_HASHTYPE_SHA256_TRUNCATED, CS_HASHTYPE_SHA384] {
            assert_eq!(check(&sign(&[(kind, ADHOC)], &[]).0), Report::default(), "{kind:?}");
        }
        let report = check(&sign(&[(CS_HASHTYPE_SHA1, ADHOC)], &[]).0);
        assert_eq!((report.verdict(), report.not_checked[0].rule), (Verdict::NotChecked, PAGES));
        // With two, the best one counts. And there cannot be two of the same.
        assert_eq!(check(&sign(&[(CS_HASHTYPE_SHA1, ADHOC), (CS_HASHTYPE_SHA256, ADHOC)], &[]).0), Report::default());
        let twice = sign(&[(CS_HASHTYPE_SHA1, ADHOC), (CS_HASHTYPE_SHA256, ADHOC), (CS_HASHTYPE_SHA256, ADHOC)], &[]);
        assert_eq!(check(&twice.0).broken[0].rule, FORMAT);
    }

    #[test]
    fn what_was_signed_with_the_pages_is_checked_too() {
        let kind = [(CS_HASHTYPE_SHA256, ADHOC)];
        let requirements = (CSSLOT_REQUIREMENTS, CSMAGIC_REQUIREMENTS, &[0; 4][..]);
        let entitlements = (CSSLOT_ENTITLEMENTS, CSMAGIC_EMBEDDED_ENTITLEMENTS, &b"<plist/>"[..]);
        let good = sign(&kind, &[requirements, entitlements]);
        assert_eq!(check(&good.0), Report::default());

        let broken = |sample: &Sample| check(&sample.0).broken.iter().map(|it| it.rule).collect::<Vec<_>>();
        let place = good.0.windows(8).position(|it| it == b"<plist/>").unwrap();
        let mut changed = good.clone();
        changed.flip(place);
        assert_eq!(broken(&changed), [PARTS]);
        // A part that is not what its slot is for, and one that comes twice.
        let mut other = good.clone();
        other.flip(place - 8);
        assert_eq!(broken(&other), [FORMAT]);
        assert_eq!(broken(&sign(&kind, &[requirements, requirements])), [FORMAT]);
        // The hash of the part is there, and the part is not.
        let mut missing = good.clone();
        let start = missing.get(missing.command(LC_CODE_SIGNATURE) + 8) as usize;
        set(&mut missing, start + 12, CSSLOT_TICKETSLOT.0);
        assert_eq!(broken(&missing), [PARTS]);
    }

    #[test]
    fn what_is_in_another_file_is_not_checked() {
        let resources = (CSSLOT_RESOURCEDIR, 0, &b"a list of files"[..]);
        let mut sample = sign(&[(CS_HASHTYPE_SHA256, ADHOC)], &[resources]);
        let start = sample.get(sample.command(LC_CODE_SIGNATURE) + 8) as usize;
        set(&mut sample, start + 12, CSSLOT_TICKETSLOT.0);
        let report = check(&sample.0);
        assert_eq!((report.verdict(), report.not_checked[0].rule), (Verdict::NotChecked, PARTS));
    }

    #[test]
    fn who_signed_it_is_not_checked() {
        let report =
            check(&sign(&[(CS_HASHTYPE_SHA256, 0)], &[(CSSLOT_SIGNATURESLOT, CSMAGIC_BLOBWRAPPER, b"somebody")]).0);
        assert_eq!((report.verdict(), report.not_checked[0].rule), (Verdict::NotChecked, AUTHOR));
    }
}
