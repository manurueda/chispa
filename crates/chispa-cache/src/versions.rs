//! Whether two compiles of the same made the same.
//!
//! They do not make the same files, because rustc and the linker write some things in another way every time:
//!
//! - The objects of a crate that Cargo wants to be incremental have something random in their names. A library has
//!   those names in it, and a list of them.
//! - What a crate shows to others is in another order if rustc remembered something of it.
//! - The linker gives a name to every program, and writes down where the objects were (`mach`).

use std::collections::BTreeSet;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use chispa_store::Digest;

use crate::archive::Members;
use crate::dep_info::DepInfo;
use crate::mach;
use crate::message::Message;
use crate::roots::Roots;

/// What there is in a library besides the code: what the crate shows, which is in a file of its own too, and the lists
/// of the rest, one of rustc and those of `ar`. On Linux these have no name, or the last one.
const NOT_CODE: [&[u8]; 6] = [b"lib.rmeta", b"lib.rmeta-link", b"__.SYMDEF", b"__.SYMDEF SORTED", b"", b"/SYM64"];

/// What came out of a compile.
#[derive(Debug)]
pub(crate) struct Version {
    /// Where its outputs are.
    pub folder: PathBuf,
    /// What the compiler said, or nothing if it did not accept the code.
    pub said: Option<Words>,
}

/// What a compiler said, in an order that does not depend on anything.
#[derive(Debug, PartialEq)]
pub(crate) struct Words {
    /// The names of its outputs, without the list of what it read.
    pub outputs: BTreeSet<String>,
    messages: Vec<String>,
    stdout: String,
    /// The files that it read and the variables that it asked for.
    read: BTreeSet<String>,
}

impl Words {
    pub fn new(messages: &[Message], stdout: &str, read: &DepInfo, roots: &Roots) -> Self {
        let (mut outputs, mut texts) = (BTreeSet::new(), Vec::new());
        for message in messages.iter().filter(|it| !it.is_about_the_machine()) {
            match message {
                Message::Ready { emit, .. } if emit == "dep-info" => {}
                Message::Ready { name, .. } => drop(outputs.insert(name.clone())),
                Message::Text(line) => texts.push(line.clone()),
            }
        }
        texts.sort_unstable();
        let variables = read.variables.iter().map(|it| format!("the variable {it}"));
        let read = read.files.iter().map(|it| roots.name(it)).chain(variables).collect();
        Self { outputs, messages: texts, stdout: stdout.into(), read }
    }
}

impl Version {
    /// In what another version is not the same, in words. `is_alike` is whether both started from nothing, so that what
    /// they show to others has to be written in the same way.
    pub fn differences(&self, other: &Self, is_alike: bool, roots: &Roots) -> io::Result<Vec<String>> {
        let (one, two) = match (&self.said, &other.said) {
            (Some(one), Some(two)) => (one, two),
            (None, None) => return Ok(Vec::new()),
            (Some(_), None) => return Ok(vec!["rustc does not accept it now".into()]),
            (None, Some(_)) => return Ok(vec!["rustc accepts it now".into()]),
        };
        let mut found = Vec::new();
        for name in one.outputs.union(&two.outputs) {
            let is_same = match (one.outputs.contains(name), two.outputs.contains(name)) {
                (true, true) if name.ends_with(".rmeta") && !is_alike => true,
                (true, true) => does(&self.folder.join(name), roots)? == does(&other.folder.join(name), roots)?,
                _ => false,
            };
            found.extend((!is_same).then(|| format!("{name} is not the same")));
        }
        found.extend((one.messages != two.messages).then(|| "it says something else".into()));
        found.extend((one.stdout != two.stdout).then(|| "it prints something else".into()));
        found.extend(one.read.symmetric_difference(&two.read).map(|it| format!("only one of them reads {it}")));
        Ok(found)
    }
}

/// The digests of all that counts in an output when somebody uses it, whatever the order.
fn does(output: &Path, roots: &Roots) -> io::Result<Vec<Digest>> {
    let file = File::open(output)?;
    if output.extension().is_none_or(|it| it != "rlib" && it != "a") {
        return Ok(vec![roots.digest_of_file(&file, &mach::parts_that_run(&file)?)?]);
    }
    let mut code = Vec::new();
    for member in Members::of(&file)? {
        let member = member?;
        if !NOT_CODE.contains(&&*member.name) {
            code.push(roots.digest_of_file(&file, &[member.content])?);
        }
    }
    code.sort_unstable();
    Ok(code)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::archive;

    /// A library with an object of that name and this content, and with that in what it shows.
    fn version(dir: &Path, object: &str, code: &str, shows: &str) -> Version {
        let folder = tempfile::tempdir_in(dir).unwrap().keep();
        let files = [("lib.rmeta", shows), (object, code), ("lib.rmeta-link", object)];
        let files = files.map(|(name, text)| {
            fs::write(folder.join(name), text).unwrap();
            folder.join(name)
        });
        archive::write(&files, &folder.join("liba.rlib")).unwrap();
        fs::write(folder.join("liba.rmeta"), shows).unwrap();
        let ready = |name: &str, emit: &str| Message::Ready { name: name.into(), emit: emit.into() };
        let messages = [ready("a.d", "dep-info"), ready("liba.rmeta", "metadata"), ready("liba.rlib", "link")];
        let roots = Roots::of_member(Path::new("/w"));
        Version { folder, said: Some(Words::new(&messages, "", &DepInfo::default(), &roots)) }
    }

    fn differences(one: &Version, two: &Version, is_alike: bool) -> Vec<String> {
        one.differences(two, is_alike, &Roots::of_member(Path::new("/w"))).unwrap()
    }

    #[test]
    fn what_changes_every_time_does_not_count() {
        let dir = tempfile::tempdir().unwrap();
        let one = version(dir.path(), "a.0x1.o", "code", "shows");
        assert_eq!(differences(&one, &version(dir.path(), "a.0x2.o", "code", "shows"), true), [""; 0]);
        let in_another_order = version(dir.path(), "a.0x2.o", "code", "wohss");
        assert_eq!(differences(&one, &in_another_order, false), [""; 0]);
        assert_eq!(differences(&one, &in_another_order, true), ["liba.rmeta is not the same"]);
        assert_eq!(
            differences(&one, &version(dir.path(), "a.0x1.o", "cope", "shows"), false),
            ["liba.rlib is not the same"]
        );
    }

    /// There the names of the objects are in a list of their own, because they are long.
    #[test]
    fn what_changes_every_time_on_linux_does_not_count_either() {
        let dir = tempfile::tempdir().unwrap();
        let library = |random: &str, code: &str| {
            let version = version(dir.path(), "a.o", "", "shows");
            let (index, names) = (format!("where {random} is"), format!("a.{random}-cgu.0.rcgu.o/\n"));
            let members = [("/", &*index), ("/SYM64/", &index), ("//", &names), ("/0", code)];
            let member = |(name, text): (&str, &str)| {
                format!("{name:<48}{:<10}`\n{text}{}", text.len(), &"\n"[..text.len() % 2])
            };
            fs::write(version.folder.join("liba.rlib"), format!("!<arch>\n{}", members.map(member).concat())).unwrap();
            version
        };
        let one = library("0x1", "code");
        assert_eq!(differences(&one, &library("0x2", "code"), true), [""; 0]);
        assert_eq!(differences(&one, &library("0x2", "cope"), true), ["liba.rlib is not the same"]);
    }

    #[test]
    fn a_static_library_counts_by_its_objects_too() {
        let dir = tempfile::tempdir().unwrap();
        let both = |object: &str, code: &str| {
            let mut version = version(dir.path(), object, code, "shows");
            fs::copy(version.folder.join("liba.rlib"), version.folder.join("liba.a")).unwrap();
            version.said.as_mut().unwrap().outputs.insert("liba.a".into());
            version
        };
        let one = both("a.0x1.o", "code");
        assert_eq!(differences(&one, &both("a.0x2.o", "code"), true), [""; 0]);
        let expected = ["liba.a is not the same", "liba.rlib is not the same"];
        assert_eq!(differences(&one, &both("a.0x1.o", "cope"), true), expected);
    }

    #[test]
    fn what_the_compiler_says_and_reads_has_no_order() {
        let read = "a.d: b.rs /w/a.rs\n\nb.rs:\n/w/a.rs:\n\n# env-dep:A\n# env-dep:B\n";
        let read = DepInfo::read(read, &Default::default()).unwrap();
        let of_the_machine =
            r#"{"message":"failed to connect to jobserver","code":null,"level":"warning","spans":[],"children":[]}"#;
        let messages = ["second", of_the_machine, "first"].map(|it| Message::Text(it.into()));
        let words = Words::new(&messages, "", &read, &Roots::of_member(Path::new("/w")));
        assert_eq!(words.messages, ["first", "second"]);
        assert_eq!(words.read, ["a.rs", "b.rs", "the variable A", "the variable B"].map(str::to_owned).into());
    }

    #[test]
    fn what_the_compiler_says_counts() {
        let dir = tempfile::tempdir().unwrap();
        let (one, mut two) = (version(dir.path(), "a.o", "", ""), version(dir.path(), "a.o", "", ""));
        let said = two.said.as_mut().unwrap();
        said.messages.push("warning".into());
        said.stdout.push('x');
        said.read.insert("the variable A".into());
        said.outputs.remove("liba.rmeta");
        let expected = [
            "liba.rmeta is not the same",
            "it says something else",
            "it prints something else",
            "only one of them reads the variable A",
        ];
        assert_eq!(differences(&one, &two, true), expected);
        two.said = None;
        assert_eq!(differences(&one, &two, true), ["rustc does not accept it now"]);
        assert_eq!(differences(&two, &one, true), ["rustc accepts it now"]);
        let nothing = Version { folder: dir.path().into(), said: None };
        assert_eq!(differences(&two, &nothing, true), [""; 0]);
    }
}
