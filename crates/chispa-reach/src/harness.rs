//! The tests of a program, as the harness of the standard library gets them.
//!
//! `rustc --test` writes a `main` that hands a list to the crate `test`. Each entry has the name of a test, whether it
//! is ignored, whether it should panic, where it is in the source and the function to call. All that is data, so it can
//! be read in the object files. The list itself is data too if the program is optimized. If not, `main` puts it
//! together.

use std::collections::{BTreeMap, HashSet};

use crate::Reason;
use crate::pieces::Kind;
use crate::program::{Node, Program, Target};

/// The functions of `test` that `main` hands the list to: the one of now, the one for `panic = "abort"`, and those of
/// older versions of Rust.
const RUNNERS: [&str; 4] = [
    "4test18test_main_env_args",
    "4test24test_main_env_args_abort",
    "4test16test_main_static",
    "4test22test_main_static_abort",
];

/// The tests of a program.
pub(crate) struct Harness {
    /// What rustc writes for each program: a `main` that only hands the list over, and the list if it is apart. How
    /// many tests there are is in both.
    pub own: Vec<u32>,
    /// The function of `test` that gets the list. What it does is the same for all the tests.
    pub runner: u32,
    /// In the order of their names.
    pub tests: Vec<Case>,
}

pub(crate) struct Case {
    pub name: String,
    /// What the harness knows of it.
    pub node: u32,
}

/// Finds the tests of a program from its `main`.
pub(crate) fn find(program: &mut Program, main: u32) -> Result<Harness, Reason> {
    let main = main_of_crate(program, main)?;
    let (mut own, mut runner, mut entries) = (vec![main], None, Vec::new());
    for to in targets(program, main)? {
        if is_runner(program, to.node) {
            runner = Some(to.node);
        } else if is_entry(program, to)? {
            entries.push(to.node);
        } else if let Some(list) = list(program, to)? {
            own.push(to.node);
            entries.extend(list);
        } else if !is_about_unwinding(program, to.node) {
            return Err(format!("its main does more than running its tests: {}", called(program, to.node)));
        }
    }
    // It takes several instructions to put one in the list.
    entries.sort_unstable();
    entries.dedup();
    let runner = runner.filter(|_| !entries.is_empty()).ok_or("we cannot find the list of its tests")?;
    Ok(Harness { own, runner, tests: cases(program, &entries)? })
}

/// The function that hands the list over. It is the `main` of the crate, which the one of the system calls.
fn main_of_crate(program: &mut Program, main: u32) -> Result<u32, Reason> {
    let (mut seen, mut next, mut waiting) = (HashSet::from([main]), 0, vec![main]);
    while let Some(node) = waiting.get(next).copied() {
        next += 1;
        for to in targets(program, node)? {
            if is_runner(program, to.node) {
                return Ok(node);
            }
            if seen.insert(to.node) {
                waiting.push(to.node);
            }
        }
    }
    Err("its tests are not run by the harness of the standard library".into())
}

fn is_runner(program: &Program, node: u32) -> bool {
    program.piece(node).is_some_and(|it| RUNNERS.iter().any(|name| it.name.contains(name)))
}

fn is_about_unwinding(program: &Program, node: u32) -> bool {
    program.piece(node).is_some_and(|it| it.section.contains("eh_frame") || it.section.contains("unwind"))
}

/// Where the links of a node lead.
fn targets(program: &mut Program, node: u32) -> Result<Vec<Target>, Reason> {
    let mut targets = Vec::new();
    for number in 0..program.links(node).len() {
        let link = program.links(node)[number];
        targets.extend(program.follow(node, &link)?);
    }
    Ok(targets)
}

/// Whether something is what the harness knows of a test: data that nobody changes, with one function.
fn is_entry(program: &mut Program, it: Target) -> Result<bool, Reason> {
    if !is_constant(program, it) {
        return Ok(false);
    }
    let leads = targets(program, it.node)?;
    let is_code = |it: &&Target| program.piece(it.node).is_some_and(|it| it.kind == Kind::Code);
    Ok(leads.iter().filter(is_code).count() == 1)
}

/// Whether something is the start of data that nobody changes.
fn is_constant(program: &Program, it: Target) -> bool {
    it.plus == 0 && program.piece(it.node).is_some_and(|it| it.kind == Kind::Constant)
}

/// What a list leads to, if it is one: only places, one after another, and an entry in each one.
fn list(program: &mut Program, list: Target) -> Result<Option<Vec<u32>>, Reason> {
    /// The size of a place.
    const SIZE: u64 = 8;
    let mut links = program.links(list.node).iter().enumerate();
    if !is_constant(program, list) || !links.all(|(number, link)| link.at == number as u64 * SIZE) {
        return Ok(None);
    }
    let mut entries = Vec::new();
    for to in targets(program, list.node)? {
        if !is_entry(program, to)? {
            return Ok(None);
        }
        entries.push(to.node);
    }
    Ok(Some(entries).filter(|it| !it.is_empty()))
}

/// The tests that some entries are about. The order of what is in an entry is not the same in all versions of Rust. So
/// the name is what looks like a path, is in the same place in all of them, and is another one in each.
fn cases(program: &mut Program, entries: &[u32]) -> Result<Vec<Case>, Reason> {
    let mut texts = Vec::new();
    for entry in entries {
        texts.push((*entry, self::texts(program, *entry)?));
    }
    let places: Vec<u64> = texts.first().map(|it| it.1.iter().map(|it| it.0).collect()).unwrap_or_default();
    let named = |place: u64| {
        let name = |texts: &[(u64, String)]| texts.iter().find(|it| it.0 == place).map(|it| it.1.clone());
        let named = texts.iter().filter_map(|(node, texts)| Some((name(texts).filter(|it| is_path(it))?, *node)));
        Some(named.collect::<BTreeMap<_, _>>()).filter(|it| it.len() == entries.len())
    };
    let mut found: Vec<_> = places.into_iter().filter_map(named).collect();
    match (found.pop(), found.pop()) {
        (Some(names), None) => Ok(names.into_iter().map(|(name, node)| Case { name, node }).collect()),
        _ => Err("we cannot tell the names of its tests".into()),
    }
}

/// The texts that an entry has, and where.
fn texts(program: &mut Program, entry: u32) -> Result<Vec<(u64, String)>, Reason> {
    let mut texts = Vec::new();
    for number in 0..program.links(entry).len() {
        let link = program.links(entry)[number];
        let Some(to) = program.follow(entry, &link)? else { continue };
        let text = program.piece(to.node).filter(|it| it.kind == Kind::Constant).and_then(|text| {
            let length = program.piece(entry).map(|it| number_at(it.bytes, link.at.saturating_add(8)))?;
            let start = usize::try_from(link.plus.checked_add_unsigned(to.plus)?).ok()?;
            let bytes = text.bytes.get(start..start.checked_add(usize::try_from(length).ok()?)?)?;
            String::from_utf8(bytes.into()).ok()
        });
        texts.extend(text.map(|it| (link.at, it)));
    }
    Ok(texts)
}

/// Eight bytes as a number. The zeros at the end of a piece can be missing.
fn number_at(bytes: &[u8], at: u64) -> u64 {
    let start = usize::try_from(at).unwrap_or(usize::MAX);
    let byte = |it: usize| bytes.get(start.saturating_add(it)).copied().unwrap_or_default();
    u64::from_le_bytes(std::array::from_fn(byte))
}

fn is_path(text: &str) -> bool {
    let is_name = |it: &str| {
        let it = it.strip_prefix("r#").unwrap_or(it);
        !it.is_empty()
            && !it.starts_with(|it: char| it.is_ascii_digit())
            && it.chars().all(|it| it.is_alphanumeric() || it == '_')
    };
    text.split("::").all(is_name)
}

/// What a node is called, for people.
fn called(program: &Program, node: u32) -> String {
    match &program.nodes[node as usize] {
        Node::Outside(name) | Node::OneOf(name, _) => (*name).into(),
        Node::Piece(..) => {
            let piece = program.piece(node).map(|it| (it.name, it.section)).unwrap_or_default();
            let file = program.path(node).and_then(|it| it.file_name()).unwrap_or_default().to_string_lossy();
            if piece.0.is_empty() { format!("{file}:{}", piece.1) } else { piece.0.into() }
        }
    }
}
