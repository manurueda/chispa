//! Where the cache of a person is, how large it can be, and whether they want it.

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::inputs::Environment;
use crate::sys;

/// What people write in a variable of ours for "I do not want this".
pub const OFF: [&str; 4] = ["0", "false", "no", "off"];

/// The variable that says where the cache is.
pub const CACHE_DIR_VARIABLE: &str = "CHISPA_CACHE_DIR";

/// The directory where the cache is, or would be if it were not turned off. Others keep things there too.
pub fn directory(variable: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let variable = |name: &str| variable(name).filter(|it| !it.is_empty()).map(PathBuf::from);
    let customary = || match cfg!(target_os = "macos") {
        true => Some(variable("HOME")?.join("Library/Caches/chispa")),
        false => {
            variable("XDG_CACHE_HOME").or_else(|| Some(variable("HOME")?.join(".cache"))).map(|it| it.join("chispa"))
        }
    };
    let chosen = variable(CACHE_DIR_VARIABLE).or_else(|| Some(variable("CHISPA_HOME")?.join("cache")));
    // A relative one would be another cache for every package.
    chosen.or_else(customary).filter(|it| it.is_absolute())
}

/// The directory of the cache, or nothing if there must not be one. It holds the store, what we write down
/// about every compile, and the secret that hides the values of variables.
pub fn place(environment: &Environment) -> Option<PathBuf> {
    let is_off = environment.get("CHISPA_CACHE").is_some_and(|it| OFF.contains(&it.as_str()));
    if is_off { None } else { directory(|name| environment.get(name).map(OsString::from)) }
}

/// Makes sure that nobody else can change what is in a directory of ours. They could leave a result there that nobody
/// made, or a program for us to run. If it is not there, that is fine, and this does not create it.
pub fn check(directory: &Path) -> Result<(), String> {
    match fs::metadata(directory) {
        Ok(it) if it.uid() != sys::user() || it.mode() & 0o022 != 0 => {
            let directory = directory.display();
            Err(format!("other users can change what is in {directory}, which has to be yours, with mode 700"))
        }
        _ => Ok(()),
    }
}

/// How many bytes the cache can take. A person can say how many gigabytes.
pub fn limit(environment: &Environment) -> u64 {
    // It is about what the target directories of two worktrees of a large project take.
    gigabytes(environment, "CHISPA_CACHE_LIMIT", 30)
}

/// The bytes in the gigabytes that a person says with a variable, or in these ones if they say none.
pub fn gigabytes(environment: &Environment, variable: &str, otherwise: u64) -> u64 {
    let number = |it: &String| it.to_uppercase().trim_end_matches("GB").trim().parse().ok();
    environment.get(variable).and_then(number).unwrap_or(otherwise).saturating_mul(1 << 30)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn found(variables: &[(&str, &str)]) -> Option<String> {
        let environment = variables.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
        place(&environment).map(|it| it.display().to_string())
    }

    #[test]
    fn somebody_can_choose_it() {
        assert_eq!(
            found(&[("HOME", "/home/a"), ("CHISPA_CACHE_DIR", "/fast/chispa")]).as_deref(),
            Some("/fast/chispa")
        );
    }

    #[test]
    fn who_moves_all_of_chispa_moves_it_too() {
        assert_eq!(found(&[("HOME", "/home/a"), ("CHISPA_HOME", "/fast")]).as_deref(), Some("/fast/cache"));
        assert_eq!(found(&[("CHISPA_CACHE_DIR", "/here"), ("CHISPA_HOME", "/fast")]).as_deref(), Some("/here"));
    }

    #[test]
    fn its_directory_is_there_for_others_when_it_is_turned_off() {
        let variables = [("CHISPA_CACHE", "off"), ("CHISPA_HOME", "/fast")];
        let variable = |name: &str| variables.iter().find(|it| it.0 == name).map(|it| it.1.into());
        assert_eq!((found(&variables), directory(variable)), (None, Some("/fast/cache".into())));
    }

    #[test]
    fn it_is_where_caches_are() {
        let home = ("HOME", "/home/a");
        if cfg!(target_os = "macos") {
            assert_eq!(found(&[home]).as_deref(), Some("/home/a/Library/Caches/chispa"));
        } else {
            assert_eq!(found(&[home]).as_deref(), Some("/home/a/.cache/chispa"));
            assert_eq!(found(&[home, ("XDG_CACHE_HOME", "/caches")]).as_deref(), Some("/caches/chispa"));
        }
        assert_eq!(found(&[]), None);
    }

    #[test]
    fn it_can_be_turned_off() {
        for off in ["off", "0", "false", "no"] {
            assert_eq!(found(&[("CHISPA_CACHE", off), ("CHISPA_CACHE_DIR", "/fast")]), None, "{off}");
        }
        assert!(found(&[("CHISPA_CACHE", "on"), ("CHISPA_CACHE_DIR", "/fast")]).is_some());
        assert_eq!(found(&[("CHISPA_CACHE_DIR", "here")]), None);
    }

    #[test]
    fn nobody_else_can_write_in_it() {
        let dir = tempfile::tempdir().unwrap();
        for (mode, is_ours) in [(0o700, true), (0o755, true), (0o770, false), (0o702, false), (0o1777, false)] {
            fs::set_permissions(dir.path(), fs::Permissions::from_mode(mode)).unwrap();
            assert_eq!(check(dir.path()).is_ok(), is_ours, "{mode:o}");
        }
        assert_eq!(check(&dir.path().join("none")), Ok(()));
        // This one is of the system, and only the system can write in it.
        assert!(sys::user() == 0 || check(Path::new("/usr")).unwrap_err().contains("/usr"));
    }

    #[test]
    fn somebody_can_say_how_large_it_can_be() {
        let limit = |text: &str| limit(&[("CHISPA_CACHE_LIMIT".to_owned(), text.to_owned())].into());
        assert_eq!((limit("0"), limit("5")), (0, 5 << 30));
        assert_eq!([limit("5GB"), limit("5 gb")], [5 << 30; 2]);
        assert_eq!(limit("a lot"), super::limit(&Environment::new()));
        assert_eq!(limit(&u64::MAX.to_string()), u64::MAX);
    }
}
