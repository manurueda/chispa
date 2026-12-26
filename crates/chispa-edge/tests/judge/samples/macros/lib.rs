//! Macros that come out of other ones.

#[macro_use]
mod gates;

parts!();

when! {
    use std::fmt;

    macro_rules! offset {
        ($a:expr) => {
            $a + base()
        };
    }

    pub struct Shown(pub u32);

    impl fmt::Display for Shown {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "<{}>", offset!(self.0))
        }
    }
}

both! {
    macro_rules! name_of {
        ($thing:expr) => {
            $thing.name()
        };
    }

    macro_rules! worth {
        ($($name:ident = $number:expr),*) => {
            $(impl From<$name> for u32 {
                fn from(_: $name) -> u32 {
                    $number
                }
            })*
        };
    }
}

exported! {
    macro_rules! tripled {
        ($a:expr) => {
            $crate::triple($a)
        };
    }
}

pub(crate) use name_of as called;

pub struct One;
pub struct Two;
pub struct Free;

worth!(One = 1, Two = 2);

pub fn moved(a: u32) -> u32 {
    let b = offset!(a) * 2;
    b ^ 1
}

fn base() -> u32 {
    7
}

#[doc(hidden)]
pub fn triple(a: u32) -> u32 {
    a * 3
}

pub mod inside {
    pub fn moved<T: Into<u32>>(t: T) -> u32 {
        offset!(t.into())
    }

    fn base() -> u32 {
        spare() + 5
    }

    fn spare() -> u32 {
        6
    }
}

pub mod named {
    use dep::ByRef;

    pub fn name<T: Copy>(t: T) -> &'static str {
        name_of!(t)
    }
}

pub mod renamed {
    use dep::ByValue as _;

    pub fn name<T: Copy>(t: T) -> &'static str {
        crate::called!(t)
    }

    pub fn length(text: &str) -> usize {
        let text = text.trim();
        text.len() + spare()
    }

    fn spare() -> usize {
        8
    }
}
