//! The libraries that a program loads, and who is who in them.

use core::cell::Cell;
use core::ffi::{CStr, c_void};
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use crate::shared::call::{Call, take_the_place_of};
use crate::shared::images::{Image, is_code};
use crate::shared::line::Event;
use crate::shared::log;
use crate::shared::paths::Asked;
use crate::shared::system::{self, HERE, LONGEST, quietly, system_libraries};
use crate::start::{Memory, may_use_all_variables};
use crate::{compiler, kernel};

unsafe extern "C" {
    /// The linker makes it, and it is where this library starts.
    static __dso_handle: c_void;
}

/// Where the code of each one starts and ends, how far it is from where it wanted to be, and where it starts. The
/// names of the functions of what does not fit here are not known, and that only makes us see less.
static IMAGES: [[AtomicUsize; 3]; 256] = [const { [const { AtomicUsize::new(0) }; 3] }; 256];
static COUNT: AtomicUsize = AtomicUsize::new(0);

/// Where the log ended before the last library that somebody asked for.
static SINCE: AtomicU32 = AtomicU32::new(0);

/// The system tells us of each library before any of its code runs, and first of all, of those that are here already.
pub extern "C" fn loaded(header: *const c_void, slide: isize) {
    let Some(image) = brought(header, slide) else { return };
    remember(image, slide);
    quietly(|| kernel::look_in(image));
    if !image.is_the_program() {
        Asked::new(HERE, image.path()).note(Event::Reads, 0, SINCE.load(Ordering::Relaxed));
    }
    image.libraries().for_each(|it| look_for(it.to_bytes(), image));
    if goes_through_the_variables(image) {
        log::note(Event::AsksForAll, b"", 0);
    }
    image.take_over(&mut |variable| {
        if variable == b"environ" {
            log::note(Event::AsksForAll, b"", 0);
        }
    });
}

/// What the system tells us about, if it is the program or something that the program brings: not a library of the
/// system, and not this one.
pub fn brought(header: *const c_void, slide: isize) -> Option<Image> {
    // SAFETY: that is what the system gives us.
    let image = unsafe { Image::new(header, slide) };
    let is_ours = image.start() == &raw const __dso_handle;
    (!image.is_of_the_system() && !is_ours).then_some(image)
}

/// Whether it may look at all the variables without asking anybody.
fn goes_through_the_variables(image: Image) -> bool {
    // What is written in Go copies all of them when it starts. They are in memory after the arguments of the program.
    if image.has_section(b"__gopclntab\0") {
        return true;
    }
    let looks = |start| may_use_all_variables(start, &Here::new());
    image.is_the_program() && image.first_instruction().is_none_or(looks)
}

/// The memory of this process, for whoever follows its code.
struct Here {
    /// Where the last code was.
    last: Cell<(usize, usize)>,
    /// Where the function is that leaves every register as it was.
    looks_at_the_stack: usize,
}

impl Here {
    fn new() -> Self {
        // SAFETY: the name is a text of C.
        let looks_at_the_stack = unsafe { system::dlsym(system::ANYWHERE, c"__chkstk_darwin".as_ptr()) } as usize;
        Self { last: Cell::default(), looks_at_the_stack }
    }
}

impl Memory for Here {
    fn instruction(&self, address: usize) -> Option<u32> {
        let is_in_code = || address >= self.last.get().0 && address < self.last.get().1;
        if !is_in_code() {
            let code = Image::with(address)?.code();
            self.last.set((code.start, code.end));
        }
        let is_one = is_in_code() && address.is_multiple_of(align_of::<u32>());
        // SAFETY: everybody can read the code.
        is_one.then(|| unsafe { *(address as *const u32) })
    }

    fn load(&self, address: usize) -> usize {
        // SAFETY: the program itself loads it from there as soon as it makes that call.
        unsafe { *(address as *const usize) }
    }

    fn is_of_the_system(&self, address: usize) -> bool {
        system_libraries().contains(&address)
    }

    fn leaves_all_as_it_was(&self, address: usize) -> bool {
        address == self.looks_at_the_stack
    }
}

/// Looks for a library as the system does for an image. When it tells us that one is here, it does so by the path
/// where that one really is. But others may have asked for a link that leads there, and tomorrow it could lead to
/// another one.
fn look_for(name: &[u8], image: Image) {
    /// The system has these in memory, and most of them are nowhere else.
    const OF_THE_SYSTEM: [&[u8]; 2] = [b"/usr/lib/", b"/System/"];
    /// Where it looks at the end if there is only a name.
    const AT_THE_END: [&[u8]; 2] = [b".", b"/usr/local/lib"];
    if OF_THE_SYSTEM.iter().any(|it| name.starts_with(it)) {
        return;
    }
    if compiler::has(name) {
        return log::lose("shares a library with the compiler");
    }
    let in_folders = name.strip_prefix(b"@rpath/");
    let is_only_a_name = !name.contains(&b'/');
    if in_folders.is_none() && !is_only_a_name {
        is_there(name, [b""; 2], image);
        return;
    }
    let name = in_folders.unwrap_or(name);
    let of = |image: Image| image.folders().map(move |it| (it.to_bytes(), image));
    let at_the_end = AT_THE_END.into_iter().filter(|_| is_only_a_name).map(|it| (it, image));
    // If it is in none of these, it is where the variables of the system say, and those are for whoever starts it.
    of(image)
        .chain(Image::program().into_iter().flat_map(of))
        .chain(at_the_end)
        .any(|(folder, image)| is_there(folder, [b"/", name], image));
}

/// Whether there is a library in a path that has several parts, and that an image says.
fn is_there(start: &[u8], rest: [&[u8]; 2], image: Image) -> bool {
    /// The folder of the image that says it, and that of the program.
    const ITS_FOLDER: &[u8] = b"@loader_path";
    const THE_FOLDER: &[u8] = b"@executable_path";
    let (from, start) = match (start.strip_prefix(ITS_FOLDER), start.strip_prefix(THE_FOLDER)) {
        (Some(rest), _) => (Some(image), rest),
        (_, Some(rest)) => (Image::program(), rest),
        _ => (None, start),
    };
    let from = from.map_or(&b""[..], |it| it.path().to_bytes());
    let end = from.iter().rposition(|it| *it == b'/').unwrap_or(0);
    let mut path = [0; LONGEST];
    let Some(path) = Asked::joined(&[&from[..end], start, rest[0], rest[1]], &mut path) else { return false };
    let is_there = path.is_there();
    path.note(if is_there { Event::Reads } else { Event::Misses }, 0, SINCE.load(Ordering::Relaxed));
    is_there
}

fn remember(image: Image, slide: isize) {
    let Some([end, slides, start]) = IMAGES.get(COUNT.fetch_add(1, Ordering::AcqRel)) else { return };
    end.store(image.code().end, Ordering::Relaxed);
    slides.store(slide as usize, Ordering::Relaxed);
    start.store(image.start() as usize, Ordering::Release);
}

/// The name of the function that is at an address, if it is of the program or of its libraries.
pub fn function_at(address: usize) -> Option<&'static CStr> {
    // The last ones first: another one may have been in the same place before.
    let [_, slide, start] = IMAGES.iter().rev().find(|[end, _, start]| {
        let start = start.load(Ordering::Acquire);
        start != 0 && (start..end.load(Ordering::Relaxed)).contains(&address)
    })?;
    let header = start.load(Ordering::Relaxed) as *const c_void;
    // SAFETY: the system told us that it was there, and it is still running code of it.
    unsafe { Image::new(header, slide.load(Ordering::Relaxed) as isize) }.function_at(address)
}

pub fn before_dlopen(call: &mut Call) {
    SINCE.store(call.since, Ordering::Relaxed);
    // Where to look depends on who asks, and now that would be us. So we ask for somebody else.
    // SAFETY: the name is a text of C.
    let on_behalf_of = unsafe { system::dlsym(system::ANYWHERE, c"dlopen_from".as_ptr()) };
    if on_behalf_of.is_null() {
        log::lose("loads a library, and this version of the system does not let us do it for others");
    } else {
        call.function = on_behalf_of;
        call.give(2, call.caller);
    }
}

pub fn after_dlopen(call: &mut Call) {
    let name = call.text(0).to_bytes();
    if name.is_empty() {
        return;
    }
    match Image::with(call.caller) {
        Some(image) => look_for(name, image),
        None => log::lose("loads a library from code that is in no library"),
    }
}

/// Whoever asks for a function by its name gets ours too.
pub fn after_dlsym(call: &mut Call) {
    if system_libraries().contains(&call.result)
        && let Some(ours) = take_the_place_of(call.text(1).to_bytes(), call.result, || is_code(call.result))
    {
        call.result = ours;
    }
}
