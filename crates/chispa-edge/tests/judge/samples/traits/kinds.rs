//! Traits for the rest of the crate.

pub(crate) trait Area {
    fn area(&self) -> u32 {
        1
    }
}

pub(crate) trait Cost {
    fn area(&self) -> u32 {
        self.rate() * 2
    }

    fn rate(&self) -> u32 {
        rate()
    }
}

impl<T> Area for T {}
impl<T> Cost for T {}

pub(crate) trait Few {
    const COUNT: usize = 1;
}

pub(crate) trait Many {
    const COUNT: usize = 2;
}

impl<T> Few for T {}
impl<T> Many for T {}

fn rate() -> u32 {
    3
}

macro_rules! numbers {
    ($($name:ident = $number:expr),*) => {
        $(fn $name(&self) -> u32 {
            $number
        })*
    };
}

pub(crate) trait Numbers {
    numbers!(five = 5, six = 6);
}

impl<T> Numbers for T {}

pub(crate) mod more {
    pub(crate) use dep::*;
}

pub(crate) mod rest {
    pub(crate) const REST: u32 = 1;
}

pub(crate) mod again {
    pub(crate) use super::Cost;
    pub(crate) use super::Numbers;
}
