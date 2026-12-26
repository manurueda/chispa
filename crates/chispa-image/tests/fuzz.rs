//! Whatever the bytes are, there is an answer: nothing crashes, nothing takes long and nothing takes much memory.

use chispa_image::{Objects, check, compare};
use chispa_vandal::read_damaged;

const PROGRAMS: [&[u8]; 3] =
    [include_bytes!("files/macos-11"), include_bytes!("files/macos-12"), include_bytes!("files/macos-12-lld")];

/// Where the tables of the last segment start in all of them. The commands are at the beginning.
const TABLES: usize = 0xc000;
const COMMANDS: usize = 0x800;

struct Nowhere;

impl Objects for Nowhere {
    fn times(&mut self, _: &[u8]) -> Vec<u64> {
        Vec::new()
    }
}

fn read(file: &[u8]) {
    check(file, &mut Nowhere);
    PROGRAMS.iter().for_each(|it| _ = compare(it, file));
}

#[test]
fn a_damaged_program_never_breaks_anything() {
    read_damaged(&PROGRAMS, read);
}

/// Most of a program is code. These are the numbers that say where everything is.
#[test]
fn damaged_commands_never_break_anything() {
    read_damaged(&PROGRAMS.map(|it| &it[..COMMANDS]), |commands| {
        PROGRAMS.iter().for_each(|it| read(&[commands, &it[COMMANDS..]].concat()));
    });
}

#[test]
fn damaged_tables_never_break_anything() {
    read_damaged(&PROGRAMS.map(|it| &it[TABLES..]), |tables| {
        PROGRAMS.iter().for_each(|it| read(&[&it[..TABLES], tables].concat()));
    });
}
