use lib::words::{Words, longest};
use lib::*;

pub fn run() {
    println!("{}", shout!("hey"));
    println!("{:?} {:?}", second(&[1, 2, 3]), second::<u8>(&[]));
    println!("{} {}", u32::from(One), u32::from(Two));
    println!("{}", join(&["a", "b"]));
    println!("{:?} {}", extra::pair('z'), extra::checked());
    let key = key(1);
    println!("{key:?} {} {:?}", key.turn(), Key::default());
    println!("{} {}", "one or two".words(), longest("one three two"));
    println!("{} {}", letters_in("a1b"), letters::vowels("education"));
}
