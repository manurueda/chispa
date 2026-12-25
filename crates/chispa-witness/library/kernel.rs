//! Whether a program asks the kernel for something by itself.
//!
//! The functions of the system do it with an instruction that anybody else can use too, and then nobody passes by us.
//! Hardly anybody does, because the system only promises that its functions go on working. But all that is written in
//! Go has that instruction, and so may have whoever writes for the processor itself.

use core::cell::UnsafeCell;
use core::ffi::{CStr, c_int};

use crate::shared::hash::hash;
use crate::shared::images::{Image, Instruction};
use crate::shared::line::Event;
use crate::shared::log;
use crate::shared::system::{self, HERE};

/// How many instructions to look at in one go. With fewer we would ask the system for them more times.
const MANY: usize = 16 * 1024;

/// Room for those that we read. That is too much for the stack of some threads.
static ROOM: Room = Room(UnsafeCell::new([[0; 4]; MANY]));

struct Room(UnsafeCell<[Instruction; MANY]>);

// SAFETY: the system tells us of one library at a time, and that is the only moment when anybody uses it.
unsafe impl Sync for Room {}

/// Looks for that instruction in an image, unless one of these programs has already done it.
pub fn look_in(image: Image) {
    let number = image.number().map(|(number, _)| hash(0, number) | 1);
    if number.is_some_and(log::has_looked_in) {
        return;
    }
    if has_it(image) {
        let text = [b"runs ", image.path().to_bytes(), b", which calls the kernel by itself"];
        log::write(Event::Loses, 0, log::end(), &text);
    }
    if let Some(number) = number {
        log::looks_in(number);
    }
}

fn has_it(image: Image) -> bool {
    let file = File::of(image);
    image.instructions().any(|(code, place)| {
        let is_in_the_file = file.as_ref().and_then(|it| it.has_it(place, code.len()));
        is_in_the_file.unwrap_or_else(|| is_there(code))
    })
}

fn is_there(code: &[Instruction]) -> bool {
    /// `svc`. It has a number, and the system does not look at it.
    const SVC: u32 = 0xd400_0001;
    const NUMBER: u32 = 0xffff << 5;
    // The processor looks at several at once if nobody wants to know which one it was.
    let is_it = |it: &Instruction| u32::from_le_bytes(*it) & !NUMBER == SVC;
    code.chunks(MANY).any(|some| some.iter().fold(false, |is_there, it| is_there | is_it(it)))
}

/// The file of an image. To read it costs less than to look at the image: the first time that somebody looks at a page,
/// the system checks its signature.
struct File(c_int);

impl File {
    /// Nothing if there is another one in its place, or none, or if it is for several kinds of processors.
    fn of(image: Image) -> Option<Self> {
        let (number, place) = image.number()?;
        let (file, mut found) = (Self::open(image.path()), [0; 16]);
        (file.read(place, &mut found) && found == *number).then_some(file)
    }

    fn open(path: &CStr) -> Self {
        const TO_READ_AND_NOT_FOR_CHILDREN: c_int = 0x100_0000;
        // SAFETY: the path is a text of C.
        Self(unsafe { system::openat(HERE, path.as_ptr(), TO_READ_AND_NOT_FOR_CHILDREN) })
    }

    /// Nothing if some of them cannot be read.
    fn has_it(&self, place: usize, count: usize) -> Option<bool> {
        // SAFETY: see `Room`.
        let room = unsafe { &mut *ROOM.0.get() };
        for first in (0..count).step_by(MANY) {
            let some = &mut room[..MANY.min(count - first)];
            if !self.read(place + first * size_of::<Instruction>(), some.as_flattened_mut()) {
                return None;
            }
            if is_there(some) {
                return Some(true);
            }
        }
        Some(false)
    }

    /// Reads as many bytes as there is room for. False if there are fewer.
    fn read(&self, place: usize, into: &mut [u8]) -> bool {
        // SAFETY: that is the room that there is.
        unsafe { system::pread(self.0, into.as_mut_ptr().cast(), into.len(), place as i64) == into.len() as isize }
    }
}

impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: nobody else has it. If there was none, this does nothing.
        unsafe { system::close(self.0) };
    }
}
