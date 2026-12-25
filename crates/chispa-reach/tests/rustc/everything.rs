//! What counts for all the tests of a program, and the programs of which nobody can say anything.

use std::fs;

use crate::kit::Desk;

const SHARED: &str = r#"
use std::alloc::{GlobalAlloc, Layout, System};

struct Mine;
unsafe impl GlobalAlloc for Mine {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 { unsafe { System.alloc(layout) } }
    unsafe fn dealloc(&self, it: *mut u8, layout: Layout) { unsafe { System.dealloc(it, layout) } }
}
#[global_allocator]
static ALLOCATOR: Mine = Mine;

extern "C" fn first() { std::hint::black_box(1_u8); }
#[used]
#[cfg_attr(target_os = "macos", link_section = "__DATA,__mod_init_func")]
#[cfg_attr(not(target_os = "macos"), link_section = ".init_array")]
static FIRST: extern "C" fn() = first;

#[test] fn a() {}
#[test] fn b() {}
"#;

#[test]
fn the_allocator_and_what_runs_before_main_count_for_all() {
    let desk = Desk::new(&[]);
    let passed = desk.groups(SHARED).unwrap();
    for (before, after) in
        [("black_box(1_u8)", "black_box(2_u8)"), ("System.alloc(layout)", "System.alloc_zeroed(layout)")]
    {
        assert_eq!(desk.changed(&passed, &SHARED.replace(before, after)), "a b", "{before}");
    }
}

/// Some crates gather what others put in a section, and there nobody names what they find.
#[test]
fn what_is_in_a_section_and_in_which_one_counts_for_all() {
    let source = r#"
#[used]
#[cfg_attr(target_os = "macos", link_section = "__DATA,first")]
#[cfg_attr(not(target_os = "macos"), link_section = "first")]
static ONE: u32 = 7;
#[test] fn a() {}
#[test] fn b() {}
"#;
    let desk = Desk::new(&[]);
    let passed = desk.groups(source).unwrap();
    // The linker of a Mac leaves out what nobody has to keep.
    let edits = [("7;", "8;"), ("first\"", "second\""), ("#[used]", "")];
    let changed = edits.map(|(before, after)| desk.changed(&passed, &source.replace(before, after)));
    assert_eq!(changed, ["a b"; 3]);
}

/// What is only for debuggers does not have to be in memory.
#[test]
fn what_is_not_read_changes_nothing() {
    for flags in [&["-Cdebuginfo=2"][..], &["-O", "-Cdebuginfo=1"], &["-Copt-level=1", "-Cembed-bitcode=yes"]] {
        let desk = Desk::new(flags);
        let whole = desk.groups_by(SHARED, |it| fs::read(it)).unwrap();
        assert_eq!(desk.groups(SHARED).unwrap(), whole, "{flags:?}");
        assert_eq!(whole.iter().map(|it| it.tests.len()).sum::<usize>(), 2);
    }
}

/// Optimized, the list of the tests is data. If not, `main` puts it together.
#[test]
fn every_test_is_found_however_the_program_is_compiled() {
    let source = r#"
mod deep {
    #[test] fn a() {}
    #[test] #[ignore = "it::is::slow"] fn r#type() {}
}
#[test] #[should_panic(expected = "some::text")] fn b() { panic!("some::text") }
#[test] #[ignore] fn c() {}
"#;
    for flags in [&[][..], &["-O"], &["-Copt-level=1"], &["-Copt-level=s", "-Ccodegen-units=1"], &["-Cdebuginfo=2"]] {
        let groups = Desk::new(flags).groups(source).unwrap_or_else(|it| panic!("{flags:?}: {it}"));
        let mut tests: Vec<_> = groups.into_iter().flat_map(|it| it.tests).collect();
        tests.sort();
        assert_eq!(tests, ["b", "c", "deep::a", "deep::r#type"], "{flags:?}");
    }
}

#[test]
fn a_program_with_another_main_has_no_tests_that_we_can_find() {
    let source = "#![no_main]\n#[no_mangle] pub extern \"C\" fn main() -> i32 { 0 }\n#[test] fn a() {}";
    let reason = Desk::new(&[]).groups(source).unwrap_err();
    assert!(reason.contains("harness"), "{reason}");
}

#[test]
fn nobody_leaves_out_a_test_of_a_program_that_counts_what_runs() {
    let reason = Desk::new(&["-Cinstrument-coverage"]).groups("#[test] fn a() {}").unwrap_err();
    assert!(reason.contains("counts what runs"), "{reason}");
}
