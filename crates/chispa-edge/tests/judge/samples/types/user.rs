use lib::{Handle, Kind, Pair, Speak, Tagged, drops, pet, secret};
use std::any::Any;
use std::collections::HashSet;
use std::mem::{needs_drop, size_of};

fn is_send<T: Send + Sync>() -> bool {
    true
}

pub fn run() {
    let handle = Handle::new(3);
    let boxed: Box<dyn Any> = Box::new(Handle::new(4));
    println!("{} {} {}", handle.total(), boxed.is::<Handle>(), is_send::<Handle>());
    drop(boxed);
    println!("{} drops", drops());
    println!("{} {} {}", size_of::<Handle>(), size_of::<Kind>(), size_of::<Tagged<u8>>());
    println!("{} {}", needs_drop::<Handle>(), needs_drop::<Pair>());
    let kinds = [Kind::Empty, Kind::Word("a".into()), Kind::Both(Pair::new(5))];
    println!("{kinds:?} {}", kinds[1] < kinds[2]);
    println!("{}", kinds.iter().cloned().collect::<HashSet<_>>().len());
    println!("{:?} {:?}", Tagged::<Vec<u8>>::default().clone(), Tagged::new('x').get());
    let speakers: [Box<dyn Speak>; 2] = [pet(3), Box::new(Pair::new(9))];
    speakers.iter().for_each(|it| println!("{}", it.speak()));
    println!("{}", secret(41));
}
