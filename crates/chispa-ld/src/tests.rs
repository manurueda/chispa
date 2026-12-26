//! Whole programs, from object files made by hand. Each of them is also checked by the rules of `chispa-image`.

use object::macho::{self, RelocationType};

use crate::testing::{
    ADD, ADRP, BL, DETAILS, Exit, HIDDEN, LDR, LOCAL, Linked, Maker, NOTHING, RET, SHOWN, Written, ask_weakly, entries,
    first, fixups, library, link, program,
};
use crate::{First, Input, Place, Program, Shared};

const CALL: RelocationType = macho::ARM64_RELOC_BRANCH26;
const PAGE: RelocationType = macho::ARM64_RELOC_PAGE21;
const OFFSET: RelocationType = macho::ARM64_RELOC_PAGEOFF12;
const SLOT_PAGE: RelocationType = macho::ARM64_RELOC_GOT_LOAD_PAGE21;
const SLOT_OFFSET: RelocationType = macho::ARM64_RELOC_GOT_LOAD_PAGEOFF12;
const THREAD_PAGE: RelocationType = macho::ARM64_RELOC_TLVP_LOAD_PAGE21;
const THREAD_OFFSET: RelocationType = macho::ARM64_RELOC_TLVP_LOAD_PAGEOFF12;
const ADDRESS: RelocationType = macho::ARM64_RELOC_UNSIGNED;

/// The kinds of the sections that have one.
const TEXTS: u32 = 2;
const NUMBERS: u32 = 4;
const ZEROS: u32 = 1;
const STARTS: u32 = 9;
const THREAD_DATA: u32 = 0x11;
const THREAD_ZEROS: u32 = 0x12;
const THREAD_VARIABLES: u32 = 0x13;

/// The kind of a name that everybody can see, and that others can replace.
const WEAK: (u8, u16) = (1, macho::N_WEAK_DEF.0);

/// `mov w0, #0`.
const ZERO: u32 = 0x5280_0000;

/// A program that does nothing.
fn nothing() -> Maker {
    Maker::new().code(&[ZERO, RET]).name("_main", SHOWN, 0)
}

fn one(object: &Maker) -> Linked {
    link(&[&object.input("a.o")], &[]).unwrap()
}

fn refused(object: &Maker) -> String {
    let input = Input::read("a.o".into(), object.bytes());
    input.and_then(|it| link(&[&it], &[])).err().expect("it is not for us")
}

#[test]
fn the_smallest_program_is_whole() {
    let program = one(&nothing());
    let main = program.symbol("_main").unwrap();
    assert_eq!(program.at(main, 8), [ZERO, RET].map(u32::to_le_bytes).concat());
    assert_eq!(program.sections(), [("__TEXT,__text".into(), 8)]);
    assert_eq!(program.names(), ["__mh_execute_header", "_main"]);
}

#[test]
fn a_program_calls_the_system_and_itself() {
    let object = Maker::new()
        .code(&[BL, BL, RET, BL, RET])
        .name("_main", SHOWN, 0)
        .note(0, CALL, "_twice")
        .note(4, CALL, "_puts")
        .name("_twice", HIDDEN, 12)
        .note(12, CALL, "_puts");
    let program = one(&object);
    let (main, twice) = (program.symbol("_main").unwrap(), program.symbol("_twice").unwrap());
    assert_eq!(program.call(main), twice);
    let stub = program.call(main + 4);
    assert_eq!(program.call(twice), stub, "one is enough for everybody");
    let slot = program.pair(stub);
    assert_eq!(program.written(slot), Some(Written::Outside(1, "_puts".into(), 0)));
    let sections = ["__TEXT,__text", "__TEXT,__stubs", "__DATA_CONST,__got"];
    assert_eq!(program.sections(), sections.map(String::from).into_iter().zip([20, 12, 8]).collect::<Vec<_>>());
    assert_eq!(program.names(), ["_twice", "__mh_execute_header", "_main", "_puts"]);
}

#[test]
fn what_nobody_uses_stays_out() {
    let object = Maker::new()
        .code(&[BL, RET, BL, RET, RET])
        .name("_main", SHOWN, 0)
        .note(0, CALL, "_used")
        .name("_dead", SHOWN, 8)
        // Nobody has it, and it does not matter.
        .note(8, CALL, "_nowhere")
        .name("_used", SHOWN, 16)
        .section("__DATA,__data", 0, 0, b"dead")
        .name("_forgotten", SHOWN, 0);
    let program = one(&object);
    assert_eq!(program.names(), ["__mh_execute_header", "_main", "_used"]);
    assert_eq!(program.sections(), [("__TEXT,__text".into(), 12)]);
}

#[test]
fn what_the_compiler_wants_to_keep_stays() {
    let object = nothing()
        .section("__DATA,__data", 0, 0, b"kept")
        .name("_kept", (0, macho::N_NO_DEAD_STRIP.0), 0)
        .section("__TEXT,__const", macho::S_ATTR_NO_DEAD_STRIP.0, 0, b"too")
        .name("_too", LOCAL, 0);
    assert_eq!(one(&object).names(), ["_too", "_kept", "__mh_execute_header", "_main"]);
}

#[test]
fn equal_texts_and_numbers_are_one() {
    let texts = |name: &str, texts: &[u8]| {
        Maker::new()
            .code(&[ADRP, ADD, ADRP, LDR, RET])
            .name(name, SHOWN, 0)
            .note(0, PAGE, "l_text")
            .note(4, OFFSET, "l_text")
            .note(8, PAGE, "l_number")
            .note(12, OFFSET, "l_number")
            .section("__TEXT,__cstring", TEXTS, 0, texts)
            .name("l_text", LOCAL, texts.len() as u64 - 4)
            .section("__TEXT,__literal8", NUMBERS, 3, &[7; 8])
            .name("l_number", LOCAL, 0)
    };
    // Both have the same one, in the middle of others that nobody uses.
    let (one, two) = (texts("_main", b"other\0abc\0"), texts("_two", b"abc\0"));
    let one = one.section("__DATA,__data", 0, 3, &[0; 8]).name("_kept", (0, 0x20), 0).note(0, ADDRESS, "_two");
    let program = link(&[&one.input("a.o"), &two.input("b.o")], &[]).unwrap();
    let functions = ["_main", "_two"].map(|it| program.symbol(it).unwrap());
    for place in [0, 8] {
        let [first, second] = functions.map(|it| program.pair(it + place));
        assert_eq!(first, second);
    }
    assert_eq!(program.at(program.pair(functions[0]), 4), b"abc\0");
    assert_eq!(program.at(program.pair(functions[0] + 8), 8), [7; 8]);
    assert!(program.sections().contains(&("__TEXT,__cstring".into(), 4)));
    assert!(program.sections().contains(&("__TEXT,__const".into(), 8)));
}

#[test]
fn nothing_of_the_program_itself_needs_a_slot() {
    let object = Maker::new()
        .code(&[ADRP, LDR, ADRP, LDR, RET])
        .name("_main", SHOWN, 0)
        .note(0, SLOT_PAGE, "_own")
        .note(4, SLOT_OFFSET, "_own")
        .note(8, SLOT_PAGE, "_environ")
        .note(12, SLOT_OFFSET, "_environ")
        .zeros("__DATA,__bss", ZEROS, 3, 24)
        .name("_other", (0, 0x20), 0)
        .name("_own", SHOWN, 16);
    let program = one(&object);
    let main = program.symbol("_main").unwrap();
    assert_eq!(program.pair(main), program.symbol("_own").unwrap());
    assert_eq!(program.word(main + 4) & 0xffc0_0000, ADD, "it computes the address, and reads nothing");
    assert_eq!(program.written(program.pair(main + 8)), Some(Written::Outside(1, "_environ".into(), 0)));
    assert!(program.sections().contains(&("__DATA_CONST,__got".into(), 8)));
    assert!(program.sections().contains(&("__DATA,__bss".into(), 24)));
}

#[test]
fn data_has_the_addresses_of_other_things() {
    let mut content = [0; 48];
    content[8] = 4;
    content[24] = 16;
    let object = Maker::new()
        .code(&[ADRP, ADD, RET, RET])
        .name("_main", SHOWN, 0)
        .note(0, PAGE, "_table")
        .note(4, OFFSET, "_table")
        .name("_other", LOCAL, 12)
        .section("__DATA,__const", 0, 3, &content)
        .name("_table", LOCAL, 0)
        // As compilers do, the last one comes first.
        .note(32, ADDRESS, "_iconv")
        .note(24, ADDRESS, "_puts")
        .note(8, ADDRESS, "_main")
        .note(0, ADDRESS, "_other")
        .place(16, 1, 12);
    let program = one(&object);
    let [main, table] = ["_main", "_table"].map(|it| program.symbol(it).unwrap());
    assert_eq!(program.pair(main), table);
    let written = [0, 8, 16, 24, 32, 40].map(|it| program.written(table + it));
    let outside = |library, name: &str, more| Some(Written::Outside(library, name.into(), more));
    let own = |it| Some(Written::Own(it));
    let other = program.symbol("_other").unwrap();
    assert_eq!(
        written,
        [own(other), own(main + 4), own(other), outside(1, "_puts", 16), outside(2, "_iconv", 0), None]
    );
}

#[test]
fn the_loader_finds_the_addresses_in_every_page() {
    let mut object = nothing().section("__DATA,__data", 0, 3, &vec![0; 0x1_4000]).name("_kept", SHOWN, 0);
    // Two pages have none, and one has only its last bytes.
    let places = [0, 8, 0x3ff8, 0x4004 & !7, 0xfff8, 0x1_0000, 0x1_3ff8];
    for place in places {
        object = object.note(place, ADDRESS, if place & 8 == 0 { "_main" } else { "_puts" });
    }
    object = object.zeros("__DATA,__bss", ZEROS, 2, 100_000).name("_zeros", (0, 0x20), 0);
    let object = object.name("_end", SHOWN, 100_000);
    let program = link(&[&object.input("a.o"), &user("_kept").input("b.o")], &[]).unwrap();
    let kept = program.symbol("_kept").unwrap();
    for place in (0..0x1_4000).step_by(8) {
        assert_eq!(program.written(kept + place).is_some(), places.contains(&(place as u32)), "{place:#x}");
    }
}

/// An object file whose only function stays, and uses a name.
fn user(name: &str) -> Maker {
    Maker::new().code(&[ADRP, LDR, RET]).name("_user", (0, 0x20), 0).note(0, SLOT_PAGE, name).note(4, SLOT_OFFSET, name)
}

#[test]
fn each_thread_has_its_own_variables() {
    let object = Maker::new()
        .code(&[ADRP, LDR, ADRP, LDR, RET])
        .name("_main", SHOWN, 0)
        .note(0, THREAD_PAGE, "_one")
        .note(4, THREAD_OFFSET, "_one")
        .note(8, THREAD_PAGE, "_two")
        .note(12, THREAD_OFFSET, "_two")
        .section("__DATA,__thread_data", THREAD_DATA, 2, &[1, 0, 0, 0])
        .name("_one$tlv$init", LOCAL, 0)
        .section("__DATA,__thread_vars", THREAD_VARIABLES, 3, &[0; 48])
        .name("_one", SHOWN, 0)
        .note(0, ADDRESS, "__tlv_bootstrap")
        .note(16, ADDRESS, "_one$tlv$init")
        .name("_two", LOCAL, 24)
        .note(24, ADDRESS, "__tlv_bootstrap")
        .note(40, ADDRESS, "_two$tlv$init")
        .zeros("__DATA,__thread_bss", THREAD_ZEROS, 4, 16)
        .name("_two$tlv$init", LOCAL, 0);
    let program = one(&object);
    let [main, one, two] = ["_main", "_one", "_two"].map(|it| program.symbol(it).unwrap());
    assert_eq!([program.pair(main), program.pair(main + 8)], [one, two]);
    assert_eq!(program.word(main + 4) & 0xffc0_0000, ADD);
    let distances = [one, two].map(|it| program.at(it + 16, 8).to_vec());
    assert_eq!(distances, [0_u64, 16].map(|it| it.to_le_bytes().to_vec()), "the second is at a multiple of 16");
    let bootstrap = Some(Written::Outside(1, "__tlv_bootstrap".into(), 0));
    assert_eq!([one, two].map(|it| program.written(it)), [bootstrap.clone(), bootstrap]);
}

#[test]
fn two_files_have_to_agree_on_what_each_thread_has_of_its_own() {
    let user = |page, offset| {
        let object = Maker::new().code(&[ADRP, LDR, RET]).name("_main", SHOWN, 0);
        object.note(0, page, "_it").note(4, offset, "_it").input("a.o")
    };
    let users = [user(THREAD_PAGE, THREAD_OFFSET), user(SLOT_PAGE, SLOT_OFFSET)];
    let of_thread = Maker::new()
        .section("__DATA,__thread_vars", THREAD_VARIABLES, 3, &[0; 24])
        .name("_it", SHOWN, 0)
        .note(0, ADDRESS, "__tlv_bootstrap")
        .note(16, ADDRESS, "_it$tlv$init")
        .zeros("__DATA,__thread_bss", THREAD_ZEROS, 3, 8)
        .name("_it$tlv$init", LOCAL, 0);
    let of_all = Maker::new().section("__DATA,__data", 0, 3, &[0; 8]).name("_it", SHOWN, 0);
    let owners = [of_thread, of_all].map(|it| it.input("b.o"));
    for at in [0, 1] {
        assert!(link(&[&users[at], &owners[at]], &[]).is_ok());
        // The program would call the variable, or read how a thread finds its own as if it were the variable.
        let reason = link(&[&users[at], &owners[1 - at]], &[]).err().unwrap();
        assert_eq!(reason, "a.o refers to something of another kind: _it");
    }
}

#[test]
fn what_runs_before_the_program_stays() {
    let object = nothing()
        .section("__DATA,__mod_init_func", STARTS, 3, &[0; 16])
        .note(0, ADDRESS, "_first")
        .note(8, ADDRESS, "_second");
    let functions = Maker::new().code(&[RET, RET]).name("_second", HIDDEN, 0).name("_first", HIDDEN, 4);
    let program = link(&[&object.input("a.o"), &functions.input("b.o")], &[]).unwrap();
    assert!(program.sections().contains(&("__DATA_CONST,__mod_init_func".into(), 16)));
    assert!(program.symbol("_first").is_some() && program.symbol("_second").is_some());
}

#[test]
fn files_are_in_order_and_what_hardly_ever_runs_is_at_the_end() {
    let function = |name: &str, cold: &str, next: &str| {
        Maker::new()
            .code(&[RET, BL, BL, RET])
            .name(cold, (0, macho::N_COLD_FUNC.0), 0)
            .name(name, SHOWN, 4)
            .note(4, CALL, next)
            .note(8, CALL, cold)
    };
    let main = function("_main", "_cold_main", "_b").input("main.o");
    // The library has more than what somebody uses, and in another order.
    let (a, b) = (function("_a", "_cold_a", "_puts"), function("_b", "_cold_b", "_a"));
    let unused = function("_c", "_cold_c", "_nobody_has_this");
    let library = Input::read("lib.rlib".into(), library(&[("c.o", &unused), ("a.o", &a), ("b.o", &b)])).unwrap();
    let program = link(&[&main], &[&library]).unwrap();
    let mut functions =
        ["_main", "_a", "_b", "_cold_main", "_cold_a", "_cold_b"].map(|it| program.symbol(it).unwrap()).to_vec();
    assert!(functions.is_sorted(), "{functions:?}");
    functions.dedup();
    assert_eq!(functions.len(), 6);
    assert_eq!(program.symbol("_c"), None);
}

#[test]
fn a_file_that_cannot_be_cut_stays_together() {
    let mut object = nothing().name("_after", SHOWN, 4);
    object.flags = 0;
    let program = one(&object);
    assert_eq!(program.symbol("_after"), program.symbol("_main").map(|it| it + 4));
}

/// How to leave a function of one instruction.
fn exit<'a>(function: &'a str, encoding: u32, cleanup: Option<(&'a str, &'a str)>) -> Exit<'a> {
    Exit { function, size: 4, encoding, cleanup }
}

/// Some functions of one instruction, one after another.
fn functions(names: &[&str]) -> Maker {
    let object = Maker::new().code(&vec![RET; names.len()]);
    (0..).step_by(4).zip(names).fold(object, |object, (at, name)| object.name(name, SHOWN, at))
}

/// A function that stays, and calls some others.
fn caller(names: &[&str]) -> Maker {
    let object = Maker::new().code(&vec![BL; names.len()]).name("_caller", (0, macho::N_NO_DEAD_STRIP.0), 0);
    (0..).step_by(4).zip(names).fold(object, |object, (at, name)| object.note(at, CALL, name))
}

#[test]
fn a_panic_finds_the_way_out_of_each_function() {
    let exits = [
        exit("_main", DETAILS, Some(("_personality", "GCC_except_table0"))),
        exit("_plain", DETAILS, None),
        exit("_short", NOTHING, Some(("_mine", "GCC_except_table2"))),
        exit("_nothing", NOTHING, None),
        exit("_dead", DETAILS, Some(("_nobody_has_this", "GCC_except_table4"))),
    ];
    let object = functions(&["_main", "_plain", "_short", "_nothing", "_unknown", "_dead", "_mine"])
        .section("__TEXT,__gcc_except_tab", 0, 2, &[1, 1, 1, 1, 2, 2, 2, 2, 4, 4, 4, 4])
        .name("GCC_except_table0", LOCAL, 0)
        .name("GCC_except_table2", LOCAL, 4)
        .name("GCC_except_table4", LOCAL, 8)
        .exits(&exits)
        .frames(&exits.iter().copied().filter(|it| it.encoding == DETAILS).collect::<Vec<_>>());
    let user = caller(&["_plain", "_short", "_nothing", "_unknown"]);
    let program = link(&[&object.input("a.o"), &user.input("b.o")], &[]).unwrap();
    assert_eq!(program.symbol("_dead"), None, "how to leave it is no reason to keep it");
    let [main, plain, short, nothing, unknown, mine] =
        ["_main", "_plain", "_short", "_nothing", "_unknown", "_mine"].map(|it| program.symbol(it).unwrap());
    let frames = program.start("__eh_frame");

    // The first one has its details, and there is the list too.
    let left = program.left(main);
    assert_eq!(left.encoding & 0x0f00_0000, DETAILS);
    let (slot, list) = left.cleanup.unwrap();
    assert_eq!(program.written(slot), Some(Written::Outside(1, "_personality".into(), 0)));
    assert_eq!(program.at(list, 4), [1; 4]);
    let frame = frames + u64::from(left.encoding & 0x00ff_ffff);
    assert_eq!((program.away(frame + 8), program.away(frame + 25)), (main, list));
    let common = frame + 4 - u64::from(program.word(frame + 4));
    let distance = program.word(common + 19) as i32;
    assert_eq!((common + 19).wrapping_add_signed(distance.into()), slot);

    let left = program.left(plain);
    assert_eq!((left.encoding & 0xff00_0000, left.cleanup), (DETAILS, None));
    assert_eq!(program.away(frames + u64::from(left.encoding & 0x00ff_ffff) + 8), plain);

    // Who cleans up is behind a slot even if it is in the program.
    let (slot, list) = program.left(short).cleanup.unwrap();
    assert_eq!(program.written(slot), Some(Written::Own(mine)));
    assert_eq!(program.at(list, 4), [2; 4]);
    assert_eq!(program.left(nothing).encoding, NOTHING);
    assert_eq!(program.left(unknown).encoding, 0, "nobody says how to leave it");
}

#[test]
fn many_functions_take_several_pages() {
    let names: Vec<_> = (0..1200).map(|it| format!("_f{it:04}")).collect();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let object = functions(&[&names[..], &["_main"]].concat())
        .section("__TEXT,__gcc_except_tab", 0, 2, &[0; 4])
        .name("l_list", LOCAL, 0);
    // Every third one has something to clean up, and of the others two in a row are the same.
    let cleanup = |at: usize| at.is_multiple_of(3).then_some(("_personality", "l_list"));
    let exits: Vec<_> = names.iter().enumerate().map(|(at, it)| exit(it, NOTHING, cleanup(at))).collect();
    let program = link(&[&object.exits(&exits).input("a.o"), &caller(&names).input("b.o")], &[]).unwrap();
    for (at, name) in names.iter().enumerate() {
        let left = program.left(program.symbol(name).unwrap());
        assert_eq!((left.encoding & 0x0f00_0000, left.cleanup.is_some()), (NOTHING, at.is_multiple_of(3)), "{name}");
    }
    // 400 with something to clean up, 400 for the pairs between them, and one for those that say nothing, in two pages.
    let size = 28 + 4 + 12 * 3 + 8 * 400 + 8 * 2 + 8 * 801;
    assert!(program.sections().contains(&("__TEXT,__unwind_info".into(), size)), "{:?}", program.sections());
}

#[test]
fn a_way_to_leave_that_we_do_not_know_is_refused() {
    let two = || functions(&["_main", "_two"]);
    let one = |encoding| two().exits(&[exit("_main", encoding, None)]);
    let details = |exits: &[Exit]| two().exits(&[exit("_main", DETAILS, None)]).frames(exits);
    let main = exit("_main", DETAILS, None);
    let list = |it: Maker| it.section("__TEXT,__gcc_except_tab", 0, 2, &[0; 4]).name("l_list", LOCAL, 0);
    let entry = [0, 0, 4, NOTHING, 0, 0, 0, 0].map(u32::to_le_bytes);
    let mut uncut = Maker::new().code(&[RET, RET]).name("_main", SHOWN, 0);
    uncut = uncut.section("__LD,__compact_unwind", 0x0200_0000, 3, entry.as_flattened()).place(0, 1, 4);
    uncut.flags = 0;
    let kinds = [("_main", "_puts"), ("_a", "_exit"), ("_b", "_personality"), ("_c", "_environ")];
    let kinds = kinds.map(|(it, who)| exit(it, NOTHING, Some((who, "l_list"))));
    let many = list(functions(&["_main", "_a", "_b", "_c"])).exits(&kinds);
    // All of them are alive.
    let many = many.section("__DATA,__data", 0, 3, &[0; 24]).name("_kept", (0, macho::N_NO_DEAD_STRIP.0), 0);
    let many = many.note(0, ADDRESS, "_a").note(8, ADDRESS, "_b").note(16, ADDRESS, "_c");
    for (object, expected) in [
        (one(0x0500_0000), "the way 0x5000000"),
        (one(0x9200_0000), "the way 0x92000000"),
        (one(0x4200_0000), "a note about how to leave its code"),
        (one(DETAILS), "the details of how to leave its code are not there"),
        (details(&[main, exit("_two", DETAILS, None)]), "nothing says so"),
        (details(&[main, main]), "nothing says so"),
        (details(&[main]).note(3, ADDRESS, "_main"), "a note about how to leave its code"),
        (two().exits(&[exit("_main", NOTHING, None), exit("_main", NOTHING, None)]), "twice"),
        (two().exits(&[exit("_puts", NOTHING, None)]), "a note about how to leave its code"),
        (one(NOTHING).note(8, ADDRESS, "_two"), "a note about how to leave its code"),
        (list(two()).exits(&[exit("l_list", NOTHING, None)]), "a note about how to leave its code"),
        (list(two()).exits(&[exit("_main", NOTHING, Some(("_puts", "_two")))]), "a note about how to leave its code"),
        (two().section("__LD,__compact_unwind", 0x0200_0000, 3, &[0; 40]), "is not whole"),
        (two().section("__TEXT,__eh_frame", 0x6800_000b, 3, &[9, 0, 0, 0, 1]), "are not whole"),
        (two().section("__TEXT,__eh_frame", 0x6800_000b, 3, &[8, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0]), "is not there"),
        (one(NOTHING).section("__LD,__compact_unwind", 0x0200_0000, 3, &[0; 32]), "is there twice"),
        (uncut, "that has no name"),
        (many, "too many ways to clean up"),
    ] {
        let reason = refused(&object);
        assert!(reason.contains(expected), "{reason:?} does not say {expected:?}");
    }
}

/// The shared part of the tests: a function, a variable, one of which each thread has its own, and one that is lost.
fn place(name: &str) -> Result<Option<Place>, String> {
    let place = |distance, is_of_thread| Ok(Some(Place { distance, is_of_thread }));
    match name {
        "_shared" => place(0x1230, false),
        "_before" => place(-16, false),
        "_of_thread" => place(0x9000, true),
        "_exit" => Err("_exit has no place".into()),
        _ => Ok(None),
    }
}

fn in_two_parts(objects: &[&Input], wants: &[String]) -> Result<Linked, String> {
    let shared = Some(Shared { name: "@rpath/libstable-1.dylib", anchor: "_anchor", place: &place, wants });
    let run_paths = &["/one", "@loader_path/two", "/one"];
    crate::write(&Program { shared, run_paths, ..program(objects, &[], &first()) }).map(Linked::new)
}

#[test]
fn a_program_says_only_once_where_the_loader_looks_for_libraries() {
    let program = in_two_parts(&[&nothing().input("a.o")], &[]).unwrap();
    assert_eq!(program.run_paths(), ["/one", "@loader_path/two"], "the loader does not take one that says it twice");
}

#[test]
fn everything_in_the_shared_part_is_at_some_distance_from_one_name() {
    let object = Maker::new()
        .code(&[BL, ADRP, LDR, ADRP, LDR, BL, RET])
        .name("_main", SHOWN, 0)
        .note(0, CALL, "_shared")
        .note(4, SLOT_PAGE, "_before")
        .note(8, SLOT_OFFSET, "_before")
        .note(12, THREAD_PAGE, "_of_thread")
        .note(16, THREAD_OFFSET, "_of_thread")
        .note(20, CALL, "_puts")
        .section("__DATA,__const", 0, 3, &[8, 0, 0, 0, 0, 0, 0, 0])
        .name("_table", (0, 0x20), 0)
        .note(0, ADDRESS, "_shared");
    let program = in_two_parts(&[&object.input("a.o")], &[]).unwrap();
    let [main, table] = ["_main", "_table"].map(|it| program.symbol(it).unwrap());
    let anchor = |distance| Some(Written::Outside(1, "_anchor".into(), distance));
    assert_eq!(program.written(program.pair(program.call(main))), anchor(0x1230));
    assert_eq!(program.written(program.pair(main + 4)), anchor(-16));
    assert_eq!(program.written(program.pair(main + 12)), anchor(0x9000));
    assert_eq!(program.written(table), anchor(0x1238));
    let puts = program.written(program.pair(program.call(main + 20)));
    assert_eq!(puts, Some(Written::Outside(2, "_puts".into(), 0)), "the libraries of the system come after it");
    // Whoever looks at the program sees what it is, and not a distance.
    let names = program.names();
    assert_eq!(names[names.len() - 4..], ["_before", "_of_thread", "_puts", "_shared"]);

    let object = Maker::new().code(&[BL, RET]).name("_main", SHOWN, 0).note(0, CALL, "_exit");
    let reason = in_two_parts(&[&object.input("a.o")], &[]).err().unwrap();
    assert_eq!(reason, "_exit has no place", "the system has one too, but it is another one");
}

#[test]
fn a_program_says_where_debuggers_find_more() {
    let object = Maker::new()
        .code(&[RET, BL, BL, BL, RET])
        .name("_cold", (0, macho::N_COLD_FUNC.0), 0)
        .name("_main", SHOWN, 4)
        .note(4, CALL, "_cold")
        .note(8, CALL, "_silent")
        .note(12, CALL, "_called")
        .section("__TEXT,__gcc_except_tab", macho::S_ATTR_NO_DEAD_STRIP.0, 2, &[0; 4])
        .name("GCC_except_table0", LOCAL, 0)
        .zeros("__DATA,__bss", ZEROS, 3, 16)
        .name("_own", (0, macho::N_NO_DEAD_STRIP.0), 0)
        .name("_of_all", (0x11, macho::N_NO_DEAD_STRIP.0), 8);
    let object = object.source("/src", "lib/a.rs/@/unit").input("/out/a.o");
    // Nobody can say where this one comes from, and it is in the program all the same.
    let silent = functions(&["_silent"]).input("/out/b.o");
    let called = functions(&["_called"]).source("", "/abs/c.rs");
    let library = Input::read("/lib/libc.rlib".into(), library(&[("c.o", &called)])).unwrap();
    let (objects, libraries, first) = ([&object, &silent], [&library], first());
    let program = Program { is_for_debuggers: true, ..program(&objects, &libraries, &first) };
    let program = Linked::new(crate::write(&program).unwrap());
    assert!(program.symbol("_silent").is_some());

    let [main, cold, called, own] = ["_main", "_cold", "_called", "_own"].map(|it| program.symbol(it).unwrap());
    let function = |name, start, size| {
        [(macho::N_BNSYM, "", 1, start), (macho::N_FUN, name, 1, start), (macho::N_FUN, "", 0, size)]
            .into_iter()
            .chain([(macho::N_ENSYM, "", 1, start)])
    };
    let source = |folder, name, object| {
        [(macho::N_SO, folder, 0, 0), (macho::N_SO, name, 0, 0), (macho::N_OSO, object, 0, 0)].into_iter()
    };
    let end = || [(macho::N_SO, "", 1, 0)].into_iter();
    let section = program.sections().iter().position(|it| it.0 == "__DATA,__bss").unwrap() as u8 + 1;
    let expected = end()
        .chain(source("/src/lib/a.rs/@/", "unit", "/out/a.o"))
        .chain(function("_cold", cold, 4))
        .chain(function("_main", main, 16))
        .chain([(macho::N_STSYM, "_own", section, own), (macho::N_GSYM, "_of_all", 0, 0)])
        .chain(end())
        .chain(source("/abs/", "c.rs", "/lib/libc.rlib(c.o)"))
        .chain(function("_called", called, 4))
        .chain(end());
    let expected: Vec<_> = expected.map(|(kind, name, section, at)| (kind, name.to_owned(), section, at)).collect();
    assert_eq!(program.notes(), expected);
    // They come after its own names, and before those that others see.
    let kinds: Vec<_> = entries(&program.0).iter().map(|it| it.n_type).collect();
    let first = kinds.iter().position(|it| it.is_stab()).unwrap();
    assert!(kinds[..first].iter().all(|it| !it.is_ext()) && first > 0);
    assert!(kinds[first + expected.len()..].iter().all(|it| it.is_ext() && !it.is_stab()));
}

#[test]
fn a_source_that_we_do_not_understand_only_matters_to_debuggers() {
    let object = nothing().section("__DWARF,__debug_info", 0x0200_0000, 0, &[1, 0, 0, 0, 9]).input("a.o");
    let (objects, first) = ([&object], first());
    let program = program(&objects, &[], &first);
    assert!(crate::write(&program).is_ok());
    let reason = crate::write(&Program { is_for_debuggers: true, ..program }).unwrap_err();
    assert_eq!(reason, "a.o: we do not understand what it says for debuggers");
}

#[test]
fn a_program_offers_what_the_shared_part_looks_for() {
    let object = nothing().name("_after", HIDDEN, 4);
    let is_offered = |wants: &[String]| {
        let program = in_two_parts(&[&object.input("a.o")], wants).unwrap();
        let at = program.names().iter().position(|it| it == "_after");
        at.map(|it| !entries(&program.0)[it].n_type.is_pext() && entries(&program.0)[it].n_type.is_ext())
    };
    assert_eq!(is_offered(&[]), None, "nobody uses it");
    assert_eq!(is_offered(&["_after".into()]), Some(true));
    let reason = in_two_parts(&[&object.input("a.o")], &["_nowhere".into()]).err().unwrap();
    assert!(reason.contains("looks for _nowhere"), "{reason}");
}

#[test]
fn the_same_files_make_the_same_program() {
    let object = |code: u32| Maker::new().code(&[code, RET]).name("_main", SHOWN, 0);
    let [one, same, other] = [ZERO, ZERO, ZERO + 32].map(|it| one(&object(it)).0);
    assert_eq!(one, same);
    let identifier = |program: &[u8]| {
        // The command says that it is a list of 24 bytes, and it is the only one like that.
        let at = program.windows(8).position(|it| it == [0x1b, 0, 0, 0, 24, 0, 0, 0]).unwrap();
        program[at + 8..at + 24].to_vec()
    };
    assert_ne!(identifier(&one), identifier(&other));
}

#[test]
fn a_program_says_of_the_system_what_the_last_one_said() {
    let object =
        Maker::new().code(&[BL, BL, RET]).name("_main", SHOWN, 0).note(0, CALL, "_puts").note(4, CALL, "_iconv");
    let program = one(&object);
    let again = First::read(&program.0, "").unwrap();
    let mut expected = first();
    expected.names.retain(|name, _| ["_puts", "_iconv"].contains(&name.as_str()));
    assert_eq!(again, expected);

    // A shared part says the same, and that anybody can have what it wants of a program.
    let mut part = program.0;
    part[12] = macho::MH_DYLIB.0 as u8;
    assert_eq!(First::read(&part, "").unwrap(), expected);
    let iconv = *entries(&part).iter().rev().nth(1).unwrap();
    let at = part.windows(16).position(|it| it == object::bytes_of(&iconv)).unwrap();
    part[at + 7] = 0xfe;
    assert_eq!(First::read(&part, "").unwrap().library("_iconv"), None);

    // In two parts it does not say what is of the shared part, which is another one after each change.
    let object =
        Maker::new().code(&[BL, BL, RET]).name("_main", SHOWN, 0).note(0, CALL, "_puts").note(4, CALL, "_shared");
    let program = in_two_parts(&[&object.input("a.o")], &[]).unwrap();
    let mut again = First::read(&program.0, "@rpath/libstable-").unwrap();
    expected.names.retain(|name, _| name == "_puts");
    assert_eq!(again, expected);
    again.add(First { names: [("_iconv".to_owned(), 1)].into(), ..first() });
    assert_eq!(again.library("_iconv").zip(again.library("_puts")), Some((1, 0)), "both know something");
    let newer = First { libraries: Vec::new(), names: Default::default(), ..first() };
    again.add(newer.clone());
    assert_eq!(again, newer, "the system is another one");
}

/// A shared part that uses `_puts`, with both flags for what others can replace. It brings `_main`.
fn part_with_replaceable() -> Vec<u8> {
    let object = Maker::new().code(&[BL, RET]).name("_main", SHOWN, 0).note(0, CALL, "_puts");
    let mut part = one(&object).0;
    part[12] = macho::MH_DYLIB.0 as u8;
    let flags = u32::from_le_bytes(*part[24..].first_chunk().unwrap());
    let flags = flags | macho::MH_WEAK_DEFINES.0 | macho::MH_BINDS_TO_WEAK.0;
    part[24..28].copy_from_slice(&flags.to_le_bytes());
    part
}

#[test]
fn a_part_that_brings_what_others_can_replace_says_the_same_of_the_system() {
    // As each one of Rust: `compiler_builtins` has names like that, and nobody asks others for them.
    let mut part = part_with_replaceable();
    let main = *entries(&part).iter().find(|it| it.n_sect != 0 && it.n_type.is_ext()).unwrap();
    let at = part.windows(16).position(|it| it == object::bytes_of(&main)).unwrap();
    part[at + 6] |= macho::N_WEAK_DEF.0 as u8;
    assert_eq!(First::read(&part, "").unwrap().library("_puts"), Some(0));
}

#[test]
fn a_part_that_asks_for_what_others_can_replace_has_to_say_something_that_we_know() {
    let asks_for = |name: &str| {
        let mut part = part_with_replaceable();
        ask_weakly(&mut part, "_puts", name);
        First::read(&part, "").map(drop)
    };
    assert_eq!(asks_for("_puts").unwrap_err(), "other images can replace _puts, and we did not know");
    assert_eq!(asks_for("__Znw"), Ok(()), "we refuse whoever uses that");
    assert_eq!(asks_for("_main"), Ok(()), "it is its own");
}

#[test]
fn a_part_has_to_say_what_others_can_replace() {
    let mut part = part_with_replaceable();
    let table = fixups(&part);
    // Another version of the table.
    part[table.start] = 9;
    assert!(First::read(&part, "").is_err());
    // The format from before that table.
    let mut part = part_with_replaceable();
    let command = part.windows(4).position(|it| it == macho::LC_DYLD_CHAINED_FIXUPS.0.to_le_bytes()).unwrap();
    part[command..command + 4].copy_from_slice(&macho::LC_FUNCTION_STARTS.0.to_le_bytes());
    assert!(First::read(&part, "").unwrap_err().contains("does not say what"));
}

#[test]
fn whatever_we_do_not_know_is_refused() {
    let data = |kind: RelocationType, name: &str| {
        nothing().section("__DATA,__data", 0, 3, &[0; 16]).name("_kept", (0, 0x20), 0).note(0, kind, name)
    };
    let code = |word: u32, kind: RelocationType, name: &str| {
        Maker::new().code(&[word, RET]).name("_main", SHOWN, 0).note(0, kind, name)
    };
    let mut flags = nothing();
    flags.flags = 0x2001;
    let with = |command: &[u32]| {
        let mut object = nothing();
        object.commands.push(command.iter().flat_map(|it| it.to_le_bytes()).collect());
        object
    };
    for (object, expected) in [
        (Maker::new().code(&[RET]).name("_other", SHOWN, 0), "nobody defines where the program starts"),
        (flags, "the flags 0x2001"),
        (with(&[0x2d, 16, 1, 0]), "its command 45"),
        (with(&[0x32, 24, 2, 0x10_0000, 0x10_0000, 0]), "it is not for macOS"),
        (nothing().section("__DATA,__mine", 0, 0, &[]), "its section __DATA,__mine"),
        (nothing().section("__DATA,__data", 0, 15, &[]), "a multiple of 2^15"),
        (nothing().section("__TEXT,__cstring", TEXTS, 0, b"abc"), "has no end"),
        (nothing().section("__TEXT,__literal8", NUMBERS, 3, &[0; 12]), "is not whole"),
        (nothing().name("_weak", WEAK, 0), "a.o: other images can replace _weak"),
        (nothing().name("__ZdlPv", SHOWN, 0), "a.o: it replaces for all images __ZdlPv"),
        (code(BL, CALL, "__Znwm"), "other images can replace __Znwm"),
        (nothing().name("_pick", (1, macho::N_SYMBOL_RESOLVER.0), 4), "_pick"),
        (nothing().name("_inside", (1, macho::N_ALT_ENTRY.0), 4), "in the middle of something else: _inside"),
        (nothing().name("_outside", SHOWN, 9), "_outside is outside of its section"),
        (nothing().name("_note", (macho::N_GSYM.0, 0), 0), "for debuggers, such as _note"),
        (code(BL, CALL, "_nowhere"), "nobody asked the system for _nowhere"),
        (code(BL, CALL, "_puts").optional("_puts"), "the program can start without _puts"),
        (code(BL, CALL, "section$start$__TEXT$__text"), "it looks at the program with section$start"),
        (data(ADDRESS, "___dso_handle"), "it looks at the program with ___dso_handle"),
        (code(RET, CALL, "_puts"), "the note 2 of its section __TEXT,__text"),
        (code(ADRP, PAGE, "_puts"), "a.o uses _puts as if it were in the program"),
        (code(ADRP, THREAD_PAGE, "_main"), "something of another kind"),
        (
            code(ADRP, PAGE, "_it")
                .section("__DATA,__thread_vars", THREAD_VARIABLES, 3, &[0; 24])
                .name("_it", LOCAL, 0),
            "something of another kind",
        ),
        (code(ADRP, ADDRESS, "_main"), "the note 0 of its section __TEXT,__text"),
        (data(CALL, "_main"), "the note 2 of its section __DATA,__data"),
        (data(ADDRESS, "_main").note(4, ADDRESS, "_main"), "on top of something else"),
        (data(ADDRESS, "_main").note(12, ADDRESS, "_main"), "on top of something else"),
        (data(ADDRESS, "_main").note(8, ADDRESS, "_main").name("_cut", LOCAL, 12), "cuts an address in two"),
        (nothing().section("__DATA,__data", 0, 0, &[0; 8]).note(0, ADDRESS, "_main"), "at an odd place"),
        // These could end up with one half in each of two pages.
        (nothing().section("__DATA,__data", 0, 2, &[0; 8]).note(0, ADDRESS, "_main"), "at an odd place"),
        (nothing().section("__DATA,__data", 0, 3, &[0; 16]).note(4, ADDRESS, "_main"), "at an odd place"),
        (
            nothing()
                .section("__DATA,__data", 0, 3, &(-0x10_0000_i64).to_le_bytes())
                .name("_kept", (0, 0x20), 0)
                .note(0, ADDRESS, "_main"),
            "something before the program",
        ),
        (code(BL, CALL, "_puts").more(4, 1), "adds something to nothing"),
        (nothing().zeros("__DATA,__bss", ZEROS, 3, 64).note(0, ADDRESS, "_main"), "says that it is zero"),
    ] {
        let reason = refused(&object);
        assert!(reason.contains(expected), "{reason:?} does not say {expected:?}");
    }
}

#[test]
fn a_file_for_another_processor_is_refused() {
    // An Intel, an Apple processor that signs its addresses, and a file that is a program already.
    for (at, byte) in [(4, 7), (8, 2), (12, 2)] {
        let mut file = nothing().bytes();
        file[at] = byte;
        assert_eq!(Input::read("a.o".into(), file).unwrap_err(), "a.o: it is not an object file for arm64");
    }
}

#[test]
fn what_others_can_replace_is_no_obstacle_if_nobody_needs_it() {
    let object =
        |code: &[u32]| Maker::new().code(code).name("_main", SHOWN, 0).name("_weak", WEAK, 8).name("_after", SHOWN, 12);
    let program = one(&object(&[ZERO, RET, RET, RET]));
    assert_eq!(program.symbol("_weak"), None);
    let used = object(&[BL, RET, RET, RET]).note(0, CALL, "_weak");
    assert_eq!(refused(&used), "a.o: other images can replace _weak");
    let kept = object(&[ZERO, RET, RET, RET]).name("_kept", (0, macho::N_NO_DEAD_STRIP.0), 8);
    assert_eq!(refused(&kept), "a.o: other images can replace _weak", "it is there with another name");
}

#[test]
fn only_who_offers_a_name_replaces_the_one_of_the_system() {
    assert!(link(&[&nothing().name("__Znwm", HIDDEN, 0).input("a.o")], &[]).is_ok());
    assert!(link(&[&nothing().name("__ZN3std2rt", SHOWN, 0).input("a.o")], &[]).is_ok(), "it is of Rust");
}

#[test]
fn two_files_with_the_same_name_are_refused() {
    let other = Maker::new().code(&[RET]).name("_main", SHOWN, 0);
    let reason = link(&[&nothing().input("a.o"), &other.input("b.o")], &[]).err().unwrap();
    assert_eq!(reason, "both a.o and b.o define _main");
}

#[test]
fn damaged_files_are_linked_or_there_is_a_reason() {
    let exits = [Exit { size: 24, ..exit("_main", DETAILS, Some(("_personality", "l_list"))) }];
    let object = Maker::new()
        .code(&[BL, ADRP, LDR, ADRP, ADD, RET])
        .name("_main", SHOWN, 0)
        .note(0, CALL, "_used")
        .note(4, SLOT_PAGE, "_environ")
        .note(8, SLOT_OFFSET, "_environ")
        .more(12, 2)
        .note(12, PAGE, "l_text")
        .more(16, 2)
        .note(16, OFFSET, "l_text")
        .section("__TEXT,__cstring", TEXTS, 0, b"one\0two\0")
        .name("l_text", LOCAL, 4)
        .section("__DATA,__const", 0, 3, &[0; 16])
        .name("_table", (0, 0x20), 0)
        .note(8, ADDRESS, "_puts")
        .place(0, 1, 0)
        .zeros("__DATA,__bss", ZEROS, 3, 64)
        .name("_zeros", SHOWN, 0)
        .section("__TEXT,__gcc_except_tab", 0, 2, &[0; 4])
        .name("l_list", LOCAL, 0)
        .exits(&exits)
        .frames(&exits)
        .source("/src", "a.rs");
    let used = Maker::new().code(&[RET]).name("_used", SHOWN, 0);
    let library = library(&[("used.o", &used)]);
    let first = first();
    let whole = object.input("a.o");
    let linked = link(&[&whole], &[&Input::read("lib.rlib".into(), library.clone()).unwrap()]).unwrap().0;
    chispa_vandal::read_damaged(&[object.bytes(), library, linked], move |file| {
        _ = First::read(file, "");
        let Ok(input) = Input::read("damaged".into(), file.to_vec()) else { return };
        let link = |objects: &[&Input], libraries: &[&Input]| {
            _ = crate::write(&Program { is_for_debuggers: true, ..program(objects, libraries, &first) });
        };
        link(&[&input], &[]);
        link(&[&whole], &[&input]);
    });
}
