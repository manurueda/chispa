//! A project of one number and a compiler of a few lines of shell: what takes seconds with Cargo
//! takes milliseconds here, and every kind of mistake is easy to make.

use std::collections::BTreeMap;
use std::path::Path;

use crate::project::{HERE, Project, UNTIL};
use crate::system::System;
use crate::tree::Tree;

/// Its version is the number, and an edit is another number.
pub struct Toy;

impl Project for Toy {
    type Version = u32;
    type Edit = u32;

    fn start(&self) -> u32 {
        0
    }

    fn after(&self, _: &u32, edit: &u32) -> u32 {
        *edit
    }

    fn tree(&self, version: &u32) -> Tree {
        let files = [("number", format!("{version:04}")), (HERE, String::new()), (UNTIL, String::new())];
        files.map(|(path, text)| (path.into(), text.into_bytes())).into()
    }

    /// A file that says which folder it is in.
    fn around(&self, folder: &Path) -> Tree {
        [("folder".into(), folder.display().to_string().into_bytes())].into()
    }
}

/// What the scripts below are made of. `compile` reads the number, waits if it is told to, and says
/// the number and where it was built, as if they were tests: running a new program takes macOS a
/// tenth of a second. The other functions are the decisions of a cache, and a flaw is another version
/// of one of them. A shell has no locks, and Perl is everywhere.
const KIT: &str = r#"
    pause() {
        perl -MFcntl=:flock -e '
            open(HERE, "<", "pause/here.txt") && open(UNTIL, "<", "pause/until.txt") or exit;
            for (1 .. 50) {
                if (flock(HERE, LOCK_EX | LOCK_NB)) { flock(UNTIL, LOCK_SH); last }
                select(undef, undef, undef, 0.001);
            }'
    }
    compile() {
        read -r number < number
        pause
        printf 'test number ... %s\ntest place ... %s\n' "$number" "$PWD"
    }
    say() {
        printf '{"reason":"compiler-artifact","filenames":["%s/target/app"],"executable":null}\n' "$PWD"
    }
    key() { read -r number < number; echo "$number-${PWD##*/}"; }
    is_good() { [ "$(cksum < "$STORE/$1")" = "$(cat "$STORE/$1.sum" 2>/dev/null)" ]; }
    is_still_right() { [ "$key" = "$(key)" ]; }
    save() { cp target/app "$STORE/$$"; cksum < target/app > "$STORE/$1.sum"; mv "$STORE/$$" "$STORE/$1"; }
    if [ -n "$CARGO_TARGET_DIR" ]; then mkdir -p "$CARGO_TARGET_DIR" && ln -sfn "$CARGO_TARGET_DIR" target; fi
    [ -d target ] || mkdir target
"#;

/// A cache that does everything well, if nobody changes any of its functions.
const CACHE: &str = r#"
    key=$(key)
    if [ -e "$STORE/$key" ] && is_good "$key"; then
        cp "$STORE/$key" target/app
    else
        compile > target/app
        if is_still_right; then save "$key"; fi
    fi
    say
"#;

/// The one that is right: it always compiles.
pub fn stock() -> System {
    system("stock", "compile > target/app; say")
}

/// A cache with another version of some of its functions.
pub fn cache(flaw: &str) -> System {
    system("cache", &format!("{flaw}{CACHE}"))
}

/// A command that runs a few lines of shell.
pub fn script(lines: &str) -> Vec<String> {
    ["sh", "-c", &format!("{KIT}{lines}")].map(String::from).to_vec()
}

/// A system that builds with a few lines of shell.
pub fn system(name: &str, build: &str) -> System {
    System {
        name: name.into(),
        build: script(build),
        test: script("cat target/app"),
        clean: vec![],
        // Whatever it is asked for, it says what it would build.
        cargo: script("compile"),
        version: script("echo toy 1"),
        env: BTreeMap::from(
            [("STORE", "{store}"), ("CARGO_INCREMENTAL", "0")].map(|(name, value)| (name.into(), value.into())),
        ),
        known: vec![],
    }
}

/// It never looks at anything.
pub const NEVER_AGAIN: &str = "[ -e target/app ] || compile > target/app; say";

/// It trusts the time of the file.
pub const BY_TIME: &str = r#"
    key() { echo "$(stat -c %y number 2>/dev/null || stat -f %Fm number)-${PWD##*/}"; }
"#;

/// It does not care where it was built.
pub const ANYWHERE: &str = r#"key() { read -r number < number; echo "$number"; }"#;

/// It never checks what it reads from the store.
pub const TRUSTING: &str = "is_good() { true; }\n";

/// It saves what it read before with the name of what is there now.
pub const LATE: &str = "is_still_right() { key=$(key); }\n";

/// Its results have their final name before they are complete.
pub const IN_PLACE: &str = r#"
    is_good() { true; }
    save() { : > "$STORE/$1"; [ "$1" = 0000-one ] || sleep 4; cp target/app "$STORE/$1"; }
"#;

/// Everybody writes to the same temporary file.
pub const ONE_NAME: &str = r#"
    is_good() { true; }
    save() {
        cp target/app "$STORE/new"
        # A slow disk, so that somebody else has time to come.
        tries=0
        while cmp -s "$STORE/new" target/app && [ $tries -lt 30 ]; do tries=$((tries + 1)); sleep 0.1; done
        cp "$STORE/new" "$STORE/$1"
    }
"#;
