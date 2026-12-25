//! What writes for others.

macro_rules! worth {
    ($($name:ident = $number:expr),*) => {
        $(impl From<$name> for u32 {
            #[inline]
            fn from(_: $name) -> u32 {
                $number
            }
        })*
    };
}

/// It mentions what nobody else does.
macro_rules! sized {
    ($name:ident) => {
        worth!($name = crate::quiet::bytes::<$name>() + crate::quiet::extra())
    };
}

/// Its patterns say `impl`, and it writes none by itself.
macro_rules! kind {
    ([impl]) => {
        1
    };
    ([fn]) => {
        2
    };
    ($($all:tt)*) => {
        $($all)*
    };
}
