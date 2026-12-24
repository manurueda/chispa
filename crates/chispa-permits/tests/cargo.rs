//! A real Cargo under a permit.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::time::Duration;

use chispa_permits::{Capacity, Permits, Priority, Request, Turn};

/// Stands in for rustc, and writes down when each crate starts and ends.
const WRAPPER: &str = r#"#!/bin/sh
case "$*" in *"--crate-name part"*) ;; *) exec "$@" ;; esac
echo + >> "$LOG"; sleep 0.15; "$@"; code=$?; echo - >> "$LOG"; exit $code
"#;

#[test]
fn a_cargo_keeps_to_the_cores_of_its_permit() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    let parts: Vec<_> = (0..5).map(|it| format!("part{it}")).collect();
    fs::write(path("Cargo.toml"), format!("[workspace]\nresolver = \"3\"\nmembers = {parts:?}\n")).unwrap();
    for part in &parts {
        fs::create_dir_all(path(part).join("src")).unwrap();
        fs::write(path(part).join("src/lib.rs"), "").unwrap();
        let manifest = format!("[package]\nname = \"{part}\"\nversion = \"0.0.0\"\nedition = \"2024\"\n");
        fs::write(path(part).join("Cargo.toml"), manifest).unwrap();
    }
    fs::write(path("wrapper"), WRAPPER).unwrap();
    fs::set_permissions(path("wrapper"), fs::Permissions::from_mode(0o755)).unwrap();

    let permits = Permits::new(path("permits"), Capacity { cores: 4, bytes: 1 << 30 });
    for cores in [1, 3] {
        let request = Request { name: "build".into(), client: 1, cores, bytes: Some(1), priority: Priority::Answer };
        let Turn::Now(permit) = permits.ask(request, Duration::ZERO).unwrap() else { panic!("there is room") };
        let (log, target) = (path(&format!("log{cores}")), path(&format!("target{cores}")));
        let mut cargo = Command::new(env!("CARGO"));
        cargo.args(["build", "--offline"]).current_dir(dir.path()).env("CARGO_TARGET_DIR", target);
        cargo.env("RUSTC_WRAPPER", path("wrapper")).env("LOG", &log).env_remove("CARGO_BUILD_JOBS");
        permit.cover(&mut cargo).unwrap();
        let output = cargo.output().unwrap();
        assert!(output.status.success(), "{output:?}");

        let (mut now, mut most) = (0, 0);
        for line in fs::read_to_string(log).unwrap().lines() {
            now = if line == "+" { now + 1 } else { now - 1 };
            most = most.max(now);
        }
        assert_eq!(most, cores, "compilers at once");
    }
}
