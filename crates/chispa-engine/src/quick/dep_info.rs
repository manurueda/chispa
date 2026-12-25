//! What rustc read to make something, as it says in a file next to it.
//!
//! The file is for `make`: `program: a.rs b\ c.rs`, once for each thing that it made, and then each source again. The
//! variables that the source asks for are in comments.

use std::path::PathBuf;

/// What rustc read.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct DepInfo {
    /// The files, relative to where rustc ran. The first one is the main one.
    pub sources: Vec<PathBuf>,
    /// The names of the variables.
    pub variables: Vec<String>,
}

impl DepInfo {
    /// Nothing if some of it means nothing to us. rustc writes a line break in a name as it is, and then a part of that
    /// name can look like another file.
    pub fn read(text: &str) -> Option<Self> {
        let lines = text.split('\n').filter(|it| !it.is_empty());
        let (comments, lines): (Vec<_>, Vec<_>) = lines.partition(|it| it.starts_with('#'));
        // There is a mark before every space of a source, so none of them has this in it.
        let (rules, sources): (Vec<_>, Vec<_>) = lines.into_iter().partition(|it| it.contains(": "));
        let sources = sources.iter().map(|it| it.strip_suffix(':')).collect::<Option<Vec<_>>>()?;
        let list = format!(": {}", sources.join(" "));
        let is_whole = !sources.is_empty() && !rules.is_empty() && rules.iter().all(|it| it.ends_with(&list));
        let variables = comments.iter().filter_map(|it| it.strip_prefix("# env-dep:"));
        is_whole.then(|| Self {
            sources: sources.iter().map(|it| it.replace("\\ ", " ").into()).collect(),
            variables: variables.map(|it| it.split_once('=').map_or(it, |it| it.0).to_owned()).collect(),
        })
    }
}

/// For the tests of whoever reads one.
#[cfg(test)]
pub(super) mod testing {
    /// As rustc writes it when it leaves two files in this directory.
    pub fn written(directory: &str, sources: &[&str]) -> String {
        let sources: Vec<_> = sources.iter().map(|it| it.replace(' ', "\\ ")).collect();
        let rules = ["leaf-1.d", "leaf-1"].map(|it| format!("{directory}/{it}: {}\n\n", sources.join(" ")));
        rules.into_iter().chain(sources.iter().map(|it| format!("{it}:\n"))).collect()
    }
}

#[cfg(test)]
mod tests {
    use chispa_vandal::read_damaged;

    use super::testing::written;
    use super::*;

    #[test]
    fn it_says_each_source_once_and_the_names_of_the_variables() {
        let text = "/t/out/leaf-1.d: leaf/src/lib.rs leaf/src/a\\ b.rs\n\n\
                    /t/out/libleaf-1.rlib: leaf/src/lib.rs leaf/src/a\\ b.rs\n\n\
                    leaf/src/lib.rs:\nleaf/src/a\\ b.rs:\n\n\
                    # env-dep:NOBODY_SET_IT\n# env-dep:CARGO_PKG_NAME=leaf: one\n";
        let read = DepInfo::read(text).unwrap();
        assert_eq!(read.sources, ["leaf/src/lib.rs", "leaf/src/a b.rs"].map(PathBuf::from));
        assert_eq!(read.variables, ["NOBODY_SET_IT", "CARGO_PKG_NAME"]);
        assert_eq!(DepInfo::read(""), None);
        assert_eq!(DepInfo::read(text.split_once("leaf/src/lib.rs:").unwrap().0), None, "somebody is writing it");
        assert_eq!(DepInfo::read("/t/out/leaf-1.d: \n"), None, "nothing is made from nothing");
        let second = text.replacen("rlib: leaf/src/lib.rs ", "rlib: ", 1);
        assert_eq!(DepInfo::read(&second), None, "each rule has all of them");
    }

    #[test]
    fn a_name_that_looks_like_others_is_not_taken_for_them() {
        const MAIN: &str = "src/lib.rs";
        for fine in [&[MAIN][..], &[MAIN, "a b", "c: d", "e:", " f", "g\r", "h\\", "i"]] {
            for directory in ["/t/out", "/my: things/out"] {
                let read = DepInfo::read(&written(directory, fine)).unwrap();
                assert_eq!(read.sources, fine.iter().map(PathBuf::from).collect::<Vec<_>>(), "{directory}");
            }
        }
        for strange in [
            &[MAIN, "data.txt\nx"][..],
            &[MAIN, "data.txt\ndata.txt:\nx"],
            &[MAIN, "x\ny:", "data.txt"],
            &[MAIN, "\n#x", "data.txt"],
            &[MAIN, "#x", "data.txt"],
        ] {
            assert_eq!(DepInfo::read(&written("/t/out", strange)), None, "{strange:?}");
        }
    }

    #[test]
    fn a_damaged_list_is_understood_only_if_it_is_whole() {
        let list = written("/t/out", &["src/lib.rs", "src/a b.rs", "data.txt"]) + "\n# env-dep:HOME=/me\n";
        read_damaged(&[list], |text| {
            let text = String::from_utf8_lossy(text);
            for source in DepInfo::read(&text).into_iter().flat_map(|it| it.sources) {
                let name = source.to_str().unwrap().replace(' ', "\\ ");
                assert!(text.contains(&format!("{name}:")) && text.contains(&format!(" {name}")), "{name}");
            }
        });
    }
}
