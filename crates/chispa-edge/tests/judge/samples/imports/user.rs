use lib::{Double, called, first, inside, len};

pub fn run() {
    println!("{} {}", called(1), called("a"));
    println!("{}", inside::called(1));
    println!("{} {}", inside::sized("abc"), inside::sized([1u8, 2].as_slice()));
    println!("{} {} {}", first(3), len("four"), 5u32.double());
}
