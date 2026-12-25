//! Digests: many small files and one large one, with one thread and with all.

use std::hint::black_box;
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use blake3::hazmat::{ChainingValue, HasherExt, Mode, merge_subtrees_non_root, merge_subtrees_root};
use chispa_bench::random::Random;
use sha2::{Digest, Sha256};

use crate::case::{Cases, Run, timed};

const SMALL: usize = 4 << 10;
const LARGE: usize = 64 << 20;
/// What one thread takes at a time. A power of two, as the tree of BLAKE3 needs.
const PIECE: usize = 1 << 20;

/// Adds all of them, with one thread and with so many.
pub fn add(cases: &mut Cases, all: usize) {
    let mut random = Random::new(7);
    let bytes: Rc<Vec<u8>> = Rc::new((0..LARGE / 8).flat_map(|_| random.number().to_le_bytes()).collect());
    let small = |hash: fn(&[u8]), threads: usize| -> Result<Run, String> {
        let bytes = bytes.clone();
        Ok(Box::new(move |_| Ok(vec![time(|| each(&bytes[..1024 * SMALL], SMALL, threads, hash))?])))
    };
    let whole = bytes.clone();
    let with_all: Result<Run, String> = Ok(Box::new(move |_| Ok(vec![time(|| hash_together(&whole, all))?])));
    let large = |hash: fn(&[u8])| -> Result<Run, String> {
        let bytes = bytes.clone();
        Ok(Box::new(move |_| Ok(vec![time(|| hash(&bytes))?])))
    };
    cases.group(vec![
        (&["005.7 SHA-256 of 1,024 times 4 KB, one thread"], small(sha256, 1)),
        (&["005.7 SHA-256 of 1,024 times 4 KB, all threads"], small(sha256, all)),
        (&["005.7 BLAKE3 of 1,024 times 4 KB, one thread"], small(blake3_alone, 1)),
        (&["005.7 BLAKE3 of 1,024 times 4 KB, all threads"], small(blake3_alone, all)),
    ]);
    cases.group(vec![
        (&["005.7 SHA-256 of 64 MB, which cannot be divided"], large(sha256)),
        (&["005.7 BLAKE3 of 64 MB, one thread"], large(blake3_alone)),
        (&["005.7 BLAKE3 of 64 MB, all threads"], with_all),
    ]);
}

fn time(work: impl FnOnce()) -> Result<Duration, String> {
    timed(|| {
        work();
        Ok(())
    })
}

fn sha256(bytes: &[u8]) {
    black_box(Sha256::digest(bytes));
}

fn blake3_alone(bytes: &[u8]) {
    black_box(blake3::hash(bytes));
}

fn hash_together(bytes: &[u8], threads: usize) {
    black_box(blake3_together(bytes, threads));
}

/// Hashes each part of so many bytes by itself. The threads start inside, because somebody has to start them.
fn each(bytes: &[u8], part: usize, threads: usize, hash: fn(&[u8])) {
    let parts: Vec<&[u8]> = bytes.chunks(part).collect();
    if threads == 1 {
        return parts.iter().for_each(|part| hash(part));
    }
    thread::scope(|scope| {
        for mine in parts.chunks(parts.len().div_ceil(threads)) {
            scope.spawn(move || mine.iter().for_each(|part| hash(part)));
        }
    });
}

/// BLAKE3 with several threads. Its own way to do this brings rayon, which nothing else of ours needs.
/// The length has to be a power of two, and more than one piece.
fn blake3_together(bytes: &[u8], threads: usize) -> blake3::Hash {
    assert!(bytes.len().is_power_of_two() && bytes.len() > PIECE);
    let pieces: Vec<(usize, &[u8])> = bytes.chunks(PIECE).enumerate().collect();
    let mine = pieces.len().div_ceil(threads);
    let mut values: Vec<ChainingValue> = thread::scope(|scope| {
        let threads: Vec<_> = pieces
            .chunks(mine)
            .map(|mine| {
                scope.spawn(move || mine.iter().map(|(at, piece)| value(at * PIECE, piece)).collect::<Vec<_>>())
            })
            .collect();
        threads.into_iter().flat_map(|thread| thread.join().expect("hashing does not panic")).collect()
    });
    while values.len() > 2 {
        values = values.chunks(2).map(|two| merge_subtrees_non_root(&two[0], &two[1], Mode::Hash)).collect();
    }
    merge_subtrees_root(&values[0], &values[1], Mode::Hash)
}

fn value(at: usize, piece: &[u8]) -> ChainingValue {
    blake3::Hasher::new().set_input_offset(at as u64).update(piece).finalize_non_root()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn together_they_find_the_same_digest_as_one_alone() {
        let bytes: Vec<u8> = (0..8 * PIECE).map(|at| (at % 251) as u8).collect();
        for (length, threads) in [(2 * PIECE, 4), (4 * PIECE, 1), (8 * PIECE, 3)] {
            assert_eq!(blake3_together(&bytes[..length], threads), blake3::hash(&bytes[..length]));
        }
    }

    #[test]
    fn every_part_is_hashed_once_with_any_number_of_threads() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static HASHED: AtomicUsize = AtomicUsize::new(0);
        for threads in [1, 3, 64] {
            HASHED.store(0, Ordering::Relaxed);
            each(&[0; 1000], 10, threads, |part| {
                HASHED.fetch_add(part.len(), Ordering::Relaxed);
            });
            assert_eq!(HASHED.load(Ordering::Relaxed), 1000);
        }
    }
}
