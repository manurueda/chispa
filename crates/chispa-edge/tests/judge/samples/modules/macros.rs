//! Macros for the rest of the crate.

macro_rules! pick {
    ($items:expr, $at:expr) => {
        $items.get($at + $crate::macros::offset())
    };
}

macro_rules! numbered {
    ($($name:ident = $number:expr),*) => {
        $(
            pub struct $name;

            impl From<$name> for u32 {
                fn from(_: $name) -> u32 {
                    $number
                }
            }
        )*
    };
}

pub(crate) fn offset() -> usize {
    0
}

macro_rules! unused {
    () => {
        offset()
    };
}

pub(crate) fn check() -> usize {
    unused!()
}
