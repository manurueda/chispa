//! Whom a program talks to.

use core::ffi::{CStr, c_int, c_void};

use crate::files::failed;
use crate::shared::call::Call;
use crate::shared::line::{Event, detail};
use crate::shared::log;
use crate::shared::paths::Asked;
use crate::shared::system::{self, HERE, error};

const TO_ANYBODY: u8 = 0;
const THROUGH_A_FILE: u8 = 1;
const INTERNET: u8 = 2;
const INTERNET_6: u8 = 30;

/// The longest address that we understand.
const LONGEST_ADDRESS: usize = 256;

/// An address as the system wants it: its size, its kind, and the rest.
///
/// # Safety
///
/// `address` is null, or has `size` bytes.
unsafe fn address<'a>(address: *const c_void, size: usize) -> &'a [u8] {
    if address.is_null() {
        return &[];
    }
    // SAFETY: by the contract of this function.
    unsafe { core::slice::from_raw_parts(address.cast(), size.min(LONGEST_ADDRESS)) }
}

/// The path of an address that is a file.
fn path_of(address: &[u8]) -> Option<&CStr> {
    CStr::from_bytes_until_nul(address.get(2..)?).ok()
}

fn kind_of(address: &[u8]) -> Option<u8> {
    address.get(1).copied()
}

/// Between programs of this machine, or through the network. What else there is tells about the machine.
pub fn after_socket(call: &mut Call) {
    if ![THROUGH_A_FILE, INTERNET, INTERNET_6].contains(&(call.int(0) as u8)) {
        log::depend("opens a connection of a kind that we do not know");
    }
}

pub fn after_bind(call: &mut Call) {
    // SAFETY: whoever calls gave it to a function that takes an address there.
    let wanted = unsafe { address(call.address(1), call.number(2)) };
    if kind_of(wanted) == Some(THROUGH_A_FILE) {
        let Some(path) = path_of(wanted) else { return log::depend("takes an address that we do not understand") };
        let path = Asked::new(HERE, path);
        match call.error {
            _ if !call.failed() => path.write(Event::Makes, detail::NEW | detail::ITSELF, call.since),
            error::ADDRESS_TAKEN => path.note(Event::Finds, detail::ITSELF, call.since),
            _ => failed(call, path, detail::ITS_FOLDER),
        }
    } else if !call.failed() {
        let mut taken = [0_u8; LONGEST_ADDRESS];
        let mut size = taken.len() as u32;
        // SAFETY: it writes no more than there is room for. If somebody asked for any port, now it is known which.
        if unsafe { system::getsockname(call.int(0), taken.as_mut_ptr().cast(), &mut size) } == 0 {
            log::write(Event::Takes, 0, call.since, &[taken.get(..size as usize).unwrap_or_default()]);
        }
    } else if call.error == error::ADDRESS_TAKEN {
        // Only one of theirs can have it, or else it depends on what else there is in the machine.
        log::write(Event::Connects, 0, call.since, &[wanted]);
    }
}

pub fn after_connect(call: &mut Call) {
    // SAFETY: see `after_bind`.
    connected(call, unsafe { address(call.address(1), call.number(2)) });
}

pub fn after_sendto(call: &mut Call) {
    // SAFETY: see `after_bind`.
    connected(call, unsafe { address(call.address(4), call.number(5)) });
}

pub fn after_sendmsg(call: &mut Call) {
    /// How a message starts.
    #[repr(C)]
    struct Message {
        address: *const c_void,
        size: u32,
    }
    // SAFETY: whoever calls gave it to a function that takes a message there.
    if let Some(message) = unsafe { call.address::<Message>(1).as_ref() } {
        // SAFETY: that is what a message has.
        connected(call, unsafe { address(message.address, message.size as usize) });
    }
}

/// It does not matter whether somebody was there: if it was not one of theirs, that depends on the machine.
fn connected(call: &Call, address: &[u8]) {
    match kind_of(address) {
        None | Some(TO_ANYBODY) => {}
        Some(THROUGH_A_FILE) => match path_of(address) {
            Some(path) if call.failed() && call.error == error::NOT_THERE => {
                Asked::new(HERE, path).note(Event::Misses, 0, call.since);
            }
            Some(path) => Asked::new(HERE, path).note(Event::Talks, 0, call.since),
            None => log::depend("connects to an address that we do not understand"),
        },
        Some(_) => log::write_once(crate::shared::hash::hash(Event::Connects as u64, address), || {
            log::write(Event::Connects, 0, call.since, &[address]);
        }),
    }
}

/// Whether a host has a number in the place of a name, or nothing, and then nobody has to look for it.
fn is_address(host: &[u8]) -> bool {
    // Without a colon, letters can be a name, as in `dead.beef`.
    let is_new = host.contains(&b':');
    host.iter().all(|it| it.is_ascii_digit() || *it == b'.' || is_new && (it.is_ascii_hexdigit() || *it == b':'))
}

pub fn after_getaddrinfo(call: &mut Call) {
    let host = call.text(0).to_bytes();
    let service = call.text(1).to_bytes();
    if !service.iter().all(u8::is_ascii_digit) {
        Asked::new(HERE, c"/etc/services").note(Event::Reads, 0, call.since);
    }
    if host == b"localhost" {
        Asked::new(HERE, c"/etc/hosts").note(Event::Reads, 0, call.since);
    } else if !is_address(host) {
        log::note(Event::LooksUp, host, call.since);
    }
}

pub fn after_getnameinfo(call: &mut Call) {
    const ONLY_NUMBERS: c_int = 0x2;
    if call.int(6) & ONLY_NUMBERS == 0 {
        log::note(Event::LooksUp, b"the name of an address", call.since);
    }
}

/// What this looks at when nobody talks to anybody yet. Cargo always starts with it, also without a network.
pub fn after_curl_global_init(call: &mut Call) {
    for variable in [&b"CURL_SSL_BACKEND"[..], b"SSLKEYLOGFILE"] {
        log::note(Event::Asks, variable, call.since);
    }
    let settings = Asked::new(HERE, c"/etc/ssl/openssl.cnf");
    settings.note(if settings.is_there() { Event::Reads } else { Event::Misses }, 0, call.since);
}

pub fn after_ioctl(call: &mut Call) {
    /// The kind of question that is about the connections of the machine.
    const NETWORK: usize = b'i' as usize;
    if call.number(1) >> 8 & 0xff == NETWORK {
        log::depend("asks how this machine is connected");
    }
}
