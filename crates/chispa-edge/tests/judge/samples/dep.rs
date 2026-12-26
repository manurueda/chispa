//! A crate that the samples can use.

/// Two traits for the same method. Which one a call means depends on what is imported.
pub trait ByRef {
    fn name(&self) -> &'static str {
        "by reference"
    }
}

impl<T> ByRef for T {}

pub trait ByValue: Sized {
    fn name(self) -> &'static str {
        "by value"
    }
}

impl<T> ByValue for T {}

pub fn twice(a: u32) -> u32 {
    a * 2
}

pub fn other() -> &'static str {
    "other"
}

pub mod more {
    pub fn thrice(a: u32) -> u32 {
        a * 3
    }
}
