//! Methods that come from a trait that nobody mentions.

use std::{fmt, io};

mod kinds;

macro_rules! area_of {
    ($thing:expr) => {
        $thing.area()
    };
}

pub(crate) use area_of as size_of;

pub mod one {
    use crate::kinds::Area;

    pub fn area<T>(t: T) -> u32 {
        t.area()
    }
}

pub mod two {
    use crate::kinds::Area as _;

    pub fn area<T>(t: T) -> u32 {
        crate::size_of!(t)
    }
}

pub mod three {
    use crate::kinds::again::*;

    pub fn area<T>(t: T) -> u32 {
        t.area() + unseen(t)
    }

    fn unseen<T>(t: T) -> u32 {
        t.five()
    }
}

pub mod four {
    use dep::*;

    pub fn name<T: Copy>(t: T) -> &'static str {
        t.name()
    }
}

pub mod five {
    use crate::kinds::more::*;
    use crate::kinds::rest::*;

    pub fn name<T: Copy>(t: T) -> &'static str {
        t.name()
    }
}

pub mod six {
    use crate::kinds::Few as _;

    pub struct Row<const N: usize>;

    impl Row<{ u8::COUNT }> {
        pub fn new() -> Self {
            Self
        }
    }

    impl<const N: usize> Row<N> {
        pub fn count(&self) -> usize {
            N
        }
    }
}

/// It can be written to in two ways.
#[derive(Default)]
pub struct Log(pub String);

impl fmt::Write for Log {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.0.push_str(text);
        Ok(())
    }
}

impl io::Write for Log {
    fn write(&mut self, text: &[u8]) -> io::Result<usize> {
        self.0.push('?');
        Ok(text.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub mod log {
    use std::fmt::Write;

    pub fn line<T: ToString>(log: &mut super::Log, t: T) {
        let _ = write!(log, "{}", t.to_string());
    }
}
