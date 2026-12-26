//! Who gives memory to a program. rustc writes some functions for each one, which the stable part calls too.

#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

use crate::project::Project;

const COUNTER: &str = r#"
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering};

/// How many blocks of the size that we look for there are.
pub static BLOCKS: AtomicIsize = AtomicIsize::new(0);
pub const SIZE: usize = 12345;

pub struct Counter;

unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.size() == SIZE {
            BLOCKS.fetch_add(1, Ordering::SeqCst);
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        if layout.size() == SIZE {
            BLOCKS.fetch_sub(1, Ordering::SeqCst);
        }
        unsafe { System.dealloc(block, layout) }
    }
}
"#;

const LOW: &str = "pub fn block() -> Vec<u8> { Vec::with_capacity(counter::SIZE) }\n\
    pub fn drop_it(block: Vec<u8>) { drop(block) }\n";

/// Each part makes a block, and lets go of that of the other.
const MAIN: &str = r#"
use std::sync::atomic::Ordering;

fn main() {
    if std::env::args().nth(1).is_some() {
        std::alloc::handle_alloc_error(std::alloc::Layout::new::<[u8; 99]>());
    }
    let blocks = || counter::BLOCKS.load(Ordering::SeqCst);
    let (theirs, ours) = (low::block(), Vec::<u8>::with_capacity(counter::SIZE));
    let all = blocks();
    drop(theirs);
    low::drop_it(ours);
    println!("{all} {}", blocks());
    middle::nothing();
}
"#;

const USE: &str = "\n#[global_allocator]\nstatic COUNTER: counter::Counter = counter::Counter;\n";

#[test]
fn the_allocator_is_the_same_for_all_wherever_it_is() {
    for (place, expected) in [("nowhere", "0 0\n"), ("app", "2 0\n"), ("middle", "2 0\n"), ("low", "2 0\n")] {
        let with = |name: &str, code: &str| if place == name { format!("{code}{USE}") } else { code.into() };
        let counter = "counter.path = '../counter'\n";
        let project = Project::new(
            "app,middle",
            &[
                (
                    "app/Cargo.toml",
                    &format!("[dependencies]\n{counter}low.path = '../low'\nmiddle.path = '../middle'\n"),
                ),
                ("app/src/main.rs", &with("app", MAIN)),
                ("middle/Cargo.toml", &format!("[dependencies]\n{counter}")),
                ("middle/src/lib.rs", &with("middle", "pub fn nothing() {}\n")),
                ("low/Cargo.toml", &format!("[dependencies]\n{counter}")),
                ("low/src/lib.rs", &with("low", LOW)),
                ("counter/Cargo.toml", ""),
                ("counter/src/lib.rs", COUNTER),
            ],
        );
        project.build("build --quiet").assert_shared(&["app"]);
        assert_eq!(project.compare(|linker| project.program(linker, "app")).output, expected, "{place}");
        let said = project.compare(|linker| {
            let mut program = project.program(linker, "app");
            program.arg("fail");
            program
        });
        assert!(said.errors.contains("99 bytes"), "{said:?}");
    }
}
