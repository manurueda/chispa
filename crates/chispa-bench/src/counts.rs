//! What a command does, counted: which programs start because of it, and what our own does with files.
//!
//! A clock says little on a machine that others use too, and these numbers are the same on any of them. On Linux
//! `strace` writes down the calls to the system, in a file for each thread, and this reads those files. Everything
//! takes longer with it, so whoever counts does not time.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::{fs, io};

/// How to start `strace`. Two things go after this: how the names of its files begin, as in `folder/t`, and the
/// command.
pub const STRACE: [&str; 8] = [
    "strace",
    "-ff",
    "-qq",
    // With the path of every file that is open.
    "-y",
    // Whatever does not count does not wait for it.
    "--seccomp-bpf",
    "-e",
    "trace=%file,%process,read,pread64,readv,preadv,write,pwrite64,writev,copy_file_range,sendfile",
    "-o",
];

/// The other programs whose starts count, whoever starts them. What a linker starts is not the same on every machine.
const TOOLS: [&str; 2] = ["cargo", "rustc"];

/// Those that ask whether something is there, or what it is like.
const LOOKS: [&str; 9] =
    ["stat", "lstat", "statx", "newfstatat", "access", "faccessat", "faccessat2", "readlink", "readlinkat"];

/// Those that make, change, move or delete something.
const CHANGES: [&str; 17] = [
    "creat",
    "rename",
    "renameat",
    "renameat2",
    "link",
    "linkat",
    "symlink",
    "symlinkat",
    "unlink",
    "unlinkat",
    "mkdir",
    "mkdirat",
    "rmdir",
    "truncate",
    "chmod",
    "fchmodat",
    "utimensat",
];

/// How much there is of something for each file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tally(BTreeMap<String, u64>);

impl Tally {
    /// For all of them together.
    pub fn total(&self) -> u64 {
        self.0.values().sum()
    }

    /// Where there is most of it. All the files of a folder go together, and folders whose names are the same but for
    /// their numbers.
    pub fn most(&self, many: usize) -> Vec<(String, u64)> {
        let mut kinds = BTreeMap::<String, u64>::new();
        self.0.iter().for_each(|(path, count)| *kinds.entry(kind(folder(path))).or_default() += count);
        let mut kinds: Vec<_> = kinds.into_iter().collect();
        kinds.sort_by_key(|it| std::cmp::Reverse(it.1));
        kinds.truncate(many);
        kinds
    }

    fn add(&mut self, path: String, count: u64) {
        *self.0.entry(path).or_default() += count;
    }
}

/// The folder of a file, or the name of a program.
fn folder(path: &str) -> &str {
    path.rfind('/').map_or(path, |at| &path[..=at])
}

/// A path with an asterisk in the place of each number, also of those that are written with letters.
fn kind(path: &str) -> String {
    let is_number = |it: &&str| it.bytes().any(|it| it.is_ascii_digit());
    let words = path.split_inclusive(|it: char| !it.is_ascii_alphanumeric()).flat_map(|word| {
        let end = word.trim_end_matches(|it: char| !it.is_ascii_alphanumeric()).len();
        let (word, rest) = word.split_at(end);
        [Some(word).filter(|it| !is_number(it)).unwrap_or("*"), rest]
    });
    words.collect()
}

/// What a command did, with everything that it started.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counts {
    /// How often each program started: ours, whatever it starts, and the tools.
    pub started: Tally,
    /// Files and folders that our program opened only to read them.
    pub opened: Tally,
    /// Times that it asked about something without opening it, or wanted to open what is not there.
    pub looked: Tally,
    /// Times that it made, changed, moved or deleted something, or opened it for that.
    pub changed: Tally,
    /// Bytes that it read.
    pub read: Tally,
    /// Bytes that it wrote.
    pub written: Tally,
}

impl Counts {
    /// Reads what [`STRACE`] has left in a folder where there was nothing else. Of what is done with files only what
    /// the program with the name `ours` does counts, wherever it was started. What a compiler does is its own business.
    pub fn read(folder: &Path, ours: &str) -> io::Result<Self> {
        let mut threads = Threads::new();
        for file in fs::read_dir(folder)? {
            let path = file?.path();
            let number = path.extension().and_then(|it| it.to_str()?.parse().ok());
            let number = number.ok_or_else(|| io::Error::other(format!("{} is of no thread", path.display())))?;
            threads.insert(number, String::from_utf8_lossy(&fs::read(&path)?).into_owned());
        }
        let started: BTreeSet<u32> = threads.values().flat_map(|it| calls(it)).filter_map(|it| it.child()).collect();
        let first = threads.keys().find(|it| !started.contains(it));
        let first = *first.ok_or_else(|| io::Error::other("nothing has started"))?;
        let mut counts = Self::default();
        counts.follow(&threads, first, "", ours);
        Ok(counts)
    }

    /// The numbers to compare: what each of them is, how much it is, and where it comes from.
    pub fn numbers(&self) -> [(&'static str, u64, &Tally); 7] {
        let rustc = self.started.0.get("rustc").copied().unwrap_or(0);
        [
            ("programs started", self.started.total(), &self.started),
            ("of them rustc", rustc, &self.started),
            ("files opened", self.opened.total(), &self.opened),
            ("looked at", self.looked.total(), &self.looked),
            ("changed", self.changed.total(), &self.changed),
            ("KB read", self.read.total() / 1024, &self.read),
            ("KB written", self.written.total() / 1024, &self.written),
        ]
    }

    /// Goes through what a thread did, and through everything that it started, thread or process.
    fn follow(&mut self, threads: &Threads, thread: u32, program: &str, ours: &str) {
        let mut program = program.to_owned();
        for call in threads.get(&thread).into_iter().flat_map(|it| calls(it)) {
            if let Some(child) = call.child() {
                self.follow(threads, child, &program, ours);
            } else if call.name == "execve" && call.result == 0 {
                let next = call.file().rsplit('/').next().unwrap_or_default().to_owned();
                if program == ours || next == ours || TOOLS.contains(&next.as_str()) {
                    self.started.add(next.clone(), 1);
                }
                program = next;
            } else if program == ours {
                self.count(&call);
            }
        }
    }

    fn count(&mut self, call: &Call) {
        let file = call.file();
        // What the kernel says of itself and of others depends on who else is there. A pipe is no file.
        if !file.starts_with('/') || ["/proc/", "/sys/", "/dev/"].iter().any(|it| file.starts_with(it)) {
            return;
        }
        // Rust can also have what it needs to build for a Mac, and only some of our jobs install it. We look at all
        // that a toolchain has, and this is Linux.
        if file.contains("-apple-darwin") {
            return;
        }
        let bytes = u64::try_from(call.result).unwrap_or(0);
        match call.name {
            "open" | "openat" if call.writes() => self.changed.add(file, 1),
            "open" | "openat" if call.result >= 0 => self.opened.add(file, 1),
            "open" | "openat" => self.looked.add(file, 1),
            "read" | "pread64" | "readv" | "preadv" => self.read.add(file, bytes),
            "write" | "pwrite64" | "writev" => self.written.add(file, bytes),
            // The system copies from one file to another.
            "copy_file_range" | "sendfile" => {
                self.read.add(file.clone(), bytes);
                self.written.add(file, bytes);
            }
            name if LOOKS.contains(&name) => self.looked.add(file, 1),
            name if CHANGES.contains(&name) => self.changed.add(file, 1),
            _ => {}
        }
    }
}

/// What `strace` wrote about each thread, by its number.
type Threads = BTreeMap<u32, String>;

fn calls(thread: &str) -> impl Iterator<Item = Call<'_>> {
    thread.lines().filter_map(Call::read)
}

/// A call to the system, on one line: `openat(AT_FDCWD</folder>, "file", O_RDONLY) = 3</folder/file>`.
struct Call<'a> {
    name: &'a str,
    words: &'a str,
    result: i64,
}

impl<'a> Call<'a> {
    /// Nothing if it is something else, such as a signal, or a call that never came back.
    fn read(line: &'a str) -> Option<Self> {
        let (name, rest) = line.split_once('(')?;
        let (words, result) = rest.rsplit_once(" = ")?;
        let end = result.find(|it: char| !it.is_ascii_digit() && it != '-').unwrap_or(result.len());
        Some(Self { name, words, result: result[..end].parse().ok()? })
    }

    /// The number of the thread or process that it started.
    fn child(&self) -> Option<u32> {
        let starts = ["clone", "clone3", "fork", "vfork"].contains(&self.name);
        u32::try_from(self.result).ok().filter(|it| starts && *it > 0)
    }

    fn writes(&self) -> bool {
        ["O_WRONLY", "O_RDWR", "O_CREAT"].iter().any(|it| self.words.contains(it))
    }

    /// The file that it is about: the one that it names, from the folder that it names, or one that is open.
    fn file(&self) -> String {
        // What is in quotes there is what goes through the file.
        let has_name = !["read", "pread64", "write", "pwrite64", "readv", "preadv", "writev"].contains(&self.name);
        let name = self.quoted().filter(|_| has_name).unwrap_or_default();
        match self.open_file() {
            Some(open) if name.is_empty() => open.into(),
            Some(folder) if !name.starts_with('/') => format!("{folder}/{name}"),
            _ => name.into(),
        }
    }

    /// The path in `3</folder/file>, …`, or in `AT_FDCWD</folder>, …`.
    fn open_file(&self) -> Option<&'a str> {
        let (number, rest) = self.words.split_once('<')?;
        let is_open = number == "AT_FDCWD" || number.bytes().all(|it| it.is_ascii_digit());
        rest.split_once('>').map(|it| it.0).filter(|_| is_open)
    }

    /// The first thing in quotes. A quote inside of it comes after a backslash.
    fn quoted(&self) -> Option<&'a str> {
        let (_, rest) = self.words.split_once('"')?;
        let mut quotes = rest.match_indices('"').map(|it| it.0);
        quotes.find(|at| !rest[..*at].ends_with('\\')).map(|end| &rest[..end])
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// As `strace` 6.19 writes, with less of everything. `ours` has another thread, and it starts Git and a compiler,
    /// which starts `ours` again.
    const THREADS: [(u32, &str); 5] = [
        (
            10,
            r#"execve("/w/bin/ours", ["ours", "test"], 0x7ffd5b0 /* 40 vars */) = 0
openat(AT_FDCWD</w>, "/lib/libc.so.6", O_RDONLY|O_CLOEXEC) = 3</lib/libc.so.6>
read(3</lib/libc.so.6>, "\177ELF\2\1\1\3\0"..., 832) = 832
statx(0, NULL, AT_STATX_SYNC_AS_STAT, STATX_ALL, NULL) = -1 EFAULT (Bad address)
clone3({flags=CLONE_VM|CLONE_THREAD, child_tid=0x7f3, exit_signal=0} => {parent_tid=[11]}, 88) = 11
openat(AT_FDCWD</w>, "/proc", O_RDONLY|O_DIRECTORY) = 4</proc>
openat(4</proc>, "1", O_RDONLY|O_PATH|O_DIRECTORY) = 5</proc/1>
vfork()                                 = 12
read(5<pipe:[23848]>, "/w\n", 4096)     = 3
clone3({flags=CLONE_VM|CLONE_VFORK, exit_signal=SIGCHLD, stack=0x7ff} => {parent_tid=[0]}, 88) = 13
openat(AT_FDCWD</w>, "notes", O_WRONLY|O_CREAT|O_TRUNC|O_CLOEXEC, 0666) = 6</w/notes>
write(6</w/notes>, "a = \"b\" (c)"..., 3000) = 3000
utimensat(6</w/notes>, NULL, [UTIME_OMIT, {tv_sec=1798126147, tv_nsec=184275}], 0) = 0
rename("/w/notes", "/w/notes-1")        = 0
--- SIGCHLD {si_signo=SIGCHLD, si_code=CLD_EXITED, si_pid=13, si_uid=1001, si_status=0} ---
wait4(13, 0x7ffd1, WNOHANG, NULL)       = ? ERESTARTSYS (To be restarted if SA_RESTART is set)
+++ exited with 0 +++
"#,
        ),
        (
            11,
            r#"statx(AT_FDCWD</w>, "src/lib.rs", AT_STATX_SYNC_AS_STAT, STATX_ALL, {stx_mask=STATX_ALL, stx_size=3}) = 0
statx(4</w/src/lib.rs>, "", AT_STATX_SYNC_AS_STAT|AT_EMPTY_PATH, STATX_ALL, {stx_mask=STATX_ALL}) = 0
readlink("/w/src", 0x7ffd0, 1023)       = -1 EINVAL (Invalid argument)
openat(7</w/src>, "gone.rs", O_RDONLY|O_CLOEXEC) = -1 ENOENT (No such file or directory)
openat(AT_FDCWD</w>, "/w/src", O_RDONLY|O_NONBLOCK|O_CLOEXEC|O_DIRECTORY) = 7</w/src>
statx(AT_FDCWD</w>, "/rust/lib/rustlib/aarch64-apple-darwin/lib/libstd-9f.rlib", 0, STATX_ALL, {stx_size=3}) = 0
"#,
        ),
        (
            12,
            r#"openat(AT_FDCWD</w>, "/w/log", O_RDWR|O_CLOEXEC) = 3</w/log>
execve("/usr/bin/git", ["git", "rev-parse"], 0x7ffd /* 9 vars */) = 0
openat(AT_FDCWD</w>, ".git/HEAD", O_RDONLY) = 3</w/.git/HEAD>
"#,
        ),
        (
            13,
            r#"execve("/usr/local/bin/rustc", ["rustc"], 0x7ffd /* 9 vars */) = -1 ENOENT (No such file or directory)
execve("/rust/bin/rustc", ["rustc"], 0x7ffd /* 9 vars */) = 0
openat(AT_FDCWD</w>, "src/lib.rs", O_RDONLY|O_CLOEXEC) = 3</w/src/lib.rs>
clone(child_stack=NULL, flags=CLONE_CHILD_CLEARTID|CLONE_CHILD_SETTID|SIGCHLD, child_tidptr=0x7f1) = 14
"#,
        ),
        (
            14,
            r#"execve("/usr/bin/cc", ["cc", "-o", "it"], 0x7ffd /* 9 vars */) = 0
openat(AT_FDCWD</w>, "it.o", O_RDONLY) = 3</w/it.o>
execve("/w/bin/ours", ["ours", "-o", "it"], 0x7ffd /* 9 vars */) = 0
copy_file_range(3</w/a>, NULL, 4</w/b>, NULL, 1073741824, 0) = 2048
"#,
        ),
    ];

    /// What those threads did.
    pub(crate) fn counts() -> Counts {
        let folder = tempfile::tempdir().unwrap();
        for (number, text) in THREADS {
            fs::write(folder.path().join(format!("t.{number}")), text).unwrap();
        }
        Counts::read(folder.path(), "ours").unwrap()
    }

    fn tally<const N: usize>(files: [(&str, u64); N]) -> Tally {
        Tally(files.map(|(path, count)| (path.to_owned(), count)).into())
    }

    #[test]
    fn what_we_start_counts_and_so_do_we_and_the_compiler_whoever_starts_them() {
        assert_eq!(counts().started, tally([("git", 1), ("ours", 2), ("rustc", 1)]));
    }

    #[test]
    fn of_what_is_done_with_files_only_ours_counts_in_any_thread_and_whoever_starts_us() {
        let counts = counts();
        assert_eq!(counts.opened, tally([("/lib/libc.so.6", 1), ("/proc", 1), ("/w/src", 1)]));
        assert_eq!(counts.looked, tally([("/w/src", 1), ("/w/src/gone.rs", 1), ("/w/src/lib.rs", 2)]));
        // Until another program starts in it, a new process is still us.
        assert_eq!(counts.changed, tally([("/w/log", 1), ("/w/notes", 3)]));
        assert_eq!(counts.read, tally([("/lib/libc.so.6", 832), ("/w/a", 2048)]));
        assert_eq!(counts.written, tally([("/w/a", 2048), ("/w/notes", 3000)]));
    }

    #[test]
    fn the_numbers_have_names_and_bytes_are_thousands() {
        let counts = counts();
        let numbers = counts.numbers();
        assert_eq!(numbers.map(|it| it.1), [4, 1, 3, 4, 4, 2, 4]);
        assert_eq!(numbers[3].0, "looked at");
    }

    #[test]
    fn files_of_a_folder_go_together_and_so_do_folders_that_differ_only_in_a_number() {
        let files = tally([("/w/m1.rs", 1), ("/w/b.rs", 2), ("/w/store/9f/a", 1), ("/w/store/3c/b", 1), ("/x/a", 1)]);
        assert_eq!(files.most(2), [("/w/".into(), 3), ("/w/store/*/".into(), 2)]);
        assert_eq!(kind("/w/.chispa-12-0/lib_9f.d"), "/w/.chispa-*-*/lib_*.d");
    }

    #[test]
    fn a_folder_with_nothing_or_with_something_else_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        assert!(Counts::read(folder.path(), "ours").is_err());
        fs::write(folder.path().join("notes.txt"), "").unwrap();
        assert!(Counts::read(folder.path(), "ours").is_err());
    }
}
