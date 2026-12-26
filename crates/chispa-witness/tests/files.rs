//! What we see of the files that a program looks at.

#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

mod watched;

use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt, symlink};
use std::path::Path;
use std::{env, ffi, mem, ptr};

use chispa_witness::{Blind, Seen};
use watched::{Trial, blind, inside, make_pipe, set};

/// A path for the functions of C.
fn c(path: &Path) -> ffi::CString {
    ffi::CString::new(path.to_str().unwrap()).unwrap()
}

/// The result of a function of C that should work.
fn well(result: i32) -> i32 {
    assert_ne!(result, -1, "{}", std::io::Error::last_os_error());
    result
}

#[test]
fn a_file_that_it_reads() {
    let seen = inside(&[|here| _ = fs::read(here.join("file")).unwrap()]);
    assert_eq!(seen, Seen { files: set(["file"]), ..Seen::default() });
}

#[test]
fn a_file_that_is_not_there() {
    let seen = inside(&[|here| assert_eq!(fs::read(here.join("no")).unwrap_err().kind(), ErrorKind::NotFound)]);
    assert_eq!(seen, Seen { absent: set(["no"]), ..Seen::default() });
}

#[test]
fn a_file_whose_size_it_asks_for() {
    let seen = inside(&[|here| assert_eq!(fs::metadata(here.join("file")).unwrap().size(), 4)]);
    assert_eq!(seen, Seen { dated: set(["file"]), ..Seen::default() });
}

#[test]
fn a_file_that_it_asks_about_and_then_reads_is_only_in_one_list() {
    let seen = inside(&[|here| {
        assert!(here.join("file").exists());
        _ = File::open(here.join("file")).unwrap().metadata().unwrap();
    }]);
    assert_eq!(seen, Seen { files: set(["file"]), ..Seen::default() });
}

#[test]
fn a_folder_that_it_lists() {
    let seen = inside(&[|here| assert_eq!(fs::read_dir(here.join("many")).unwrap().count(), 2)]);
    assert_eq!(seen, Seen { folders: set(["many"]), ..Seen::default() });
}

#[test]
fn a_folder_that_is_not_there() {
    let seen = inside(&[|here| assert!(fs::read_dir(here.join("no")).is_err())]);
    assert_eq!(seen, Seen { absent: set(["no"]), ..Seen::default() });
}

#[test]
fn a_folder_that_it_opens_and_does_not_list() {
    let seen = inside(&[|here| _ = File::open(here.join("many")).unwrap()]);
    assert_eq!(seen, Seen { present: set(["many"]), ..Seen::default() });
}

#[test]
fn a_link_that_it_follows() {
    let seen = inside(&[|here| assert_eq!(fs::read_link(here.join("link")).unwrap(), Path::new("file"))]);
    assert_eq!(seen, Seen { links: set(["link"]), ..Seen::default() });
}

#[test]
fn a_file_that_it_asks_whether_it_is_a_link() {
    let seen = inside(&[|here| {
        assert!(fs::symlink_metadata(here.join("link")).unwrap().is_symlink());
        assert!(!fs::symlink_metadata(here.join("file")).unwrap().is_symlink());
        assert!(fs::read_link(here.join("other")).is_err());
    }]);
    assert_eq!(seen, Seen { links: set(["link", "file", "other"]), dated: set(["file"]), ..Seen::default() });
}

#[test]
fn a_file_that_it_takes_for_a_folder() {
    let seen = inside(&[|here| {
        for file in ["file", "other", "file/no"] {
            assert_eq!(fs::read_dir(here.join(file)).unwrap_err().kind(), ErrorKind::NotADirectory);
        }
        fs::read(here.join("file")).unwrap();
    }]);
    let expected = Seen { files: set(["file"]), dated: set(["other"]), absent: set(["file/no"]), ..Seen::default() };
    assert_eq!(seen, expected);
}

#[test]
fn a_file_where_it_wants_to_make_something_as_if_it_were_a_folder() {
    let seen = inside(&[|here| {
        assert!(here.join("file").exists() && fs::create_dir(here.join("file/new")).is_err());
    }]);
    assert_eq!(seen, Seen { dated: set(["file"]), absent: set(["file/new"]), ..Seen::default() });
}

#[test]
fn a_file_that_it_opens_if_there_is_no_link_on_the_way() {
    const NO_LINKS_AT_ALL: ffi::c_int = 0x2000_0000;
    let blind = blind(&[|here| {
        let here = here.canonicalize().unwrap();
        OpenOptions::new().read(true).custom_flags(NO_LINKS_AT_ALL).open(here.join("file")).unwrap();
    }]);
    let why = "opens a file only if there is no link on the way".into();
    assert_eq!(blind, Blind { why, is_restless: false });
}

#[test]
fn a_file_that_it_opens_if_it_is_not_a_link() {
    let seen = inside(&[|here| {
        let open = |name| OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(here.join(name));
        open("file").unwrap();
        assert_eq!(open("link").unwrap_err().raw_os_error(), Some(libc::ELOOP));
        assert_eq!(open("no").unwrap_err().kind(), ErrorKind::NotFound);
    }]);
    let expected = Seen { files: set(["file"]), links: set(["file", "link"]), absent: set(["no"]), ..Seen::default() };
    assert_eq!(seen, expected);
}

#[test]
fn a_file_that_it_is_not_allowed_to_open() {
    let mut trial = Trial::new(&[|here| {
        for name in ["file", "empty/no"] {
            assert_eq!(fs::read(here.join(name)).unwrap_err().kind(), ErrorKind::PermissionDenied);
        }
    }]);
    let paths = ["file", "empty"].map(|it| trial.folder().join(it));
    let allow = |mode| paths.iter().for_each(|it| fs::set_permissions(it, Permissions::from_mode(mode)).unwrap());
    allow(0);
    let seen = trial.run_well().read().unwrap();
    // Or nobody could remove it.
    allow(0o700);
    assert_eq!(trial.relative(seen), Seen { dated: set(["file", "empty/no"]), ..Seen::default() });
}

/// Some files say that nobody can change them, not even their owner. We do not know what else can say no.
#[test]
fn a_file_that_the_system_does_not_let_it_remove() {
    let mut trial = Trial::new(&[|here| {
        assert_eq!(fs::remove_file(here.join("file")).unwrap_err().raw_os_error(), Some(libc::EPERM));
    }]);
    let file = trial.folder().join("file");
    // SAFETY: it is a text of C.
    let mark = |how| assert_eq!(unsafe { libc::chflags(c(&file).as_ptr(), how) }, 0);
    mark(libc::UF_IMMUTABLE);
    let told = trial.run_well().read();
    mark(0);
    let why = format!("is not allowed to look at {}", file.display());
    assert_eq!(told, Err(Blind { why, is_restless: false }));
}

#[test]
fn a_path_whose_links_it_resolves() {
    let seen = inside(&[|here| {
        assert!(here.join("link").canonicalize().unwrap().ends_with("file"));
        assert!(here.join("no").canonicalize().is_err());
    }]);
    assert_eq!(seen, Seen { links: set(["link"]), absent: set(["no"]), ..Seen::default() });
}

#[test]
fn a_file_that_it_makes_is_not_something_that_it_looks_at() {
    let seen = inside(&[|here| {
        fs::write(here.join("new"), "new").unwrap();
        assert_eq!(fs::read(here.join("new")).unwrap(), b"new");
        assert_eq!(fs::metadata(here.join("new")).unwrap().size(), 3);
    }]);
    assert_eq!(seen, Seen { written: set(["new"]), present: set([""]), ..Seen::default() });
}

#[test]
fn a_file_that_it_empties_is_not_something_that_it_looks_at() {
    let seen = inside(&[|here| {
        fs::write(here.join("file"), "new").unwrap();
        assert_eq!(fs::read(here.join("file")).unwrap(), b"new");
    }]);
    assert_eq!(seen, Seen { written: set(["file"]), present: set([""]), ..Seen::default() });
}

#[test]
fn a_file_that_it_reads_and_then_writes_is_both() {
    let seen = inside(&[|here| {
        let old = fs::read(here.join("file")).unwrap();
        fs::write(here.join("file"), [old, b"new".into()].concat()).unwrap();
    }]);
    assert_eq!(seen, Seen { files: set(["file"]), written: set(["file"]), present: set([""]), ..Seen::default() });
}

#[test]
fn a_file_where_it_adds_something_has_a_length_that_matters() {
    let seen = inside(&[|here| {
        let mut file = OpenOptions::new().append(true).open(here.join("file")).unwrap();
        file.write_all(b"more").unwrap();
    }]);
    assert_eq!(seen, Seen { dated: set(["file"]), written: set(["file"]), ..Seen::default() });
}

#[test]
fn a_file_that_has_to_be_new_was_not_there() {
    let seen = inside(&[|here| {
        File::create_new(here.join("new")).unwrap();
        assert_eq!(File::create_new(here.join("file")).unwrap_err().kind(), ErrorKind::AlreadyExists);
    }]);
    let expected = Seen { absent: set(["new"]), written: set(["new"]), present: set(["", "file"]), ..Seen::default() };
    assert_eq!(seen, expected);
}

#[test]
fn a_file_that_it_opens_to_write_without_emptying_it_was_there_or_not() {
    let seen = inside(&[|here| {
        for file in ["new", "file"] {
            OpenOptions::new().read(true).write(true).create(true).truncate(false).open(here.join(file)).unwrap();
        }
    }]);
    let (files, absent) = (set(["file"]), set(["new"]));
    assert_eq!(seen, Seen { files, absent, written: set(["file", "new"]), present: set([""]), ..Seen::default() });
}

#[test]
fn a_file_that_it_empties_and_does_not_make_was_there() {
    let seen = inside(&[|here| {
        let empty = |name| OpenOptions::new().write(true).truncate(true).open(here.join(name));
        empty("file").unwrap();
        assert_eq!(empty("no").unwrap_err().kind(), ErrorKind::NotFound);
        assert_eq!(fs::read(here.join("file")).unwrap(), b"");
    }]);
    let expected = Seen { absent: set(["no"]), written: set(["file"]), present: set(["", "file"]), ..Seen::default() };
    assert_eq!(seen, expected);
}

#[test]
fn what_is_in_a_folder_that_it_makes_is_its_own() {
    let seen = inside(&[|here| {
        fs::create_dir_all(here.join("a/b")).unwrap();
        fs::write(here.join("a/b/c"), "c").unwrap();
        assert!(!here.join("a/no").exists());
        assert_eq!(fs::read_dir(here.join("a")).unwrap().count(), 1);
        assert_eq!(fs::read(here.join("a/b/c")).unwrap(), b"c");
    }]);
    assert_eq!(seen, Seen { absent: set(["a"]), written: set(["a"]), present: set([""]), ..Seen::default() });
}

#[test]
fn what_it_makes_and_removes_leaves_nothing_behind() {
    let seen = inside(&[|here| {
        fs::create_dir(here.join("a")).unwrap();
        fs::write(here.join("a/b"), "b").unwrap();
        fs::write(here.join("c"), "c").unwrap();
        fs::remove_dir_all(here.join("a")).unwrap();
        fs::remove_file(here.join("c")).unwrap();
        assert!(!here.join("c").exists());
    }]);
    assert_eq!(seen, Seen { absent: set(["a"]), present: set([""]), ..Seen::default() });
}

#[test]
fn what_it_removes_and_makes_again_is_there() {
    let seen = inside(&[|here| {
        for _ in 0..2 {
            let _ = fs::remove_file(here.join("new"));
            fs::write(here.join("new"), "new").unwrap();
        }
    }]);
    assert_eq!((seen.written, seen.absent), (set(["new"]), set(["new"])));
}

#[test]
fn a_file_that_it_removes_was_there() {
    let seen = inside(&[|here| {
        fs::remove_file(here.join("file")).unwrap();
        assert!(!here.join("file").exists());
        assert!(fs::remove_file(here.join("no")).is_err());
    }]);
    let (present, absent) = (set(["file"]), set(["no"]));
    assert_eq!(seen, Seen { present, absent, written: set(["file"]), ..Seen::default() });
}

#[test]
fn a_file_that_it_empties_and_removes_is_not_as_it_was() {
    let seen = inside(&[|here| {
        for name in ["file", "new"] {
            fs::write(here.join(name), "mine").unwrap();
            fs::remove_file(here.join(name)).unwrap();
        }
    }]);
    assert_eq!(seen, Seen { written: set(["file"]), present: set([""]), ..Seen::default() });
}

#[test]
fn a_folder_that_it_can_remove_was_empty() {
    let seen = inside(&[|here| {
        fs::remove_dir(here.join("empty")).unwrap();
        assert!(fs::remove_dir(here.join("many")).is_err());
    }]);
    assert_eq!(seen, Seen { folders: set(["empty", "many"]), written: set(["empty"]), ..Seen::default() });
}

#[test]
fn a_file_that_it_moves_is_read_and_goes_away() {
    let seen = inside(&[|here| {
        fs::rename(here.join("file"), here.join("new")).unwrap();
        assert_eq!(fs::read(here.join("new")).unwrap(), b"file");
        assert!(!here.join("file").exists());
    }]);
    let expected = Seen { files: set(["file"]), written: set(["file", "new"]), present: set([""]), ..Seen::default() };
    assert_eq!(seen, expected);
}

#[test]
fn a_file_that_it_writes_apart_and_puts_in_its_place_is_only_written() {
    let seen = inside(&[|here| {
        fs::write(here.join("half"), "new").unwrap();
        fs::rename(here.join("half"), here.join("file")).unwrap();
        assert_eq!(fs::read(here.join("file")).unwrap(), b"new");
    }]);
    assert_eq!(seen, Seen { written: set(["file"]), present: set([""]), ..Seen::default() });
}

#[test]
fn a_file_that_it_puts_in_a_place_and_removes_leaves_nothing_behind() {
    let seen = inside(&[|here| {
        fs::write(here.join("half"), "new").unwrap();
        fs::rename(here.join("half"), here.join("new")).unwrap();
        fs::remove_file(here.join("new")).unwrap();
    }]);
    assert_eq!(seen, Seen { present: set([""]), ..Seen::default() });
}

#[test]
fn a_file_that_it_cannot_move_is_there() {
    let seen = inside(&[|here| {
        assert_eq!(fs::rename(here.join("file"), here.join("many")).unwrap_err().kind(), ErrorKind::IsADirectory);
        assert_eq!(fs::rename(here.join("other"), here.join("no/no")).unwrap_err().kind(), ErrorKind::NotFound);
    }]);
    assert_eq!(seen, Seen { present: set(["file", "many", "other"]), absent: set(["no"]), ..Seen::default() });
}

#[test]
fn a_folder_that_was_there_and_moves_is_more_than_we_can_follow() {
    let blind = blind(&[|here| fs::rename(here.join("many"), here.join("new")).unwrap()]);
    assert!(blind.why.ends_with("/folder/many, which was there before"), "{blind:?}");
    assert!(!blind.is_restless);
}

#[test]
fn a_folder_of_its_own_can_move() {
    let seen = inside(&[|here| {
        fs::create_dir(here.join("a")).unwrap();
        fs::write(here.join("a/b"), "b").unwrap();
        fs::rename(here.join("a"), here.join("c")).unwrap();
        assert_eq!(fs::read(here.join("c/b")).unwrap(), b"b");
    }]);
    assert_eq!(seen, Seen { absent: set(["a"]), written: set(["c"]), present: set([""]), ..Seen::default() });
}

#[test]
fn two_files_that_change_places_are_both_read() {
    let seen = inside(&[|here| {
        const SWAP: u32 = 2;
        // SAFETY: they are texts of C.
        well(unsafe { libc::renamex_np(c(&here.join("file")).as_ptr(), c(&here.join("other")).as_ptr(), SWAP) });
        assert_eq!(fs::read(here.join("file")).unwrap(), b"other");
    }]);
    let both = set(["file", "other"]);
    assert_eq!(seen, Seen { files: both.clone(), written: both, present: set([""]), ..Seen::default() });
}

#[test]
fn a_second_name_for_a_file_leads_to_the_same_one() {
    let seen = inside(&[|here| {
        fs::hard_link(here.join("file"), here.join("second")).unwrap();
        fs::write(here.join("second"), "new").unwrap();
        assert_eq!(fs::read(here.join("file")).unwrap(), b"new");
    }]);
    let expected = Seen {
        files: set(["file"]),
        absent: set(["second"]),
        written: set(["file", "second"]),
        present: set([""]),
        ..Seen::default()
    };
    assert_eq!(seen, expected);
}

#[test]
fn what_it_changes_through_a_name_that_is_not_there_any_more() {
    let seen = inside(&[|here| {
        let other = here.join("other");
        let add = || _ = OpenOptions::new().append(true).open(&other).unwrap();
        add();
        fs::remove_file(&other).unwrap();
        fs::hard_link(here.join("file"), &other).unwrap();
        // This is the same as before, but with another file.
        add();
        fs::remove_file(&other).unwrap();
    }]);
    let expected =
        Seen { files: set(["file"]), dated: set(["other"]), written: set(["file", "other"]), ..Seen::default() };
    assert_eq!(seen, expected);
}

#[test]
fn a_link_of_its_own_leads_to_what_others_made() {
    let seen = inside(&[|here| {
        symlink("many", here.join("mine")).unwrap();
        assert_eq!(fs::read(here.join("mine/one")).unwrap(), b"many/one");
        fs::write(here.join("mine/new"), "new").unwrap();
        assert_eq!(fs::read(here.join("many/new")).unwrap(), b"new");
    }]);
    let expected = Seen {
        files: set(["many/one"]),
        absent: set(["mine"]),
        written: set(["mine", "many/new"]),
        present: set(["", "many"]),
        ..Seen::default()
    };
    assert_eq!(seen, expected);
}

#[test]
fn a_link_of_its_own_that_changes_leads_to_another_place() {
    let seen = inside(&[|here| {
        let link_to = |name: &str| here.join(name).with_extension("link");
        for name in ["file", "other"] {
            symlink(name, link_to(name)).unwrap();
        }
        // It makes no other link from here on, so only the change of name says that the second path is another one.
        for name in ["file", "other"] {
            fs::rename(link_to(name), here.join("current")).unwrap();
            assert_eq!(fs::read(here.join("current")).unwrap(), name.as_bytes());
        }
    }]);
    let (files, absent) = (set(["file", "other"]), set(["file.link", "other.link"]));
    assert_eq!(seen, Seen { files, absent, written: set(["current"]), present: set([""]), ..Seen::default() });
}

#[test]
fn a_file_that_it_changes_under_another_name_is_changed_under_both() {
    let seen = inside(&[|here| {
        fs::read(here.join("link")).unwrap();
        fs::write(here.join("file"), "new").unwrap();
    }]);
    let expected = Seen { files: set(["link"]), written: set(["file", "link"]), present: set([""]), ..Seen::default() };
    assert_eq!(seen, expected);
}

#[test]
fn a_path_starts_in_the_folder_where_the_program_is() {
    let seen = inside(&[|here| {
        env::set_current_dir(here).unwrap();
        fs::read("file").unwrap();
        assert!(!Path::new("one").exists());
        env::set_current_dir("many").unwrap();
        fs::read("one").unwrap();
        fs::read("../other").unwrap();
        assert!(!Path::new("./file").exists());
    }]);
    let expected = Seen {
        files: set(["file", "many/one", "other"]),
        absent: set(["one", "many/file"]),
        present: set(["", "many"]),
        ..Seen::default()
    };
    assert_eq!(seen, expected);
}

#[test]
fn a_path_starts_where_the_folder_of_the_program_is_after_somebody_moves_it() {
    let seen = inside(&[|here| {
        fs::create_dir(here.join("new")).unwrap();
        env::set_current_dir(here.join("new")).unwrap();
        assert!(!Path::new("../one").exists());
        fs::rename(here.join("new"), here.join("many/new")).unwrap();
        assert_eq!(fs::read("../one").unwrap(), b"many/one");
    }]);
    let expected = Seen {
        files: set(["many/one"]),
        absent: set(["new", "one"]),
        written: set(["many/new"]),
        present: set(["", "many"]),
        ..Seen::default()
    };
    assert_eq!(seen, expected);
}

#[test]
fn a_path_starts_in_an_open_folder() {
    let seen = inside(&[|here| {
        let many = File::open(here.join("many")).unwrap();
        // SAFETY: they are texts of C, and the file is ours.
        let mut file = unsafe {
            assert_eq!(libc::faccessat(many.as_raw_fd(), c"no".as_ptr(), libc::F_OK, 0), -1);
            assert_eq!(libc::mkdirat(many.as_raw_fd(), c"new".as_ptr(), 0o777), 0);
            File::from_raw_fd(well(libc::openat(many.as_raw_fd(), c"one".as_ptr(), libc::O_RDONLY)))
        };
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        assert_eq!(text, "many/one");
    }]);
    let expected = Seen {
        files: set(["many/one"]),
        absent: set(["many/no", "many/new"]),
        written: set(["many/new"]),
        present: set(["many"]),
        ..Seen::default()
    };
    assert_eq!(seen, expected);
}

#[test]
fn a_path_goes_up_from_where_a_link_leads() {
    let seen = inside(&[|here| {
        symlink("../many", here.join("empty/mine")).unwrap();
        fs::read(here.join("empty/mine/../file")).unwrap();
        fs::read(here.join("many/../other")).unwrap();
    }]);
    let expected = Seen {
        files: set(["file", "other"]),
        absent: set(["empty/mine"]),
        written: set(["empty/mine"]),
        present: set(["empty", "many"]),
        ..Seen::default()
    };
    assert_eq!(seen, expected);
}

#[test]
fn a_path_goes_up_from_where_the_link_of_somebody_else_leads() {
    let mut trial = Trial::new(&[|here| _ = fs::read(here.join("empty/theirs/../file")).unwrap()]);
    symlink("../many", trial.folder().join("empty/theirs")).unwrap();
    let seen = trial.run_well().read().unwrap();
    let expected =
        Seen { files: set(["file"]), links: set(["empty/theirs"]), present: set(["empty", "many"]), ..Seen::default() };
    assert_eq!(trial.relative(seen), expected);
}

#[test]
fn a_copy_reads_one_file_and_makes_another() {
    let seen = inside(&[|here| {
        fs::copy(here.join("file"), here.join("copy")).unwrap();
        fs::copy(here.join("file"), here.join("other")).unwrap();
        assert_eq!(fs::read(here.join("copy")).unwrap(), b"file");
        assert!(fs::copy(here.join("no"), here.join("copy")).is_err());
    }]);
    assert_eq!(seen.files, set(["file"]));
    assert_eq!(seen.written, set(["copy", "other"]));
    assert!(seen.absent.is_subset(&set(["copy", "no"])), "{seen:?}");
}

#[test]
fn a_clone_of_a_file_reads_it() {
    let seen = inside(&[|here| {
        // SAFETY: they are texts of C.
        well(unsafe { libc::clonefile(c(&here.join("file")).as_ptr(), c(&here.join("new")).as_ptr(), 0) });
        fs::read(here.join("new")).unwrap();
    }]);
    let expected = Seen {
        files: set(["file"]),
        absent: set(["new"]),
        written: set(["new"]),
        present: set([""]),
        ..Seen::default()
    };
    assert_eq!(seen, expected);
}

/// It can be a link, or have some inside, and nobody says where those lead.
#[test]
fn a_copy_of_something_that_is_not_a_file_is_more_than_we_can_follow() {
    for (function, what) in
        ["clonefile", "copyfile"].iter().flat_map(|it| ["many", "mine", "mine/link"].map(|what| (it, what)))
    {
        let mut trial = Trial::new(&[|here| {
            const LINKS_TOO: u32 = 1;
            const EVERYTHING: u32 = libc::COPYFILE_DATA | libc::COPYFILE_RECURSIVE | libc::COPYFILE_NOFOLLOW_SRC;
            fs::create_dir(here.join("mine")).unwrap();
            symlink(here.join("file"), here.join("mine/link")).unwrap();
            let (what, new) = (c(&here.join(env::var("WHAT").unwrap())), c(&here.join("new")));
            let is_a_clone = env::var("FUNCTION").unwrap() == "clonefile";
            // SAFETY: they are texts of C.
            well(unsafe {
                if is_a_clone {
                    libc::clonefile(what.as_ptr(), new.as_ptr(), LINKS_TOO)
                } else {
                    libc::copyfile(what.as_ptr(), new.as_ptr(), ptr::null_mut(), EVERYTHING)
                }
            });
        }]);
        trial.program.env("FUNCTION", function).env("WHAT", what);
        let blind = trial.run_well().read().expect_err(what);
        assert_eq!((blind.why.as_str(), blind.is_restless), ("copies something that is not a file", false));
    }
}

#[test]
fn a_temporary_file_is_its_own() {
    let seen = inside(&[|here| {
        let mut file = tempfile::NamedTempFile::new_in(here).unwrap();
        file.write_all(b"new").unwrap();
        assert_eq!(fs::read(file.path()).unwrap(), b"new");
        let folder = tempfile::tempdir_in(here).unwrap();
        fs::write(folder.path().join("a"), "a").unwrap();
        file.persist(here.join("kept")).unwrap();
    }]);
    assert_eq!((seen.written, seen.present), (set(["kept"]), set([""])));
    assert_eq!((seen.files, seen.dated), (set([]), set([])));
}

#[test]
fn what_it_changes_and_does_not_read() {
    let seen = inside(&[|here| {
        let file = here.join("file");
        let mut can = fs::metadata(here.join("other")).unwrap().permissions();
        can.set_readonly(true);
        fs::set_permissions(&file, can).unwrap();
        // SAFETY: it is a text of C.
        assert_eq!(unsafe { libc::truncate(c(&here.join("many/one")).as_ptr(), 1) }, 0);
    }]);
    let changed = ["file", "many/one"];
    assert_eq!(seen, Seen { dated: set(["other"]), written: set(changed), present: set(changed), ..Seen::default() });
}

/// Opens one side of a pipe that has a name, without waiting for the other.
fn open_pipe(path: &Path) {
    OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path).unwrap();
}

fn uses_the_pipe(blind: Blind) {
    assert!(blind.why.ends_with("/folder/pipe, which is not a file"), "{blind:?}");
    assert!(blind.is_restless);
}

#[test]
fn a_pipe_with_a_name_is_restless() {
    uses_the_pipe(blind(&[|here| open_pipe(&here.join("pipe"))]));
}

#[test]
fn a_pipe_with_a_name_where_nobody_listens_is_restless() {
    uses_the_pipe(blind(&[|here| {
        let open = OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(here.join("pipe"));
        assert_eq!(open.unwrap_err().raw_os_error(), Some(libc::ENXIO));
    }]));
}

#[test]
fn a_pipe_of_its_own_says_nothing() {
    let seen = inside(&[|here| {
        make_pipe(&here.join("new"));
        open_pipe(&here.join("new"));
    }]);
    assert_eq!(seen, Seen { absent: set(["new"]), written: set(["new"]), present: set([""]), ..Seen::default() });
}

#[test]
fn devices_that_say_nothing() {
    let seen = watched::seen(&[|_| {
        fs::write("/dev/null", "nothing").unwrap();
        for device in ["/dev/null", "/dev/zero", "/dev/random", "/dev/urandom"] {
            _ = File::open(device).unwrap().read(&mut [0; 4]).unwrap();
        }
        assert!(fs::read_dir("/dev/fd").unwrap().count() >= 3);
    }]);
    let all = [seen.files, seen.folders, seen.dated, seen.present, seen.written];
    assert!(all.iter().flatten().all(|it| !it.starts_with("/dev")), "{all:?}");
}

#[test]
fn devices_that_can_say_anything_are_restless() {
    let blind = blind(&[|_| _ = File::open("/dev/ptmx").unwrap()]);
    assert_eq!(blind.why, "uses /dev/ptmx, which is not a file");
    assert!(blind.is_restless);
}

#[test]
fn a_file_that_is_there_and_one_that_it_can_use() {
    let seen = inside(&[|here| {
        let many = File::open(here.join("many")).unwrap();
        // SAFETY: they are texts of C.
        let results = unsafe {
            [
                libc::access(c(&here.join("file")).as_ptr(), libc::F_OK),
                libc::access(c(&here.join("other")).as_ptr(), libc::R_OK),
                libc::faccessat(many.as_raw_fd(), c"one".as_ptr(), libc::F_OK, 0),
                libc::faccessat(many.as_raw_fd(), c"two".as_ptr(), libc::R_OK, 0),
            ]
        };
        assert_eq!(results, [0; 4]);
    }]);
    let present = set(["file", "many", "many/one"]);
    assert_eq!(seen, Seen { present, dated: set(["other", "many/two"]), ..Seen::default() });
}

#[test]
fn a_folder_that_it_opens_to_know_its_date() {
    let seen = inside(&[|here| assert!(File::open(here.join("many")).unwrap().metadata().unwrap().is_dir())]);
    assert_eq!(seen, Seen { dated: set(["many"]), ..Seen::default() });
}

#[test]
fn what_it_asks_for_with_a_list_of_attributes() {
    let seen = inside(&[|here| {
        // SAFETY: a list with zeros asks for nothing, and this one asks for a date.
        let mut list: libc::attrlist = unsafe { mem::zeroed() };
        (list.bitmapcount, list.commonattr) = (libc::ATTR_BIT_MAP_COUNT, libc::ATTR_CMN_MODTIME);
        let (list, open) = ((&raw mut list).cast::<ffi::c_void>(), |name| File::open(here.join(name)).unwrap());
        let mut found = [0_u8; 64];
        let (into, size) = (found.as_mut_ptr().cast::<ffi::c_void>(), found.len());
        let path = |name| c(&here.join(name));
        // SAFETY: there is room for a date, and the rest are texts of C.
        let results = unsafe {
            [
                libc::getattrlist(path("link").as_ptr(), list, into, size, 0),
                libc::getattrlist(path("many/two").as_ptr(), list, into, size, libc::FSOPT_NOFOLLOW),
                libc::getattrlistat(open("many").as_raw_fd(), c"one".as_ptr(), list, into, size, 0),
                libc::fgetattrlist(open("empty").as_raw_fd(), list, into, size, 0),
                libc::getattrlist(path("no").as_ptr(), list, into, size, 0),
            ]
        };
        assert_eq!(results, [0, 0, 0, 0, -1]);
    }]);
    let expected = Seen {
        dated: set(["empty", "link", "many/one", "many/two"]),
        links: set(["many/two"]),
        present: set(["many"]),
        absent: set(["no"]),
        ..Seen::default()
    };
    assert_eq!(seen, expected);
}

#[test]
fn attributes_are_more_than_we_can_follow() {
    let blind = blind(&[|here| {
        let (file, name) = (c(&here.join("file")), c"com.apple.quarantine");
        // SAFETY: they are texts of C, and there is no room to write in.
        unsafe { libc::getxattr(file.as_ptr(), name.as_ptr(), ptr::null_mut(), 0, 0, 0) };
    }]);
    assert!(blind.why.starts_with("looks at the attributes of "), "{blind:?}");
    assert!(!blind.is_restless);
}
