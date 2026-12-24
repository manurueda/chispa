//! Values that others know when they compile.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

pub const WIDTH: usize = HALF * 2;
const HALF: usize = 3;

pub const GREETING: &str = "hello";
pub static NAMES: [&str; COUNT] = ["one", "two"];
const COUNT: usize = 2;

static CALLS: AtomicUsize = AtomicUsize::new(START);
const START: usize = 10;

pub const fn area(a: usize) -> usize {
    square(a) + EXTRA
}

const fn square(a: usize) -> usize {
    a * a
}

const EXTRA: usize = 1;

pub fn call() -> usize {
    CALLS.fetch_add(step(), Relaxed)
}

fn step() -> usize {
    let one = 1;
    one + 1
}

#[inline]
pub fn calls() -> usize {
    CALLS.load(Relaxed) + offset()
}

fn offset() -> usize {
    100
}

pub struct Table {
    pub rows: [u8; HALF],
}

impl Table {
    pub const EMPTY: Table = Table { rows: [FILL; HALF] };
    const LIMIT: u8 = 9;

    pub fn add(&mut self, a: u8) {
        for row in &mut self.rows {
            *row = (*row + a).min(Self::LIMIT);
        }
    }

    pub fn total(&self) -> u32 {
        self.rows.iter().map(|it| u32::from(*it)).sum()
    }
}

const FILL: u8 = 1;

pub const ACTIONS: [fn(u32) -> u32; 2] = [double, half];

fn double(a: u32) -> u32 {
    a * 2
}

fn half(a: u32) -> u32 {
    a / 2
}

#[repr(u8)]
#[derive(Clone, Copy)]
pub enum Level {
    Low = LOW,
    High = LOW + 5,
}

const LOW: u8 = 2;

pub static mut RAW: u32 = 5;

#[unsafe(no_mangle)]
pub extern "C" fn chispa_sample_total(a: u32) -> u32 {
    let extra = 7;
    a + extra
}
