//! Names that travel through modules and macros.

#[macro_use]
mod macros;
mod tools;
pub mod words;

pub use tools::*;
pub use words::letters::{self, count as letters_in};

pub(crate) fn mark() -> char {
    '!'
}

#[macro_export]
macro_rules! shout {
    ($text:expr) => {
        $crate::loud($crate::ended!($text))
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! ended {
    ($text:expr) => {
        format!("{}{}", $text, $crate::end())
    };
}

#[doc(hidden)]
pub fn loud(text: String) -> String {
    text.to_uppercase()
}

#[doc(hidden)]
pub fn end() -> char {
    mark()
}

pub fn second<T>(items: &[T]) -> Option<&T> {
    pick!(items, 1)
}

numbered!(One = 1, Two = 2);
