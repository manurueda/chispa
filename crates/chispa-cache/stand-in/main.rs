//! Lies where Cargo looks for the build script of a downloaded package, and has us do what that one did elsewhere.
//!
//! macOS reads a program whole before its first launch, and every worktree has a copy of this one for each script. So it
//! is as small as a program can be: it only starts Chispa, which does the rest (`src/script`).
//!
//! It must never be in the way. If Cargo does not work with Chispa, or if Chispa is not there any more, it becomes the
//! script itself, which lies next to it.

#![no_std]
#![no_main]

use core::ffi::{CStr, c_char, c_int};
use core::ptr::null;

/// The name of the script itself. The other side has the same one.
const SCRIPT: &[u8] = b"real-build-script\0";
/// What Chispa hears first. Those of earlier versions stay in target directories, so this goes on meaning the same: after
/// it comes the script itself, and then the name that Cargo gave it.
const WORD: &CStr = c"--build-script";
/// Where Cargo says what runs in the place of rustc.
const WRAPPER: &CStr = c"RUSTC_WRAPPER";

/// No path is longer for the system.
const LONGEST: usize = 1024;

#[link(name = "System")]
unsafe extern "C" {
    fn _NSGetExecutablePath(path: *mut c_char, size: *mut u32) -> c_int;
    fn abort() -> !;
    fn getenv(name: *const c_char) -> *const c_char;
    fn execv(file: *const c_char, words: *const *const c_char) -> c_int;
    fn execvp(file: *const c_char, words: *const *const c_char) -> c_int;
    fn write(file: c_int, text: *const u8, size: usize) -> isize;
}

#[unsafe(no_mangle)]
extern "C" fn main(count: c_int, words: *const *const c_char) -> c_int {
    let mut path = [0; LONGEST + SCRIPT.len()];
    if let Some(script) = script(&mut path) {
        // SAFETY: the words that the system gives to a program are texts of C, and a null one comes after them. So it is
        // in the words that we give, and a program that starts takes our place.
        unsafe {
            let wrapper = getenv(WRAPPER.as_ptr());
            // Cargo gives it no words besides its name.
            if count == 1 && is_chispa(wrapper) {
                execvp(wrapper, [wrapper, WORD.as_ptr(), script, *words, null()].as_ptr());
            }
            execv(script, words);
        }
    }
    let trouble = "chispa: the build script is not where we left it, next to this program\n";
    // SAFETY: it reads that many bytes.
    unsafe { write(2, trouble.as_ptr(), trouble.len()) };
    1
}

/// The path of the script itself, which is next to us. Nothing if we are in its place too: we would start ourselves, and
/// that would never end.
fn script(path: &mut [u8]) -> Option<*const c_char> {
    let mut size = LONGEST as u32;
    // SAFETY: there is room for that many bytes.
    if unsafe { _NSGetExecutablePath(path.as_mut_ptr().cast(), &mut size) } != 0 {
        return None;
    }
    let end = path.iter().position(|it| *it == 0)?;
    let name = path.get(..end)?.iter().rposition(|it| *it == b'/')? + 1;
    let place = path.get_mut(name..name + SCRIPT.len())?;
    if place == SCRIPT {
        return None;
    }
    place.copy_from_slice(SCRIPT);
    Some(path.as_ptr().cast())
}

/// Whether that is one of our programs, by its name.
fn is_chispa(wrapper: *const c_char) -> bool {
    // SAFETY: it is null, or a text of C.
    let name = (!wrapper.is_null()).then(|| unsafe { CStr::from_ptr(wrapper) }.to_bytes());
    name.and_then(|it| it.rsplit(|it| *it == b'/').next()).is_some_and(|it| it.starts_with(b"chispa"))
}

/// Nothing here panics, but the language wants an answer.
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: it ends the program, whatever there is in memory.
    unsafe { abort() }
}
