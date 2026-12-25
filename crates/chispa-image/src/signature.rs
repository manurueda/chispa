//! The signature: the hash of each page of the file, and of whatever was signed with them.
//!
//! The kernel reads it before it runs anything, and this follows
//! [`cs_validate_csblob`](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/bsd/kern/ubc_subr.c#L504).

use std::collections::HashMap;
use std::fmt::Display;

use object::BigEndian;
use object::macho::{self, CsHashType};
use object::read::macho::{CodeDirectory, CodeSignature, CodeSignatureBlob, LoadCommandVariant};
use sha2::{Digest, Sha256, Sha384};

use crate::image::{ENDIAN, Image};
use crate::report::{Report, broken};
use crate::rules::signature::{FORMAT, PRESENT};

pub(crate) struct Signature<'a> {
    /// Where it starts in the file.
    pub start: u64,
    /// The hashes that the kernel compares.
    pub hashes: CodeDirectory<'a>,
    /// The rest of its parts, by their slot.
    pub parts: HashMap<u32, &'a [u8]>,
}

/// The kinds of hash that the kernel knows, with their size in bytes. If a signature has several, it uses the
/// last of them.
const KINDS: [(CsHashType, u8); 4] = [
    (macho::CS_HASHTYPE_SHA1, 20),
    (macho::CS_HASHTYPE_SHA256_TRUNCATED, 20),
    (macho::CS_HASHTYPE_SHA256, 32),
    (macho::CS_HASHTYPE_SHA384, 48),
];

/// The kernel refuses these parts if they start with anything else.
const MAGICS: [(macho::CsSlot, u32); 6] = [
    (macho::CSSLOT_ENTITLEMENTS, macho::CSMAGIC_EMBEDDED_ENTITLEMENTS),
    (macho::CSSLOT_DER_ENTITLEMENTS, macho::CSMAGIC_EMBEDDED_DER_ENTITLEMENTS),
    (macho::CSSLOT_LAUNCH_CONSTRAINT_SELF, macho::CSMAGIC_EMBEDDED_LAUNCH_CONSTRAINT),
    (macho::CSSLOT_LAUNCH_CONSTRAINT_PARENT, macho::CSMAGIC_EMBEDDED_LAUNCH_CONSTRAINT),
    (macho::CSSLOT_LAUNCH_CONSTRAINT_RESPONSIBLE, macho::CSMAGIC_EMBEDDED_LAUNCH_CONSTRAINT),
    (macho::CSSLOT_LIBRARY_CONSTRAINT, macho::CSMAGIC_EMBEDDED_LAUNCH_CONSTRAINT),
];

impl<'a> Signature<'a> {
    /// Reads all but the hashes themselves. The report says why it could not.
    pub fn read(image: &Image<'a>) -> Result<Self, Report> {
        let command = image.commands.iter().find(|it| it.cmd() == macho::LC_CODE_SIGNATURE).map(|it| it.variant());
        let Some(Ok(LoadCommandVariant::LinkeditData(command))) = command else {
            return Err(broken(PRESENT, "it is not signed, and Apple silicon runs nothing without a signature"));
        };
        // After what it says that it has, there is only room.
        let place = command.data(ENDIAN, image.bytes).map_err(wrong)?;
        let length = CodeSignature::parse(place).map_err(wrong)?.header().length.get(BigEndian) as usize;
        let own = place.get(..length).ok_or_else(|| wrong("it is longer than its place"))?;
        let signature = CodeSignature::parse(own).map_err(wrong)?;
        let mut hashes: Vec<(usize, CodeDirectory)> = Vec::new();
        let mut parts = HashMap::new();
        for part in signature.blobs() {
            let part = part.map_err(wrong)?;
            let slot = part.slot();
            if slot == macho::CSSLOT_CODEDIRECTORY || slot.is_alternate_codedirectory() {
                let (rank, directory) = directory(&part)?;
                if hashes.iter().any(|it| it.0 == rank) {
                    return Err(wrong("it has two lists of hashes of the same kind"));
                }
                hashes.push((rank, directory));
            } else if MAGICS.iter().any(|it| it.0 == slot && it.1 != part.magic()) {
                return Err(wrong(format_args!("{slot:?} does not start as it should")));
            } else if parts.insert(slot.0, part.data()).is_some() {
                return Err(wrong(format_args!("it has {slot:?} twice")));
            }
        }
        let best = hashes.into_iter().max_by_key(|it| it.0).ok_or_else(|| wrong("it has no list of hashes"))?;
        Ok(Self { start: command.dataoff.get(ENDIAN).into(), hashes: best.1, parts })
    }

    pub fn page_size(&self) -> usize {
        1 << self.hashes.header().page_size
    }

    /// The hash of something, as this signature writes it. `None` if we do not compute hashes of that kind.
    pub fn hash(&self, content: &[u8]) -> Option<Vec<u8>> {
        match self.hashes.header().hash_type {
            macho::CS_HASHTYPE_SHA256 => Some(Sha256::digest(content).to_vec()),
            macho::CS_HASHTYPE_SHA256_TRUNCATED => Some(Sha256::digest(content)[..20].to_vec()),
            macho::CS_HASHTYPE_SHA384 => Some(Sha384::digest(content).to_vec()),
            _ => None,
        }
    }
}

/// One list of hashes, and how much the kernel prefers it.
fn directory<'a>(part: &CodeSignatureBlob<'a>) -> Result<(usize, CodeDirectory<'a>), Report> {
    let directory =
        part.code_directory().map_err(wrong)?.ok_or_else(|| wrong("a list of hashes does not start as one"))?;
    let header = directory.header();
    let Some(rank) = KINDS.iter().position(|it| *it == (header.hash_type, header.hash_size)) else {
        let message = format_args!("there is no {:?} of {} bytes", header.hash_type, header.hash_size);
        return Err(wrong(message));
    };
    if !matches!(header.page_size, 12 | 14) {
        return Err(wrong(format_args!(
            "its pages have 2^{} bytes, and the kernel wants 2^12 or 2^14",
            header.page_size
        )));
    }
    let size = u64::from(header.hash_size);
    let start = u64::from(header.hash_offset.get(BigEndian));
    let before = u64::from(header.n_special_slots.get(BigEndian)) * size;
    let after = u64::from(header.n_code_slots.get(BigEndian)) * size;
    if before > start || start + after > part.data().len() as u64 {
        return Err(wrong("the list of hashes is longer than its place"));
    }
    directory.ident().map_err(wrong)?;
    directory.team_id().map_err(wrong)?;
    Ok((rank, directory))
}

fn wrong(problem: impl Display) -> Report {
    broken(FORMAT, format_args!("the signature makes no sense: {problem}"))
}
