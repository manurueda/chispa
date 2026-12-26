//! Things that are more than what their signature says.

use std::collections::BTreeMap;
use std::future::Future;

pub fn evens(limit: u32) -> impl Iterator<Item = u32> + Clone {
    let step = stride();
    (0..limit).filter(is_even).map(move |it| it * step)
}

fn is_even(it: &u32) -> bool {
    it % 2 == 0
}

fn stride() -> u32 {
    3
}

macro_rules! given {
    ($($it:tt)*) => {
        $($it)*
    };
}

pub fn odds(limit: u32) -> given!(impl Iterator<Item = u32>) {
    (0..limit).map(|it| it * 2 + 1)
}

pub async fn wait(a: u32) -> u32 {
    let b = later(a).await;
    b + stride()
}

fn later(a: u32) -> impl Future<Output = u32> {
    let doubled = a * 2;
    async move { doubled + BONUS }
}

const BONUS: u32 = 1;

pub fn adder(a: u32) -> Box<dyn Fn(u32) -> u32> {
    let extra = stride();
    Box::new(move |b| a + b + extra)
}

pub struct Report {
    lines: BTreeMap<String, u32>,
}

impl Report {
    pub fn new(words: &[&str]) -> Self {
        let mut lines = BTreeMap::new();
        for word in words {
            *lines.entry(clean(word)).or_insert(0) += 1;
        }
        Self { lines }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, u32)> {
        self.lines.iter().map(|(name, count)| (name.as_str(), *count))
    }

    pub fn most(&self) -> Option<(&str, u32)> {
        self.iter().max_by_key(|it| it.1)
    }
}

fn clean(word: &str) -> String {
    word.trim_matches('.').to_lowercase()
}

pub trait Source {
    fn items(&self) -> impl Iterator<Item = u8>;

    fn total(&self) -> u32 {
        self.items().map(u32::from).sum()
    }
}

pub struct Bytes(pub &'static str);

impl Source for Bytes {
    fn items(&self) -> impl Iterator<Item = u8> {
        self.0.bytes().map(|it| it - BASE)
    }
}

const BASE: u8 = b'a';

struct Quiet;

impl std::fmt::Debug for Quiet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("quiet")
    }
}

pub fn quiet() -> impl std::fmt::Debug {
    Quiet
}
