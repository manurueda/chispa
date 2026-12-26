//! Which tests can leave something for each other.
//!
//! All the tests of a program run in one process, so what one of them leaves in data that can change, another one can
//! find. If only one of the two runs again, the other one never says what it would say now. So two tests that reach the
//! same data that can change run together or not at all, and with them whoever shares something with either.
//!
//! What one test leaves for another one has to be somewhere. That is one of these:
//!
//! - A `static`, or what a `static` leads to. No function gets to one without naming it, so it is in what the test
//!   reaches.
//! - What the system keeps for the process or for everybody: files, the current directory, the variables of the
//!   environment, what signals do. For that a test has to call the system, and all those that do so count as if they
//!   shared one `static`, but for the functions of which we know that nobody else notices. Some of these only read what
//!   another function changes, and count as soon as one of the tests can call that one.
//! - What belongs to a thread. The harness gives each test a new one, so no other test finds it.
//!
//! What the standard library keeps for itself joins nobody if we have read what it is ([`standard`]), and it either
//! says the same to everybody or cannot be read. The rest of it counts as any other data.
//!
//! Some things reach all the tests, whatever each one names. Then all of them run together: if one can change what a
//! panic does or how much memory there is, if one can read the arguments, which are others when only some tests run,
//! and if the harness itself changes data of the program, as it does with an allocator that counts.

use std::collections::HashSet;

use crate::graph::{Edge, Graph};
use crate::pieces::Kind;
use crate::program::Program;
use crate::standard;

/// Functions of the standard library in which we do not look, by a piece of their names. None of them gets a function
/// of somebody else to call, but those that say what a panic does.
const CLOSED: &[&str] = &[
    // What a panic does until it unwinds. It prints, and it counts the panics of its own thread. What it calls can be
    // something of a test, but then that test reaches one of `CHANGES`.
    "3std9panicking15panic_with_hook",
    // These two end the process, and then no test of the program has passed.
    "3std5alloc8rust_oom",
    "3std7process5abort",
    // They read the program itself, to say where something happened.
    "3std12backtrace_rs9symbolize",
    // Chance, wherever the system has it.
    "3std3sys6random",
    "3std3sys3pal4unix4rand",
    // Linux says in some files how much of the processors we get.
    "3std3sys6thread4unix21available_parallelism",
    "3std6thread9functions21available_parallelism",
    "3std6thread21available_parallelism",
    // To wait for another thread, and to wake one.
    "3std3sys3pal4unix5futex",
];
/// Functions of the standard library that change something for all the tests, or that see how the program was started.
const CHANGES: &[&str] = &[
    "3std9panicking8set_hook",
    "3std9panicking9take_hook",
    "3std9panicking11update_hook",
    "3std5panic19set_backtrace_style",
    "3std5panic12always_abort",
    "3std5alloc20set_alloc_error_hook",
    "3std5alloc21take_alloc_error_hook",
    "3std3env4args",
    "3std3env7args_os",
    "3std3sys4args",
];
/// The same, if it is not the standard library that names them. They lead to the arguments and to the variables of the
/// environment, and whoever has those in its hand can change them without a word to the system.
const HANDS: &[&str] = &["_NSGetArgv", "_NSGetArgc", "_NSGetEnviron", "environ", "__environ"];
/// Functions of the system that change what those of `QUIET` do for everybody: how much memory there is, how large the
/// stack of a thread is, or who hears of it.
const LIMITS: &[&str] = &[
    "setrlimit",
    "setrlimit64",
    "prlimit",
    "prlimit64",
    "mallopt",
    "mlockall",
    "malloc_zone_register",
    "malloc_zone_unregister",
    "malloc_logger",
    "__malloc_hook",
];
/// Where whoever reads what somebody writes to the program goes through.
const INPUT: &str = "3std2io5stdio5stdin";

/// Functions of the system that only do something for whoever calls them, or that say the same to everybody.
const QUIET: &[&str] = &[
    // Memory.
    "malloc",
    "calloc",
    "realloc",
    "free",
    "posix_memalign",
    "aligned_alloc",
    "malloc_usable_size",
    "memcpy",
    "memmove",
    "memset",
    "memcmp",
    "memchr",
    "memrchr",
    "bcmp",
    "bzero",
    "strlen",
    "strnlen",
    "strcmp",
    "strncmp",
    "madvise",
    // Time and chance.
    "clock_gettime",
    "clock_nanosleep",
    "nanosleep",
    "mach_absolute_time",
    "mach_timebase_info",
    "mach_wait_until",
    "getrandom",
    "getentropy",
    "CCRandomGenerateBytes",
    // Threads.
    "sched_yield",
    "pause",
    "gettid",
    "dispatch_release",
    "dispatch_semaphore_create",
    "dispatch_semaphore_signal",
    "dispatch_semaphore_wait",
    "dispatch_time",
    "sigaltstack",
    "__tls_get_addr",
    "_tlv_bootstrap",
    "_tlv_atexit",
    // What went wrong, and the end of the process.
    "__errno_location",
    "__error",
    "abort",
    "_exit",
    "exit",
    // About the machine and the program.
    "getauxval",
    "getpid",
    "__dso_handle",
    "_GLOBAL_OFFSET_TABLE_",
    // Mathematics.
    "sin",
    "cos",
    "tan",
    "asin",
    "acos",
    "atan",
    "atan2",
    "sinh",
    "cosh",
    "tanh",
    "exp",
    "exp2",
    "expm1",
    "log",
    "log2",
    "log10",
    "log1p",
    "pow",
    "cbrt",
    "hypot",
    "fmod",
];
/// The same, for whole families.
const FAMILIES: &[&str] = &["pthread_", "_Unwind_", "__cxa_"];
/// Those of a family that others notice: what the process does when it starts another one, and signals, for which
/// somebody else may have said what to do.
const LOUD: &[&str] = &["pthread_atfork", "pthread_kill", "pthread_sigqueue"];
/// The same, if it is the standard library that calls them.
const OF_RUST: &[&str] = &[
    // What works with a file that is already open. It only does that for whoever has opened it, and that one has called
    // something else. Others can do it with a file that belongs to all, such as the input.
    "read", "readv", "pread", "pread64", "write", "writev", "pwrite", "pwrite64", "close", "lseek", "lseek64", "fstat",
    "fstat64", "isatty", "poll", "fcntl",
    // The size of a page, how many processors there are, and which functions this version of the system has. Others can
    // ask for a limit that somebody changes.
    "sysconf", "dlsym",
    // On Linux it waits for other threads and wakes them in this way, and asks for chance. What it does so with a file
    // that it has to find, it can also do with a function that has a name, and then that one counts.
    "syscall",
    // Memory for threads. Others can put code there that they have just made, and nobody sees what that calls.
    "mmap", "mmap64", "munmap", "mprotect",
];
/// Functions that say something of the process, and those that change it. As long as no test calls one of the second,
/// nobody notices the first.
const READS: &[[&[&str]; 2]] = &[
    // The variables of the environment.
    [&["getenv", "environ", "_NSGetEnviron"], &["setenv", "unsetenv", "putenv", "clearenv"]],
    // In which language the system says what went wrong.
    [&["strerror_r", "__xpg_strerror_r"], &["setlocale"]],
    // Where it is. Whoever prints an error can get here, because a backtrace says where files are from there.
    [&["getcwd"], &["chdir", "fchdir"]],
];
/// A byte that rustc puts in each program, so that nobody forgets the allocator. Nobody writes in it.
const MARK: &str = "__rust_no_alloc_shim_is_unstable";
/// Where the standard library starts other programs. What it changes there, it changes in the new one.
const STARTS: &[&str] = &["3std3sys7process", "3pal4unix7process", "7Command7do_exec"];

/// What joins the tests of a program.
pub(crate) struct Rule<'a> {
    program: &'a Program<'a>,
    graph: &'a Graph,
    /// What somebody can get to without naming it.
    found: &'a [u32],
    /// The nodes in which we do not look.
    closed: Vec<bool>,
}

impl<'a> Rule<'a> {
    pub fn new(program: &'a Program<'a>, graph: &'a Graph, found: &'a [u32]) -> Self {
        // What a program makes out of something generic can call anything, whatever it is called.
        let is_closed = |it: u32| graph.is_there(it) && program.is_of_rust(it) && is_one_of(program, it, CLOSED);
        Self { program, graph, found, closed: (0..program.nodes.len() as u32).map(is_closed).collect() }
    }

    /// The sets of all that some tests reach.
    pub fn shared(&self, tests: &[u32]) -> Shared {
        let (circles, mut shared) = (self.circles(tests), Shared::new(self.program.nodes.len() as u32));
        let changed = self.changed(&circles);
        for circle in &circles {
            let mut touched = Vec::new();
            for node in circle {
                touched.extend(self.touched(*node, &changed).map(|it| shared.place(it, self.has_to_be_named(it))));
                // What it leads to outside of the circle came before.
                touched.extend(self.next(*node).filter(|it| shared.touches[*it as usize]));
            }
            shared.join(circle, &touched);
        }
        shared
    }

    /// What a node touches by itself that somebody else can notice: itself, or functions of the system that it calls.
    /// Some of those count because of what other tests do ([`Rule::changed`]).
    pub fn touched(&self, node: u32, changed: &[&str]) -> impl Iterator<Item = u32> {
        let is_input = self.program.piece(node).is_some_and(|it| it.name.contains(INPUT));
        let calls = !self.program.is_of_rust(node) && self.program.has_system_call(node);
        let itself = (is_input || calls || self.is_own_state(node)).then_some(node);
        itself.into_iter().chain(self.next(node).filter(move |it| self.is_noticed(node, *it, changed)))
    }

    /// The functions of [`READS`] that say something that some test can change, given all that the tests reach.
    pub fn changed(&self, circles: &[Vec<u32>]) -> Vec<&'static str> {
        let nodes = circles.iter().flatten().filter(|it| !is_one_of(self.program, **it, STARTS));
        let calls = nodes.flat_map(|it| self.next(*it)).filter_map(|it| self.program.outside(it));
        let reached: HashSet<_> = calls.collect();
        let changed = READS.iter().filter(|[_, writes]| writes.iter().any(|it| reached.contains(it)));
        changed.flat_map(|[reads, _]| reads.iter().copied()).collect()
    }

    /// What some nodes reach, without going on where we do not look.
    pub fn circles(&self, from: &[u32]) -> Vec<Vec<u32>> {
        self.graph.circles(from, &|it| self.closed[it as usize])
    }

    /// Something that the tests or what runs before them reach, and that changes what all the tests find, whatever each
    /// one reaches.
    pub fn for_all(&self, from: &[u32]) -> Option<u32> {
        let has_hand = |node: u32| {
            let is_one =
                |to: u32| self.program.outside(to).is_some_and(|it| HANDS.contains(&it) || LIMITS.contains(&it));
            !self.program.is_of_rust(node) && self.next(node).any(is_one)
        };
        let is = |it: &u32| is_one_of(self.program, *it, CHANGES) || has_hand(*it);
        self.circles(from).into_iter().flatten().find(is)
    }

    /// Data of the program that the harness changes while it runs the tests, whichever they are.
    pub fn changed_by(&self, harness: &[u32]) -> Option<u32> {
        self.circles(harness).into_iter().flatten().find(|it| self.is_own_state(*it))
    }

    /// Where a node leads, unless we do not look there.
    pub fn next(&self, node: u32) -> impl Iterator<Item = u32> {
        let edges: &[Edge] = if self.closed[node as usize] { &[] } else { self.graph.edges(node) };
        edges.iter().map(|it| it.to)
    }

    /// Whether a node is data that nobody gets to without naming it. Whoever looks through the section of some other
    /// data asks the linker where that is, and all that the linker or the system gives counts as one.
    fn has_to_be_named(&self, node: u32) -> bool {
        self.is_own_state(node) && !self.found.contains(&node)
    }

    /// Whether a node is data that can change, and not one of those of the standard library that we have read.
    fn is_own_state(&self, node: u32) -> bool {
        let Some(piece) = self.program.piece(node).filter(|it| it.kind == Kind::State) else { return false };
        piece.name != MARK && !(self.program.is_of_rust(node) && standard::is_known(piece))
    }

    /// Whether somebody else can notice that a node calls another one, because that is a function of the system.
    fn is_noticed(&self, node: u32, to: u32, changed: &[&str]) -> bool {
        // Some have several versions on macOS, as `close$NOCANCEL`.
        let Some(name) = self.program.outside(to).and_then(|it| it.split('$').next()) else { return false };
        let only_reads = READS.iter().any(|[reads, _]| reads.contains(&name)) && !changed.contains(&name);
        !(only_reads || is_quiet(name) || (OF_RUST.contains(&name) && self.program.is_of_rust(node)))
    }
}

/// Sets of nodes that lead to the same data that can change. The last node stands for the system.
pub(crate) struct Shared {
    parents: Vec<u32>,
    touches: Vec<bool>,
}

impl Shared {
    fn new(count: u32) -> Self {
        Self { parents: (0..=count).collect(), touches: vec![false; count as usize + 1] }
    }

    /// The set of a node. Nothing if it leads to nothing that can change.
    pub fn set(&mut self, node: u32) -> Option<u32> {
        self.touches[node as usize].then(|| self.first(node))
    }

    /// What a node counts as, if somebody touches it: itself, or the system.
    fn place(&self, node: u32, is_itself: bool) -> u32 {
        if is_itself { node } else { self.parents.len() as u32 - 1 }
    }

    /// Puts the nodes of a circle in one set with all that they touch. They all lead to the same.
    fn join(&mut self, circle: &[u32], touched: &[u32]) {
        let Some(first) = touched.first() else { return };
        for node in circle {
            self.touches[*node as usize] = true;
        }
        for node in circle.iter().chain(touched) {
            let (one, other) = (self.first(*node), self.first(*first));
            self.parents[one as usize] = other;
        }
    }

    fn first(&mut self, mut node: u32) -> u32 {
        while self.parents[node as usize] != node {
            let next = self.parents[node as usize];
            self.parents[node as usize] = self.parents[next as usize];
            node = next;
        }
        node
    }
}

fn is_quiet(name: &str) -> bool {
    // Those for `f32` have the same name with a letter more.
    let is = |it: &str| QUIET.contains(&it) || FAMILIES.iter().any(|family| it.starts_with(family));
    !LOUD.contains(&name) && (is(name) || name.strip_suffix('f').is_some_and(is))
}

fn is_one_of(program: &Program, node: u32, names: &[&str]) -> bool {
    program.piece(node).is_some_and(|piece| names.iter().any(|it| piece.name.contains(it)))
}
