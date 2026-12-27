//! A compiler, for whoever wants to see what its macros do.
//!
//! They are libraries that come once the compiler has started, and each one gets what the libraries of any program get.
//! The compiler says by itself which sources it reads. So of what it does we only write down which programs it starts,
//! and which libraries it opens: for those it has whole folders, and nobody hears which ones it needs.
//!
//! While we are there, it also gets a copy of a file wherever it asks for one more name of it ([`linkat`]).

use core::ffi::{CStr, c_char, c_int, c_void};
use core::sync::atomic::{AtomicU32, Ordering};

use crate::libraries::{self, brought};
use crate::shared::call::{Call, place_of};
use crate::shared::images::{Change, Image};
use crate::shared::line::Event;
use crate::shared::log;
use crate::shared::paths::Asked;
use crate::shared::system::{self, HERE};

/// What we call one of its functions among those that we watch. No function of the system has a name like these.
macro_rules! by_a_compiler {
    ($name:ident) => {
        concat!(stringify!($name), ", by a compiler")
    };
}
pub(crate) use by_a_compiler;

/// How many libraries it had when it started. They are the first ones that the system knows. It is zero until then, and
/// always if this is not a compiler that somebody watches.
static ITS_OWN: AtomicU32 = AtomicU32::new(0);

/// Whether this program is a compiler. All that it does is in a library, for rustc and for Clippy.
pub fn is_here() -> bool {
    const ITS_LIBRARY: &[u8] = b"/librustc_driver-";
    let is_it = |it: &CStr| it.to_bytes().windows(ITS_LIBRARY.len()).any(|it| it == ITS_LIBRARY);
    Image::program().is_some_and(|it| it.libraries().any(is_it))
}

pub fn has_started() {
    // SAFETY: it only gives a number.
    ITS_OWN.store(unsafe { system::_dyld_image_count() }, Ordering::Release);
}

/// The system tells us of each library, and first of all, of those of the compiler.
pub extern "C" fn loaded(header: *const c_void, slide: isize) {
    if ITS_OWN.load(Ordering::Acquire) > 0 {
        return libraries::loaded(header, slide);
    }
    if let Some(image) = brought(header, slide) {
        image.change_calls(&changes());
    }
}

fn changes() -> [Change; 7] {
    macro_rules! change {
        ($name:ident) => {
            Change::new(stringify!($name), system::$name as *const c_void, const { place_of(by_a_compiler!($name)) })
        };
    }
    [
        change!(open),
        change!(posix_spawn),
        change!(posix_spawnp),
        change!(execv),
        change!(execve),
        change!(execvp),
        change!(linkat),
    ]
}

/// Whether the compiler has a library that is called like this one. If a macro wants it too, the system gives it the
/// same one, and what that does for the macro looks as if the compiler did it.
pub fn has(library: &[u8]) -> bool {
    (0..ITS_OWN.load(Ordering::Acquire)).any(|place| {
        // SAFETY: it gives a text of C, or null if there are not so many.
        let own = unsafe { system::_dyld_get_image_name(place) };
        // SAFETY: the system keeps it for as long as the library is there, and these never go away.
        !own.is_null() && last(unsafe { CStr::from_ptr(own) }.to_bytes()) == last(library)
    })
}

/// The last part of a path.
fn last(path: &[u8]) -> &[u8] {
    path.rsplit(|it| *it == b'/').next().unwrap_or(path)
}

/// It opens many files, and only the libraries say something. To make another library it only needs their metadata.
pub fn after_open(call: &mut Call) {
    const ENDINGS: [&[u8]; 4] = [b".dylib", b".rlib", b".rmeta", b".so"];
    let path = call.text(0);
    let is_library = ENDINGS.iter().any(|it| path.to_bytes().ends_with(it));
    if !call.failed() && is_library && !is_draft(path.to_bytes()) {
        Asked::new(HERE, path).note(Event::CompilerOpens, 0, call.since);
    }
}

/// Whether these are metadata that the compiler itself is making. It reads them back, and until they are in their place
/// there is no crate in their name: `full.rmeta`, or `lib.rmeta` in the older versions.
fn is_draft(path: &[u8]) -> bool {
    last(path).strip_suffix(b".rmeta").is_some_and(|it| it == b"lib" || !it.starts_with(b"lib"))
}

pub fn before_spawn(call: &mut Call) {
    log::note(Event::CompilerStarts, call.text(1).to_bytes(), call.since);
}

/// Often it makes a copy of itself first, and that one becomes the linker. The copy is a compiler for us too.
pub fn before_exec(call: &mut Call) {
    log::note(Event::CompilerStarts, call.text(0).to_bytes(), call.since);
}

/// After asking which words the program was started with. Whoever starts a test knows them. A macro gets those of the
/// compiler, and there it can see where Cargo builds.
pub fn after_asking_for_words(_: &mut Call) {
    if ITS_OWN.load(Ordering::Acquire) > 0 {
        log::lose("looks at how its program was started");
    }
}

/// Gives the compiler a copy of a file where it asks for one more name. After an edit it does that with each piece of
/// code that is as it was, from the folder where it remembers them and back, and there can be a thousand. Here a copy
/// that shares all that is inside takes half the time of a name (experiment 0026), and has the same date.
///
/// Where the system has no such copies, the file gets the name.
pub unsafe extern "C" fn linkat(
    from: c_int,
    file: *const c_char,
    to: c_int,
    name: *const c_char,
    flags: c_int,
) -> c_int {
    /// If the file is a link, that is what gets a name when there are no other flags. So it is what gets copied.
    const NOT_FURTHER: c_int = 1;
    // SAFETY: both take the same, and it is what the compiler gave.
    unsafe {
        if flags == 0 {
            let said = system::clonefileat(from, file, to, name, NOT_FURTHER);
            // Often there is an older one in its place. The compiler takes that away and asks again, as with a name.
            if said == 0 || system::last_error() == system::error::ALREADY_THERE {
                return said;
            }
        }
        system::linkat(from, file, to, name, flags)
    }
}
