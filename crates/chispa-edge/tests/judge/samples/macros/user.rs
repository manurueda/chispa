use lib::{One, Shown, Two, inside, moved, named, renamed, tripled};

pub fn run() {
    println!("{} {} {}", Shown(3), moved(4), tripled!(5));
    println!("{} {}", u32::from(One), u32::from(Two));
    println!("{} {}", inside::moved(6u8), inside::moved('a'));
    println!("{} {}", named::name(1), renamed::name(1));
    println!("{}", renamed::length(" seven "));
}
