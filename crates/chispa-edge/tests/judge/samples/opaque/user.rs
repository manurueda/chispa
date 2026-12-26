use lib::{Bytes, Report, Source, adder, evens, odds, quiet, wait};
use std::future::Future;
use std::mem::size_of_val;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

struct Fixed;

impl Source for Fixed {
    fn items(&self) -> impl Iterator<Item = u8> {
        [1, 2].into_iter()
    }
}

fn finish<T>(future: impl Future<Output = T>) -> Option<T> {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(it) => Some(it),
        Poll::Pending => None,
    }
}

pub fn run() {
    let evens = evens(9);
    println!("{} {:?}", size_of_val(&evens), evens.clone().collect::<Vec<_>>());
    println!("{:?}", odds(4).collect::<Vec<_>>());
    println!("{:?} {}", finish(wait(4)), size_of_val(&wait(4)));
    println!("{}", adder(1)(2));
    let report = Report::new(&["One.", "two", "one"]);
    println!("{:?} {:?}", report.iter().collect::<Vec<_>>(), report.most());
    println!("{} {}", Bytes("abc").total(), Fixed.total());
    println!("{:?}", quiet());
}
