//! Build scripts that go by something that nobody tells Cargo, one for each kind.
//!
//! Files, folders, variables and programs are in the other tests, because there we can say when they change. Here is what a
//! script can only learn from the system. All of them are downloads of one workspace, so that two builds are enough.

use super::*;
use crate::desk::Compiled;

/// Functions of the system that Rust has no other way to call.
const SYSTEM: &str = r#"
use std::ffi::{c_char, c_int, c_void};

extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    fn gethostname(name: *mut c_char, size: usize) -> c_int;
    fn getloadavg(numbers: *mut f64, count: c_int) -> c_int;
    fn getxattr(path: *const c_char, name: *const c_char, value: *mut c_void, size: usize, at: u32, how: c_int) -> isize;
    fn localtime_r(time: *const i64, parts: *mut c_void) -> *mut c_void;
    fn shm_open(name: *const c_char, how: c_int, ...) -> c_int;
    fn statfs(path: *const c_char, found: *mut c_void) -> c_int;
    fn sysctlbyname(name: *const c_char, old: *mut c_void, size: *mut usize, new: *mut c_void, more: usize) -> c_int;
}
"#;

/// What each one does, and why nobody else gets what comes out of it.
const KINDS: [(&str, &str, &str); 17] = [
    (
        "machine",
        "let mut name = [0; 256]; words(unsafe { gethostname(name.as_mut_ptr(), 256) });",
        "it can use gethostname",
    ),
    (
        "model",
        r#"
        let mut size = 0;
        words(unsafe { sysctlbyname(c"hw.model".as_ptr(), 0 as _, &mut size, 0 as _, 0) });
        "#,
        "it can use sysctlbyname",
    ),
    ("busy", "let mut load = 0.0; words(unsafe { getloadavg(&mut load, 1) });", "it can use getloadavg"),
    (
        "disk",
        r#"let mut disk = [0_u64; 512]; words(unsafe { statfs(c"/".as_ptr(), disk.as_mut_ptr().cast()) });"#,
        "it can use statfs",
    ),
    (
        "attribute",
        r#"words(unsafe { getxattr(c"build.rs".as_ptr(), c"it".as_ptr(), 0 as _, 0, 0, 0) });"#,
        "it can use getxattr",
    ),
    (
        "zone",
        "let mut parts = [0_u64; 16]; words(unsafe { localtime_r(&0, parts.as_mut_ptr().cast()) }.is_null());",
        "it can use localtime_r",
    ),
    ("memory", r#"words(unsafe { shm_open(c"/chispa-nothing".as_ptr(), 0) });"#, "it can use shm_open"),
    ("person", "words(env::home_dir());", "it can use getpwuid_r"),
    ("itself", "words(env::current_exe().is_ok());", "it can use _NSGetExecutablePath"),
    ("process", "words(std::process::id() > 0);", "it can use getpid"),
    ("parent", "words(std::os::unix::process::parent_id() > 0);", "it can use getppid"),
    ("library", r#"words(unsafe { dlopen(c"/usr/lib/libz.dylib".as_ptr(), 1) }.is_null());"#, "it loads a library"),
    (
        "function",
        r#"words(unsafe { dlsym(-2_isize as _, c"getuid".as_ptr()) }.is_null());"#,
        "it asks for a function by its name",
    ),
    (
        "socket",
        r#"words(std::os::unix::net::UnixStream::connect("/var/run/nothing").is_err());"#,
        "it uses the network",
    ),
    ("port", r#"words(std::net::TcpListener::bind("127.0.0.1:0").is_ok());"#, "it can use bind"),
    ("name", r#"words(std::net::ToSocketAddrs::to_socket_addrs("localhost:1").is_ok());"#, "it can use freeaddrinfo"),
    ("kernel", KERNEL, "it can call the kernel by itself"),
];

/// Asks who the parent is, as the function of the system does. Nobody else sees it.
const KERNEL: &str = r#"
    let parent: usize;
    unsafe { std::arch::asm!("svc #0x80", in("x16") 39, lateout("x0") parent, lateout("x1") _) };
    words(parent > 0);
"#;

/// A workspace whose only program has all of these downloads.
fn all(kinds: &[(&str, &str)]) -> Desk {
    let place = |name: &str, file: &str| format!("{DOWNLOADS}/{name}/{file}");
    // What the compiler writes down says which one has run.
    let script = |name: &str, code: &str| {
        TOOLS.replace("--crate-name script", &format!("--crate-name asks_{name}"))
            + SYSTEM
            + &format!("\nfn script() {{\n{code}\n}}\n")
    };
    let mut files = vec![("Cargo.toml".to_owned(), "[workspace]\nmembers = ['tool']\nresolver = '2'\n".to_owned())];
    for (name, code) in kinds {
        files.push((place(name, "Cargo.toml"), package(name, "")));
        files.push((place(name, "build.rs"), script(name, code)));
        files.push((place(name, "src/lib.rs"), "include!(concat!(env!(\"OUT_DIR\"), \"/words.rs\"));\n".into()));
    }
    let needs = kinds.iter().map(|it| format!("{} = {{ path = '../{DOWNLOADS}/{}' }}\n", it.0, it.0));
    files.push(("tool/Cargo.toml".into(), package("tool", &format!("[dependencies]\n{}", needs.collect::<String>()))));
    let says = kinds.iter().map(|it| format!("    println!(\"{} {{}}\", {}::WORDS);\n", it.0, it.0));
    files.push(("tool/src/main.rs".into(), format!("fn main() {{\n{}}}\n", says.collect::<String>())));
    Desk::with(&files.iter().map(|(name, text)| (name.as_str(), text.as_str())).collect::<Vec<_>>())
}

/// Those of them whose script has run.
fn have_run<const N: usize>(compiled: &Compiled, kinds: [&'static str; N]) -> Vec<&'static str> {
    kinds.into_iter().filter(|it| compiled.has(&format!("asks_{it}"))).collect()
}

#[test]
fn what_only_the_system_can_tell_is_asked_in_every_worktree() {
    let desk = all(&KINDS.map(|(name, code, _)| (name, code)));
    let names = KINDS.map(|it| it.0);
    for worktree in ["one", "two"] {
        assert_eq!(have_run(&desk.worktree(worktree).build("build"), names), names, "in {worktree}");
    }
    let runs = runs(&desk);
    for (name, _, reason) in KINDS.iter().filter(|_| shares_everything()) {
        let run = runs.iter().find(|it| it.what == format!("the build script of {name}")).expect(name);
        assert!(run.unshared.as_ref().is_some_and(|it| it.contains(reason)), "{name}: {run:?}");
    }
}

/// We do not notice these, and the documentation of the cache says so. Whoever finds a way to takes them from there and
/// from here.
#[test]
fn what_nobody_sees_is_for_everybody() {
    let kinds = [
        ("chance", "words(std::collections::HashSet::from([1, 2, 3, 4, 5, 6, 7, 8, 9]));"),
        ("cores", "words(std::thread::available_parallelism());"),
        (
            "date",
            r#"fs::write(out("new"), "").unwrap(); words(fs::metadata(out("new")).unwrap().modified().unwrap());"#,
        ),
        ("size", r#"words(fs::metadata("build.rs").unwrap().len());"#),
        ("length", r#"words(out("").as_os_str().len());"#),
    ];
    let desk = all(&kinds);
    let [one, another] = ["one", "another"].map(|name| {
        let worktree = desk.worktree(name);
        let compiled = worktree.build("build");
        let says = Command::new(worktree.path.join("target/debug/tool")).output().unwrap().stdout;
        (have_run(&compiled, kinds.map(|it| it.0)).len(), String::from_utf8(says).unwrap())
    });
    assert_eq!((one.0, another.0), (5, if shares_everything() { 0 } else { 5 }), "{:?}", runs(&desk));
    assert_eq!(one.1 == another.1, shares_everything(), "{}{}", one.1, another.1);
}
