//! Macros that pass what they receive, as it is.

macro_rules! when {
    ($($item:item)*) => {
        $(
            #[cfg(not(windows))]
            $item
        )*
    };
}

macro_rules! both {
    ($($word:tt)*) => {
        when! { $($word)* }
    };
}

macro_rules! exported {
    ($item:item) => {
        #[macro_export]
        $item
    };
}

macro_rules! apply {
    ($name:ident, $a:expr) => {
        $name!($a)
    };
    ($name:ident: $($word:tt)*) => {
        $name! { $($word)* }
    };
}
