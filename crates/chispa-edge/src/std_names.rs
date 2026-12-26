//! What can be imported from the standard library and is not a trait.

use crate::uses::Import;

const CRATES: [&str; 3] = ["alloc", "core", "std"];

/// The types that people import most. In Rust 1.100 no trait has the name of one of them.
const TYPES: &str = "
    Arc AssertUnwindSafe AtomicBool AtomicI32 AtomicI64 AtomicPtr AtomicU8 AtomicU16 AtomicU32 AtomicU64 AtomicUsize
    BTreeMap BTreeSet BinaryHeap BorrowedFd Bound Box BufReader BufWriter CStr CString Cell Child Command Component
    Condvar Context ControlFlow Cow Cursor DefaultHasher Duration Entry ErrorKind ExitCode ExitStatus File Formatter
    HashMap HashSet Infallible Instant IpAddr Ipv4Addr Ipv6Addr JoinHandle Layout LazyLock LinkedList ManuallyDrop
    MaybeUninit Mutex MutexGuard NonNull NonZero NonZeroU32 NonZeroU64 NonZeroUsize Once OnceCell OnceLock OpenOptions
    Ordering OsStr OsString OwnedFd Path PathBuf Peekable PhantomData PhantomPinned Pin Poll RandomState Range
    RangeInclusive RawFd Rc RefCell Result Reverse RwLock SeekFrom Sender SocketAddr Stdio String SystemTime
    TcpListener TcpStream TypeId UnsafeCell Vec VecDeque Waker Weak Wrapping
";

/// Whether an import only brings its name. Traits bring methods too.
pub(crate) fn is_known(import: &Import) -> bool {
    let name = import.target();
    // All of its traits have names `LikeThis`, and its modules, functions and constants do not.
    let can_be_a_trait = name.starts_with(char::is_uppercase) && name.contains(char::is_lowercase);
    CRATES.contains(&import.start()) && (!can_be_a_trait || TYPES.split_whitespace().any(|it| it == name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uses::imports;

    #[test]
    fn what_is_not_a_trait() {
        let is_known = |item: &str| imports(&syn::parse_str(item).unwrap()).iter().all(is_known);
        assert!(is_known("use std::{fs, mem::take, sync::{Arc, atomic::AtomicBool}, time::UNIX_EPOCH};"));
        assert!(is_known("use core::fmt::{self, Formatter as F};"));
        assert!(is_known("use alloc::{sync::Arc, vec};"));
        for item in ["use std::io::Read;", "use alloc::borrow::ToOwned as _;", "use std::time::New;", "use dep::fs;"] {
            assert!(!is_known(item), "{item}");
        }
    }
}
