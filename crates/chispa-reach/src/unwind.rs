//! What the unwinder reads of each function.
//!
//! A panic runs the destructors of a function, or stops in it, by what is written in these sections, and no function
//! names them. So each of their records is a piece, and we add a link from the function to it.
//!
//! For Linux the records are those of DWARF, in `.eh_frame`. For macOS most are entries of `__compact_unwind`, and
//! those of the few functions for which that is not enough are in `__eh_frame`.

use crate::Reason;
use crate::pieces::{Link, To};

/// The size of an entry of `__compact_unwind`: a function, how long it is, how to unwind it, the function that decides,
/// and what that one reads.
const ENTRY: usize = 32;

/// How long a record is and what it is, in front of what it says.
const HEAD: usize = 8;

/// What a record says.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Frame<'a> {
    /// The function that it is about.
    pub function: Option<u32>,
    /// The record that has the rest of it, by its number.
    pub shared: Option<u32>,
    /// What it says besides which function it is about.
    pub bytes: &'a [u8],
    pub links: Vec<Link>,
}

/// Where each record of a section starts.
pub(crate) fn records(section: &str, bytes: &[u8]) -> Result<Vec<u64>, Reason> {
    if section == "__compact_unwind" {
        return Ok((0..bytes.len() / ENTRY).map(|it| (it * ENTRY) as u64).collect());
    }
    let (mut starts, mut at) = (Vec::new(), 0);
    while let Some(length) = word(bytes, at).filter(|it| *it != 0) {
        starts.push(at as u64);
        at = end(bytes, at, length)?;
    }
    Ok(starts)
}

/// What each record says, in their order. `links` has all those of the section, in order, and `near` says which piece
/// is that far from its start.
pub(crate) fn frames<'a>(
    section: &str,
    bytes: &'a [u8],
    links: &[Link],
    near: &dyn Fn(u64) -> Option<u32>,
) -> Result<Vec<Frame<'a>>, Reason> {
    let starts = records(section, bytes)?;
    let between = |start: usize, end: usize| {
        let place = |at: usize| links.partition_point(|it| it.at < at as u64);
        &links[place(start)..place(end)]
    };
    let one = |start: &u64| {
        let start = *start as usize;
        if section == "__compact_unwind" {
            return entry(&bytes[start..], between(start, start + ENTRY), start);
        }
        let end = end(bytes, start, word(bytes, start).unwrap_or_default())?;
        // How far back the record is that has the rest. If it is 0, this is one of those.
        let Some(back) = word(bytes, start + 4).filter(|it| *it != 0) else {
            return Ok(rest(bytes, start + HEAD, end, between(start, end)));
        };
        let shared = (start as u64 + 4).checked_sub(u64::from(back)).and_then(|it| starts.binary_search(&it).ok());
        let shared = shared.ok_or("what it says about unwinding is not there")?;
        about(bytes, start, end, between(start, end), near).map(|it| Frame { shared: u32::try_from(shared).ok(), ..it })
    };
    starts.iter().map(one).collect()
}

/// A record about a function, which is the first thing that it says.
fn about<'a>(
    bytes: &'a [u8],
    start: usize,
    end: usize,
    links: &[Link],
    near: &dyn Fn(u64) -> Option<u32>,
) -> Result<Frame<'a>, Reason> {
    let place = start + HEAD;
    let (function, size) = match links.iter().find(|it| it.at == place as u64) {
        Some(Link { to: To::Piece(piece), hole, .. }) => (*piece, usize::from(*hole)),
        Some(_) => return Err("it says how to unwind something that is not there".into()),
        None => {
            let distance = bytes.get(place..place + 8).and_then(|it| Some(u64::from_le_bytes(it.try_into().ok()?)));
            let piece = distance.and_then(|it| near(it.wrapping_add(place as u64)));
            (piece.ok_or("it says how to unwind something that is not there")?, 8)
        }
    };
    Ok(Frame { function: Some(function), ..rest(bytes, place + size, end, links) })
}

fn entry<'a>(bytes: &'a [u8], links: &[Link], start: usize) -> Result<Frame<'a>, Reason> {
    let function = links.iter().find(|it| it.at == start as u64).map(|it| it.to);
    let Some(To::Piece(function)) = function else {
        return Err("it says how to unwind something that is not there".into());
    };
    let links: Vec<_> = links.iter().map(|it| Link { at: it.at - start as u64, ..*it }).collect();
    Ok(Frame { function: Some(function), ..rest(bytes, 8, ENTRY, &links) })
}

/// What comes after some place of a record.
fn rest<'a>(bytes: &'a [u8], from: usize, end: usize, links: &[Link]) -> Frame<'a> {
    let after = links.iter().filter(|it| it.at >= from as u64).map(|it| Link { at: it.at - from as u64, ..*it });
    Frame { function: None, shared: None, bytes: bytes.get(from..end).unwrap_or_default(), links: after.collect() }
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// Where a record ends that says how long it is.
fn end(bytes: &[u8], start: usize, length: u32) -> Result<usize, Reason> {
    let end = start.checked_add(4).and_then(|it| it.checked_add(length as usize));
    // The largest number means that the length is written in another way, which no compiler of ours uses.
    end.filter(|it| *it <= bytes.len()).ok_or_else(|| "what it says about unwinding is cut short".into())
}
