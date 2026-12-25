//! And everybody sees this.

pub fn half<T: Into<u32>>(t: T) -> u32 {
    halved!(t.into())
}

pub fn quarter(a: u32) -> u32 {
    halved!(super::hidden::doubled(a)) / 4
}

pub fn letters() -> usize {
    word![macro_rules].len()
}

fn two() -> u32 {
    2
}
