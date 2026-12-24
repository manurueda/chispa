//! What a program wants from other images, as the linker writes it in the file: a name and a library for each thing.
//!
//! The pointers of the program say which of them they are for, by its number. So here each one becomes a place in the
//! library instead of a name, and nothing else in the program has to know.

use std::collections::HashMap;
use std::mem::offset_of;
use std::ops::Range;

use object::LittleEndian;
use object::macho::{self, BindDylib, DyldChainedFixupsHeader, LinkeditDataCommand, MachHeader64};
use object::read::macho::MachHeader;

use crate::Reason;

const ENDIAN: LittleEndian = LittleEndian;

/// Has a program ask a library for one name, the anchor, and for everything else by its distance from it. Says which
/// bytes of the file may be others now.
pub(crate) fn aim(
    file: &mut [u8],
    library: &str,
    anchor: &str,
    distance: impl Fn(&str) -> Option<i32>,
) -> Result<Range<usize>, Reason> {
    let unreadable = |error: object::Error| format!("what the linker wrote makes no sense: {error}");
    let found = find(file, library).map_err(unreadable)?;
    let (number, command) = found.ok_or("the program does not use the library, or is in an older format")?;
    let chains = command.chained_fixups(ENDIAN, &*file).map_err(unreadable)?;
    let header = chains.header();
    let place = |it: object::U32<LittleEndian>| it.get(ENDIAN) as usize;
    let (starts, imports, names) = (header.starts_offset, header.imports_offset, header.symbols_offset);
    let is_known =
        matches!(header.imports_format.get(ENDIAN), macho::DYLD_CHAINED_IMPORT | macho::DYLD_CHAINED_IMPORT_ADDEND);
    // What comes out goes in the place of the table and the names, so they have to be the last things there.
    if !is_known || !(place(starts) < place(imports) && place(imports) <= place(names)) {
        return Err("the linker wrote what the program wants from others in a way that we do not know".into());
    }

    let (mut table, mut pool, mut known) = (Vec::new(), vec![0], HashMap::new());
    for import in chains.imports(ENDIAN).map_err(unreadable)? {
        let import = import.map_err(unreadable)?;
        let (mut name, mut addend) = (import.name, import.addend);
        if import.dylib == number {
            let text = str::from_utf8(name).map_err(|_| "a name is not text")?;
            addend += i64::from(distance(text).ok_or_else(|| format!("nobody knows where {text} is"))?);
            name = anchor.as_bytes();
        }
        let at = *known.entry(name).or_insert_with(|| {
            pool.extend(name);
            pool.push(0);
            pool.len() - name.len() - 1
        });
        // Eight bits for the library, one if the program can do without it, and the rest for the name.
        let at = u32::try_from(at).ok().filter(|it| *it < 1 << 23).ok_or("it wants too much from other libraries")?;
        let word = u32::from(import.dylib.0 as u8) | u32::from(import.weak_import) << 8 | at << 9;
        let addend = i32::try_from(addend).map_err(|_| "something is too far")?;
        table.extend(word.to_le_bytes().into_iter().chain(addend.to_le_bytes()));
    }

    let start = command.dataoff.get(ENDIAN) as usize;
    let end = start + command.datasize.get(ENDIAN) as usize;
    let [imports, names] = [place(imports), place(imports) + table.len()];
    // The names that go away are much longer than the distances, unless the program uses almost nothing.
    if start + names + pool.len() > end {
        return Err("there is no room for the distances".into());
    }
    let numbers = [
        (offset_of!(DyldChainedFixupsHeader<LittleEndian>, symbols_offset), names as u32),
        (offset_of!(DyldChainedFixupsHeader<LittleEndian>, imports_format), macho::DYLD_CHAINED_IMPORT_ADDEND.0),
    ];
    for (at, number) in numbers {
        file[start + at..][..4].copy_from_slice(&number.to_le_bytes());
    }
    let place = &mut file[start + imports..end];
    place.fill(0);
    place[..table.len()].copy_from_slice(&table);
    place[table.len()..][..pool.len()].copy_from_slice(&pool);
    Ok(start..end)
}

/// The number that a library has in a program, and where the program says what it wants.
fn find(file: &[u8], library: &str) -> object::Result<Option<(BindDylib, LinkeditDataCommand<LittleEndian>)>> {
    let header = MachHeader64::<LittleEndian>::parse(file, 0)?;
    let (mut commands, mut libraries) = (header.load_commands(ENDIAN, file, 0)?, 0);
    let (mut number, mut place) = (None, None);
    while let Some(command) = commands.next()? {
        if let Some(it) = command.dylib()? {
            libraries += 1;
            if command.string(ENDIAN, it.dylib.name)? == library.as_bytes() {
                number = Some(BindDylib(libraries));
            }
        } else if command.cmd() == macho::LC_DYLD_CHAINED_FIXUPS {
            place = Some(*command.data::<LinkeditDataCommand<LittleEndian>>()?);
        }
    }
    Ok(number.zip(place))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::process::Command;

    use tempfile::TempDir;

    use super::*;
    use crate::image::Image;
    use crate::linker::CC;
    use crate::part::Library;
    use crate::places::Places;
    use crate::signature;
    use crate::testing::{damage_ends, object, run};

    /// A library that offers the anchor and keeps the rest.
    fn library(dir: &Path, code: &str) -> Library {
        object(dir, "all", &format!("int anchor(void) {{ return 0; }} {code}"));
        let path = dir.join("libstable-1.dylib");
        let words = "-dynamiclib all.o -o libstable-1.dylib -install_name @rpath/libstable-1.dylib \
                     -Wl,-exported_symbol,_anchor";
        run(dir, CC, &words.split_whitespace().collect::<Vec<_>>());
        let file = fs::read(&path).unwrap();
        let defined = Image::read(&file).unwrap().defined;
        let places = Places::new(&defined.iter().collect::<Vec<_>>(), "_anchor").unwrap();
        Library { path, anchor: "_anchor".into(), places }
    }

    /// Links a program that uses these names of a library, as the linker writes it.
    fn program(dir: &Path, library: &Library, names: &[&str], code: &str, format: &str) -> Vec<u8> {
        object(dir, "main", code);
        let names: Vec<_> = names.iter().map(|it| it.to_string()).collect();
        fs::write(dir.join("libstable.tbd"), library.describe(&names).unwrap()).unwrap();
        let words = ["main.o", "libstable.tbd", "-o", "app", "-Wl,-rpath,@executable_path", "-Wl,-U,_nobody"];
        run(dir, CC, &[&words[..], &["-mmacosx-version-min=11.0.0", format]].concat());
        fs::read(dir.join("app")).unwrap()
    }

    /// Has a program ask by distances, and runs it.
    fn status(dir: &TempDir, library: &Library, mut file: Vec<u8>) -> Option<i32> {
        let distance = |name: &str| library.places.get(name).map(|it| it.distance);
        let changed = aim(&mut file, &library.name(), &library.anchor, distance).unwrap();
        signature::renew(&mut file, changed).unwrap();
        let app = dir.path().join("app-1");
        // A copy can be run, and what is written in it is a new file for the system.
        fs::copy(dir.path().join("app"), &app).unwrap();
        fs::write(&app, file).unwrap();
        run(dir.path(), "/usr/bin/codesign", &["--verify", "--strict", "app-1"]);
        Command::new(&app).status().unwrap().code()
    }

    const NEW: &str = "-Wl,-fixup_chains";
    const OLD: &str = "-Wl,-no_fixup_chains";

    #[test]
    fn everything_is_found_from_the_anchor() {
        let dir = tempfile::tempdir().unwrap();
        let library = library(
            dir.path(),
            "int one(void) { return 1; } int table[200] = { [3] = 3, [150] = 150 }; _Thread_local int each = 4; \
             int maybe(void) { return 5; }",
        );
        let code = "int puts(const char *); int one(void); extern int table[]; extern _Thread_local int each; \
             int maybe(void) __attribute__((weak_import)); int nobody(void) __attribute__((weak_import)); \
             int *close = &table[3], *far = &table[150], (*call)(void) = one; \
             int main(void) { \
                 if (one() != 1 || call() != 1 || call != one) return 1; \
                 if (table[0] != 0 || *close != 3 || close != &table[3]) return 2; \
                 if (*far != 150 || far != &table[150]) return 3; \
                 if (each != 4 || each++ != 4 || each != 5) return 4; \
                 if (!maybe || maybe() != 5) return 5; \
                 if (nobody) return 6; \
                 return puts(\"\") < 0 ? 7 : 0; \
             }";
        let mut file = program(dir.path(), &library, &["_one", "_table", "_each", "_maybe"], code, NEW);
        assert_eq!(status(&dir, &library, file.clone()), Some(0));

        let output = Command::new("/usr/bin/dyld_info").arg("-imports").arg(dir.path().join("app-1")).output().unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        let ours: Vec<_> = text.lines().filter(|it| it.contains("libstable")).collect();
        assert!(ours.len() >= 4 && ours.iter().all(|it| it.contains("_anchor")), "{text}");
        assert!(text.lines().any(|it| it.contains("_puts") && it.contains("libSystem")), "{text}");

        // The same program always has the same bytes, whatever was there before.
        let distance = |name: &str| library.places.get(name).map(|it| it.distance);
        let changed = aim(&mut file, &library.name(), "_anchor", distance).unwrap();
        assert!(!String::from_utf8_lossy(&file[changed]).contains("_table"));
    }

    #[test]
    fn a_damaged_program_is_changed_or_there_is_a_reason() {
        let dir = tempfile::tempdir().unwrap();
        // The names have to leave room for the distances.
        let names = ["_a_name_of_rust_that_is_as_long_as_they_are", "_another_name_of_rust_that_is_as_long"];
        let [one, two] = names.map(|it| &it[1..]);
        let library = library(dir.path(), &format!("int {one}(void) {{ return 1; }} int {two}(void) {{ return 2; }}"));
        let code = format!("int {one}(void); int {two}(void); int main(void) {{ return {one}() + {two}(); }}");
        let whole = program(dir.path(), &library, &names, &code, NEW);
        let change = move |file: &[u8]| {
            let mut file = file.to_vec();
            let changed = aim(&mut file, &library.name(), "_anchor", |it| it.starts_with("_a").then_some(i32::MAX))?;
            signature::renew(&mut file, changed)
        };
        assert_eq!(change(&whole), Ok(()));
        damage_ends(&[whole], move |file| _ = change(file));
    }

    #[test]
    fn what_cannot_be_written_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let names: Vec<_> = (b'a'..=b'z').map(|it| char::from(it).to_string()).collect();
        let define = |it: &String| format!("int {it}{it}(void) {{ return 0; }}");
        let library = library(dir.path(), &names.iter().map(define).collect::<String>());
        let link = |names: &[String], format: &str| {
            let define = |it: &String| format!("int {it}{it}(void);");
            let call = |it: &String| format!(" + {it}{it}()");
            let (define, call): (String, String) =
                (names.iter().map(define).collect(), names.iter().map(call).collect());
            let names: Vec<_> = names.iter().map(|it| format!("_{it}{it}")).collect();
            let names: Vec<_> = names.iter().map(String::as_str).collect();
            program(dir.path(), &library, &names, &format!("{define} int main(void) {{ return 0{call}; }}"), format)
        };
        let refused = |mut file: Vec<u8>, name: &str, distance: Option<i32>| {
            let before = file.clone();
            let reason = aim(&mut file, name, "_anchor", |_| distance).unwrap_err();
            assert!(file == before, "it is as it was");
            reason
        };
        let (name, few) = (library.name(), &names[..1]);
        assert!(refused(link(few, NEW), &name, None).contains("_aa"));
        assert!(refused(link(few, NEW), "@rpath/other.dylib", Some(1)).contains("does not use"));
        assert!(refused(link(few, OLD), &name, Some(1)).contains("older"));
        assert!(refused(link(&names, NEW), &name, Some(1)).contains("no room"));
        assert!(refused(vec![0; 100], &name, Some(1)).contains("no sense"));
    }

    #[test]
    fn what_is_too_far_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let library = library(dir.path(), "int a_long_table[200];");
        let code = "extern int a_long_table[]; int *far = &a_long_table[150]; int main(void) { return *far; }";
        let file = program(dir.path(), &library, &["_a_long_table"], code, NEW);
        let ask = |distance: i32| aim(&mut file.clone(), &library.name(), "_anchor", |_| Some(distance)).map(drop);
        assert_eq!(ask(i32::MAX - 600), Ok(()));
        assert!(ask(i32::MAX - 599).unwrap_err().contains("too far"));
    }
}
