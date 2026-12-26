//! The addresses of the network that some programs used.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use crate::Blind;

/// Those of some programs. It does not matter which one was first: people try until the other one is there.
#[derive(Default)]
pub(crate) struct Addresses {
    /// They were waiting there for others.
    own: HashSet<SocketAddr>,
    /// They connected there.
    others: HashSet<SocketAddr>,
}

impl Addresses {
    /// Somebody takes an address, which is as the system wants it.
    pub fn take(&mut self, address: &[u8]) -> Result<(), Blind> {
        self.own.insert(understand(address)?);
        Ok(())
    }

    /// Somebody connects to an address.
    pub fn connect(&mut self, address: &[u8]) -> Result<(), Blind> {
        self.others.insert(understand(address)?);
        Ok(())
    }

    /// An address where they connected and that was not of any of them.
    pub fn stranger(&self) -> Option<&SocketAddr> {
        self.others.iter().find(|it| !self.own.iter().any(|own| is_behind(own, it)))
    }
}

/// Whether whoever connects to `other` finds the one who took `own`.
fn is_behind(own: &SocketAddr, other: &SocketAddr) -> bool {
    let is_here = |it: &SocketAddr| it.ip().is_loopback() || it.ip().is_unspecified();
    own.port() == other.port() && (own.ip() == other.ip() || is_here(own) && is_here(other))
}

/// The system writes an address like this: its size, its kind, a port, and the rest.
fn understand(address: &[u8]) -> Result<SocketAddr, Blind> {
    const INTERNET: u8 = 2;
    const INTERNET_6: u8 = 30;
    let ip = || -> Option<IpAddr> {
        match *address.get(1)? {
            INTERNET => Some(Ipv4Addr::from(*address.get(4..)?.first_chunk()?).into()),
            // One of the old addresses can be written as a new one, and it is the same place.
            INTERNET_6 => Some(Ipv6Addr::from(*address.get(8..)?.first_chunk::<16>()?).to_canonical()),
            _ => None,
        }
    };
    let port = address.get(2..).and_then(|it| it.first_chunk()).map(|it| u16::from_be_bytes(*it));
    let (ip, port) = ip().zip(port).ok_or_else(|| Blind::restless("uses an address that we do not understand"))?;
    Ok(SocketAddr::new(ip, port))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system(address: &str) -> Vec<u8> {
        let address: SocketAddr = address.parse().unwrap();
        let port = address.port().to_be_bytes();
        match address.ip() {
            IpAddr::V4(ip) => [&[16, 2], &port[..], &ip.octets(), &[0; 8]].concat(),
            IpAddr::V6(ip) => [&[28, 30], &port[..], &[0; 4], &ip.octets(), &[0; 4]].concat(),
        }
    }

    fn stranger(own: &[&str], other: &str) -> Option<SocketAddr> {
        let mut addresses = Addresses::default();
        own.iter().for_each(|it| addresses.take(&system(it)).unwrap());
        addresses.connect(&system(other)).unwrap();
        addresses.stranger().copied()
    }

    #[test]
    fn a_server_of_their_own_is_not_a_stranger() {
        for (own, other) in [
            ("127.0.0.1:80", "127.0.0.1:80"),
            ("0.0.0.0:80", "127.0.0.1:80"),
            ("[::]:80", "127.0.0.1:80"),
            ("[::]:80", "[::1]:80"),
            ("127.0.0.1:80", "[::ffff:127.0.0.1]:80"),
            ("192.168.1.2:80", "192.168.1.2:80"),
        ] {
            assert_eq!(stranger(&[own], other), None, "{other} is {own}");
        }
    }

    #[test]
    fn any_other_server_is_a_stranger() {
        for (own, other) in [
            (&[][..], "127.0.0.1:80"),
            (&["127.0.0.1:81"], "127.0.0.1:80"),
            (&["0.0.0.0:80"], "1.1.1.1:80"),
            (&["192.168.1.2:80"], "192.168.1.3:80"),
        ] {
            assert_eq!(stranger(own, other), Some(other.parse().unwrap()), "{other} is not {own:?}");
        }
    }

    #[test]
    fn what_we_do_not_understand_can_be_anybody() {
        for address in [&[][..], &[16], &[16, 2, 0], &[16, 9, 0, 80, 127, 0, 0, 1], &[16, 2, 0, 80, 127]] {
            assert!(Addresses::default().take(address).unwrap_err().is_restless, "{address:?}");
        }
    }
}
