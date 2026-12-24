//! A number for a text, which can be worked out while compiling too.

/// Two texts have the same number once in 2^64 times, or almost.
pub const fn hash(seed: u64, text: &[u8]) -> u64 {
    let (words, rest) = text.as_chunks::<8>();
    let mut state = mix(seed ^ (text.len() as u64) << 32 ^ 0xa076_1d64_78bd_642f);
    let mut at = 0;
    while at < words.len() {
        state = mix(state ^ u64::from_le_bytes(words[at]));
        at += 1;
    }
    let mut last = 0;
    at = 0;
    while at < rest.len() {
        last = last << 8 | rest[at] as u64;
        at += 1;
    }
    mix(state ^ last)
}

/// Makes every bit of a number depend on all the others.
pub const fn mix(number: u64) -> u64 {
    let wide = (number ^ 0xe703_7ed1_a0b4_28db) as u128 * 0x8ebc_6af0_9c88_c6e3;
    wide as u64 ^ (wide >> 64) as u64
}
