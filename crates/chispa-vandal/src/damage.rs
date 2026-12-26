//! What can happen to a file.

use crate::dice::Dice;

/// No version is this much longer than its sample, however often something is repeated in it.
const LONGER: usize = 256 << 10;

/// One of the samples, damaged in a few places. The same case is always the same.
pub fn damaged(samples: &[&[u8]], case: u64) -> Vec<u8> {
    let mut dice = Dice(case.wrapping_mul(0x1_0000_0001));
    let mut file = dice.pick(samples).to_vec();
    let longest = file.len() + LONGER;
    for _ in 0..=dice.roll(3) {
        damage(&mut file, dice.pick(samples), &mut dice);
        file.truncate(longest);
    }
    file
}

fn damage(file: &mut Vec<u8>, other: &[u8], dice: &mut Dice) {
    let place = place(file, dice);
    // The end of a piece that starts there, and most pieces are short.
    let end = (place + (1 << dice.roll(7))).min(file.len());
    match dice.roll(16) {
        // Somebody was killed while they wrote it.
        0 => file.truncate(place),
        1 => drop(file.drain(place..end)),
        2 => {
            let piece = file[place..end].repeat(1 << dice.roll(12));
            file.splice(place..place, piece);
        }
        // Two of them were written at the same time.
        3 => {
            file.truncate(place);
            file.extend(&other[dice.roll(other.len() + 1)..]);
        }
        4 => _ = file.splice(place..place, dice.pick(ODD).iter().copied()),
        5..8 => change_text_number(file, place, dice),
        8..12 => change_number(file, place, dice),
        _ if place < file.len() => file[place] ^= 1 << dice.roll(8),
        _ => {}
    }
}

/// What means something in one kind of text or another.
const ODD: &[&[u8]] = &[
    b"\0",
    b"\n",
    b"\r\n",
    b"\\",
    b"\"",
    b"'",
    b" ",
    b":",
    b"=",
    b"[",
    b"{",
    b"/",
    b"..",
    b"/../",
    b"~",
    b"#",
    b"%",
    b"\xff",
    b"\xc3",
    b"\xe2\x80\xae",
    b"\x1b[",
    b"null",
    b"-",
];

/// Somewhere in a file, most often near its beginning and where there is something: most of a program is zeros that
/// nobody reads.
fn place(file: &[u8], dice: &mut Dice) -> usize {
    let near = *dice.pick(&[&64, &1024, &usize::MAX, &usize::MAX]);
    let is_something = |it: &usize| file[*it..].iter().take(8).any(|it| *it != 0);
    let mut anywhere = || dice.roll(file.len().saturating_add(1).min(near));
    let first = anywhere();
    if is_something(&first) { first } else { (0..8).map(|_| anywhere()).find(is_something).unwrap_or(first) }
}

/// Changes a number as programs write it. Those that say how much there is of something are the interesting ones.
fn change_number(file: &mut [u8], place: usize, dice: &mut Dice) {
    let size = *dice.pick(&[&1, &2, &4, &8]);
    // They usually start where their size says.
    let place = if dice.roll(4) == 0 { place } else { place - place % size };
    let end = (place + size).min(file.len());
    let value = match dice.roll(6) {
        0 => dice.number(),
        1 => u64::MAX,
        2 => 1 << dice.roll(64),
        3 => (1 << dice.roll(64)) - 1,
        4 => (file.len() as u64 + dice.roll(3) as u64).wrapping_sub(1),
        _ => 0,
    };
    let bytes = if dice.roll(2) == 0 { value.to_le_bytes() } else { (value << (64 - 8 * size)).to_be_bytes() };
    file[place..end].copy_from_slice(&bytes[..end - place]);
}

/// Changes a number that people could read: the one that is there, or the next one.
fn change_text_number(file: &mut Vec<u8>, place: usize, dice: &mut Dice) {
    let is_digit = |it: &u8| it.is_ascii_digit();
    let Some(digit) = file[place..].iter().position(is_digit).map(|it| place + it) else { return };
    let start = file[..digit].iter().rposition(|it| !is_digit(it)).map_or(0, |it| it + 1);
    let end = file[digit..].iter().position(|it| !is_digit(it)).map_or(file.len(), |it| digit + it);
    let other = dice.pick(&[
        "",
        "0",
        "-1",
        "2.5",
        "4294967295",
        "9223372036854775807",
        "18446744073709551615",
        "99999999999999999999999999999999999999999",
    ]);
    file.splice(start..end, other.bytes());
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    const SAMPLES: [&[u8]; 3] = [b"{\"size\":12,\"names\":[\"a\",\"b\"]}\n", b"\x07\0\0\0\0\0\0\0name", b""];

    #[test]
    fn a_case_is_always_the_same() {
        let all = || (0..1000).map(|it| damaged(&SAMPLES, it)).collect::<Vec<_>>();
        assert_eq!(all(), all());
        assert!(all().iter().all(|it| it.len() <= SAMPLES[0].len() + LONGER));
        let different: BTreeSet<_> = all().into_iter().collect();
        assert!(different.len() > 500, "{}", different.len());
    }

    #[test]
    fn every_kind_of_damage_happens() {
        let all: Vec<_> = (0..5000).map(|it| damaged(&SAMPLES[..2], it)).collect();
        for piece in [
            &b"\"size\":18446744073709551615,"[..],
            b"\xff\xff\xff\xff\xff\xff\xff\xffname",
            b"\0\0\0names\":",
            b"[[[[",
            b"\"b\"]}\n\"]}\n",
            b"\"a\0\"",
        ] {
            let has = |it: &&Vec<u8>| it.windows(piece.len()).any(|it| it == piece);
            assert!(all.iter().any(|it| has(&it)), "{}", piece.escape_ascii());
        }
        assert!(all.iter().any(|it| it.len() < 5) && all.iter().any(|it| it.len() > 10_000));
    }
}
