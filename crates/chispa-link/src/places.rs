//! Where each name is in a shared library.
//!
//! The system looks for the names of a program each time that it starts, and before that it walks through everything
//! that each library offers. With the names of all the crates of a program, that is most of a launch. So a shared
//! library offers only what somebody may look for by its name, as plugins do, and one name of those is the anchor. A
//! program asks for everything by its distance from it. That is the same at each launch, because the system puts the
//! whole image in one piece.

use crate::Reason;
use crate::image::Definition;
use crate::table::{Table, number};

/// Where something is, seen from the anchor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Place {
    pub distance: i32,
    /// Whether each thread has its own. Code uses those in another way.
    pub is_of_thread: bool,
}

/// The place of each name.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Places(pub Table);

impl Places {
    /// Takes the places of these definitions of a library. One of them is the anchor.
    pub fn new(definitions: &[&Definition], anchor: &str) -> Result<Self, Reason> {
        let found = definitions.iter().find(|it| it.name == anchor && it.is_exported);
        let anchor = found.ok_or_else(|| format!("the shared part does not offer {anchor}"))?;
        let place = |it: &&Definition| {
            let distance = i64::try_from(it.address).ok()? - i64::try_from(anchor.address).ok()?;
            let place = Place { distance: distance.try_into().ok()?, is_of_thread: it.is_of_thread };
            Some((number(it.name), place.value(it.name)))
        };
        let table: Option<Table> = definitions.iter().map(place).collect();
        let table = table.ok_or("the shared part is too large")?;
        // One of them would lead to the other.
        if table.len() < definitions.len() {
            return Err("two names of the shared part cannot be told from each other".into());
        }
        Ok(Self(table))
    }

    pub fn get(&self, name: &str) -> Option<Place> {
        Place::from_value(name, self.0.get(name)?)
    }
}

impl Place {
    /// The place in the low half. The rest is one more number for the name: somebody who asks for a name that the
    /// library does not have must not get the place of another.
    fn value(self, name: &str) -> u64 {
        u64::from(self.distance as u32) | u64::from(self.is_of_thread) << 32 | other_number(name) << 33
    }

    fn from_value(name: &str, value: u64) -> Option<Self> {
        let place = Self { distance: value as u32 as i32, is_of_thread: value >> 32 & 1 != 0 };
        (value >> 33 == other_number(name)).then_some(place)
    }
}

/// Thirty-one bits that have nothing to do with [`number`].
fn other_number(name: &str) -> u64 {
    number(&format!("again {name}")) >> 33
}

#[cfg(test)]
mod tests {
    use super::*;

    fn definition(name: &str, address: u64, is_of_thread: bool) -> Definition<'_> {
        Definition { name, address, is_of_thread, is_exported: name != "hidden" }
    }

    #[test]
    fn a_place_is_a_distance_from_the_anchor() {
        let [one, two, three] = [("one", 0x4000, false), ("two", 0x9000, true), ("three", 0x100, false)]
            .map(|(a, b, c)| definition(a, b, c));
        let places = Places::new(&[&one, &two, &three], "one").unwrap();
        let place = |distance, is_of_thread| Some(Place { distance, is_of_thread });
        assert_eq!(places.get("one"), place(0, false));
        assert_eq!(places.get("two"), place(0x5000, true));
        assert_eq!(places.get("three"), place(-0x3f00, false));
        assert_eq!(places.get("four"), None);
    }

    #[test]
    fn a_name_never_gets_the_place_of_another() {
        let value = Place { distance: 1, is_of_thread: false }.value("one");
        assert!(Place::from_value("one", value).is_some());
        assert!(Place::from_value("two", value).is_none(), "even if both had the same number");
    }

    #[test]
    fn what_has_no_place_is_refused() {
        let (one, far) = (definition("one", 0, false), definition("far", 1 << 31, false));
        assert!(Places::new(&[&one], "two").unwrap_err().contains("two"));
        assert!(Places::new(&[&one, &far], "one").unwrap_err().contains("too large"));
        assert!(Places::new(&[&one, &one], "one").unwrap_err().contains("told"));
        assert!(Places::new(&[&one, &definition("hidden", 0, false)], "hidden").is_err(), "nobody would find it");
    }
}
