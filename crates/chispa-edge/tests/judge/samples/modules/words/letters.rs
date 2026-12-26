//! The last one.

const VOWELS: [char; 5] = ['a', 'e', 'i', 'o', 'u'];

pub fn count(word: &str) -> usize {
    word.chars().filter(|it| it.is_alphabetic()).count()
}

#[inline]
pub fn vowels(word: &str) -> usize {
    word.chars().filter(is_vowel).count()
}

fn is_vowel(it: &char) -> bool {
    VOWELS.contains(it)
}
