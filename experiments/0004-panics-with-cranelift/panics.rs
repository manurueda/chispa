//! What a panic has to do, in the smallest programs that show it. Each one runs in a process of its own, because those
//! that go wrong end it or wait for ever. No crates:
//!
//!     rustc panics.rs && ./panics
//!     rustc +nightly -Zcodegen-backend=cranelift panics.rs && ./panics
use std::panic::catch_unwind;
use std::process::{Command, Stdio, exit};
use std::sync::{Mutex, Once, TryLockError};
use std::time::{Duration, Instant};
use std::{env, thread};

struct Says(&'static str);

impl Drop for Says {
    fn drop(&mut self) {
        println!("{}", self.0);
    }
}

static LOCK: Mutex<()> = Mutex::new(());
static ONCE: Once = Once::new();

/// What has to happen, the program, and what it says if it does.
const CASES: [(&str, fn(), &str); 5] = [
    ("a destructor runs", destructor, "cleaned\n"),
    ("a panic is caught", caught, "caught true\n"),
    ("a lock is given back", lock, "free true\n"),
    ("through the standard library, which LLVM has compiled, and back", through_std, "inside\npoisoned true\n"),
    ("in another thread", other_thread, "thread\njoined true\n"),
];

fn destructor() {
    let _ = catch_unwind(|| {
        let _it = Says("cleaned");
        panic!("on purpose");
    });
}

fn caught() {
    println!("caught {}", catch_unwind(|| panic!("on purpose")).is_err());
}

fn lock() {
    let _ = catch_unwind(|| {
        let _held = LOCK.lock();
        panic!("on purpose");
    });
    println!("free {}", !matches!(LOCK.try_lock(), Err(TryLockError::WouldBlock)));
}

fn through_std() {
    let _ = catch_unwind(|| {
        ONCE.call_once(|| {
            let _it = Says("inside");
            panic!("on purpose");
        });
    });
    println!("poisoned {}", catch_unwind(|| ONCE.call_once(|| ())).is_err());
}

fn other_thread() {
    let it = thread::spawn(|| {
        let _it = Says("thread");
        panic!("on purpose");
    });
    println!("joined {}", it.join().is_err());
}

fn main() {
    if let Some(n) = env::args().nth(1) {
        return CASES[n.parse::<usize>().unwrap()].1();
    }
    let mut wrong = 0;
    for (n, (what, _, says)) in CASES.iter().enumerate() {
        let mut it = Command::new(env::current_exe().unwrap())
            .arg(n.to_string())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let start = Instant::now();
        let ended = loop {
            match it.try_wait().unwrap() {
                Some(status) => break status.to_string(),
                None if start.elapsed() > Duration::from_secs(10) => {
                    it.kill().unwrap();
                    break "waited for ever".to_owned();
                }
                None => thread::sleep(Duration::from_millis(10)),
            }
        };
        let said = String::from_utf8(it.wait_with_output().unwrap().stdout).unwrap();
        let is_right = said == *says && ended == "exit status: 0";
        println!("{} {what}: {ended}, said {said:?}", if is_right { "right" } else { "WRONG" });
        wrong += i32::from(!is_right);
    }
    exit(wrong);
}
