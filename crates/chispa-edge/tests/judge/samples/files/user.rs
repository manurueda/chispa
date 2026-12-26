use lib::quiet::label;
use lib::{Free, Late, Stamp, stamp};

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
    println!("{} {} {}", u32::from(Late(2)), u32::from(Stamp), Probe(Free).number());
    println!("{} {}", stamp(), label(" seven "));
}
