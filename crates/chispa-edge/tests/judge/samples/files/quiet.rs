//! And these write nothing for others.

pub(crate) fn bytes<T>() -> u32 {
    std::mem::size_of::<T>() as u32 * STEP
}

const STEP: u32 = 2;

pub(crate) fn extra() -> u32 {
    let one = 1;
    one + 5
}

pub fn label(text: &str) -> String {
    let text = text.trim();
    format!("<{text}{}>", mark())
}

fn mark() -> char {
    let _ = kind!([fn]);
    '!'
}
