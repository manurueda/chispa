//! Which version is newer.

use std::fmt;

/// Three numbers, such as 1.2.3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl Version {
    /// None if it is written in another way, as one that is only there to be tried is ("1.2.3-beta").
    pub fn read(text: &str) -> Option<Self> {
        let mut numbers = text.split('.').map(|number| number.parse().ok());
        let mut next = || numbers.next().flatten();
        let version = Self(next()?, next()?, next()?);
        // There is one way to write it: "1.2.3.4", "+1.2.3" and "01.2.3" are something else.
        (version.to_string() == text).then_some(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_one_has_the_greater_number_and_not_the_later_letter() {
        let versions = ["0.3.0", "0.3.9", "0.3.10", "0.10.0", "1.0.0", "10.0.0"];
        let versions = versions.map(|text| Version::read(text).unwrap());
        assert!(versions.is_sorted_by(|older, newer| older < newer), "{versions:?}");
        assert_eq!(versions[2].to_string(), "0.3.10");
    }

    #[test]
    fn what_is_not_three_numbers_is_no_version() {
        for other in ["", "1", "1.2", "1.2.", "1.2.3.4", "1.2.3-beta", "v1.2.3", "01.2.3", "+1.2.3", "1.2.-3", "1.2.3 "]
        {
            assert_eq!(Version::read(other), None, "{other:?}");
        }
        assert_eq!(Version::read("1.2.99999999999"), None);
    }
}
