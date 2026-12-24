//! What starts by itself before `main`, and what only the linker can put together. Many crates do one or the other to
//! gather things that are written in several places.

use crate::project::{KNOWN, Project};

/// A list that others add to before `main`, like that of the crate `inventory`.
const REGISTRY: &str = r#"
use std::sync::Mutex;

static NAMES: Mutex<Vec<&str>> = Mutex::new(Vec::new());

pub fn add(name: &'static str) {
    NAMES.lock().unwrap().push(name);
}

/// In the order in which they were added.
pub fn names() -> String {
    NAMES.lock().unwrap().join(" ")
}

#[macro_export]
macro_rules! submit {
    ($name:literal) => {
        const _: () = {
            extern "C" fn start() {
                $crate::add($name);
            }
            #[used]
            #[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
            #[cfg_attr(not(target_os = "macos"), unsafe(link_section = ".init_array"))]
            static START: extern "C" fn() = start;
        };
    };
}
"#;

/// Two modules that add something. rustc makes a file of each.
fn plugin(name: &str) -> String {
    format!(
        "registry::submit!(\"{name}\");\npub fn used() -> u32 {{ 1 }}\n\n\
         pub mod more {{\n    registry::submit!(\"{name}-more\");\n    pub fn used() -> u32 {{ 1 }}\n}}\n"
    )
}

fn project(app: &str, middle: &str) -> Project {
    let plugins = ["one", "two", "three"].map(plugin);
    let registry = "[dependencies]\nregistry.path = '../registry'\n";
    let others = "one.path = '../one'\ntwo.path = '../two'\nthree.path = '../three'\n";
    Project::new(
        "app,middle",
        &[
            ("app/Cargo.toml", &format!("{registry}{others}middle.path = '../middle'\n")),
            ("app/src/main.rs", app),
            ("middle/Cargo.toml", &format!("{registry}{others}")),
            ("middle/src/lib.rs", middle),
            ("registry/Cargo.toml", ""),
            ("registry/src/lib.rs", REGISTRY),
            ("one/Cargo.toml", registry),
            ("one/src/lib.rs", &plugins[0]),
            ("two/Cargo.toml", registry),
            ("two/src/lib.rs", &plugins[1]),
            ("three/Cargo.toml", registry),
            ("three/src/lib.rs", &plugins[2]),
        ],
    )
}

/// What a program that prints the list says, and why it was linked as rustc asks.
#[track_caller]
fn names(project: &Project) -> (String, Option<String>) {
    let linked = project.build("build --quiet");
    let said = project.compare(|linker| project.program(linker, "app"));
    (said.output.trim().into(), linked.reason("app").map(str::to_owned))
}

#[test]
fn what_starts_in_the_stable_part_is_only_what_the_program_uses() {
    let main = "fn main() { let _ = middle::all(); println!(\"{}\", registry::names()); }";
    // rustc tells the linker to take everything that says `#[used]` of every crate that somebody names.
    for (middle, expected) in [
        ("pub fn all() -> u32 { 0 }", vec![]),
        ("pub fn all() -> u32 { three::used() }", vec!["three", "three-more"]),
        ("pub fn all() -> u32 { three::more::used() + one::used() }", vec!["one", "one-more", "three", "three-more"]),
    ] {
        let (said, reason) = names(&project(main, middle));
        let mut said: Vec<_> = said.split_whitespace().collect();
        said.sort();
        assert_eq!(said, expected);
        assert_eq!(reason.is_none(), KNOWN, "{reason:?}");
    }
}

#[test]
fn what_starts_in_the_program_finds_the_stable_part_ready() {
    let main = "registry::submit!(\"app\"); fn main() { middle::nothing(); println!(\"{}\", registry::names()); }";
    let (said, reason) = names(&project(main, "registry::submit!(\"middle\"); pub fn nothing() {}"));
    assert!(said.contains("app") && said.contains("middle"), "{said}");
    assert_eq!(reason.is_none(), KNOWN, "{reason:?}");
}

#[test]
fn if_both_start_something_nothing_is_shared() {
    let main = "registry::submit!(\"app\"); fn main() { middle::all(); println!(\"{}\", registry::names()); }";
    let (said, reason) = names(&project(main, "pub fn all() -> u32 { two::used() }"));
    assert!(said.contains("app") && said.contains("two"), "{said}");
    let reason = reason.unwrap();
    assert!(!KNOWN || reason.contains("order"), "{reason}");
}

/// A list that the linker makes by putting together what is in one section, like those of the crate `linkme`.
const SLICE: &str = r#"
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__slice"))]
#[cfg_attr(not(target_os = "macos"), unsafe(link_section = "slice"))]
#[used]
pub static OURS: u32 = 5;

unsafe extern "C" {
    #[cfg_attr(target_os = "macos", link_name = "\u{1}section$start$__DATA$__slice")]
    #[cfg_attr(not(target_os = "macos"), link_name = "__start_slice")]
    static START: u32;
    #[cfg_attr(target_os = "macos", link_name = "\u{1}section$end$__DATA$__slice")]
    #[cfg_attr(not(target_os = "macos"), link_name = "__stop_slice")]
    static STOP: u32;
}

pub fn all() -> &'static [u32] {
    let (start, stop) = (&raw const START, &raw const STOP);
    unsafe { std::slice::from_raw_parts(start, stop.offset_from_unsigned(start)) }
}
"#;

#[test]
fn what_the_linker_puts_together_is_not_cut() {
    let mine = "#[cfg_attr(target_os = \"macos\", unsafe(link_section = \"__DATA,__slice\"))] \
                #[cfg_attr(not(target_os = \"macos\"), unsafe(link_section = \"slice\"))] \
                #[used] static MINE: u32 = 7;";
    let main = "fn main() { low::nothing(); println!(\"{}\", slice::all().iter().sum::<u32>()); }";
    let main = format!("{mine}\n{main}");
    for changing in ["app", "app,slice"] {
        let project = Project::new(
            changing,
            &[
                ("app/Cargo.toml", "[dependencies]\nslice.path = '../slice'\nlow.path = '../low'\n"),
                ("app/src/main.rs", &main),
                ("low/Cargo.toml", ""),
                ("low/src/lib.rs", "pub fn nothing() {}\n"),
                ("slice/Cargo.toml", ""),
                ("slice/src/lib.rs", SLICE),
            ],
        );
        let (said, reason) = names(&project);
        assert_eq!(said, "12");
        let reason = reason.unwrap();
        assert!(!KNOWN || reason.contains("__DATA,__slice"), "{reason}");
    }
}
