# RFC 0000: Is this file still a valid program?

- **Status:** draft
- **Author:** Manu Rueda, with Claude
- **Opened:** 2026-12-24
- **Work packages:** WP-403

## The problem

A linked file for macOS is a set of tables that describe each other: where things are in memory, which pointers to adjust, how a panic leaves each function, one hash for each page. Whoever writes one, or changes a few bytes in one, has to keep [all of them](../architecture/image.md#what-must-stay-true) right.

When one of them is wrong, the system says little. The loader refuses the file, or it starts and crashes much later, or everything works until somebody opens a debugger. Many of the rules are written down only in the source of the kernel, the loader, the unwinder and the debugger. Before anybody [patches a program instead of linking it](../../DELEGATION.md#wp-404-patch-instead-of-link), something has to be able to say *this is still right*, and *this does the same as a full link*.

## The proposal

[`chispa-image`](../../crates/chispa-image/src/lib.rs) is a library and a command that read files and never change them.

```text
chispa-image check   [--json] <file>
chispa-image compare [--json] <first> <second>
```

It looks at the arm64 part of programs, libraries and bundles for macOS, whoever linked them. It knows both ways to say which pointers to adjust: the lists of before macOS 12, and the chains since then.

### Three answers, not two

| | `check` | `compare` | Ends with |
|---|---|---|---|
| Everything was looked at, and it is right | `valid` | `equivalent` | 0 |
| Something is wrong | `broken` | `different` | 1 |
| Nothing is wrong in what was looked at, and something was not | `not_checked` | `not_compared` | 2 |

**What it does not understand is never right.** A command that nobody knows, a jump that it cannot follow or an object file that is not there make the third answer, with the reason. A tool that says *valid* when it means *I did not see anything* would be worse than none.

### Rules with names

Each thing that must hold has a name that never changes, so that other tools can rely on it. Its documentation links to the place that enforces it, in the source of Apple's loader or kernel, of LLVM's unwinder or debugger, or of the linker that writes it.

| Family | What must hold |
|---|---|
| `header` | The commands fit, none contradicts another, none is missing and nothing is loaded twice |
| `segments`, `linkedit` | Order, alignment, permissions, and no two things in one place |
| `symbols`, `exports` | Three groups that follow each other, names that end, addresses inside their section |
| `functions` | The list of where they start is complete. Many of the others need it. |
| `fixups` | Each pointer is adjusted once, for the symbol that the code expects, in memory that can be written |
| `start`, `branches` | The program starts at a function, and each thread can get its variables. Each call lands at the start of a function, or at a jump that gets there. |
| `unwind` | Sorted and complete, and what an entry says is what the code of its function saves |
| `debug-map` | Each object file has the time that the program says. Debuggers ignore it if not. |
| `identifier`, `signature` | There is one, and each page has the hash that was signed |

A program can also ask a library for one name, and for the rest by its distance from there, as those of `chispa-link` do. The file does not say what is at that distance, so such a pointer is *not checked*. Comparing with a program that Apple's linker made does look at it.

They go in that order, more or less, because each family trusts the ones before. If the segments are wrong, the rest would be nonsense, and it says that it did not look at it.

One finding for each rule is enough: the first place, and how many more there are.

```json
{"file": "app", "verdict": "broken",
 "broken": [{"rule": "signature/pages", "message": "…", "more": 0}],
 "not_checked": []}
```

### Do two files do the same?

Two linkers put things in different places, so their files never have the same bytes. `compare` starts with what has the same name in both, or the same job, and follows every reference from there. Two functions are the same if their instructions are, without the addresses, and if each address is for the same thing.

There is a third list between *different* and *the same*: **explained**. A linker may put a near address in a register with one instruction and a `nop` instead of two. It may leave out what nobody uses, or keep only one of two equal functions. It may leave other zeros between two things, because each one starts at a round address and the first one is somewhere else. Those are choices, not mistakes, and it names them.

## How it fails

| What happens | What it does | How it is noticed |
|---|---|---|
| The file is damaged, or made to do harm | It is read as data and never run. Nothing is read outside of it, and a small file cannot ask for endless work. | *Broken* or *not checked* |
| It takes something right for wrong | A good patch is thrown away, and somebody links again | Files that work and are *broken*. The rule most likely to do it is `unwind/frame`, which compares code with what the table says about it. |
| It takes something wrong for right | A bad program gets through | The program crashes. Then the rule that is missing gets a name, and a broken file for its test. |
| Apple changes the format | *Not checked*, for what is new. A rule that changes its meaning can become a false alarm. | The tests that check what this Mac's tools build now |
| The two files were linked for different SDKs | `compare/system` calls them different, and it is right | Link both for the same one |
| Crash halfway, full disk, two at once | It keeps nothing, so there is nothing to lose | |

### What it does not look at

- **arm64e**, the variant of Apple's own programs, beyond its tables: its jumps are signed. Those programs are *not checked*.
- **The tables of Objective-C and Swift**, and what the DWARF for unwinding says about functions that also have a compact entry.
- **Object files, before they are linked.** It reads their times and nothing else, so it knows nothing about relocations.
- **It says nothing** about names, kinds and attributes of sections, or about some fields of the signature. This one is a debt: they should be at least *not checked*.
- **Where a constant ends.** Nothing in a program says that. If somebody moves a zero inside of a text, `compare` can take it for one of those that round up the next place. It says so in *explained*, and never of a number at a round address.
- **Names that any library can replace,** like `operator new` of C++, when the program takes them from one library. [Only that library knows](../architecture/image.md#what-other-linkers-know).
- **Any system but macOS.** A program for Linux is not a Mach-O file.

## What we considered instead

- **Do nothing, and run the program.** It finds what crashes at once. It does not find a wrong unwind table until there is a panic, or a wrong debug map until somebody needs it.
- **`codesign --verify`.** It checks the signature, which is one family of these.
- **`dyld_info -validate_only`,** which comes with macOS. It applies the loader's own rules, so what it refuses is broken. We gave it four files that we had broken on purpose: a page that does not match its hash, an unwind table out of order, the wrong time of an object file, and a call to the middle of a function. It said nothing about any of them, because the loader does not look there. It only exists on a Mac, too, and a checker should run where the linkers are developed.
- **Compare the bytes.** Two links of the same objects with two linkers would always be different.
- **A parser of our own.** The `object` library already reads the structures, and `gimli` reads DWARF. Ours is what comes after: whether they agree.
- **Put this in a linker.** It would check itself. The author of a linker who misunderstood a rule would write the same mistake twice.

## Evidence

- [Three small programs](../../crates/chispa-image/tests/files/README.md) linked by Apple's `ld` and by LLVM's linker have an example of everything it looks at. The tests of each family break them on purpose, and expect the name of the rule.
- On a Mac, [`real.rs`](../../crates/chispa-image/tests/real.rs) builds programs with the tools that are installed. What `rustc` and `clang` build is valid. The same objects linked by both linkers do the same. A change in the source is a difference.
- [`fuzz.rs`](../../crates/chispa-image/tests/fuzz.rs) damages those files at random, thousands of times on each run, and expects an answer every time.
- **An indication, with no raw data kept:** one pass over 727 files of a Mac found none broken. 35 were valid. The other 692 had something that it does not look at, mostly because they are arm64e. So for the system's own programs it says little.
- **Nobody outside of Chispa has read this code,** and no linker project has tried it. In Chispa only the tests of [our linkers](../architecture/README.md#crates) use it, and [a comparison of 238 programs](../../experiments/0018-our-own-linker/README.md#are-they-the-same-programs) that found a mistake in it.

If it calls files broken that work, and the reason is not a bug that can be fixed, the rules are ours and not the system's. Then it is of no use as a judge.

## Migration and exit

There is nothing to move. It keeps nothing, and nothing depends on it.

The names of the rules are the interface, together with the three answers and the exit codes. A new rule can turn a file that was *valid* into *broken*, so whoever uses it as a gate should fix its version.

## Open questions

1. Should a section that it does not know make the answer *not checked*? It would be more honest, and almost no real program would be *valid*.
2. WP-404 needs an answer after every patch, in a few milliseconds. This one reads the whole file. Is it enough to check what changed, and who checks that? *It can wait: [we patch nothing](../architecture/image.md#patch-instead-of-link).*
3. Do the linker projects want it as a library, a command, or a set of broken files for their own tests? Task 403.12 is to ask them.
4. Who follows the changes in Apple's sources? They are published months after the system.
