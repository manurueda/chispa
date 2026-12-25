//! Source that needs something from outside of the worktree, or something that does not count.

use super::*;
use crate::{Key, chosen, given_variables};

/// A workspace with one crate, and another crate next to the repository.
fn with_neighbour() -> Repo {
    let repo = Repo::new();
    repo.write("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n");
    repo.write("crates/one/Cargo.toml", "[package]\nname = \"one\"\n");
    repo.write("crates/one/src/lib.rs", "");
    repo.write("../other/Cargo.toml", "[package]\nname = \"other\"\n");
    repo.write("../other/src/lib.rs", "");
    repo
}

fn outside(result: Result<Snapshot, Error>) -> (String, String) {
    match result {
        Err(Error::Outside { from, to }) => (from.display().to_string(), to.display().to_string()),
        other => panic!("expected something outside, got {other:?}"),
    }
}

/// What both ways of naming say about a file with this text.
fn outside_with(repo: &Repo, path: &str, text: &str) -> (String, String) {
    let before = fs::read(repo.dir.join(path)).ok();
    repo.write(path, text);
    repo.git(["add", "-A"]);
    let found = outside(repo.worktree().snapshot());
    assert_eq!(outside(repo.worktree().staged()), found, "{text}");
    match before {
        Some(text) => fs::write(repo.dir.join(path), text).unwrap(),
        None => repo.remove(path),
    }
    repo.git(["add", "-A"]);
    found
}

fn assert_fine_with(repo: &Repo, path: &str, text: &str) {
    repo.write(path, text);
    repo.git(["add", "-A"]);
    assert_eq!(repo.staged().id(), repo.snapshot().id(), "{text}");
}

#[test]
fn a_manifest_that_needs_another_directory_says_so() {
    let repo = with_neighbour();
    let manifest = "crates/one/Cargo.toml";
    for text in [
        "[dependencies]\nother = { path = \"../../../other\" }\n",
        "[dependencies.other]\nversion = \"1\"\npath = '../../../other'\n",
        "[target.'cfg(unix)'.dev-dependencies]\nother.path = \"../../../other\"\n",
        "[build-dependencies]\nother = { path = \"\\u002e./../../other/\" }\n",
        "[lib]\npath = \"../../../other\"\n",
        "[[bin]]\nname = \"x\"\npath = \"../../../other\"\n",
        "[package]\nworkspace = \"../../../other\"\n",
        "[package]\nbuild = \"../../../other\"\n",
    ] {
        let (from, to) = outside_with(&repo, manifest, text);
        assert_eq!(from, manifest);
        assert_eq!(to.trim_end_matches('/'), "../../../other", "{text}");
    }
    let whole = repo.beside("other").display().to_string();
    for (text, to) in [
        ("[workspace]\nmembers = [\"crates/*\", \"../other\"]\n".to_owned(), "../other"),
        ("[workspace]\nmembers = [\"../oth*\"]\n".to_owned(), "../oth*"),
        ("[workspace.dependencies]\nother = { path = \"../other\" }\n".to_owned(), "../other"),
        ("[patch.crates-io]\nother = { path = \"../other\" }\n".to_owned(), "../other"),
        (format!("[patch.crates-io]\nother = {{ path = {whole:?} }}\n"), &whole),
    ] {
        assert_eq!(outside_with(&repo, "Cargo.toml", &text), ("Cargo.toml".into(), to.into()));
    }
}

#[test]
fn a_manifest_that_needs_only_what_counts_is_fine() {
    let repo = with_neighbour();
    repo.write("crates/two/Cargo.toml", "[package]\nname = \"two\"\n");
    repo.write("crates/caf\u{e9}/Cargo.toml", "[package]\nname = \"cafe\"\n");
    let manifest = "crates/one/Cargo.toml";
    for text in [
        "[dependencies]\ntwo = { path = \"../two\" }\n",
        "[dependencies]\ntwo = { path = \"../../crates/../crates/two/\" }\n",
        "[lib]\npath = \"src/lib.rs\"\n[package]\nworkspace = \"../..\"\n",
        // Two names that are the same to most Macs, and elsewhere these are nowhere.
        "[dependencies]\ntwo = { path = \"../TWO\" }\ncafe = { path = \"../cafe\u{301}\" }\n",
        // Nobody finds this one, neither here nor in a copy.
        "[dependencies]\nnowhere = { path = \"../../../nowhere\" }\n",
        // Only other tools read this.
        "[package.metadata.tool]\npath = \"../../../other\"\n",
        // Somebody is still writing. Cargo will say what is wrong.
        "[dependencies]\nother = { path = \"../../../other\n",
        "\u{feff}[package]\r\nname = \"one\"\r\n",
    ] {
        assert_fine_with(&repo, manifest, text);
    }
}

#[test]
fn the_configuration_of_cargo_may_need_something_too() {
    let repo = with_neighbour();
    repo.write("../other/config.toml", "");
    repo.write("../other/linker.sh", "");
    for text in [
        "paths = [\"../other\"]\n",
        "[patch.crates-io]\nother = { path = \"../other\" }\n",
        "[source.vendored]\ndirectory = \"../other\"\n",
        "[env]\nPLACE = { value = \"../other\", relative = true }\n",
    ] {
        assert_eq!(outside_with(&repo, ".cargo/config.toml", text), (".cargo/config.toml".into(), "../other".into()));
    }
    let include = "include = [\"../../other/config.toml\"]\n";
    assert_eq!(outside_with(&repo, ".cargo/config.toml", include).1, "../../other/config.toml");
    let linker = "[target.aarch64-apple-darwin]\nlinker = \"../other/linker.sh\"\n";
    assert_eq!(outside_with(&repo, ".cargo/config", linker), (".cargo/config".into(), "../other/linker.sh".into()));
    // Tools of the machine are part of the environment.
    assert_fine_with(&repo, ".cargo/config.toml", "[build]\nrustc-wrapper = \"/bin/sh\"\ntarget-dir = \"../other\"\n");
}

#[test]
fn what_a_configuration_includes_may_need_something_too() {
    let repo = with_neighbour();
    let patch = "[patch.crates-io]\nother = { path = \"../other\" }\n";
    let found = |from: &str| (from.to_owned(), "../other".to_owned());
    repo.write(".cargo/config.toml", "include = [\"more.toml\", { path = \"../conf/deep.toml\" }]\n");
    repo.write("conf/deep.toml", "");
    assert_eq!(outside_with(&repo, ".cargo/more.toml", patch), found(".cargo/more.toml"));
    assert_eq!(outside_with(&repo, "conf/deep.toml", patch), found("conf/deep.toml"));
    // One that another one includes, and they may include each other.
    repo.write(".cargo/config.toml", "include = [\"more.toml\"]\n");
    repo.write(".cargo/more.toml", "include = [\"../conf/deep.toml\", \"config.toml\"]\n");
    assert_eq!(outside_with(&repo, "conf/deep.toml", patch), found("conf/deep.toml"));
    // Paths start two directories above the file where they are, whoever includes it.
    repo.write("conf/further/deep.toml", "");
    repo.write(".cargo/more.toml", "include = [\"../conf/further/deep.toml\"]\n");
    let further = patch.replace("../other", "../../other");
    let from_further = outside_with(&repo, "conf/further/deep.toml", &further);
    assert_eq!(from_further, ("conf/further/deep.toml".into(), "../../other".into()));
    assert_fine_with(&repo, "conf/further/deep.toml", patch);

    // What will be committed may not be on disk.
    repo.write("conf/further/deep.toml", &further);
    repo.git(["add", "-A"]);
    repo.write("conf/further/deep.toml", "");
    repo.snapshot();
    assert_eq!(outside(repo.worktree().staged()).0, "conf/further/deep.toml");
    // Nobody includes it any more.
    repo.write(".cargo/more.toml", "");
    assert_fine_with(&repo, "conf/further/deep.toml", &further);
}

#[test]
fn a_configuration_that_includes_itself_by_more_and_more_names_cannot_be_named() {
    let repo = with_neighbour();
    repo.write(".cargo/config.toml", "include = [\"a/config.toml\"]\n");
    repo.link(".cargo/a", ".");
    repo.link(".cargo/b", ".");
    repo.snapshot();
    // Now each name leads to two more.
    repo.write(".cargo/config.toml", "include = [\"a/config.toml\", \"b/config.toml\"]\n");
    let said = repo.worktree().snapshot().unwrap_err().to_string();
    assert!(said.ends_with("links give too many names to what is behind it"), "{said}");
}

#[test]
fn what_is_read_through_a_link_is_read_as_what_the_link_is_called() {
    let repo = with_neighbour();
    repo.write(".cargo/readme", "");
    repo.write("shared/cargo.toml", "[patch.crates-io]\nother = { path = \"../other\" }\n");
    repo.write("shared/leaf", "[dependencies]\nother = { path = \"../../../other\" }\n");
    repo.git(["add", "-A"]);
    assert_eq!(repo.staged().id(), repo.snapshot().id());
    let check = |link: &str, to: &str, found: &str| {
        let before = fs::read(repo.dir.join(link)).ok();
        _ = fs::remove_file(repo.dir.join(link));
        repo.link(link, to);
        assert_eq!(both(&repo, outside), (link.into(), found.into()));
        // Git writes a file with the same text where there are no links, and what is committed is still a link.
        repo.remove(link);
        repo.write(link, to);
        assert_eq!(outside(repo.worktree().staged()), (link.into(), found.into()));
        repo.remove(link);
        if let Some(text) = before {
            fs::write(repo.dir.join(link), text).unwrap();
        }
    };
    check(".cargo/config.toml", "../shared/cargo.toml", "../other");
    check("crates/one/Cargo.toml", "../../shared/leaf", "../../../other");
    repo.link("again", "shared/leaf");
    check("crates/one/Cargo.toml", "../../again", "../../../other");

    // What Git ignores may be behind a link, but not if it is a manifest.
    repo.write(".gitignore", "/generated\n");
    repo.write("generated/leaf", "");
    repo.link("crates/one/data", "../../generated/leaf");
    assert_fine(&repo);
    repo.remove("crates/one/Cargo.toml");
    repo.link("crates/one/Cargo.toml", "../../generated/leaf");
    assert_eq!(both(&repo, cannot_name).0, "generated/leaf");
}

/// What both ways of naming say about a worktree where everything is staged.
fn both<T: PartialEq + std::fmt::Debug>(repo: &Repo, what: impl Fn(Result<Snapshot, Error>) -> T) -> T {
    repo.git(["add", "-A"]);
    let found = what(repo.worktree().snapshot());
    assert_eq!(what(repo.worktree().staged()), found);
    found
}

fn assert_fine(repo: &Repo) {
    assert_eq!(both(repo, |it| it.map(|it| it.id()).map_err(|it| it.to_string())).err(), None);
}

/// Cargo reads the manifest of `link/Cargo.toml`, and starts there. That is not where the system would go.
#[test]
fn a_crate_behind_a_link_needs_what_is_near_the_link() {
    let repo = with_neighbour();
    let needs = |path: &str| format!("[package]\nname = \"far\"\n[dependencies]\nother = {{ path = \"{path}\" }}\n");
    let found = |from: &str, to: &str| (from.to_owned(), to.to_owned());
    repo.write("deep/er/far/Cargo.toml", &needs("../../other"));
    assert_fine(&repo);
    repo.link("link", "deep/er/far");
    assert_eq!(both(&repo, outside), found("link/Cargo.toml", "../../other"));
    // By another link, only for whoever comes through both.
    repo.write("deep/er/far/Cargo.toml", &needs("../../../other"));
    repo.write("deep/er/other/Cargo.toml", "");
    repo.remove("link");
    fs::create_dir_all(repo.dir.join("one/two/three/four")).unwrap();
    repo.link("one/two/three/four/far", "../../../../deep/er/far");
    repo.write("one/two/other/Cargo.toml", "");
    repo.write("other/Cargo.toml", "");
    assert_fine(&repo);
    repo.link("near", "one/two/three/four");
    assert_eq!(both(&repo, outside), found("near/far/Cargo.toml", "../../../other"));
    repo.remove("near");
    // Links that lead to each other end somewhere.
    repo.link("one/up", "..");
    repo.link("one/two/again", "../two");
    repo.link("one/self", "self");
    assert_fine(&repo);
}

#[test]
fn a_directory_with_a_configuration_can_be_a_link() {
    let repo = with_neighbour();
    repo.write("conf/real/config.toml", "[patch.crates-io]\nother = { path = \"../other\" }\n");
    assert_fine(&repo);
    repo.link(".cargo", "conf/real");
    assert_eq!(both(&repo, outside), (".cargo/config.toml".into(), "../other".into()));
}

#[test]
fn going_up_from_a_link_is_going_up_from_its_name_or_from_where_it_leads() {
    let repo = with_neighbour();
    repo.write("deep/er/far/lib.rs", "");
    repo.write("deep/other/Cargo.toml", "");
    repo.write("deep/other/lib.rs", "");
    repo.write("a/other/lib.rs", "");
    repo.write("top/lib.rs", "");
    repo.link("link", "deep/er/far");
    repo.link("a/link", "../top");
    assert_fine(&repo);
    // By its letters this is next to the worktree, and on the disk it is in `deep`.
    let by_letters = "[workspace.dependencies]\nother = { path = \"link/../../other\" }\n";
    assert_eq!(outside_with(&repo, "Cargo.toml", by_letters).1, "link/../../other");
    // Here it is the other way round, and it is rustc who opens the file.
    repo.write("../other/lib.rs", "");
    let by_disk = "[lib]\npath = \"a/link/../../other/lib.rs\"\n";
    assert_eq!(outside_with(&repo, "Cargo.toml", by_disk).1, "a/link/../../other/lib.rs");
    assert_fine_with(&repo, "Cargo.toml", "[lib]\npath = \"a/link/../top/lib.rs\"\n");
    // Git may ignore the only link.
    repo.remove("link");
    repo.write(".gitignore", "/a/link\n");
    repo.git(["rm", "-q", "--cached", "a/link"]);
    assert_eq!(outside_with(&repo, "Cargo.toml", by_disk).1, "a/link/../../other/lib.rs");
}

/// Most Macs do not mind capital letters, and then neither does Cargo.
#[test]
fn a_manifest_is_one_however_its_name_is_written() {
    let repo = with_neighbour();
    repo.write("crates/two/cargo.toml", "[dependencies]\nother = { path = \"../../../other\" }\n");
    assert_eq!(both(&repo, outside).0, "crates/two/cargo.toml");
    repo.remove("crates/two/cargo.toml");
    repo.write(".Cargo/Config.toml", "paths = [\"../other\"]\n");
    assert_eq!(both(&repo, outside).0, ".Cargo/Config.toml");
    fs::remove_dir_all(repo.dir.join(".Cargo")).unwrap();
    repo.write("conf/CONFIG.TOML", "paths = [\"../other\"]\n");
    assert_fine(&repo);
    repo.link(".cargo", "conf");
    assert_eq!(both(&repo, outside).0, ".cargo/CONFIG.TOML");
}

/// Cargo takes every directory that matches for a crate of the workspace.
#[test]
fn a_crate_of_the_workspace_that_does_not_count_cannot_be_named() {
    let repo = with_neighbour();
    let package = |name: &str| format!("[package]\nname = \"{name}\"\n");
    let check = |members: &str, expected: Option<&str>| {
        repo.write("Cargo.toml", &format!("[workspace]\n{members}\n"));
        let Some(expected) = expected else { return assert_fine(&repo) };
        let (path, reason) = both(&repo, cannot_name);
        assert_eq!(path, expected, "{members}");
        assert_eq!(reason, "Cargo.toml needs it, and Git ignores it or it is in another repository");
    };
    repo.write(".gitignore", "generated*\n");
    repo.write("crates/generated/notes.txt", "");
    check("members = [\"crates/*\"]", None);
    repo.write("crates/generated/Cargo.toml", &package("generated"));
    repo.write("crates/generated/deep/rust/Cargo.toml", &package("rust"));
    check("members = [\"crates/*\"]", Some("crates/generated"));
    check("members = [\"./crates/../crates/gen*\"]", Some("crates/generated"));
    check("members = [\"Crates/*\"]", Some("crates/generated"));
    check("members = [\"crates/on?\"]", None);
    check("members = [\"crates/one\"]", None);
    check("members = [\"crates/*\"]\nexclude = [\"crates/generated\"]", None);
    check("members = [\"crates/*/deep/r*\"]", Some("crates/generated/deep/rust"));
    check("members = [\"crates/*/deeper/r*\"]", None);
    // A link to it counts, and what is behind the link does not.
    fs::rename(repo.dir.join("crates/generated"), repo.dir.join("generated")).unwrap();
    check("members = [\"crates/*\"]", None);
    repo.link("crates/linked", "../generated");
    check("members = [\"crates/*\"]", Some("crates/linked"));
    check("members = [\"crates/o*\"]", None);
    repo.remove("crates/linked");
    // Somebody else's repository.
    repo.git(["init", "-q", "crates/cloned"]);
    repo.write("crates/cloned/Cargo.toml", &package("cloned"));
    repo.git_in(&repo.dir.join("crates/cloned"), ["add", "-A"]);
    repo.write(".git/info/exclude", "/crates/cloned\n");
    check("members = [\"crates/*\"]", Some("crates/cloned"));
}

#[test]
fn a_link_that_leads_away_says_so() {
    let repo = with_neighbour();
    repo.link("crates/one/src/shared.rs", "../../../../other/src/lib.rs");
    repo.git(["add", "-A"]);
    let expected = ("crates/one/src/shared.rs".to_owned(), "../../../../other/src/lib.rs".to_owned());
    assert_eq!(outside(repo.worktree().snapshot()), expected);
    assert_eq!(outside(repo.worktree().staged()), expected);
    repo.remove("crates/one/src/shared.rs");
    // In a copy, this one would lead to the original.
    let whole = repo.dir.join("crates/one/src/lib.rs").display().to_string();
    repo.link("whole", &whole);
    assert_eq!(outside(repo.worktree().snapshot()), ("whole".into(), whole));
    repo.remove("whole");

    repo.link("nowhere", "../nowhere");
    repo.link("nothing", "/nowhere/at/all");
    repo.link("inside", "crates/../crates/one");
    repo.git(["add", "-A"]);
    assert_eq!(repo.snapshot().id(), repo.staged().id());
    // Once there is something, nobody can forget to look.
    repo.write("../nowhere", "now there is");
    assert_eq!(outside(repo.worktree().snapshot()), ("nowhere".into(), "../nowhere".into()));
}

#[test]
fn a_crate_that_git_ignores_cannot_be_named() {
    let repo = with_neighbour();
    repo.write(".gitignore", "/generated\n");
    repo.write("generated/api/Cargo.toml", "[package]\nname = \"api\"\n");
    repo.snapshot();
    repo.write("crates/one/Cargo.toml", "[dependencies]\napi = { path = \"../../generated/api\" }\n");
    let (path, reason) = cannot_name(repo.worktree().snapshot());
    assert_eq!(path, "generated/api");
    assert_eq!(reason, "crates/one/Cargo.toml needs it, and Git ignores it or it is in another repository");
    // Through a link that counts, it is still the crate that counts.
    repo.link("alias", "crates");
    repo.write("crates/two/Cargo.toml", "[package]\nname = \"two\"\n");
    assert_fine_with(&repo, "crates/one/Cargo.toml", "[dependencies]\ntwo = { path = \"../../alias/two\" }\n");
}

#[test]
fn a_package_without_a_workspace_may_belong_to_one_above() {
    let repo = with_neighbour();
    repo.write("../Cargo.toml", "[workspace]\nmembers = [\"work\"]\n");
    assert_eq!(repo.snapshot().id(), repo.snapshot().id(), "ours has a workspace, so nobody looks above");
    repo.write("Cargo.toml", "[package]\nname = \"alone\"\n");
    let above = repo.beside("Cargo.toml").display().to_string();
    assert_eq!(outside(repo.worktree().snapshot()), ("Cargo.toml".into(), above));
    repo.write("../Cargo.toml", "[package]\nname = \"another\"\n");
    repo.snapshot();
}

#[test]
fn what_counts_is_what_will_be_committed_and_not_what_is_on_disk() {
    let repo = with_neighbour();
    repo.write("crates/one/Cargo.toml", "[dependencies]\nother = { path = \"../../../other\" }\n");
    repo.git(["add", "-A"]);
    repo.write("crates/one/Cargo.toml", "[package]\nname = \"one\"\n");
    repo.snapshot();
    assert_eq!(outside(repo.worktree().staged()).0, "crates/one/Cargo.toml");
    repo.git(["add", "-A"]);
    repo.write("crates/one/Cargo.toml", "[dependencies]\nother = { path = \"../../../other\" }\n");
    repo.staged();
    assert_eq!(outside(repo.worktree().snapshot()).0, "crates/one/Cargo.toml");
}

/// As in a clone that does not have everything yet.
#[test]
fn a_manifest_that_git_does_not_have_cannot_be_named() {
    let repo = with_neighbour();
    repo.git(["add", "-A"]);
    let nowhere = "100644,0123456789012345678901234567890123456789,crates/one/Cargo.toml";
    repo.git(["update-index", "--cacheinfo", nowhere]);
    let (path, reason) = cannot_name(repo.worktree().staged());
    let expected = "it is in the commit, and Git does not have what it says, as in a partial clone";
    assert_eq!((&*path, &*reason), ("crates/one/Cargo.toml", expected));
    // What is on disk is another version, and that one is known.
    repo.snapshot();
}

#[test]
fn a_command_means_the_same_in_a_copy() {
    let repo = with_neighbour();
    repo.write("crates/one/near.toml", "paths = [\"one\"]\n");
    let top = repo.dir.display().to_string();
    let said = |dir: &str, args: &str| {
        let args: Vec<_> = args.split(' ').map(Into::into).collect();
        let said = repo.worktree().arguments(&repo.dir.join(dir), &args).unwrap();
        said.join(std::ffi::OsStr::new(" ")).into_string().unwrap()
    };
    for (dir, args) in [
        ("", "-p one --manifest-path crates/one/Cargo.toml"),
        ("crates/one", "--manifest-path=../../Cargo.toml --lib -- --manifest-path /other"),
        ("", "--config crates/one/near.toml --config build.jobs=2 --config=paths=[\"crates/one\"]"),
        ("", "--manifest-path nowhere/Cargo.toml"),
        ("", "--manifest-path"),
        ("crates/one", "-m ../../Cargo.toml --lib -- -m /other"),
        ("", "-vm=crates/one/Cargo.toml -m"),
        ("", &*format!("-pm {top}/nowhere -Fm={top}/nowhere -p path+file://{top}/crates/one -- one{top} /")),
    ] {
        assert_eq!(said(dir, args), args);
    }
    for (dir, args, expected) in [
        ("", format!("--manifest-path {top}/crates/one/Cargo.toml"), "--manifest-path crates/one/Cargo.toml"),
        ("crates/one", format!("--manifest-path={top}/Cargo.toml -v"), "--manifest-path=../../Cargo.toml -v"),
        ("crates", "--manifest-path ../../work/Cargo.toml".into(), "--manifest-path ../Cargo.toml"),
        ("crates", format!("--config {top}/crates/one/near.toml"), "--config ../crates/one/near.toml"),
        ("", format!("-m {top}/crates/one/Cargo.toml"), "-m crates/one/Cargo.toml"),
        ("crates/one", format!("-vm {top}/Cargo.toml -v"), "-vm ../../Cargo.toml -v"),
        ("", format!("-m{top}/Cargo.toml"), "-mCargo.toml"),
        ("", format!("-qrm={top}/Cargo.toml"), "-qrm=Cargo.toml"),
    ] {
        assert_eq!(said(dir, &args), expected);
    }
}

#[test]
fn a_command_that_needs_something_else_says_so() {
    let repo = with_neighbour();
    repo.write("crates/one/far.toml", "[patch.crates-io]\nother = { path = \"../../other\" }\n");
    let (other, one) = (repo.beside("other/Cargo.toml"), repo.dir.join("crates/one"));
    let needs = |args: &[&str]| {
        let args: Vec<_> = args.iter().map(Into::into).collect();
        match repo.worktree().arguments(&repo.dir, &args) {
            Err(Error::Outside { from, to }) => (from.display().to_string(), to.display().to_string()),
            said => panic!("expected something outside, got {said:?}"),
        }
    };
    let whole = other.display().to_string();
    for file in ["../other/Cargo.toml", &whole] {
        for option in ["--manifest-path", "--config"] {
            assert_eq!(needs(&["-p", "one", option, file]), (option.into(), file.into()));
            assert_eq!(needs(&[&format!("{option}={file}"), "--", "x"]), (option.into(), file.into()));
        }
        let of_manifest = ("--manifest-path".to_owned(), file.to_owned());
        assert_eq!(needs(&["-vm", file]), of_manifest);
        assert_eq!(needs(&[&format!("-m{file}")]), of_manifest);
    }
    let of_config = |it: &str| ("--config".to_owned(), it.to_owned());
    assert_eq!(needs(&["--config", "crates/one/far.toml"]), of_config("../../other"));
    assert_eq!(needs(&["--config", "patch.crates-io.other.path='../other'"]), of_config("../other"));
    let original = one.display().to_string();
    assert_eq!(needs(&["--config", &format!("paths = ['{original}']")]), of_config(&original), "a copy has its own");
    // For an option that we do not know, or for a program of somebody's own.
    for words in [["--target", &original], ["--", &original], ["-v", &format!("--new={original}")]] {
        let said = repo.worktree().arguments(&repo.dir, &words.map(OsString::from));
        assert!(matches!(said, Err(Error::CannotName { .. })), "{words:?}: {said:?}");
    }
}

/// What whoever runs this has in their home counts too, so nothing here says that there are none.
#[test]
fn cargo_gives_what_the_directory_and_the_command_say() {
    let repo = with_neighbour();
    let key = Key::open(&repo.beside("state")).unwrap();
    let given = |dir: &str, args: &str| {
        let args: Vec<_> = args.split_whitespace().map(Into::into).collect();
        given_variables(&repo.dir.join(dir), &args, &key).unwrap()
    };
    let write = |text: &str| repo.write("crates/.cargo/config.toml", text);
    let before = given("", "");
    write("env.LEVEL = '1'\n");
    let one = given("crates/one", "");
    assert_ne!(one, before);
    assert_eq!(given("", ""), before, "only those below hear it");
    write("env.LEVEL = '1'\nbuild.jobs = 2\n");
    assert_eq!(given("crates/one", ""), one);
    write("env.LEVEL = '2'\n");
    assert_ne!(given("crates/one", ""), one);

    let typed = given("", "-p one --config env.LEVEL='1'");
    assert!(typed != before && typed != given("", "-p one --config=env.LEVEL='2'"));
    assert_eq!(given("", "-- --config env.LEVEL='1'"), before, "that is for the tests");
}

/// The same for a key that nobody has in their home.
#[test]
fn what_somebody_has_chosen_is_in_the_command_or_in_the_nearest_file() {
    let repo = with_neighbour();
    let chosen = |dir: &str, args: &str| {
        let args: Vec<_> = args.split_whitespace().map(Into::into).collect();
        chosen(&repo.dir.join(dir), &args, "flavour").unwrap()
    };
    assert_eq!(chosen("crates/one", ""), None);
    repo.write(".cargo/config.toml", "build.flavour = 'top'\n");
    repo.write("crates/.cargo/config.toml", "build.flavour = 'near'\n");
    assert_eq!(chosen("crates/one", "").as_deref(), Some("near"));
    assert_eq!(chosen("", "").as_deref(), Some("top"));
    assert_eq!(chosen("crates/one", "-p one --config build.flavour='typed'").as_deref(), Some("typed"));
    assert_eq!(chosen("", "-- --config build.flavour='typed'").as_deref(), Some("top"), "that is for the tests");
}
