//! The libraries that are not of Rust, which a command line only names.

use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::Reason;
use crate::line::{Line, Word};
use crate::linker::{ADDED, Environment};

/// Where the linker finds a library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Native {
    /// An archive. What a program uses of it becomes a part of the program.
    Archive(PathBuf),
    /// Another image, which the program loads when it starts.
    Image(PathBuf),
    /// One of the system. We do not look for these.
    System,
}

/// Where the linker looks for the libraries of a command line.
///
/// This is only what the line and the variables say. The compiler adds nothing to that if it knows where the SDK is. If
/// it has to look for one, it also adds `/usr/local/lib`, but we [cut no program](crate::linker::Linker::new) then.
#[derive(Debug)]
pub(crate) struct Folders {
    /// In order. Those of the variable come after those of the line.
    given: Vec<PathBuf>,
    /// Where it looks afterwards, also if nobody says so.
    system: PathBuf,
}

impl Folders {
    pub fn new(line: &Line, environment: &Environment, sdk: &Path) -> Self {
        let folder = |it: &Word| if let Word::Folder(it) = it { Some(it.clone()) } else { None };
        // With more than one in the variable, we do not know the linker.
        let given = line.words.iter().filter_map(folder).chain(environment.get(ADDED.0).map(PathBuf::from));
        Self { given: given.map(|it| looked_in(it, sdk)).collect(), system: sdk.join("usr/lib") }
    }

    /// Looks for a library as the linker does: the first folder that has it. If there are both kinds in it, the image
    /// goes before the archive.
    pub fn find(&self, name: &str) -> Result<Native, Reason> {
        for folder in &self.given {
            let file = |kind: &str| Some(folder.join(format!("lib{name}.{kind}"))).filter(|it| it.exists());
            let images: Vec<_> = ["tbd", "dylib", "so"].into_iter().filter_map(file).collect();
            let found = match images.as_slice() {
                [] => file("a").map(Native::Archive),
                [image] => Some(Native::Image(image.clone())),
                _ => return Err(format!("there are several libraries called {name} in {}", folder.display())),
            };
            match found {
                // It finds that one without the folder too.
                Some(_) if *folder == self.system => return Ok(Native::System),
                Some(found) => return Ok(found),
                None => {}
            }
        }
        Ok(Native::System)
    }
}

/// The folder where the linker looks if somebody gives it this one. If the SDK has one with the same path it is that
/// one, and then it never looks in the one of the Mac. So `-L /usr/lib`, which many build scripts say, means the
/// system.
fn looked_in(given: PathBuf, sdk: &Path) -> PathBuf {
    let goes_up = given.components().any(|it| it == Component::ParentDir);
    let given = if goes_up { fs::canonicalize(&given).unwrap_or(given) } else { given };
    let of_sdk = sdk.join(given.strip_prefix("/").unwrap_or(&given));
    if of_sdk.is_dir() { of_sdk } else { given }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the linker looks for whoever gives it these folders, with some variables and an SDK.
    fn folders(given: &[PathBuf], more: &[(&str, &str)], sdk: &Path) -> Folders {
        let words = given.iter().cloned().map(Word::Folder).collect();
        let environment = more.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
        Folders::new(&Line { words, output: PathBuf::new() }, &environment, sdk)
    }

    /// Writes some files, with the folders where they are.
    fn write(files: &[PathBuf]) {
        for file in files {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "").unwrap();
        }
    }

    #[test]
    fn the_first_folder_that_has_it_is_the_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        write(&["a/libone.a", "b/libone.dylib", "b/libtwo.dylib", "b/libthree.tbd", "b/libthree.dylib"].map(path));
        let folders = folders(&["none", "a", "b"].map(path), &[], Path::new("/nowhere"));
        assert_eq!(folders.find("one"), Ok(Native::Archive(path("a/libone.a"))));
        assert_eq!(folders.find("two"), Ok(Native::Image(path("b/libtwo.dylib"))));
        assert!(folders.find("three").unwrap_err().contains("three"));
        assert_eq!(folders.find("System"), Ok(Native::System));
    }

    /// `ld -v` says so. In the sources of the older one it is `buildSearchPaths`, in the `Options.cpp` of ld64.
    #[test]
    fn a_folder_of_the_sdk_takes_the_place_of_the_same_one_of_the_mac() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        let (sdk, opt, both) = (root.join("sdk"), root.join("opt"), root.join("both"));
        let of_sdk = sdk.join(both.strip_prefix("/").unwrap());
        write(&[sdk.join("usr/lib/libz.tbd"), of_sdk.join("libz.tbd")]);
        write(&["libz.dylib", "libown.dylib"].map(|it| opt.join(it)));
        write(&["libz.dylib", "libown.dylib"].map(|it| both.join(it)));

        let usual = PathBuf::from("/usr/lib");
        let first = folders(&[usual.clone(), opt.clone()], &[], &sdk);
        assert_eq!(first.find("z"), Ok(Native::System), "that is what the build script asked for");
        assert_eq!(first.find("own"), Ok(Native::Image(opt.join("libown.dylib"))));
        let last = folders(&[opt.clone(), usual], &[], &sdk);
        assert_eq!(last.find("z"), Ok(Native::Image(opt.join("libz.dylib"))));

        for given in [both, opt.join("../both")] {
            let folders = folders(&[given], &[], &sdk);
            assert_eq!(folders.find("z"), Ok(Native::Image(of_sdk.join("libz.tbd"))));
            assert_eq!(folders.find("own"), Ok(Native::System), "nobody looks in the one of the Mac");
        }
    }

    /// The compiler does not add it by itself, because rustc says where the SDK is.
    #[test]
    fn only_with_the_variable_it_looks_where_people_install() {
        let dir = tempfile::tempdir().unwrap();
        let (sdk, opt) = (dir.path().join("sdk"), dir.path().join("opt"));
        // Nobody can write in the one of the machine. With one like that in the SDK it is the same.
        let installed = sdk.join("usr/local/lib/libfar.dylib");
        write(&[installed.clone(), opt.join("libfar.dylib")]);
        let find = |given: &[PathBuf], more: &[(&str, &str)]| folders(given, more, &sdk).find("far");
        assert_eq!(find(&[], &[]), Ok(Native::System));
        assert_eq!(find(&[], &[ADDED]), Ok(Native::Image(installed)));
        let before = Native::Image(opt.join("libfar.dylib"));
        assert_eq!(find(&[opt], &[ADDED]), Ok(before), "the line goes first");
    }

    /// With `-v` it writes them down before it does anything else.
    #[test]
    #[cfg(target_os = "macos")]
    fn the_linker_looks_in_the_same_ones() {
        use std::ffi::OsString;

        use crate::Stable;
        use crate::testing::{linker, object, stable};

        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name).display().to_string();
        let object = object(dir.path(), "main", "int main(void) { return 0; }").display().to_string();
        ["a", "b"].iter().for_each(|it| fs::create_dir(dir.path().join(it)).unwrap());
        let mut words = vec![object, "-lSystem".into()];
        words.extend(["-arch", "arm64", "-Wl,-dead_strip", "-nodefaultlibs", "-o", &path("main")].map(str::to_owned));
        for given in ["/usr/lib", &path("a"), &path("a/../b"), "/usr/local/../lib", "/usr/./lib/", "/usr/lib/swift"] {
            words.extend(["-L", given].map(str::to_owned));
        }
        let line = Line::parse(&words.iter().map(OsString::from).collect::<Vec<_>>()).unwrap();
        words.push("-Wl,-v".into());
        let linker = linker();
        for added in [None, Some(ADDED)] {
            let mut environment = stable().environment.clone();
            environment.remove(ADDED.0);
            environment.extend(added.map(|(name, value)| (name.to_owned(), value.to_owned())));
            let linked = linker.link(Stable { environment: &environment, ..stable() }, &words, dir.path()).unwrap();
            let said = String::from_utf8(linked.output.stderr).unwrap();
            let theirs = said.lines().skip_while(|it| !it.starts_with("Library search paths")).skip(1);
            let theirs: Vec<_> = theirs.map_while(|it| it.strip_prefix('\t')).map(PathBuf::from).collect();
            let ours = Folders::new(&line, &environment, linker.sdk());
            // It does not name those that are not there.
            let ours: Vec<_> = ours.given.into_iter().filter(|it| it.is_dir()).chain([ours.system]).collect();
            assert!(theirs.starts_with(&ours), "{ours:?} and not {said}");
        }
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_linker_finds_the_same_one_if_there_are_both() {
        use crate::linker::CC;
        use crate::testing::{library, linker, object, run, stable};

        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        object(dir.path(), "main", "int both(void); int main(void) { return both(); }");
        fs::rename(library(dir.path(), "both", &["int both(void) { return 1; }"]), path("libboth.a")).unwrap();
        run(dir.path(), CC, &["-dynamiclib", "both-0.o", "-o", "libboth.dylib"]);
        let [object, folder, program] = [path("main.o"), path(""), path("main")].map(|it| it.display().to_string());
        let args = [&object, "-lboth", "-L", &folder, "-o", &program].map(str::to_owned);
        let linker = linker();
        let linked = linker.link(stable(), &args, dir.path()).unwrap();
        let found = folders(&[dir.path().into()], &[], linker.sdk()).find("both");
        let Ok(Native::Image(ours)) = found else { panic!("it is not an image") };
        let is_ours = |it: &&PathBuf| it.file_name() == ours.file_name();
        assert!(linked.read.iter().any(|it| is_ours(&it)), "{:?}", linked.read);
        assert!(!linked.read.iter().any(|it| it.ends_with("libboth.a")), "{:?}", linked.read);
    }
}
