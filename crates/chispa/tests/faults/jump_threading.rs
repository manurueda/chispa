//! Correct and safe code that LLVM 23 compiles wrongly: https://github.com/rust-lang/rust/issues/165528
//!
//! The point walks from `y 6` to `y 4`. `DFAJumpThreading` loses the second of its two steps, so it stays where it was,
//! or the program dies.

use std::cmp::Ordering;

#[derive(Clone, Copy)]
enum Step {
    DecX(usize),
    DecY(usize),
    IncX(usize),
    IncY(usize),
}

impl Step {
    fn apply(self, s: &mut State, d: i64) {
        match self {
            Step::DecX(i) => s.x[i] -= d,
            Step::IncX(i) => s.x[i] += d,
            Step::DecY(i) => s.y[i] -= d,
            Step::IncY(i) => s.y[i] += d,
        }
    }

    fn sign(self) -> i64 {
        match self {
            Step::DecX(_) | Step::IncY(_) => -1,
            Step::DecY(_) | Step::IncX(_) => 1,
        }
    }
}

struct State {
    x: [i64; 1],
    y: [i64; 1],
}

fn pick(s: &mut State) -> Option<(i64, Step)> {
    let mut out = None;
    let cur = s.x[0] - s.y[0];
    let first = match s.x[0].cmp(&4) {
        Ordering::Greater => Some(Step::DecX(0)),
        Ordering::Less => Some(Step::IncX(0)),
        Ordering::Equal => None,
    };
    let second = match s.y[0].cmp(&0) {
        Ordering::Greater => Some(Step::DecY(0)),
        Ordering::Less => Some(Step::IncY(0)),
        Ordering::Equal => None,
    };
    for step in [first, second].into_iter().flatten() {
        if step.sign() < 0 && cur < -2 {
            continue;
        }
        step.apply(s, 1);
        let after = s.y[0] - s.x[0];
        step.apply(s, -1);
        out = Some((after, step));
    }
    out
}

fn run(s: &mut State) {
    while s.y[0] > s.x[0] {
        let Some((_, step)) = pick(s) else { break };
        step.apply(s, 1);
    }
}

fn main() {
    let mut s = State { x: [4], y: [6] };
    run(&mut s);
    println!("x {:?} y {:?}", s.x, s.y);
}
