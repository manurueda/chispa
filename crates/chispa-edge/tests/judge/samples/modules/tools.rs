//! Everything here is for others, through `pub use`.

use crate::macros::check;
use crate::mark;

pub(crate) const TWO: usize = 2;

pub fn join<T: AsRef<str>>(parts: &[T]) -> String {
    let mut text = String::new();
    for part in parts {
        text.push_str(part.as_ref());
        text.push(mark());
    }
    trim(text)
}

fn trim(text: String) -> String {
    let end = text.trim_end_matches(mark()).len();
    text[..end].to_owned()
}

pub mod extra {
    use super::TWO;

    pub fn pair<T: Copy>(t: T) -> [T; TWO] {
        [t; TWO]
    }

    pub fn checked() -> usize {
        super::check() + 1
    }
}

mod locked {
    #[derive(Debug, Default)]
    pub struct Key(pub(super) u8);

    impl Key {
        pub fn turn(&self) -> u8 {
            self.0.wrapping_add(turns())
        }
    }

    fn turns() -> u8 {
        4
    }

    pub fn nobody() -> u8 {
        5
    }
}

pub use locked::Key;

pub fn key(a: u8) -> Key {
    Key(a + locked::nobody())
}
