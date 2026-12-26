//! C, assembly in three ways, and a library for other languages.

use std::ffi::{CStr, c_char, c_int};

#[cfg(not(target_os = "macos"))]
core::arch::global_asm!(include_str!("one.s"));
#[cfg(target_os = "macos")]
core::arch::global_asm!(include_str!("one-mac.s"));
// The assembler reads this one, and rustc does not say so.
#[cfg(not(target_os = "macos"))]
core::arch::global_asm!(".section .rodata", "read_by_the_assembler: .incbin \"here/src/data.bin\"", ".text");
#[cfg(target_os = "macos")]
core::arch::global_asm!(".const", "read_by_the_assembler: .incbin \"here/src/data.bin\"", ".text");

unsafe extern "C" {
    fn where_it_was() -> *const c_char;
    fn plain(a: c_int) -> c_int;
    fn add_in_assembly(a: u64, b: u64) -> u64;
    fn one() -> u64;
}

#[no_mangle]
pub extern "C" fn here_sum() -> u64 {
    unsafe { add_in_assembly(one(), plain(1) as u64) }
}

pub fn file_of_c() -> &'static str {
    unsafe { CStr::from_ptr(where_it_was()) }.to_str().unwrap()
}

#[test]
fn it_adds() {
    assert_eq!(here_sum(), 3);
    assert!(file_of_c().ends_with("where.c"));
}
