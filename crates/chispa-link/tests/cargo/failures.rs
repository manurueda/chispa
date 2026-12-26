//! Programs that cannot be linked. Whoever writes them has to see what the linker of the system says.

use crate::project::{Linker, Project};

const MAIN: &str = "unsafe extern \"C\" { fn getppid() -> i32; }\n\n\
    fn main() { low::low(); assert_ne!(unsafe { getppid() }, 0); }\n";

#[test]
fn whoever_asks_for_what_nobody_has_sees_the_same() {
    let project = Project::new(
        "app",
        &[
            ("app/Cargo.toml", "[dependencies]\nlow.path = '../low'\n"),
            ("app/src/main.rs", &MAIN.replace("getppid", "nobody")),
            ("low/Cargo.toml", ""),
            ("low/src/lib.rs", "pub fn low() {}\n"),
        ],
    );
    let [theirs, ours] = [Linker::Theirs, Linker::Ours].map(|linker| {
        let said = project.run(project.cargo(linker, "build --quiet"));
        assert!(!said.status.success() && !project.target(linker).join("debug/app").exists());
        // It says it in a note. After that of some linkers, rustc adds others with what one could do.
        let its_note = said.errors.split("= note: ").find(|it| it.contains("nobody"));
        let its_note = its_note.unwrap_or_else(|| panic!("nobody says what is missing: {}", said.errors));
        // Part of the name of an object file is only for that time.
        its_note.split_whitespace().filter(|it| !it.contains(".rcgu.o")).collect::<Vec<_>>().join(" ")
    });
    assert_eq!(ours, theirs);

    project.write("app/src/main.rs", MAIN);
    project.build("run --quiet").assert_shared(&["app"]);
}
