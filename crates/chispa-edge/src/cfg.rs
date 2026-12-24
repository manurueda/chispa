//! What `#[cfg(...)]` leaves in, for somebody who only knows whether these are the tests.

use syn::punctuated::Punctuated;
use syn::{Attribute, Meta, Token};

/// Whether rustc compiles what has these attributes. `None` is that we cannot tell.
pub(crate) fn is_compiled(attributes: &[Attribute], is_test: bool) -> Option<bool> {
    let conditions = attributes.iter().filter(|it| it.path().is_ident("cfg")).map(|it| it.parse_args().ok());
    all(conditions.map(|it: Option<Meta>| holds(&it?, is_test)))
}

/// Whether a condition holds.
pub(crate) fn holds(condition: &Meta, is_test: bool) -> Option<bool> {
    let list = match condition {
        Meta::Path(name) => return name.is_ident("test").then_some(is_test),
        Meta::NameValue(_) => return None,
        Meta::List(list) => list,
    };
    let parts = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated).ok()?;
    let parts = parts.iter().map(|it| holds(it, is_test));
    let not = |it: Option<bool>| it.map(|it| !it);
    match list.path.get_ident()?.to_string().as_str() {
        "all" => all(parts),
        "any" => not(all(parts.map(not))),
        "not" => not(all(parts)),
        _ => None,
    }
}

/// Whether both things are true.
pub(crate) fn and(one: Option<bool>, other: Option<bool>) -> Option<bool> {
    all([one, other].into_iter())
}

fn all(parts: impl Iterator<Item = Option<bool>>) -> Option<bool> {
    let parts: Vec<_> = parts.collect();
    if parts.contains(&Some(false)) { Some(false) } else { parts.iter().all(Option::is_some).then_some(true) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_and_without_tests(attributes: &str) -> [Option<bool>; 2] {
        let item: syn::ItemStruct = syn::parse_str(&format!("{attributes} struct S;")).unwrap();
        [true, false].map(|it| is_compiled(&item.attrs, it))
    }

    #[test]
    fn test_is_the_only_thing_that_we_know() {
        assert_eq!(with_and_without_tests("#[allow(unused)]"), [Some(true), Some(true)]);
        assert_eq!(with_and_without_tests("#[cfg(test)]"), [Some(true), Some(false)]);
        assert_eq!(with_and_without_tests("#[cfg(not(test))]"), [Some(false), Some(true)]);
        assert_eq!(with_and_without_tests("#[cfg(unix)]"), [None, None]);
        assert_eq!(with_and_without_tests(r#"#[cfg(feature = "test")]"#), [None, None]);
        assert_eq!(with_and_without_tests(r#"#[cfg(test = "yes")]"#), [None, None]);
        assert_eq!(with_and_without_tests("#[cfg(true)]"), [None, None]);
        assert_eq!(with_and_without_tests("#[cfg(target(test))]"), [None, None]);
    }

    #[test]
    fn half_of_a_condition_can_be_enough() {
        assert_eq!(with_and_without_tests("#[cfg(all(test, unix))]"), [None, Some(false)]);
        assert_eq!(with_and_without_tests("#[cfg(any(test, unix))]"), [Some(true), None]);
        assert_eq!(with_and_without_tests("#[cfg(not(any(test, unix)))]"), [Some(false), None]);
        assert_eq!(with_and_without_tests("#[cfg(all())]"), [Some(true), Some(true)]);
        assert_eq!(with_and_without_tests("#[cfg(any())]"), [Some(false), Some(false)]);
        assert_eq!(with_and_without_tests("#[cfg(unix)] #[cfg(test)]"), [None, Some(false)]);
    }
}
