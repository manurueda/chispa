//! What links programs on this machine. rustc does not say what the linker reads by itself.
//!
//! On a Mac that is Apple's `cc`, which runs the tools of the selected Xcode against its SDK. Their files
//! only change when somebody installs another version, so their stamps are enough. We do not know how to
//! describe any other linker yet, and what they make is not shared.

use std::path::{Path, PathBuf};

use chispa_store::Digest;

use crate::arguments::Reason;
use crate::inputs::Environment;
use crate::key::Key;
use crate::search;
use crate::stamp::Stamp;

/// The only `cc` that we know. It finds Xcode and runs its compiler.
const CC: &str = "/usr/bin/cc";

/// It says where the SDK is, and rustc asks it.
const XCRUN: &str = "/usr/bin/xcrun";

/// Where Xcode is, unless a variable says something else.
const SELECTED: &str = "/var/db/xcode_select_link";

/// Variables that change what the linker reads or does.
const VARIABLES: &[&str] = &["CCC_OVERRIDE_OPTIONS", "COMPILER_PATH", "LIBRARY_PATH", SDK];
const SDK: &str = "SDKROOT";

/// Where the SDK is in Xcode, and in the command line tools.
const SDKS: [&str; 2] = ["Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk", "SDKs/MacOSX.sdk"];

/// Whether a program is part of the only linker that we know. What it goes by is in the [`identity`].
pub(crate) fn is_one(program: &Path) -> bool {
    [CC, XCRUN].iter().any(|it| program == Path::new(it))
}

/// The digest of the linker that rustc would run.
pub(crate) fn identity(environment: &Environment) -> Result<Digest, Reason> {
    let variable = |name: &str| environment.get(name).map(String::as_str);
    match search::find(Path::new("cc"), environment) {
        // Elsewhere that is another one. A test can say where there is something that looks like Xcode.
        Some(cc) if cc == Path::new(CC) && cfg!(any(test, target_os = "macos")) => {}
        Some(cc) => return Err(format!("we cannot describe the linker {}", cc.display())),
        None => return Err("there is no cc".into()),
    }
    if variable("TOOLCHAINS").is_some() {
        return Err("TOOLCHAINS chooses the linker".into());
    }
    let xcode = xcode(environment).ok_or("Xcode is not selected")?;
    let mut key = Key::new("linker");
    for name in VARIABLES {
        key.add(name, variable(name).filter(|it| !says_nothing(name, it, &xcode)).unwrap_or_default());
    }
    let sdk = |folder: &str| variable(SDK).map_or_else(|| xcode.join(folder), PathBuf::from).join("SDKSettings.json");
    // Xcode has one layout and the command line tools have another.
    for (tools, sdk) in ["Toolchains/XcodeDefault.xctoolchain/usr/bin", "usr/bin"].into_iter().zip(SDKS.map(sdk)) {
        let files = [CC.into(), xcode.join(tools).join("clang"), xcode.join(tools).join("ld"), sdk];
        let stamps: Result<Vec<_>, _> = files.iter().map(|it| Stamp::of(it)).collect();
        if let Ok(stamps) = stamps {
            for (file, stamp) in files.iter().zip(stamps) {
                key.add(&file.to_string_lossy(), &format!("{stamp:?}"));
            }
            return Ok(key.digest());
        }
    }
    Err(format!("there is no linker in {}", xcode.display()))
}

/// Whether a variable only says what happens without it too. Apple's programs for developers give these to all that they
/// start, as `git` to a hook.
fn says_nothing(name: &str, value: &str, xcode: &Path) -> bool {
    match name {
        // `cc` adds it by itself.
        "LIBRARY_PATH" => value == "/usr/local/lib",
        SDK => SDKS.iter().any(|it| xcode.join(it) == Path::new(value)),
        _ => false,
    }
}

/// The directory of the tools and the SDK.
pub(crate) fn xcode(environment: &Environment) -> Option<PathBuf> {
    environment.get("DEVELOPER_DIR").map(PathBuf::from).or_else(|| std::fs::read_link(SELECTED).ok())
}

/// For the tests of whoever needs a linker that we can describe.
#[cfg(test)]
pub(crate) mod testing {
    use std::fs;
    use std::path::Path;

    /// Leaves in a folder something that looks like Apple's command line tools.
    pub fn tools(folder: &Path) {
        for file in ["usr/bin/clang", "usr/bin/ld", "SDKs/MacOSX.sdk/SDKSettings.json"] {
            let path = folder.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "1").unwrap();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::thread::sleep;
    use std::time::Duration;

    use tempfile::TempDir;

    use super::*;

    const TOOLS: &str = "Toolchains/XcodeDefault.xctoolchain/usr/bin";
    const SDK: &str = SDKS[0];

    /// Something that looks like Xcode.
    fn xcode() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        for file in [&format!("{TOOLS}/clang"), &format!("{TOOLS}/ld"), &format!("{SDK}/SDKSettings.json")] {
            let path = dir.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "1").unwrap();
        }
        sleep(Duration::from_millis(20));
        dir
    }

    fn with(xcode: &Path, more: &[(&str, &str)]) -> Result<Digest, Reason> {
        let xcode = xcode.display().to_string();
        let usual = [("PATH", "/nowhere:/usr/bin:/bin"), ("DEVELOPER_DIR", &xcode)];
        identity(&usual.iter().chain(more).map(|(name, value)| (name.to_string(), value.to_string())).collect())
    }

    #[test]
    fn another_version_is_another_linker() {
        for file in [format!("{TOOLS}/clang"), format!("{TOOLS}/ld"), format!("{SDK}/SDKSettings.json")] {
            let xcode = xcode();
            let before = with(xcode.path(), &[]).unwrap();
            assert_eq!(with(xcode.path(), &[]).unwrap(), before);
            fs::write(xcode.path().join(&file), "2").unwrap();
            assert_ne!(with(xcode.path(), &[]).unwrap(), before, "{file}");
        }
    }

    #[test]
    fn variables_that_the_linker_reads_are_part_of_it() {
        let xcode = xcode();
        let sdk = xcode.path().join("another.sdk");
        fs::create_dir(&sdk).unwrap();
        fs::write(sdk.join("SDKSettings.json"), "1").unwrap();
        let usual = with(xcode.path(), &[]).unwrap();
        assert_ne!(with(xcode.path(), &[("SDKROOT", sdk.to_str().unwrap())]).unwrap(), usual);
        assert_ne!(with(xcode.path(), &[("LIBRARY_PATH", "/opt/lib")]).unwrap(), usual);
        assert_eq!(with(xcode.path(), &[("EDITOR", "vi")]).unwrap(), usual);
    }

    /// Apple's `git` gives these to a hook, and its `cc` finds the same without them.
    #[test]
    fn it_is_the_same_linker_behind_one_of_apples_programs() {
        let xcode = xcode();
        let usual = with(xcode.path(), &[]).unwrap();
        let sdk = xcode.path().join(SDK).display().to_string();
        let given = [("LIBRARY_PATH", "/usr/local/lib"), ("SDKROOT", &sdk)];
        assert_eq!(with(xcode.path(), &given).unwrap(), usual);
        assert_ne!(with(xcode.path(), &[("COMPILER_PATH", "/usr/local/lib")]).unwrap(), usual);
    }

    #[test]
    fn the_command_line_tools_have_another_layout() {
        let dir = tempfile::tempdir().unwrap();
        testing::tools(dir.path());
        assert!(with(dir.path(), &[]).is_ok());
    }

    #[test]
    fn what_we_cannot_describe_has_no_identity() {
        let xcode = xcode();
        let mine = tempfile::tempdir().unwrap();
        fs::write(mine.path().join("cc"), "").unwrap();
        fs::set_permissions(mine.path().join("cc"), fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:/usr/bin", mine.path().display());
        assert!(with(xcode.path(), &[("PATH", &path)]).unwrap_err().contains(mine.path().to_str().unwrap()));
        assert!(with(xcode.path(), &[("PATH", "/nowhere")]).is_err());
        assert!(with(mine.path(), &[]).is_err());
        assert!(with(xcode.path(), &[("TOOLCHAINS", "swift")]).is_err());
    }
}
