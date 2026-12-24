//! Types with private parts.

use std::fmt;
use std::sync::atomic::{AtomicU32, Ordering};

static DROPS: AtomicU32 = AtomicU32::new(0);

pub fn drops() -> u32 {
    DROPS.load(Ordering::Relaxed)
}

/// Who drops it compiles how to drop what it has.
pub struct Handle {
    token: Token,
    count: Count,
}

struct Token(u8);

impl Drop for Token {
    fn drop(&mut self) {
        DROPS.fetch_add(u32::from(self.0), Ordering::Relaxed);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Count {
    used: u16,
    free: u16,
}

const SPARE: u16 = 9;

impl Handle {
    pub fn new(a: u8) -> Self {
        Self { token: Token(a), count: Count { used: u16::from(a), free: SPARE } }
    }

    pub fn total(&self) -> u32 {
        u32::from(self.count.used) + u32::from(self.count.free) + u32::from(self.token.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Empty,
    Word(String),
    Both(Pair),
}

type Half = u16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Pair {
    pub left: u8,
    right: Half,
}

impl Pair {
    pub fn new(left: u8) -> Self {
        Self { left, right: Half::from(left) * 2 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Tagged<T> {
    value: T,
    tag: Tag,
}

#[derive(Clone, Debug)]
enum Tag {
    None,
    Some(u8),
}

impl Default for Tag {
    fn default() -> Self {
        Tag::Some(7)
    }
}

impl<T> Tagged<T> {
    pub fn new(value: T) -> Self {
        Self { value, tag: Tag::None }
    }

    pub fn get(&self) -> &T {
        &self.value
    }
}

struct Hidden {
    secret: u64,
}

impl Hidden {
    fn peek(&self) -> u64 {
        self.secret
    }
}

impl fmt::Display for Hidden {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<{}>", self.peek())
    }
}

pub fn secret(a: u64) -> String {
    let hidden = Hidden { secret: a + 1 };
    hidden.to_string()
}

pub trait Speak {
    fn speak(&self) -> String;
}

#[derive(Clone)]
struct Dog {
    age: u8,
}

impl Speak for Dog {
    fn speak(&self) -> String {
        format!("woof {}", self.age)
    }
}

pub fn pet(age: u8) -> Box<dyn Speak> {
    let dog = Dog { age };
    Box::new(dog.clone())
}

impl Speak for Pair {
    fn speak(&self) -> String {
        format!("{} and {}", self.left, self.right)
    }
}
