//! What we see of the things that a program looks at and that are not files: variables, the date, the machine and the
//! network.

#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

mod watched;

use std::collections::BTreeSet;
use std::ffi::{CStr, c_int};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::os::unix::net::{UnixDatagram, UnixListener, UnixStream};
use std::os::unix::process::{CommandExt, parent_id};
use std::path::Path;
use std::process::{self, Command};
use std::time::{Instant, SystemTime};
use std::{env, ptr, thread};

use chispa_witness::Seen;
use watched::{Step, Trial, blind, seen, step};

/// What a program sees that does nothing, because the tests ask for a few things too.
fn nothing() -> Seen {
    Trial::idle().run_well().read().unwrap()
}

/// The variables that some programs asked for, without those that every test asks for.
fn variables(steps: &[Step]) -> BTreeSet<String> {
    let seen = seen(steps);
    assert!(seen.all_variables.is_empty(), "{seen:?}");
    let mut variables = seen.variables;
    variables.retain(|it| it.starts_with("MY_"));
    variables
}

fn start(program: &mut Command) {
    assert!(program.status().unwrap().success(), "{program:?}");
}

#[test]
fn a_program_that_does_nothing_is_not_seen_doing_anything() {
    let seen = nothing();
    let is_empty = [&seen.written, &seen.programs, &seen.known, &seen.folders].iter().all(|it| it.is_empty());
    assert!(is_empty && seen.all_variables.is_empty() && !seen.clock && !seen.place, "{seen:?}");
}

#[test]
fn a_variable_that_it_asks_for() {
    assert_eq!(variables(&[|_| assert!(env::var_os("MY_NAME").is_none())]), ["MY_NAME".to_owned()].into());
}

#[test]
fn a_variable_that_it_gave_a_value_to() {
    let variables = variables(&[|_| {
        // SAFETY: no other thread is looking at them.
        unsafe { env::set_var("MY_NAME", "1") };
        assert_eq!(env::var("MY_NAME").unwrap(), "1");
        // SAFETY: see above.
        unsafe { env::remove_var("MY_NAME") };
        assert!(env::var_os("MY_NAME").is_none());
    }]);
    assert_eq!(variables, [].into());
}

#[test]
fn a_variable_that_it_asks_for_before_giving_it_a_value() {
    let variables = variables(&[|_| {
        assert!(env::var_os("MY_NAME").is_none());
        // SAFETY: no other thread is looking at them.
        unsafe { env::set_var("MY_NAME", "1") };
    }]);
    assert_eq!(variables, ["MY_NAME".to_owned()].into());
}

#[test]
fn all_the_variables() {
    let itself = env::current_exe().unwrap().canonicalize().unwrap();
    let seen = seen(&[
        |_| {
            // This asks for all of them too, but only to hand them on.
            assert!(step(1).status().unwrap().success());
            assert!(env::vars_os().count() > 0);
        },
        |_| {},
    ]);
    assert_eq!(seen.all_variables, [itself].into());
}

#[test]
fn a_variable_that_it_gives_to_a_program() {
    let variables = variables(&[
        |_| start(step(1).env("MY_NAME", "1")),
        |_| {
            assert_eq!(env::var("MY_NAME").unwrap(), "1");
            assert!(env::var_os("MY_OTHER").is_none());
        },
    ]);
    assert_eq!(variables, ["MY_OTHER".to_owned()].into());
}

#[test]
fn a_variable_that_it_gives_to_a_program_in_the_old_way() {
    let variables = variables(&[
        |_| {
            let mut program = step(1);
            // SAFETY: it does nothing.
            start(unsafe { program.env("MY_NAME", "1").pre_exec(|| Ok(())) });
        },
        |_| {
            assert_eq!(env::var("MY_NAME").unwrap(), "1");
            assert!(env::var_os("MY_OTHER").is_none());
        },
    ]);
    assert_eq!(variables, ["MY_OTHER".to_owned()].into());
}

#[test]
fn a_variable_that_it_takes_from_a_program() {
    let mut trial = Trial::new(&[
        |_| start(step(1).env_remove("MY_NAME")),
        |_| {
            assert!(env::var_os("MY_NAME").is_none());
            assert_eq!(env::var("MY_OTHER").unwrap(), "2");
        },
    ]);
    trial.program.env("MY_NAME", "1").env("MY_OTHER", "2");
    let seen = trial.run_well().read().unwrap();
    assert!(!seen.variables.contains("MY_NAME") && seen.variables.contains("MY_OTHER"), "{seen:?}");
}

#[test]
fn a_variable_that_goes_through_several_programs() {
    let variables = variables(&[
        |_| {
            // SAFETY: no other thread is looking at them.
            unsafe { env::set_var("MY_NAME", "1") };
            start(&mut step(1));
        },
        |_| start(&mut step(2)),
        |_| assert_eq!(env::var("MY_NAME").unwrap(), "1"),
    ]);
    assert_eq!(variables, [].into());
}

/// The list with all of them goes to another place when it grows.
#[test]
fn many_variables_that_a_copy_of_itself_sets_before_it_becomes_another_program() {
    let mut trial = Trial::new(&[
        |_| {
            // SAFETY: nobody else is looking at the variables, and the copy never comes back to the test.
            unsafe {
                env::set_var("MY_FIRST", "1");
                let copy = libc::fork();
                if copy == 0 {
                    (0..300).for_each(|it| env::set_var(format!("MY_{it}"), "2"));
                    eprintln!("{}", step(1).exec());
                    libc::_exit(1);
                }
                let mut status = 0;
                assert_eq!((libc::waitpid(copy, &mut status, 0), status), (copy, 0));
            }
        },
        |_| assert_eq!((env::var("MY_FIRST").unwrap(), env::var("MY_299").unwrap()), ("1".into(), "2".into())),
    ]);
    // Whoever looks at the memory of the old list finds nothing good.
    trial.program.env("MallocScribble", "1");
    let seen = trial.run_well().read().unwrap();
    assert!(!seen.variables.iter().any(|it| it.starts_with("MY_")), "{seen:?}");
}

#[test]
fn the_date() {
    assert!(seen(&[|_| assert!(SystemTime::now() > SystemTime::UNIX_EPOCH)]).clock);
}

#[test]
fn how_long_something_takes_is_not_the_date() {
    assert!(!seen(&[|_| assert!(Instant::now().elapsed().as_secs() < 60)]).clock);
}

/// Whether they looked at the time zone of the machine.
fn looks_at_the_time_zone(seen: &Seen) -> bool {
    seen.variables.contains("TZ") && seen.files.contains(Path::new("/private/etc/localtime"))
}

#[test]
fn what_time_it_is_here() {
    let seen = seen(&[|_| {
        // SAFETY: zeros are a good date, and the function only writes there.
        let mut date = unsafe { std::mem::zeroed() };
        // SAFETY: both are there for as long as it runs.
        assert!(!unsafe { libc::localtime_r(&0, &mut date) }.is_null());
    }]);
    assert!(looks_at_the_time_zone(&seen) && !seen.clock, "{seen:?}");
}

#[test]
fn what_the_time_zone_is_called() {
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFTimeZoneCopySystem() -> *const libc::c_void;
        fn CFTimeZoneGetName(zone: *const libc::c_void) -> *const libc::c_void;
    }
    // SAFETY: the second takes what the first one gives.
    let seen = seen(&[|_| assert!(!unsafe { CFTimeZoneGetName(CFTimeZoneCopySystem()) }.is_null())]);
    assert!(looks_at_the_time_zone(&seen), "{seen:?}");
    assert!(seen.links.contains(Path::new("/private/etc/localtime")), "{seen:?}");
}

#[test]
fn in_which_folder_it_is() {
    assert!(seen(&[|_| _ = env::current_dir().unwrap()]).place);
}

#[test]
fn what_is_the_whole_path_of_something() {
    let steps: &[Step] = &[|here| {
        env::set_current_dir(here).unwrap();
        assert!(Path::new(&env::var_os("ITS_PATH").unwrap()).canonicalize().unwrap().ends_with("folder/file"));
    }];
    let mut trial = Trial::new(steps);
    let absolute = trial.folder().join("file");
    for (path, says_where_it_is) in [(Path::new("file"), true), (&absolute, false)] {
        trial.program.env("ITS_PATH", path);
        assert_eq!(trial.run_well().read().unwrap().place, says_where_it_is, "{path:?}");
    }
}

#[test]
fn where_its_program_is() {
    assert!(seen(&[|_| _ = env::current_exe().unwrap()]).place);
}

#[test]
fn how_many_processors_there_are() {
    assert!(seen(&[|_| _ = thread::available_parallelism().unwrap()]).machine.contains("its processors"));
}

#[test]
fn who_is_using_the_machine() {
    // SAFETY: it only asks for a number.
    assert!(seen(&[|_| _ = unsafe { libc::getuid() }]).machine.contains("its users"));
}

/// Asks the system something about a process.
fn ask_about(pid: u32, what: c_int) {
    let mut found = [0_u8; 4096];
    // SAFETY: there is room for what the system writes.
    let size = unsafe { libc::proc_pidinfo(pid as c_int, what, 0, found.as_mut_ptr().cast(), found.len() as c_int) };
    assert!(size > 0, "{}", std::io::Error::last_os_error());
}

#[test]
fn how_much_memory_it_uses_itself_says_nothing() {
    assert_eq!(seen(&[|_| ask_about(process::id(), libc::PROC_PIDTASKINFO)]), nothing());
}

#[test]
fn in_which_folder_it_is_as_the_system_sees_it() {
    assert!(seen(&[|_| ask_about(process::id(), libc::PROC_PIDVNODEPATHINFO)]).place);
}

#[test]
fn who_is_using_it_as_the_system_sees_it() {
    let seen = seen(&[|_| ask_about(process::id(), libc::PROC_PIDTBSDINFO)]);
    assert!(seen.machine.contains("its users") && !seen.place, "{seen:?}");
}

#[test]
fn how_much_memory_another_process_uses_is_restless() {
    let blind = blind(&[|_| ask_about(parent_id(), libc::PROC_PIDTASKINFO)]);
    assert_eq!(blind.why, "asks about a process that it did not start, or sends it a signal");
    assert!(blind.is_restless);
}

/// Asks the system something about itself by its name.
fn ask_the_system(name: &CStr) {
    let mut size = 0;
    // SAFETY: the name is a text of C, and the only thing that it writes is a size.
    unsafe { libc::sysctlbyname(name.as_ptr(), ptr::null_mut(), &mut size, ptr::null_mut(), 0) };
}

/// The same, with numbers.
fn ask_with_numbers(mut numbers: [c_int; 2]) {
    let mut size = 0;
    // SAFETY: there are two, and the only thing that it writes is a size.
    unsafe { libc::sysctl(numbers.as_mut_ptr(), 2, ptr::null_mut(), &mut size, ptr::null_mut(), 0) };
}

#[test]
fn something_about_the_machine_that_does_not_change() {
    let seen = seen(&[|_| {
        ask_the_system(c"hw.memsize");
        ask_with_numbers([libc::CTL_HW, libc::HW_MODEL]);
    }]);
    assert!(seen.machine.contains("hw.memsize") && seen.machine.contains("hw.model"), "{seen:?}");
}

#[test]
fn something_about_the_machine_that_changes_is_restless() {
    let blind = blind(&[|_| ask_the_system(c"vm.swapusage")]);
    assert_eq!(blind.why, "asks the system for `vm.swapusage`, which can change at any moment");
    assert!(blind.is_restless);
}

#[test]
fn something_that_changes_and_has_a_number_is_restless_too() {
    let blind = blind(&[|_| ask_with_numbers([libc::CTL_VM, libc::VM_SWAPUSAGE])]);
    assert_eq!(blind.why, "asks the system for `vm.swapusage`, which can change at any moment");
}

#[test]
fn a_server_of_its_own() {
    let seen = seen(&[|_| {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        // There can only be one, and that is itself.
        assert!(TcpListener::bind(server.local_addr().unwrap()).is_err());
        let mut client = TcpStream::connect(server.local_addr().unwrap()).unwrap();
        client.write_all(b"hello").unwrap();
        drop(client);
        let mut said = String::new();
        server.accept().unwrap().0.read_to_string(&mut said).unwrap();
        assert_eq!(said, "hello");
    }]);
    assert_eq!(seen, nothing());
}

#[test]
fn a_server_in_another_of_its_programs() {
    let seen = seen(&[
        |_| {
            let server = TcpListener::bind("0.0.0.0:0").unwrap();
            start(step(1).env("PORT", server.local_addr().unwrap().port().to_string()));
        },
        |_| _ = TcpStream::connect(("localhost", env::var("PORT").unwrap().parse().unwrap())).unwrap(),
    ]);
    assert!(seen.files.contains(Path::new("/private/etc/hosts")), "{seen:?}");
}

#[test]
fn messages_between_its_own_sockets() {
    let seen = seen(&[|_| {
        let (one, other) = (UdpSocket::bind("127.0.0.1:0").unwrap(), UdpSocket::bind("127.0.0.1:0").unwrap());
        one.send_to(b"hello", other.local_addr().unwrap()).unwrap();
        assert_eq!(other.recv_from(&mut [0; 8]).unwrap(), (5, one.local_addr().unwrap()));
    }]);
    assert_eq!(seen, nothing());
}

#[test]
fn somebody_else_in_the_network_is_restless() {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap().to_string();
    let mut trial = Trial::new(&[|_| _ = TcpStream::connect(env::var("ADDRESS").unwrap()).unwrap()]);
    trial.program.env("ADDRESS", &address);
    let blind = trial.run_well().read().unwrap_err();
    assert_eq!(blind.why, format!("connects to {address}, which is not one of its own servers"));
    assert!(blind.is_restless);
}

#[test]
fn an_address_that_somebody_else_has_is_restless() {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut trial = Trial::new(&[|_| assert!(TcpListener::bind(env::var("ADDRESS").unwrap()).is_err())]);
    trial.program.env("ADDRESS", server.local_addr().unwrap().to_string());
    assert!(trial.run_well().read().unwrap_err().is_restless);
}

#[test]
fn nobody_in_the_network_is_restless_too() {
    // Somebody had this port, and now it is free.
    let address = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    let mut trial = Trial::new(&[|_| assert!(TcpStream::connect(env::var("ADDRESS").unwrap()).is_err())]);
    trial.program.env("ADDRESS", &address);
    assert!(trial.run_well().read().unwrap_err().is_restless);
}

#[test]
fn a_name_in_the_network_is_restless() {
    let blind = blind(&[|_| assert!(TcpStream::connect("chispa.invalid:80").is_err())]);
    assert_eq!(blind.why, "looks for chispa.invalid in the network");
    assert!(blind.is_restless);
}

#[test]
fn a_server_with_a_path_of_its_own() {
    let seen = watched::inside(&[|here| {
        env::set_current_dir(here).unwrap();
        let server = UnixListener::bind("server").unwrap();
        UnixStream::connect("server").unwrap();
        server.accept().unwrap();
        let (one, other) = (UnixDatagram::bind("one").unwrap(), UnixDatagram::unbound().unwrap());
        other.send_to(b"hello", "one").unwrap();
        assert_eq!(one.recv(&mut [0; 8]).unwrap(), 5);
        assert!(UnixStream::connect("no").is_err());
    }]);
    let (written, absent) = (watched::set(["server", "one"]), watched::set(["server", "one", "no"]));
    assert_eq!(seen, Seen { written, absent, present: watched::set([""]), ..Seen::default() });
}

#[test]
fn a_path_that_a_server_cannot_have() {
    let seen = watched::inside(&[|here| {
        env::set_current_dir(here).unwrap();
        for path in ["other", "no/server", "file/server"] {
            assert!(UnixListener::bind(path).is_err());
        }
    }]);
    // If the file had been a folder, the last one would have worked.
    let (dated, absent) = (watched::set(["file"]), watched::set(["no", "file/server"]));
    assert_eq!(seen, Seen { dated, absent, present: watched::set(["", "other"]), ..Seen::default() });
}

#[test]
fn a_server_with_a_path_of_somebody_else_is_restless() {
    let mut trial = Trial::new(&[|here| {
        env::set_current_dir(here).unwrap();
        UnixStream::connect("server").unwrap();
    }]);
    // The path of the folder is too long for an address.
    let short = tempfile::tempdir_in("/tmp").unwrap();
    let server = UnixListener::bind(short.path().join("server")).unwrap();
    std::fs::rename(short.path().join("server"), trial.folder().join("server")).unwrap();
    let blind = trial.run_well().read().unwrap_err();
    drop(server);
    assert!(blind.why.ends_with("/folder/server, which is not a file"), "{blind:?}");
    assert!(blind.is_restless);
}

#[test]
fn memory_with_a_name_is_restless() {
    let blind = blind(&[|_| {
        // SAFETY: the name is a text of C. There is no memory with that name, so nothing opens.
        assert_eq!(unsafe { libc::shm_open(c"/chispa-nothing".as_ptr(), libc::O_RDONLY) }, -1);
    }]);
    assert_eq!(blind.why, "calls `shm_open`, and we do not know what that looks at");
    assert!(blind.is_restless);
}

#[test]
fn a_function_that_we_do_not_know_is_only_told_if_somebody_calls_it() {
    fn child(_: &Path) {
        let is_used = env::var_os("USE").is_some();
        if is_used {
            // SAFETY: it does not take anything.
            unsafe { libc::setpwent() };
        }
    }
    assert_eq!(seen(&[child]).machine, nothing().machine);
    let mut trial = Trial::new(&[child]);
    trial.program.env("USE", "1");
    let blind = trial.run_well().read().unwrap_err();
    assert_eq!(blind.why, "calls `setpwent`, and we do not know what that looks at");
    assert!(!blind.is_restless);
}

#[test]
fn a_reason_that_is_restless_goes_before_the_others() {
    let blind = blind(&[|_| {
        // SAFETY: it does not take anything.
        unsafe { libc::setpwent() };
        ask_the_system(c"vm.swapusage");
    }]);
    assert_eq!(blind.why, "asks the system for `vm.swapusage`, which can change at any moment");
    assert!(blind.is_restless);
}
