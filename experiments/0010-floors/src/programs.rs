//! Whatever starts a program: a trivial one, a new one, rustc, the linker and Cargo. And libraries that are loaded.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Map, Value};

use crate::case::{Cases, Run, ask, run, timed};
use crate::sys;

/// Adds all of them, and says which tools they are.
pub fn add(cases: &mut Cases, work: &Path, workspace: &Path) -> Result<Map<String, Value>, String> {
    let tools = Tools::find(work, workspace)?;
    let (direct, proxy) = (&tools.direct, &tools.proxy);
    let start = |bin: Result<&PathBuf, &String>, name: &str, argument: &'static str| -> Result<Run, String> {
        let (program, folder) = (bin?.join(name), tools.folder.clone());
        Ok(Box::new(move |_| Ok(vec![run(tool(&program, &folder).arg(argument))?])))
    };
    cases.group(vec![(&["005.1 Start an empty program that has run before"], old_program(&tools))]);
    cases.group(vec![
        (&["005.3 `rustc -vV`, directly"], start(Ok(direct), "rustc", "-vV")),
        (&["005.3 `rustc -vV`, through rustup"], start(proxy.as_ref(), "rustc", "-vV")),
        (&["005.3 `cargo -V`, directly"], start(Ok(direct), "cargo", "-V")),
        (&["005.3 `cargo -V`, through rustup"], start(proxy.as_ref(), "cargo", "-V")),
    ]);
    cases.group(vec![
        (&["005.4 An empty library to metadata"], empty_library(&tools, "metadata")),
        (&["005.4 An empty library to object code"], empty_library(&tools, "obj")),
    ]);
    cases.group(vec![
        (
            &[
                "005.5 Compile and link the smallest program",
                "005.2 First launch of the program just linked",
                "005.2 Second launch of the same",
            ],
            new_program(&tools),
        ),
        (&["005.6 Link the smallest program again, without rustc"], linker(&tools)),
    ]);
    cases.group(vec![(
        &["005.12 Load a library just linked, and call it", "005.12 Load the same library again, and call it"],
        library(work),
    )]);
    cases.group(vec![
        (&["005.14 `cargo build` with nothing to do, one empty package"], small_build(&tools)),
        (&["005.14 `cargo build` with nothing to do, a workspace"], build(&tools, workspace)),
    ]);
    tools.versions()
}

/// Where the tools are.
struct Tools {
    /// The programs of the toolchain.
    direct: PathBuf,
    /// The proxies of rustup, or why there are none.
    proxy: Result<PathBuf, String>,
    /// A folder that says which toolchain it wants, as a repository does.
    folder: PathBuf,
}

impl Tools {
    fn find(work: &Path, workspace: &Path) -> Result<Self, String> {
        let folder = work.join("programs");
        fs::create_dir(&folder).map_err(|error| error.to_string())?;
        let wanted = "rust-toolchain.toml";
        if workspace.join(wanted).exists() {
            fs::copy(workspace.join(wanted), folder.join(wanted)).map_err(|error| error.to_string())?;
        }
        let first = on_the_path("rustc").ok_or("there is no rustc")?;
        let direct = Path::new(&ask(tool(&first, &folder).args(["--print", "sysroot"]))?).join("bin");
        let is_proxy = !first.starts_with(&direct) && first.with_file_name("rustup").exists();
        let proxy = if is_proxy { Ok(first.with_file_name("")) } else { Err("rustc does not come from rustup".into()) };
        Ok(Self { direct, proxy, folder })
    }

    fn rustc(&self) -> Command {
        tool(&self.direct.join("rustc"), &self.folder)
    }

    /// Cargo as people start it.
    fn cargo(&self, folder: &Path) -> Command {
        tool(&self.proxy.as_ref().unwrap_or(&self.direct).join("cargo"), folder)
    }

    fn versions(&self) -> Result<Map<String, Value>, String> {
        let mut versions = Map::new();
        versions.insert("rustc".into(), ask(self.rustc().arg("-vV"))?.into());
        versions.insert("cargo".into(), ask(tool(&self.direct.join("cargo"), &self.folder).arg("-V"))?.into());
        let cc = ask(Command::new("cc").arg("--version"))?;
        versions.insert("cc".into(), cc.lines().next().unwrap_or_default().into());
        Ok(versions)
    }
}

fn on_the_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|folder| folder.join(name)).find(|path| path.is_file())
}

/// A program of the toolchain as a terminal would start it. Cargo and rustup leave variables for what they start,
/// and those change where it finds things. `CI` changes what Cargo does.
fn tool(program: &Path, folder: &Path) -> Command {
    let mut command = Command::new(program);
    command.current_dir(folder);
    let ours = |name: &str| {
        name.starts_with("CARGO_") && !["CARGO_HOME", "CARGO_BUILD_JOBS"].contains(&name)
            || name.starts_with("RUSTC")
            || ["CARGO", "RUSTFLAGS", "RUSTUP_TOOLCHAIN", "RUST_RECURSION_COUNT", "CI"].contains(&name)
            || ["LD_LIBRARY_PATH", "DYLD_FALLBACK_LIBRARY_PATH"].contains(&name)
    };
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(ours) {
            command.env_remove(name);
        }
    }
    command
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|error| format!("{path:?}: {error}"))
}

fn remove(path: &Path) -> Result<(), String> {
    fs::remove_file(path).map_err(|error| format!("{path:?}: {error}"))
}

/// The smallest program, with a number inside so that no two are alike.
fn smallest(number: usize) -> String {
    format!("#[used]\nstatic NUMBER: usize = {number};\nfn main() {{}}\n")
}

fn old_program(tools: &Tools) -> Result<Run, String> {
    let (source, program) = (tools.folder.join("old.rs"), tools.folder.join("old"));
    write(&source, &smallest(usize::MAX))?;
    run(tools.rustc().arg(&source).arg("-o").arg(&program))?;
    // The warm-up blocks launch it for the first time.
    Ok(Box::new(move |_| Ok(vec![run(&mut Command::new(&program))?])))
}

fn new_program(tools: &Tools) -> Result<Run, String> {
    let (rustc, folder) = (tools.direct.join("rustc"), tools.folder.clone());
    Ok(Box::new(move |block| {
        let (source, program) = (folder.join("new.rs"), folder.join(format!("new-{block}")));
        write(&source, &smallest(block))?;
        let built = run(tool(&rustc, &folder).arg(&source).arg("-o").arg(&program))?;
        let first = run(&mut Command::new(&program))?;
        let second = run(&mut Command::new(&program))?;
        remove(&program)?;
        Ok(vec![built, first, second])
    }))
}

fn empty_library(tools: &Tools, emit: &str) -> Result<Run, String> {
    let (rustc, folder) = (tools.direct.join("rustc"), tools.folder.clone());
    let source = folder.join("empty.rs");
    write(&source, "")?;
    let (emit, out) = (format!("--emit={emit}"), folder.join(format!("empty.{emit}")));
    Ok(Box::new(move |_| {
        let mut command = tool(&rustc, &folder);
        Ok(vec![run(command.args(["--crate-type=lib", &emit]).arg(&source).arg("-o").arg(&out))?])
    }))
}

/// Asks rustc how it links, and has it keep what the linker reads. From then on the linker can run without it.
fn linker(tools: &Tools) -> Result<Run, String> {
    let (source, program) = (tools.folder.join("linked.rs"), tools.folder.join("linked"));
    write(&source, &smallest(0))?;
    let command =
        ask(tools.rustc().args(["--print", "link-args", "-C", "save-temps"]).arg(&source).arg("-o").arg(&program))?;
    // What rustc says begins with variables, so it needs `env`.
    let folder = tools.folder.clone();
    let link = move || {
        remove(&program)?;
        let took = run(Command::new("sh").args(["-c", &format!("exec env {command}")]).current_dir(&folder))?;
        run(&mut Command::new(&program))?;
        Ok(vec![took])
    };
    link()?;
    Ok(Box::new(move |_| link()))
}

fn library(work: &Path) -> Result<Run, String> {
    let folder = work.join("libraries");
    fs::create_dir(&folder).map_err(|error| error.to_string())?;
    Ok(Box::new(move |block| {
        let (source, library) = (folder.join("library.c"), folder.join(format!("library-{block}.so")));
        write(&source, &format!("int number(void) {{ return {block}; }}\n"))?;
        run(Command::new("cc").args(["-shared", "-fPIC"]).arg(&source).arg("-o").arg(&library))?;
        let load = || match sys::call(&library)? {
            number if number == block as i32 => Ok(()),
            number => Err(format!("the library says {number} and not {block}")),
        };
        let took = vec![timed(load)?, timed(load)?];
        remove(&library)?;
        Ok(took)
    }))
}

fn small_build(tools: &Tools) -> Result<Run, String> {
    let package = tools.folder.join("package");
    fs::create_dir_all(package.join("src")).map_err(|error| error.to_string())?;
    write(&package.join("Cargo.toml"), "[package]\nname = \"small\"\nedition = \"2024\"\n[workspace]\n")?;
    write(&package.join("src/lib.rs"), "")?;
    run(tools.cargo(&package).args(["generate-lockfile", "--offline"]))?;
    build(tools, &package)
}

/// Builds all of it once, and then there is nothing left to do.
fn build(tools: &Tools, package: &Path) -> Result<Run, String> {
    let target = tools.folder.join("target");
    let mut command = tools.cargo(package);
    command.args(["build", "--workspace", "--locked", "--target-dir"]).arg(target);
    run(&mut command)?;
    Ok(Box::new(move |_| Ok(vec![run(&mut command)?])))
}

/// Compiles one of our small programs in C, which use what only a Mac has.
#[cfg(target_os = "macos")]
pub fn helper(work: &Path, name: &str, source: &str, frameworks: &[&str]) -> Result<PathBuf, String> {
    let (file, program) = (work.join(name), work.join(name).with_extension(""));
    write(&file, source)?;
    let mut command = Command::new("cc");
    command.args(["-O1", "-fobjc-arc"]).arg(&file).arg("-o").arg(&program);
    command.args(frameworks.iter().flat_map(|it| ["-framework", it]));
    run(&mut command)?;
    Ok(program)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_library_is_loaded_and_says_its_own_number() {
        let work = tempfile::tempdir().unwrap();
        let mut run = library(work.path()).unwrap();
        for block in 0..3 {
            assert_eq!(run(block).unwrap().len(), 2);
        }
        assert!(sys::call(&work.path().join("no-library.so")).is_err());
    }

    #[test]
    fn a_program_is_built_linked_again_and_launched() {
        let work = tempfile::tempdir().unwrap();
        let tools = Tools::find(work.path(), work.path()).unwrap();
        assert_eq!(new_program(&tools).unwrap()(3).unwrap().len(), 3);
        assert_eq!(linker(&tools).unwrap()(3).unwrap().len(), 1);
        assert!(!tools.folder.join("new-3").exists());
    }

    #[test]
    fn a_build_with_nothing_to_do_compiles_nothing() {
        let work = tempfile::tempdir().unwrap();
        let tools = Tools::find(work.path(), work.path()).unwrap();
        let mut again = small_build(&tools).unwrap();
        let made = tools.folder.join("target/debug/libsmall.rlib");
        let time = || fs::metadata(&made).unwrap().modified().unwrap();
        let before = time();
        again(0).unwrap();
        assert_eq!(time(), before);
    }
}
