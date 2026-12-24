//! What a call means can depend on what is imported.

use dep::ByRef;
use other::*;

mod other;

pub fn called<T>(t: T) -> &'static str {
    t.name()
}

pub fn first(a: u32) -> u32 {
    let b = local(a);
    b + 1
}

fn local(a: u32) -> u32 {
    a.wrapping_mul(7)
}

pub mod inside {
    use super::*;

    pub fn called<T>(t: T) -> &'static str {
        t.name()
    }

    pub fn sized<T: Size>(t: T) -> usize {
        t.size()
    }
}

pub fn len(text: &str) -> usize {
    text.size() + private::seven()
}

mod private {
    pub fn seven() -> usize {
        6 + ONE
    }

    const ONE: usize = 1;
}

pub trait Double {
    fn double(self) -> Self;
}

impl Double for u32 {
    fn double(self) -> u32 {
        let two = 2;
        self * two
    }
}
