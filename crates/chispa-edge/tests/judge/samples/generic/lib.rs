//! Code that others compile again for each type.

use std::fmt::Debug;

const STEP: u32 = 3;
const LIMIT: u32 = 8;

pub fn scaled<T: Into<u32>>(t: T) -> u32 {
    helper(t.into()) + STEP
}

fn helper(a: u32) -> u32 {
    let b = a * 2;
    inner(b) + 1
}

fn inner(a: u32) -> u32 {
    a ^ 5
}

pub struct Stack<T, const N: usize> {
    items: Vec<T>,
    limit: Limit,
}

struct Limit {
    max: u16,
    hits: u8,
}

impl Limit {
    fn new(max: usize) -> Self {
        Self { max: max as u16, hits: 0 }
    }

    fn is_over(&self, len: usize) -> bool {
        len > usize::from(self.max)
    }
}

impl<T: Debug, const N: usize> Stack<T, N> {
    pub fn new() -> Self {
        Self { items: Vec::new(), limit: Limit::new(N) }
    }

    pub fn push(&mut self, item: T) -> bool {
        let is_over = self.limit.is_over(self.items.len() + 1);
        if is_over { self.limit.hits += 1 } else { self.items.push(item) }
        !is_over
    }

    pub fn show(&self) -> String {
        format!("{} and {} more", describe(&self.items), self.limit.hits)
    }
}

fn describe<T: Debug>(items: &[T]) -> String {
    format!("{items:?}{}", suffix(items.len()))
}

fn suffix(len: usize) -> &'static str {
    if len > 1 { " many" } else { " few" }
}

pub trait Shape {
    const SIDES: u32;

    fn area(&self) -> u32;

    fn report(&self) -> String {
        format!("{} sides, {}", Self::SIDES, rounded(self.area()))
    }
}

pub struct Square(pub u32);

impl Shape for Square {
    const SIDES: u32 = 4;

    fn area(&self) -> u32 {
        let side = self.0;
        side * side
    }
}

fn rounded(a: u32) -> u32 {
    a / 10 * 10
}

#[inline]
pub fn quick(a: u32) -> u32 {
    rounded(a) + 1
}

pub fn each(f: impl Fn(u32) -> u32) -> u32 {
    (0..STEP).map(f).sum::<u32>() + padding(0) as u32
}

fn padding(a: u8) -> u8 {
    a
}

pub fn plain(a: u32) -> u32 {
    let b = rounded(a);
    if b > LIMIT { b - 1 } else { inner(b) }
}

pub fn words(text: &str) -> usize {
    let mut found = Vec::new();
    for word in text.split(' ') {
        found.push(word.len() as u32);
    }
    found.iter().filter(|it| **it > 1).count()
}
