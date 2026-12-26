use lib::{Shape, Square, Stack, each, plain, quick, scaled, words};

struct Triangle;

impl Shape for Triangle {
    const SIDES: u32 = 3;

    fn area(&self) -> u32 {
        27
    }
}

pub fn run() {
    println!("{} {}", scaled(4u8), scaled(300u16));
    let mut stack = Stack::<_, 2>::new();
    println!("{} {} {}", stack.push('a'), stack.push('b'), stack.push('c'));
    println!("{}", stack.show());
    println!("{} / {}", Square(7).report(), Triangle.report());
    println!("{} {} {}", quick(59), each(|it| it * it), plain(48));
    let mut numbers = vec![1u32];
    numbers.push(words("a word or two") as u32);
    println!("{numbers:?}");
}
