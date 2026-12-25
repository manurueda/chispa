//! Edits without any order. As long as a group has the same key, its tests have to say the same.
//!
//! What they say comes from the program itself, which runs on this machine. So it can judge what we read in the files
//! of another one, with `CHISPA_REACH_TARGET`.

use std::collections::HashMap;
use std::ops::Range;

use chispa_vandal::{Dice, is_usual, seed};

use crate::kit::{Desk, said};

/// Each function is reached in another way: by its name, by a pointer, through a table, as a method of nobody knows
/// whom. Each one is in a line, so that two of them can change places.
const PROGRAM: &str = r##"#![allow(warnings)]
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::fmt::{self, Debug, Display};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
fn f0(a: u32) -> u32 { a + 1 }
fn f1(a: u32) -> u32 { a * 2 }
fn f2(a: u32) -> u32 { f0(a) + 3 }
fn f3(a: u32) -> u32 { if a > 4 { f1(a) } else { f2(a) } }
fn f4(a: u32) -> u32 { (0..a).map(|it| it * 3 + 1).sum() }
fn f5(a: u32) -> u32 { if a == 0 { 5 } else { f6(a - 1) + 1 } }
fn f6(a: u32) -> u32 { if a == 0 { 7 } else { f5(a - 1) + 2 } }
#[inline(always)] fn f7(a: u32) -> u32 { a ^ 9 }
#[inline(never)] fn f8(a: u32) -> u32 { TABLE[(a % 4) as usize] }
const fn f9(a: u32) -> u32 { a + 100 }
static TABLE: [u32; 4] = [10, 20, 30, 40];
static OPS: [fn(u32) -> u32; 3] = [f0, f1, f2];
static NAMES: &[&str] = &["one", "two", "three"];
static NESTED: &[(&str, fn(u32) -> u32, &[u32])] = &[("a", f3, &[1, 2]), ("b", f4, &[3, 4])];
static SHAPES: &[&(dyn Shape + Sync)] = &[&Square(2), &Circle(3)];
static LAZY: LazyLock<u32> = LazyLock::new(|| f0(50));
static ONCE: OnceLock<String> = OnceLock::new();
static FLOATS: [f64; 3] = [1.5, 2.5, 3.5];
static COUNT: AtomicU32 = AtomicU32::new(11);
static WORDS: Mutex<Vec<u32>> = Mutex::new(Vec::new());
const MADE: u32 = f9(1);
const WIDE: [u8; 40] = [3; 40];
static TEXT: &str = "some text that is long";
static BYTES: &[u8] = b"bytes";
static BIG: u128 = 340_000_000_000_000_000_000;
thread_local!(static OURS: Cell<u32> = const { Cell::new(6) });
thread_local!(static LATE: RefCell<Vec<u32>> = RefCell::new(vec![f1(8)]));
trait Shape { fn area(&self) -> u32; fn name(&self) -> String { format!("shape {}", self.area() + 1) } }
struct Square(u32);
struct Circle(u32);
impl Shape for Square { fn area(&self) -> u32 { self.0 * self.0 } }
impl Shape for Circle { fn area(&self) -> u32 { self.0 * self.0 * 3 } fn name(&self) -> String { "circle".into() } }
trait Sides { const SIDES: u32; fn sides() -> u32 { Self::SIDES + 1 } }
impl Sides for Square { const SIDES: u32 = 4; }
impl Sides for Circle { const SIDES: u32 = 0; fn sides() -> u32 { 77 } }
#[derive(Debug, Clone, PartialEq, PartialOrd)] enum Kind { Small, Middle(u32), Large { wide: u32, high: u32 }, Named(String) }
fn kind(a: u32) -> Kind { match a { 0 => Kind::Small, 1 => Kind::Middle(8), 2 => Kind::Large { wide: 5, high: 6 }, 3 => Kind::Named("three".into()), _ => Kind::Middle(a) } }
fn jump(a: u32) -> u32 { match a { 0 => 12, 1 => 99, 2 => 5, 3 => 61, 4 => 8, 5 => 17, 6 => 71, 7 => 2, _ => 1 } }
fn word(a: u32) -> &'static str { match a { 0 => "zero", 1 => "uno", 2 => "due", 3 => "tre", _ => "many" } }
struct Bye(Arc<Mutex<Vec<u32>>>);
impl Drop for Bye { fn drop(&mut self) { self.0.lock().unwrap().push(f0(33)); } }
struct Shown(u32);
impl Display for Shown { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, "<{}>", f1(self.0)) } }
fn shown<T: Display>(it: T) -> String { format!("[{it}]") }
fn largest<T: PartialOrd + Copy>(all: &[T]) -> T { let mut it = all[0]; for other in all { if *other > it { it = *other } } it }
fn boxed(a: u32) -> Box<dyn Fn(u32) -> u32> { if a > 1 { Box::new(move |it| it + a) } else { Box::new(|it| f7(it)) } }
fn adder(a: u32) -> impl Fn(u32) -> u32 { move |it| it + a + 2 }
fn apply(it: fn(u32) -> u32, a: u32) -> u32 { it(a) + 1 }
fn through(it: &dyn Any) -> u32 { if let Some(it) = it.downcast_ref::<u32>() { *it + 4 } else if it.is::<String>() { 8 } else { 9 } }
extern "C" fn callback(a: u32) -> u32 { a + 44 }
fn calls_back(it: extern "C" fn(u32) -> u32) -> u32 { it(6) }
macro_rules! sum { ($($it:expr),*) => { 0 $(+ $it)* + 1 } }
fn summed() -> u32 { sum!(1, 2, 3) }
fn floats(a: f64) -> f64 { a * 1.25 + FLOATS[1] }
struct Tree { left: Option<Box<Tree>>, value: u32 }
impl Tree { fn sum(&self) -> u32 { self.value + self.left.as_ref().map_or(2, |it| it.sum()) } }
impl std::ops::Add for Square { type Output = Square; fn add(self, other: Square) -> Square { Square(self.0 + other.0 + 1) } }
struct Counter(u32);
impl Iterator for Counter { type Item = u32; fn next(&mut self) -> Option<u32> { self.0 += 1; (self.0 < 6).then_some(self.0 * 2) } }
fn parsed(it: &str) -> Result<u32, String> { it.parse::<u32>().map_err(|it| format!("bad: {it}")) }
fn fails(a: u32) -> u32 { if a > 3 { panic!("too many: {a}") } a }
mod inner { pub fn f0(a: u32) -> u32 { a + 1000 } pub static TABLE: [u32; 2] = [5, 6]; pub mod deep { pub fn it() -> u32 { super::f0(1) + super::TABLE[1] } } }
fn show(it: impl Debug) { println!("{it:?}"); }
#[test] fn calls() { show((f0(1), f1(2))); }
#[test] fn calls_what_calls() { show(f2(3)); }
#[test] fn chooses() { show((f3(3), f3(9))); }
#[test] fn goes_round() { show(f4(4)); }
#[test] fn calls_in_circles() { show((f5(3), f6(4))); }
#[test] fn is_inside() { show(f7(5)); }
#[test] fn reads_a_table() { show(f8(6)); }
#[test] fn has_a_constant() { show(MADE); }
#[test] fn calls_a_table() { show(OPS.iter().map(|it| it(4)).collect::<Vec<_>>()); }
#[test] fn reads_names() { show(NAMES); }
#[test] fn reads_what_data_leads_to() { show(NESTED.iter().map(|it| (it.0, it.1(it.2[1]))).collect::<Vec<_>>()); }
#[test] fn calls_what_data_leads_to() { show(SHAPES.iter().map(|it| (it.area(), it.name())).collect::<Vec<_>>()); }
#[test] fn is_lazy() { show(*LAZY); }
#[test] fn is_there_once() { show(ONCE.get_or_init(|| word(2).to_uppercase())); }
#[test] fn has_floats() { show(floats(2.0)); }
#[test] fn counts() { show(COUNT.load(Relaxed)); }
#[test] fn pushes() { WORDS.lock().unwrap().push(f0(2)); show(WORDS.lock().unwrap().contains(&3)); }
#[test] fn pushes_too() { WORDS.lock().unwrap().push(f1(2)); show(WORDS.lock().unwrap().contains(&4)); }
#[test] fn has_a_wide_constant() { show(WIDE.iter().map(|it| *it as u32).sum::<u32>()); }
#[test] fn reads_text() { show((TEXT, BYTES, BIG)); }
#[test] fn has_its_own() { show((OURS.get(), LATE.with_borrow(|it| it.clone()))); }
#[test] fn has_shapes() { show((Square(3).area(), Circle(4).name())); }
#[test] fn has_sides() { show((Square::sides(), Circle::sides(), Circle::SIDES)); }
#[test] fn has_kinds() { show((0..5).map(kind).collect::<Vec<_>>()); }
#[test] fn compares_kinds() { show((0..4).map(|it| kind(it) < kind(it + 1)).collect::<Vec<_>>()); }
#[test] fn jumps() { show((0..9).map(jump).collect::<Vec<_>>()); }
#[test] fn has_words() { show((0..5).map(word).collect::<Vec<_>>()); }
#[test] fn says_bye() { let all = Arc::new(Mutex::new(vec![])); drop(Bye(all.clone())); show(all.lock().unwrap().clone()); }
#[test] fn shows() { show((shown(Shown(6)), shown(7))); }
#[test] fn is_generic() { show((largest(&[1, 5, 3]), largest(&[1.5, 0.5]))); }
#[test] fn has_closures() { show((boxed(1)(5), boxed(2)(5), adder(4)(5))); }
#[test] fn gives_functions() { show((apply(f1, 7), apply(|it| it + 3, 7))); }
#[test] fn looks_at_types() { show((through(&4_u32), through(&String::new()), through(&'a'))); }
#[test] fn is_called_back() { show(calls_back(callback)); }
#[test] fn has_macros() { show(summed()); }
#[test] fn has_a_tree() { show(Tree { left: Some(Box::new(Tree { left: None, value: 4 })), value: 3 }.sum()); }
#[test] fn adds() { show((Square(1) + Square(2)).area()); }
#[test] fn iterates() { show(Counter(1).take(20).collect::<Vec<_>>()); }
#[test] fn parses() { show((parsed("12"), parsed("a"))); }
#[test] fn catches() { show(std::panic::catch_unwind(|| fails(5)).map_err(|it| it.downcast_ref::<String>().cloned())); }
#[test] #[should_panic(expected = "too many")] fn panics() { fails(6); }
#[test] fn has_threads() { show(std::thread::spawn(|| f3(8)).join().unwrap()); }
#[test] fn is_deep() { show(inner::deep::it() + inner::f0(3)); }
#[test] fn has_a_map() { show(HashMap::from([(1, f0(1)), (2, f1(2))]).values().sum::<u32>()); }
#[test] fn has_an_ordered_map() { show(BTreeMap::from([("b", word(1)), ("a", word(3))])); }
#[test] fn has_a_shape_of_somebody() { let it: Rc<dyn Shape> = Rc::new(Square(5)); show(it.name()); }
"##;

/// Words that can be in the place of each other, most of the time without a mistake.
const FAMILIES: &[&[&str]] = &[
    &["f0", "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9"],
    &["Square", "Circle"],
    &["always", "never"],
    &["area", "sides"],
    &[" + ", " - ", " * ", " ^ "],
    &[" < ", " > ", " == "],
];

/// Where each word of a source is. A text is one, and so is what is around an operator.
fn words(source: &str) -> Vec<Range<usize>> {
    let is_name = |it: char| it.is_alphanumeric() || it == '_';
    let (mut words, mut at) = (Vec::new(), 0);
    while let Some(first) = source[at..].chars().next() {
        let rest = &source[at..];
        let operator =
            FAMILIES.iter().flat_map(|it| it.iter()).find(|it| it.starts_with(' ') && rest.starts_with(**it));
        let size = match first {
            '"' => 2 + rest[1..].find('"').unwrap(),
            ' ' => operator.map_or(1, |it| it.len()),
            _ if is_name(first) => rest.find(|it| !is_name(it)).unwrap_or(rest.len()),
            _ => first.len_utf8(),
        };
        words.push(at..at + size);
        at += size;
    }
    words
}

/// What could be in the place of a word, if we know of anything.
fn another(word: &str, dice: &mut Dice) -> Option<String> {
    if let Some(family) = FAMILIES.iter().find(|it| it.contains(&word)) {
        return Some(family[dice.roll(family.len())].into());
    }
    if let Some(text) = word.strip_prefix('"') {
        let shorter = text.chars().next().filter(|it| *it != '"').map(|it| &text[it.len_utf8()..]);
        return Some(if dice.roll(2) == 0 { format!("\"x{text}") } else { format!("\"{}", shorter?) });
    }
    let digits = word.find(|it: char| !it.is_ascii_digit()).unwrap_or(word.len());
    let number: u32 = word[..digits].parse().ok()?;
    let others = [number + 1, number.saturating_sub(1), number / 2 + 3];
    Some(format!("{}{}", others[dice.roll(others.len())], &word[digits..]))
}

/// The same program with another word somewhere, or with two of its lines in the place of each other.
fn edited(source: &str, dice: &mut Dice) -> String {
    if dice.roll(6) == 0 {
        let mut lines: Vec<_> = source.lines().collect();
        // The first ones say what there is of the standard library, and have to stay there.
        let [one, other] = [0, 1].map(|_| 8 + dice.roll(lines.len() - 8));
        lines.swap(one, other);
        return lines.join("\n") + "\n";
    }
    let words = words(source);
    loop {
        let at = words[dice.roll(words.len())].clone();
        if let Some(word) = another(&source[at.clone()], dice).filter(|it| *it != source[at.clone()]) {
            return [&source[..at.start], &word, &source[at.end..]].concat();
        }
    }
}

/// The lines in which two sources are not the same.
fn difference(one: &str, other: &str) -> String {
    let lines = one.lines().zip(other.lines()).filter(|(one, other)| one != other);
    lines.map(|(one, other)| format!("- {one}\n+ {other}\n")).collect()
}

/// To try others, choose `CHISPA_SEED`, and how many with `CHISPA_STEPS`.
#[test]
fn whoever_has_the_same_key_says_the_same() {
    let steps = std::env::var("CHISPA_STEPS").map_or(3, |it| it.parse().unwrap());
    let mut dice = Dice(seed(7));
    let checked = ["-Coverflow-checks=yes", "-Cdebug-assertions=yes"];
    let desks = [
        Desk::incremental(),
        Desk::new(&["-Copt-level=1", checked[0], checked[1]]),
        Desk::new(&["-Copt-level=3", checked[0], checked[1]]),
    ];
    // By desk and key: the source, the tests of the group, and what they said.
    let mut known = HashMap::<_, (String, Vec<String>, Vec<Option<String>>)>::new();
    let (mut now, mut again, mut all, mut wrong) = (PROGRAM.to_owned(), 0, 0, Vec::new());
    let mut step = 0;
    while step <= steps {
        let Some(said) = said(&now) else {
            // It does not compile, or it does not end well. Then nobody keeps anything of it.
            now = edited(PROGRAM, &mut dice);
            continue;
        };
        for (place, desk) in desks.iter().enumerate() {
            for group in desk.groups(&now).unwrap() {
                let theirs: Vec<_> = group.tests.iter().map(|it| said.get(it).cloned()).collect();
                all += 1;
                let Some((before, tests, once)) = known.get(&(place, group.key)) else {
                    known.insert((place, group.key), (now.clone(), group.tests, theirs));
                    continue;
                };
                again += 1;
                if *once != theirs {
                    wrong.push(format!(
                        "WRONG at step {step}, desk {place}: {tests:?} said {once:?}, and {:?} say {theirs:?}\n{}",
                        group.tests,
                        difference(before, &now)
                    ));
                }
            }
        }
        step += 1;
        // Now and then somebody begins again, and most edits come after others.
        let from = if dice.roll(4) == 0 { PROGRAM } else { &now };
        now = edited(from, &mut dice);
    }
    println!("{again} of {all} groups were known");
    assert!(wrong.is_empty(), "{} are wrong:\n{}", wrong.len(), wrong.join("\n"));
    assert!(!is_usual() || (0 < again && again < all));
}
