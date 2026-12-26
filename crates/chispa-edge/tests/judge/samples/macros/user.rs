use lib::{Free, One, Shown, Two, inside, moved, named, renamed, shown, tripled};

/// Its number is another one if somebody has written an `impl` for what is inside.
struct Probe<T>(T);

trait Found {
    fn number(self) -> u32;
}

impl<T: Into<u32>> Found for Probe<T> {
    fn number(self) -> u32 {
        self.0.into()
    }
}

trait Missing {
    fn number(&self) -> u32 {
        0
    }
}

impl<T> Missing for Probe<T> {}

pub fn run() {
    println!("{} {} {}", Shown(3), moved(4), tripled!(5));
    println!("{} {} {}", u32::from(One), u32::from(Two), Probe(Free).number());
    println!("{} {}", inside::moved(6u8), inside::moved('a'));
    println!("{} {}", named::name(1), renamed::name(1));
    println!("{}", renamed::length(" seven "));
    println!("{} {} {}", shown::half(8u8), shown::quarter(8), shown::letters());
}
