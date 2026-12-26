//! What a name is for the stable libraries, for every name that they mention.

use crate::table::Table;

/// What a name is for the stable libraries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Role {
    /// They use it, and it is not theirs.
    Wanted,
    /// They define it, and only they can use it.
    Kept,
    /// They define it for everybody. What starts by itself when it is used is one bit for each file that does.
    Offered(u64),
}

/// How many files that start something fit in a [`Role`].
pub(crate) const STARTERS: usize = 62;

/// The names with their roles.
///
/// If two names had the same number, one would be taken for the other. Then a program would not be linked with the
/// shared part, or the linker would complain.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Names(pub Table);

impl Names {
    pub fn role(&self, name: &str) -> Option<Role> {
        self.0.get(name).map(Role::from_value)
    }
}

/// From the numbers of the names. If one has several roles, the last of them in order is the one that counts.
impl FromIterator<(u64, Role)> for Names {
    fn from_iter<I: IntoIterator<Item = (u64, Role)>>(names: I) -> Self {
        Self(names.into_iter().map(|(number, role)| (number, role.value())).collect())
    }
}

impl Role {
    fn value(self) -> u64 {
        match self {
            Role::Wanted => 0,
            Role::Kept => 1,
            Role::Offered(starts) => 2 | starts << 2,
        }
    }

    fn from_value(value: u64) -> Self {
        match value {
            0 => Role::Wanted,
            1 => Role::Kept,
            _ => Role::Offered(value >> 2),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table::number;

    #[test]
    fn a_name_has_the_role_that_says_most() {
        let names = [
            ("both", Role::Wanted),
            ("both", Role::Offered(0)),
            ("hidden", Role::Kept),
            ("hidden", Role::Wanted),
            ("wanted", Role::Wanted),
        ];
        let names: Names = names.into_iter().map(|(name, role)| (number(name), role)).collect();
        assert_eq!(names.role("both"), Some(Role::Offered(0)));
        assert_eq!(names.role("hidden"), Some(Role::Kept));
        assert_eq!(names.role("wanted"), Some(Role::Wanted));
        assert_eq!(names.role("other"), None);
    }

    #[test]
    fn every_role_has_its_value_in_the_same_order() {
        let roles = [Role::Wanted, Role::Kept, Role::Offered(0), Role::Offered(5), Role::Offered(1 << (STARTERS - 1))];
        assert_eq!(roles.map(|it| Role::from_value(it.value())), roles);
        assert!(roles.is_sorted_by_key(|it| it.value()) && roles.is_sorted());
    }
}
