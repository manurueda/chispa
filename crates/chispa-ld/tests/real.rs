//! What rustc compiles now, linked by us and by somebody else. Both programs have to do the same.
//!
//! On a Mac the other one is Apple's linker, and there both programs also run. Elsewhere it is the one of LLVM, which
//! comes with Rust, and a list of names stands for the whole system. Rust for a Mac has to be there: `rustup target add
//! aarch64-apple-darwin`.

use std::borrow::BorrowMut;
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use chispa_image::{Conclusion, Finding, ObjectFiles, check, compare};
use chispa_ld::{First, Input, Place, Program, Shared};
use object::macho::{self, DyldChainedFixupsHeader, LinkeditDataCommand, Nlist64};
use object::read::archive::ArchiveFile;
use object::read::macho::{MachOFile64, MachOSection64, Nlist, Section as _};
use object::{LittleEndian, Object, ObjectKind, ObjectSection, ObjectSymbol, SymbolSection};
use tempfile::TempDir;

/// Whether Apple's linker is here.
const IS_MAC: bool = cfg!(target_os = "macos");

/// Has panics that go through functions with something to clean up, variables for each thread, a table of functions,
/// data that changes, and much of what the system offers.
const SOURCE: &str = r#"
unsafe extern "C" { safe fn c_answer(it: i32) -> i32; }

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, mpsc};

thread_local!(static DEPTH: Cell<u32> = const { Cell::new(7) });
thread_local!(static WORDS: RefCell<Vec<String>> = RefCell::default());
static CALLS: AtomicU32 = AtomicU32::new(3);
static TABLE: [fn(u32) -> u32; 3] = [|it| it + 1, |it| it * 2, total];
static NAMES: Mutex<BTreeMap<&str, u32>> = Mutex::new(BTreeMap::new());

pub trait Shape { fn area(&self) -> f64; }
struct Square(f64);
struct Circle(f64);
impl Shape for Square { #[inline(never)] fn area(&self) -> f64 { self.0 * self.0 } }
impl Shape for Circle { #[inline(never)] fn area(&self) -> f64 { self.0 * self.0 * 3.25 } }

struct Bye(&'static str);
impl Drop for Bye { fn drop(&mut self) { println!("bye {}", self.0); } }

pub fn total(count: u32) -> u32 {
    let _bye = Bye("total");
    let shapes: Vec<Box<dyn Shape>> = (0..count)
        .map(|it| if it % 2 == 0 { Box::new(Square(it.into())) as Box<dyn Shape> } else { Box::new(Circle(it.into())) })
        .collect();
    CALLS.fetch_add(1, Ordering::Relaxed);
    DEPTH.with(|it| it.set(it.get() + count));
    shapes.iter().map(|it| it.area() as u32).sum::<u32>() + DEPTH.with(Cell::get)
}

#[inline(never)]
fn risky(limit: u32) -> u32 {
    let _bye = Bye("risky");
    if total(6) > limit { panic!("too much for {limit}") }
    limit
}

fn threads() -> u32 {
    let (send, receive) = mpsc::channel();
    let shared = Arc::new(Mutex::new(HashMap::new()));
    let all: Vec<_> = (0..4).map(|it| {
        let (send, shared) = (send.clone(), Arc::clone(&shared));
        std::thread::spawn(move || {
            WORDS.with_borrow_mut(|words| words.push(format!("thread {it}")));
            shared.lock().unwrap().insert(it, WORDS.with_borrow(|words| words.join(" ")));
            send.send(TABLE[it as usize % 2](it)).unwrap();
        })
    }).collect();
    drop(send);
    all.into_iter().for_each(|it| it.join().unwrap());
    receive.iter().sum::<u32>() + shared.lock().unwrap().len() as u32
}

pub fn all() {
    let caught = std::panic::catch_unwind(|| risky(10));
    NAMES.lock().unwrap().insert("one", total(4));
    println!("{} {:?} {} {:?}", TABLE[2](3), caught.is_ok(), threads(), NAMES.lock().unwrap());
    let path = std::env::temp_dir().join(format!("chispa-ld-{}", std::process::id()));
    std::fs::File::create(&path).unwrap().write_all(b"kept").unwrap();
    println!("{:?} {:?}", std::fs::read_to_string(&path).unwrap(), "3.5e2".parse::<f64>());
    std::fs::remove_file(&path).unwrap();
    println!("{:?}", std::net::TcpStream::connect("127.0.0.1:0").is_err());
    println!("{:?}", (0..6).map(|it| c_answer(it)).collect::<Vec<_>>());
}
"#;

/// The same for C: something that runs before the program, numbers of several sizes, and variables that several files
/// know.
const C: &str = r#"
int printf(const char *, ...);
struct point { const char *name; int (*change)(int); double size; };
static int calls;
int c_shared;
int c_common[100];
static _Thread_local int depth = 5;
_Thread_local long c_fresh;

__attribute__((constructor)) static void before_main(void) { calls = 40; }
__attribute__((cold, noinline)) static int rare(int it) { return printf("rare %d\n", it); }
static int twice(int it) { return 2 * it; }
static const struct point POINTS[] = {{"one", twice, 1.5}, {"two", rare, 2.25}, {"one", twice, 1e100}};

int c_answer(int it) {
    const struct point *point = &POINTS[it % 3];
    calls += it;
    depth += calls;
    c_fresh += depth;
    c_shared = point->change(it);
    c_common[it] = c_shared;
    switch (it) {
        case 0: return 7;
        case 1: return calls;
        case 2: return printf("%s %f\n", point->name, point->size * 3.7);
        case 3: return depth;
        case 4: return c_common[2];
        default: return (int)c_fresh;
    }
}
"#;

const MAIN: &str = "fn main() { all(); if std::env::args().count() > 1 { risky(1); } }";

const TESTS: &str =
    "#[test] fn everything_works() { all(); } #[test] #[should_panic] fn some_things_do_not() { risky(1); }";

/// Keeps the files that rustc gives to a linker, because it removes them afterwards. Then it links, if it can.
const LINKER: &str = r#"#!/bin/sh
# The one that was made from C comes first.
set -- c.o "$@"
mkdir given
at=1000
for word in "$@"; do
    case $word in
        *.o | *.rlib | *.dylib) at=$((at + 1)); mkdir given/$at; cp "$word" given/$at/ ;;
    esac
done
"#;

/// What makes an object file for a Mac out of C, and what makes one out of Rust and wants a program of it. Without an
/// option Apple's compiler lets several files define the same variable, and ours leaves that to Apple's linker.
const CC: &str = if IS_MAC {
    "cc -fno-common -arch arm64 -mmacosx-version-min=11.0"
} else {
    "clang -fno-common --target=arm64-apple-macos11"
};
const RUSTC: &str = "rustc program.rs -o theirs --edition 2024 --target aarch64-apple-darwin";

/// A folder with a program that two linkers have made.
struct Shop {
    folder: TempDir,
    /// The object files of the program, and then the libraries.
    given: Vec<PathBuf>,
    /// What the program has in another file.
    part: Option<Part>,
    /// Whether the program says where debuggers find more.
    is_for_debuggers: bool,
}

/// The standard library as a library of the system's loader. It is what a program shares with others if rustc has to
/// link it in two parts.
struct Part {
    path: PathBuf,
    /// What programs call it.
    name: String,
    /// The name from which all the others are found.
    anchor: String,
    places: HashMap<String, Place>,
}

impl Part {
    fn read(path: &Path) -> Self {
        let bytes = fs::read(path).unwrap();
        let file = object::File::parse(&*bytes).unwrap();
        let offered = || file.symbols().filter(|it| it.is_definition() && it.is_global());
        // There is one in every version, and no program asks for it.
        let anchor = offered().find(|it| it.name().unwrap().starts_with("_rust_metadata_std_")).unwrap();
        let of_threads = file.section_by_name("__thread_vars").unwrap().index();
        let place = |it: object::Symbol| {
            let distance = it.address() as i64 - anchor.address() as i64;
            let is_of_thread = it.section_index() == Some(of_threads);
            (it.name().unwrap().to_owned(), Place { distance: distance.try_into().unwrap(), is_of_thread })
        };
        Self {
            path: path.into(),
            name: format!("@rpath/{}", path.file_name().unwrap().display()),
            anchor: anchor.name().unwrap().into(),
            places: offered().map(place).collect(),
        }
    }
}

impl Shop {
    /// Compiles a program, and has the other linker link it.
    #[track_caller]
    fn new(source: &str, options: &str) -> Self {
        let is_for_debuggers = options.contains("debuginfo");
        let mut shop = Self { folder: tempfile::tempdir().unwrap(), given: Vec::new(), part: None, is_for_debuggers };
        fs::write(shop.path("c.c"), C).unwrap();
        shop.run(command(&format!("{CC} -g -O1 -c c.c -o c.o")));
        fs::write(shop.path("program.rs"), source).unwrap();
        fs::write(shop.path("linker"), LINKER.to_owned() + if IS_MAC { "exec cc \"$@\"\n" } else { "" }).unwrap();
        fs::set_permissions(shop.path("linker"), PermissionsExt::from_mode(0o755)).unwrap();
        // As Cargo does it, but with the newer format for addresses, as in what changes of a program in two parts.
        let strip = if is_for_debuggers { "" } else { "-C link-arg=-Wl,-S" };
        let mut rustc = command(&format!("{RUSTC} -C link-arg=-Wl,-fixup_chains {strip} {options}"));
        rustc.arg("-C").arg(format!("linker={}", shop.path("linker").display()));
        if !IS_MAC {
            // There is no SDK, and nobody will look at it.
            rustc.env("SDKROOT", shop.folder.path());
        }
        shop.run(&mut rustc);
        let files = |folder: PathBuf| fs::read_dir(folder).unwrap().map(|it| it.unwrap().path());
        shop.given = files(shop.path("given")).flat_map(files).collect();
        shop.given.sort();
        shop.part =
            shop.given.iter().find(|it| it.extension().is_some_and(|it| it == "dylib")).map(|it| Part::read(it));
        assert_eq!(shop.part.is_some(), options.contains("prefer-dynamic"));
        if !IS_MAC {
            shop.link_elsewhere();
        }
        shop
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// Runs a command that has to work.
    #[track_caller]
    fn run(&self, mut command: impl BorrowMut<Command>) {
        let command = command.borrow_mut().current_dir(&self.folder);
        let output = command.output().unwrap();
        let [said, errors] = [output.stdout, output.stderr].map(|it| String::from_utf8_lossy(&it).into_owned());
        assert!(output.status.success(), "{command:?}: {said}{errors}");
    }

    /// Links with the linker of LLVM.
    fn link_elsewhere(&self) {
        let names: Vec<_> = self.missing().iter().map(|it| format!("'{it}'")).collect();
        let system = format!(
            "--- !tapi-tbd\ntbd-version: 4\ntargets: [ arm64-macos ]\ninstall-name: '/usr/lib/libSystem.B.dylib'\n\
             current-version: 1351\nexports:\n  - targets: [ arm64-macos ]\n    symbols: [ {} ]\n...\n",
            names.join(", ")
        );
        fs::write(self.path("libSystem.tbd"), system).unwrap();
        let strip = if self.is_for_debuggers { "" } else { "-S" };
        let system = "-arch arm64 -platform_version macos 12.0 15.4 -fixup_chains";
        // It leaves the instructions as they are, like ours. Where it needs fewer, a register can keep an old address,
        // and `compare` does not know that nobody reads it any more.
        let rest = format!("-ignore_optimization_hints -dead_strip {strip} -o theirs");
        let words = format!("{} {system} {rest}", lld().display());
        // The system comes after the shared part, as rustc says it.
        self.run(command(&words).args(&self.given).arg("libSystem.tbd"));
    }

    /// The names that some file wants and none defines.
    fn missing(&self) -> BTreeSet<String> {
        let (mut wanted, mut defined) = (BTreeSet::new(), BTreeSet::new());
        let mut read = |bytes: &[u8]| {
            // The metadata of Rust are in the libraries too, and they are not an object file.
            let Ok(file) = object::File::parse(bytes) else { return };
            // What the shared part takes from the system is no matter of whoever uses it.
            let is_part = file.kind() == ObjectKind::Dynamic;
            for symbol in file.symbols().filter(|it| if it.is_undefined() { !is_part } else { it.is_global() }) {
                let names = if symbol.is_undefined() { &mut wanted } else { &mut defined };
                names.insert(symbol.name().unwrap().to_owned());
            }
        };
        for path in &self.given {
            let bytes = fs::read(path).unwrap();
            match ArchiveFile::parse(&*bytes) {
                Ok(library) => library.members().for_each(|it| read(it.unwrap().data(&*bytes).unwrap())),
                Err(_) => read(&bytes),
            }
        }
        &wanted - &defined
    }

    fn inputs(&self, extension: &str) -> Vec<Input> {
        let paths = self.given.iter().filter(|it| it.extension().is_some_and(|it| it == extension));
        paths.map(|it| Input::read(it.display().to_string(), fs::read(it).unwrap()).unwrap()).collect()
    }

    /// Links with ours, which has to know everything that is there.
    #[track_caller]
    fn link(&self) -> Vec<u8> {
        let part = self.part.as_ref();
        let first = First::read(&fs::read(self.path("theirs")).unwrap(), part.map_or("", |it| &it.name)).unwrap();
        let (objects, libraries) = (self.inputs("o"), self.inputs("rlib"));
        let place = |name: &str| Ok(part.and_then(|it| it.places.get(name).copied()));
        let program = Program {
            objects: &objects.iter().collect::<Vec<_>>(),
            libraries: &libraries.iter().collect::<Vec<_>>(),
            shared: part.map(|it| Shared { name: &it.name, anchor: &it.anchor, place: &place, wants: &[] }),
            first: &first,
            name: "ours",
            run_paths: &[],
            is_for_debuggers: self.is_for_debuggers,
        };
        chispa_ld::write(&program).unwrap()
    }

    /// Runs one of the two programs, and gives how it ended and what it said, without what changes each time.
    fn say(&self, program: &str, arguments: &str) -> String {
        let mut command = command(&format!("{} {arguments}", self.path(program).display()));
        if let Some(part) = &self.part {
            command.env("DYLD_LIBRARY_PATH", part.path.parent().unwrap());
        }
        let output = command.env("RUST_BACKTRACE", "1").current_dir(&self.folder).output().unwrap();
        let text = [output.stdout, output.stderr].map(|it| String::from_utf8_lossy(&it).into_owned()).concat();
        let text: Vec<_> = text.lines().map(without_what_changes).collect();
        format!("{:?}\n{}", output.status, text.join("\n"))
    }
}

/// A command, from words without spaces.
fn command(words: &str) -> Command {
    let mut words = words.split_whitespace();
    let mut command = Command::new(words.next().unwrap());
    command.args(words);
    command
}

/// A line without how long something took, and without the number of a thread.
fn without_what_changes(line: &str) -> &str {
    let line = line.split_once("finished in ").map_or(line, |it| it.0);
    if line.starts_with("thread '") { line.rsplit_once(") ").map_or(line, |it| it.1) } else { line }
}

/// The linker of LLVM, for programs of a Mac.
fn lld() -> PathBuf {
    let ask = |what: [&str; 2]| String::from_utf8(Command::new("rustc").args(what).output().unwrap().stdout).unwrap();
    let (sysroot, about) = (ask(["--print", "sysroot"]), ask(["-v", "-V"]));
    let host = about.lines().find_map(|it| it.strip_prefix("host: ")).unwrap();
    Path::new(sysroot.trim()).join(format!("lib/rustlib/{host}/bin/gcc-ld/ld64.lld"))
}

/// The names of a program, each with the section where it is and with who can see it.
fn names(program: &[u8]) -> Vec<String> {
    let file = object::File::parse(program).unwrap();
    let section = |it: SymbolSection| match it {
        SymbolSection::Section(at) => file.section_by_index(at).unwrap().name().unwrap().to_owned(),
        _ => "outside".into(),
    };
    // Apple's linker takes away what LLVM puts behind a name that another part of the crate needs.
    let own = |it: &str| it.split_once(".llvm.").map_or(it, |it| it.0).to_owned();
    let name = |it: object::Symbol| format!("{} {} {:?}", own(it.name().unwrap()), section(it.section()), it.scope());
    // Of a text that is there several times, each linker chooses which copies keep their names. What each text says is
    // for `compare`.
    let is_text = |it: &object::Symbol| section(it.section()) == "__cstring";
    let mut all: Vec<_> = file.symbols().filter(|it| !is_text(it)).map(name).collect();
    all.sort();
    all
}

/// What the loader and other tools have to know about each section of a program, and how large it is. Each linker has
/// its own order, fills in its own way what is left between two constants or after the last variable of a thread, keeps
/// more or fewer copies of a text, and puts how to unwind the stack in pages of its own. Whether what is there is right
/// is for `check` and `compare`.
fn sections(program: &[u8]) -> Vec<String> {
    let file = MachOFile64::<LittleEndian>::parse(program).unwrap();
    let section = |it: MachOSection64<LittleEndian>| {
        let it = it.macho_section();
        let [segment, name] = [it.segment_name(), it.name()].map(String::from_utf8_lossy);
        let (power, flags) = (it.align(LittleEndian), it.flags(LittleEndian));
        let is_its_own = ["__const", "__cstring", "__thread_bss", "__unwind_info"].contains(&&*name);
        let size = if is_its_own { "some".into() } else { it.size(LittleEndian).to_string() };
        format!("{segment},{name}: {size} bytes, 2 to the power of {power}, {flags:#x}")
    };
    let mut all: Vec<_> = file.sections().map(section).collect();
    all.sort();
    all
}

/// What Apple's linker writes for debuggers, without where anything is. The object files are in order. Of the functions
/// and variables of each one the order says nothing, and Apple's linker goes by where it has put them.
fn notes(program: &[u8]) -> Vec<String> {
    let file = MachOFile64::<LittleEndian>::parse(program).unwrap();
    let table = file.macho_symbol_table();
    let note = |it: &Nlist64<_>| {
        let kind = it.n_type.stab()?;
        let name = String::from_utf8_lossy(it.name(LittleEndian, table.strings()).unwrap()).into_owned();
        // Only the end of a function has a number that is not a place. And ours has the copies of the object files.
        let size = if kind == macho::N_FUN && name.is_empty() { it.n_value.get(LittleEndian) } else { 0 };
        let name = if kind == macho::N_OSO { without_folders(&name) } else { &name };
        Some(format!("{kind:?} {} {:?} {size} {name}", it.n_sect, it.n_desc.get(LittleEndian)))
    };
    let all: Vec<_> = table.iter().filter_map(note).collect();
    let is = |it: &str, kinds: [&str; 2]| kinds.iter().any(|kind| it.starts_with(kind));
    // There are four for each function, from where it begins to where it ends.
    let mut all: Vec<_> = all.chunk_by(|one, _| is(one, ["N_BNSYM", "N_FUN"])).map(|it| it.join(" ")).collect();
    let is_of_file = |it: &str| is(it, ["N_SO", "N_OSO"]);
    all.chunk_by_mut(|one, other| !is_of_file(one) && !is_of_file(other)).for_each(<[_]>::sort);
    all
}

/// What a panic takes from them: how long each function is, and in which object file there is more about it.
fn functions(program: &[u8]) -> Vec<String> {
    let map = object::File::parse(program).unwrap().object_map();
    let text = |it: &[u8]| String::from_utf8_lossy(it).into_owned();
    // If a function has several names, LLVM's linker says its size only with one of them.
    let mut sizes = HashMap::new();
    for it in map.symbols() {
        let size = sizes.entry(it.address()).or_insert(0);
        *size = it.size().max(*size);
    }
    let function = |it: &object::read::ObjectMapEntry| {
        let (file, name) = (it.object(&map), text(it.name()));
        let size = if IS_MAC { it.size() } else { sizes[&it.address()] };
        format!("{name} {size:#x} {} {:?}", without_folders(&text(file.path())), file.member().map(text))
    };
    // It also has the lists of what each function has to clean up, and no debugger looks for them.
    let is_list = |it: &object::read::ObjectMapEntry| it.name().starts_with(b"GCC_except_table");
    let mut all: Vec<_> = map.symbols().iter().filter(|it| IS_MAC || !is_list(it)).map(function).collect();
    all.sort();
    all
}

fn without_folders(path: &str) -> &str {
    path.rsplit('/').next().unwrap()
}

/// Shows only the first difference, because the rest are often thousands of lines.
#[track_caller]
fn are_the_same(theirs: &[String], ours: &[String]) {
    let first = theirs.iter().zip(ours).take_while(|(one, other)| one == other).count();
    let near = |all: &[String]| all[first.saturating_sub(3)..all.len().min(first + 5)].to_vec();
    assert!(theirs == ours, "theirs: {:#?}\nours: {:#?}", near(theirs), near(ours));
}

/// Has a program ask its shared part for one name, and for everything else by its distance from there, as ours does. No
/// other linker writes that, and for [`compare`] another name is another thing. Nothing else changes, so the signature
/// is wrong afterwards.
fn aim(program: &mut [u8], part: &Part) {
    let file = MachOFile64::<LittleEndian>::parse(&*program).unwrap();
    let mut commands = file.macho_load_commands().unwrap().map(Result::unwrap);
    let command = commands.find(|it| it.cmd() == macho::LC_DYLD_CHAINED_FIXUPS).unwrap();
    let command = *command.data::<LinkeditDataCommand<LittleEndian>>().unwrap();
    let chains = command.chained_fixups(LittleEndian, &*program).unwrap();
    let (mut wants, mut names) = (Vec::new(), vec![0]);
    for import in chains.imports(LittleEndian).unwrap() {
        let import = import.unwrap();
        // The shared part is the first library that a program loads.
        let (name, distance) = match import.dylib.0 {
            1 => (part.anchor.as_bytes(), part.places[str::from_utf8(import.name).unwrap()].distance),
            _ => (import.name, 0),
        };
        let word = u32::from(import.dylib.0 as u8) | u32::from(import.weak_import) << 8 | (names.len() as u32) << 9;
        wants.extend([word.to_le_bytes(), (distance + import.addend as i32).to_le_bytes()].concat());
        names.extend([name, b"\0"].concat());
    }
    let imports = chains.header().imports_offset.get(LittleEndian) as usize;

    let place = &mut program[command.dataoff.get(LittleEndian) as usize..];
    let (header, _) = object::from_bytes_mut::<DyldChainedFixupsHeader<LittleEndian>>(place).unwrap();
    header.imports_format.set(LittleEndian, macho::DYLD_CHAINED_IMPORT_ADDEND);
    header.symbols_offset.set(LittleEndian, (imports + wants.len()) as u32);
    // There is room for it, because the names that go away are longer.
    let place = &mut place[..command.datasize.get(LittleEndian) as usize][imports..];
    place[..wants.len() + names.len()].copy_from_slice(&[wants, names].concat());
}

/// Links a program twice, and expects both to be the same but for their addresses.
#[track_caller]
fn both_are_the_same(source: &str, options: &str) {
    let shop = Shop::new(source, options);
    let (mut theirs, ours) = (fs::read(shop.path("theirs")).unwrap(), shop.link());
    fs::write(shop.path("ours"), &ours).unwrap();
    let report = check(&ours, &mut ObjectFiles::default());
    // Only the shared part knows what is at each distance, and it says the same of both programs.
    let is_known = |it: &Finding| shop.part.is_some() && ["fixups/slot", "branches/stub"].contains(&it.rule);
    assert!(report.broken.is_empty() && report.not_checked.iter().all(is_known), "{report:#?}");
    if let Some(part) = &shop.part {
        aim(&mut theirs, part);
    }
    for (one, other) in [(&theirs, &ours), (&ours, &theirs)] {
        let comparison = compare(one, other);
        assert_eq!(comparison.conclusion(), Conclusion::Equivalent, "{comparison:#?}");
    }
    are_the_same(&names(&theirs), &names(&ours));
    are_the_same(&functions(&theirs), &functions(&ours));
    assert_eq!(functions(&ours).is_empty(), !shop.is_for_debuggers);
    // The others have an order of their own, and other rules for what is there only to fill a place.
    if IS_MAC {
        both_say_the_same(&shop, options);
        are_the_same(&sections(&theirs), &sections(&ours));
        are_the_same(&notes(&theirs), &notes(&ours));
    }
}

/// Runs both programs, also when they end with a panic that says where it was.
#[track_caller]
fn both_say_the_same(shop: &Shop, options: &str) {
    fs::set_permissions(shop.path("ours"), PermissionsExt::from_mode(0o755)).unwrap();
    shop.run(command("/usr/bin/codesign --verify --strict ours"));
    let arguments = if options.contains("--test") { ["--test-threads=1", "some"] } else { ["", "panic"] };
    for arguments in arguments {
        let [theirs, ours] = ["theirs", "ours"].map(|it| shop.say(it, arguments));
        assert_eq!(theirs, ours, "with {arguments:?}");
    }
}

#[test]
fn an_unoptimized_program_is_the_same_with_both() {
    both_are_the_same(&[SOURCE, MAIN].concat(), "");
}

#[test]
fn a_program_with_debug_information_is_the_same_with_both() {
    both_are_the_same(&[SOURCE, MAIN].concat(), "-C debuginfo=2 -C split-debuginfo=unpacked");
}

/// As in a debug build, where everything that nobody edits is in another file.
#[test]
fn what_changes_of_a_program_is_the_same_with_both() {
    both_are_the_same(&[SOURCE, MAIN].concat(), "-C prefer-dynamic -C debuginfo=2 -C split-debuginfo=unpacked");
}

#[test]
fn an_optimized_program_is_the_same_with_both() {
    both_are_the_same(&[SOURCE, MAIN].concat(), "-C opt-level=3");
}

#[test]
fn a_program_as_small_as_it_can_be_is_the_same_with_both() {
    both_are_the_same(&[SOURCE, MAIN].concat(), "-C opt-level=z -C codegen-units=1");
}

#[test]
fn a_program_that_stops_at_a_panic_is_the_same_with_both() {
    both_are_the_same(&[SOURCE, MAIN].concat(), "-C panic=abort");
}

#[test]
fn the_tests_of_a_crate_are_the_same_with_both() {
    both_are_the_same(&[SOURCE, TESTS].concat(), "--test -C debuginfo=1 -C split-debuginfo=unpacked");
}
