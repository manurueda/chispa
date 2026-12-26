# The image: linking, signing, launching

After the compiler has done its part, somebody has to put the pieces together in one file, sign it, start it and run the tests. For a large project and a small edit these steps can take longer than compiling. On a Mac they have rules of their own.

The work is Phase 4. The order matters: **link less, make fewer new files, and link faster.** We looked at changing the old program instead of linking it, and [we do not do it](#patch-instead-of-link).

## Where the time goes

| Step | What happens | What it depends on |
|---|---|---|
| Link | Reads every object and library, places the code, resolves references, writes the tables | Size of the whole program, not of the edit |
| Sign | A hash for every page of the file | Size of the program. [7 ms for 157 MB](https://github.com/rui314/mold/pull/1697) on an M5 Max: negligible |
| First launch | macOS checks every program it has never seen | Number *and size* of new files |
| Load | The system maps the file and adjusts pointers | Number of libraries and pointers |
| Tests | Your code | |

## Link less

The cheapest link has little to do. If the dependencies live in one dynamic library that rarely changes, each edit links only your code.

Bevy has an option for exactly that, and calls it [the most impactful compilation time decrease](https://bevy.org/learn/quick-start/getting-started/setup/#dynamic-linking). The whole engine becomes one library. It is not for a game that somebody publishes, because the library has to go with it and some optimizations are lost. It needs no new tools, and it also makes the [first launch](#the-first-launch) shorter. What was missing is a way to do it for any project without editing its manifests. There more can break: a static can be there twice, some crates cannot be dynamic libraries, and other functions are inlined. That is [WP-401](../../DELEGATION.md#wp-401-link-less), and it comes first because it may make the rest unnecessary.

[`chispa-link`](../../crates/chispa-link/src/lib.rs) does it below rustc, with the object files that it has already made. So nothing is compiled in another way, and no crate has to be able to be a dynamic library. The part that nobody edits is linked once, and [`quick`](verdicts.md#which-one-first) uses it for all the programs of all the worktrees that have the same dependencies. If one of its rules is not met, the program is linked in one piece. rustc does not even run for a program whose own code is the same: [how that works](../rfcs/0000-shared-cache.md#linking-without-the-compiler).

What is left of each program are the few object files that change. They do not need a linker for everybody, so [`chispa-ld`](../../crates/chispa-ld/src/lib.rs) is one only for them. It never reads the SDK, which is most of what Apple's linker does for a program that small: what it has to know of the system is in what Apple's linker has made, that library and whole programs. A program with something that `chispa-ld` does not know stays whole. [What it saves, and in which programs we compared both](../../experiments/0018-our-own-linker/README.md#result), are indications from one Mac. Its tests [compare](#what-must-stay-true) what both make of the same files. [`CHISPA_LINKER=apple`](../rfcs/0000-shared-cache.md#linking-without-the-compiler) turns it off.

It is only for provisional answers. What stock Rust confirms is linked as always.

## Linkers

Extra time compared with Wild 0.11.0, on an M4 Mac mini, in three programs. **Published** by [the Wild project](https://github.com/wild-linker/wild/blob/main/benchmarks/mac-mini-m4.md), which calls it *very preliminary*:

| Linker | State on arm64 macOS | Extra time |
|---|---|---|
| Wild | Off by default. No debug information yet. | |
| mold | [Since 3.1.0](https://github.com/rui314/mold/releases/tag/v3.1.0), of 24 December 2026, as a beta. The figures are from a version before it. | +19% to +35% |
| Apple `ld` | What everybody uses | +109% to +161% |
| LLD | Not the default for Rust on macOS | +203% to +320% |

On an M3 Max that was busy, LLD made people wait [11 to 32% longer](../../experiments/0010-floors/README.md#larger-programs) than Apple's linker, with a bit over half of its processor time (*an indication*).

None of them links incrementally on a Mac. Wild has begun an incremental mode, [only for Linux on x86-64](https://github.com/wild-linker/wild/blob/7481fb03ad2b580ef04fe8ae261018a8f324ee85/libwild/src/incremental.rs#L17). Since Wild is written in Rust, welcomes contributions and is already the fastest there, it is where our work goes ([WP-402](../../DELEGATION.md#wp-402-linkers-that-work-on-a-mac)). Our own is not one more in this table: it only knows [one case](#link-less).

## What must stay true

A Mach-O file is a set of tables that describe each other. Whoever writes or patches one must keep all of this right:

| Part | Rule | If it breaks |
|---|---|---|
| Segments | Fixed order, 16 KB pages, last one read-only | The loader refuses the file |
| Branches | Reach ±128 MB; beyond that they need an intermediate jump | Wrong code runs |
| Pointers to adjust | One chain per page in the modern format, or a list in the older one | Crash at launch |
| Unwind table | Sorted by address, complete, in `__TEXT` | A panic ends the program without cleaning up |
| Symbols | Local, defined and external ones, in groups | Tools stop working |
| Debug map | Path *and time* of each object file | [The debugger ignores that object](https://github.com/llvm/llvm-project/blob/main/lldb/source/Plugins/SymbolFile/DWARF/SymbolFileDWARFDebugMap.cpp), usually with a warning nobody reads |
| Identifier | Changes when the content changes | Crash reports and debuggers mix up versions |
| Signature | Every page matches its hash | The system kills the program |

[`chispa-image`](../../crates/chispa-image/src/lib.rs) ([WP-403](../../DELEGATION.md#wp-403-image-checker)) checks these rules on any file for arm64, whoever wrote it, and compares two of them function by function. It is useful to every linker project as it is. What it does not understand it reports as *not checked*, never as right. [What it covers and what it does not](../rfcs/0000-image-checker.md) is a draft.

The format of adjusted pointers depends on the oldest macOS version that the program supports. Rust's default, 11.0, produces the older format. From 12.0 on, the newer one, which is harder to patch: rustd [links everything again](https://github.com/DioxusLabs/rustd/blob/ebcd234a02f769e380875b8b80e18164bba1b353/docs/platforms.md?plain=1#L128) in that case, and Roc [asks the linker for the older one](https://github.com/roc-lang/roc/blob/34a1cb187a9d767e2b4f487fa06269fedb60a60f/src/cli/macho/HostPrelink.zig#L5).

### What other linkers know

On 25 December 2026 we read how mold, which is written in Rust now, and Wild write a program for macOS. *All of this is code. We have not run them.* Where they do something else than [our own linker](../../crates/chispa-ld/src/lib.rs) or LLVM's, this is who is right by Apple's sources. Its older linker is public, and the one of today is not.

| What | Who does what | By Apple's sources |
|---|---|---|
| A program that uses `operator new` of C++, or another name that programs can replace | mold [lets the loader look for it everywhere](https://github.com/rui314/mold/blob/7a88ce3f815e630f912d5d078120aeaf47fa635e/macho/symbol.rs#L565). Wild takes it [from its library](https://github.com/wild-linker/wild/blob/7481fb03ad2b580ef04fe8ae261018a8f324ee85/libwild/src/macho_writer.rs#L1459). | mold. The [older linker](https://github.com/apple-oss-distributions/ld64/blob/f60a74eaa2c99585de1dc0f2820e7a9f8aaf522c/src/ld/OutputFile.cpp#L2911) does the same, and the header [has to say it](https://github.com/apple-oss-distributions/ld64/blob/f60a74eaa2c99585de1dc0f2820e7a9f8aaf522c/src/ld/HeaderAndLoadCommands.hpp#L673). |
| A program that has its own | mold [says so in the header](https://github.com/rui314/mold/blob/7a88ce3f815e630f912d5d078120aeaf47fa635e/macho/symbol.rs#L551) | mold. If not, the loader [does not look at the program](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/dyld/JustInTimeLoader.cpp#L723), and the libraries of the system keep theirs. |
| The end of the unwind table | mold writes [one more](https://github.com/rui314/mold/blob/7a88ce3f815e630f912d5d078120aeaf47fa635e/macho/chunks/unwind_info.rs#L331) than the end of the last function, as the [older linker](https://github.com/apple-oss-distributions/ld64/blob/f60a74eaa2c99585de1dc0f2820e7a9f8aaf522c/src/ld/passes/compact_unwind.cpp#L261) does. Wild, LLVM and we write [the end](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/lld/MachO/UnwindInfoSection.cpp#L691). | Both work: the unwinder looks for the instruction before the one where a call returns |
| The part of the program that the signature calls code | mold takes [only `__text`](https://github.com/rui314/mold/blob/7a88ce3f815e630f912d5d078120aeaf47fa635e/macho/chunks/code_signature.rs#L204). Wild, LLVM and we take [all of `__TEXT`](https://github.com/llvm/llvm-project/blob/ea432da4cd3077502f71d2852d9d789018537e1d/lld/MachO/SyntheticSections.cpp#L1987). | Both work: on a Mac the kernel [does not use it there](https://github.com/apple-oss-distributions/xnu/blob/f6217f891ac0bb64f3d375211650a4c1ff8ca1ea/bsd/kern/ubc_subr.c#L4335) |
| The first values of the variables of each thread | mold, Wild and we give both sections [the same alignment](https://github.com/wild-linker/wild/blob/7481fb03ad2b580ef04fe8ae261018a8f324ee85/libwild/src/macho.rs#L2597). mold also checks that [nothing is between them](https://github.com/rui314/mold/blob/7a88ce3f815e630f912d5d078120aeaf47fa635e/macho/passes.rs#L5364). | The loader takes [all that is from the first to the last](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/libdyld/ThreadLocalVariables.cpp#L68), whatever it is |
| What runs before the program starts | mold and Wild write [distances](https://github.com/wild-linker/wild/blob/7481fb03ad2b580ef04fe8ae261018a8f324ee85/libwild/src/macho_writer.rs#L399), and we write pointers | [Both are right](https://github.com/apple-oss-distributions/dyld/blob/fd8d0c4d52320ebf64db34f3cb280310d905c5ae/mach_o/Image.cpp#L566) |

The first two are what `chispa-ld` did wrong, or did not refuse, when only tests used it. `chispa-image` checks the second one. **It does not check the first one:** in the five programs of today's linker that we looked at, the table of symbols does not say which names can be replaced, so only the library knows.

## Patch instead of link

After an edit inside one function, a few hundred bytes change in a file of many megabytes. To link everything again looks like a waste. Can the old program be changed instead?

It can, and **we do not do it**. On 24 December 2026 we read how others do. *All of this is from their code and documents, and the times are claimed. We have run none of them.*

| On a Mac with an Apple processor | After an edit | It links everything again if |
|---|---|---|
| [rustd](https://github.com/DioxusLabs/rustd/blob/ebcd234a02f769e380875b8b80e18164bba1b353/docs/architecture.md?plain=1#L165) | In a copy of the last full link, the new functions go [behind all the rest](https://github.com/DioxusLabs/rustd/blob/ebcd234a02f769e380875b8b80e18164bba1b353/docs/platforms.md?plain=1#L122), and each old one now starts with a jump to the new one. ripgrep: [41.5 ms instead of 89.3](https://github.com/DioxusLabs/rustd/blob/ebcd234a02f769e380875b8b80e18164bba1b353/docs/reports/MACOS.md?plain=1#L138). | The new code [uses a thread-local](https://github.com/DioxusLabs/rustd/blob/ebcd234a02f769e380875b8b80e18164bba1b353/crates/rustd/src/splice/macho.rs#L1041) or needs something new of a library, [a static grew, or somebody else changed the file](https://github.com/DioxusLabs/rustd/blob/ebcd234a02f769e380875b8b80e18164bba1b353/docs/reports/MACOS.md?plain=1#L40), or the project asks for [macOS 12 or later](#what-must-stay-true) |
| Blaze, the version that is out, only for `blaze build` | In a copy, it changes [only code](https://github.com/indexable-inc/blaze/blob/383e7f5fbb64feb04d624d967d9d57f57949ca17/crates/blaze-export/src/inplace_patch.rs#L1), in its place. Each function has [at least twice the room it needs](https://github.com/indexable-inc/blaze/blob/383e7f5fbb64feb04d624d967d9d57f57949ca17/crates/blaze-export/src/layout.rs#L2476). | [Anything else changes](https://github.com/indexable-inc/blaze/blob/383e7f5fbb64feb04d624d967d9d57f57949ca17/crates/blaze-export/src/inplace_patch.rs#L133): a function more or less, data, an import. Or a function with an entry in the unwind table [grows](https://github.com/indexable-inc/blaze/blob/383e7f5fbb64feb04d624d967d9d57f57949ca17/crates/blaze-export/src/inplace_patch.rs#L882). |
| Blaze, the version that is coming | It writes the whole program. The code that patches [refuses unwind tables](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/codegen/macho.zig#L529), and only its own test uses it. | |
| [Roc](https://github.com/roc-lang/roc/blob/34a1cb187a9d767e2b4f487fa06269fedb60a60f/src/cli/macho/PatchLink.zig), a language of its own | What does not belong to the user is linked once. All the code of the user goes behind it again, after each edit. | What does not belong to the user changes |

No general linker does it there. Wild has begun, for Linux on x86-64 and [without debug information](https://github.com/wild-linker/wild/blob/7481fb03ad2b580ef04fe8ae261018a8f324ee85/libwild/src/incremental.rs#L17).

What they teach:

- **The code is the easy part. The tables are what breaks,** and only when something panics or somebody debugs. rustd first listed its new unwind tables in a segment of its own. On macOS 15 the loader looks for them in `__TEXT` and nowhere else, so every patched program [ended at its first panic](https://github.com/DioxusLabs/rustd/pull/5). Now it [keeps room for them there](https://github.com/DioxusLabs/rustd/blob/ebcd234a02f769e380875b8b80e18164bba1b353/crates/rustd/src/splice/macho.rs#L16). What a debugger sees in such a program on a Mac, [it has not checked](https://github.com/DioxusLabs/rustd/blob/ebcd234a02f769e380875b8b80e18164bba1b353/docs/platforms.md?plain=1#L134).
- **What is left out is common.** Blaze links everything when a function that has an entry in the unwind table grows. With the usual panics rustc [asks for an entry for every function](https://github.com/rust-lang/rust/blob/20ddd01716a87c0fcf06ae4752d85a4abc15bcdf/compiler/rustc_session/src/session.rs#L1136).
- **One of the two is leaving it.** Blaze's design [took it out](https://github.com/indexable-inc/blaze/blob/383e7f5fbb64feb04d624d967d9d57f57949ca17/docs/plan/design/run.md?plain=1#L176) of `run`, and what it exports is to be ["written whole"](https://github.com/indexable-inc/blaze/blob/383e7f5fbb64feb04d624d967d9d57f57949ca17/docs/plan/design/run.md?plain=1#L263).

### Two parts instead

What we do is to [link less](#link-less): a library with what nobody edits, and a part with what changes, which is linked whole each time.

There is a third way: the last full build in one library, only the functions that changed in another, and a table that sends each call to the newest one. Dioxus does it [inside of a program that is running](https://github.com/DioxusLabs/dioxus/blob/6fb42d6b6444db1606b198111ce5cc4eb26fb058/packages/subsecond/subsecond/src/lib.rs#L46). It says that it changes [only the crate with `main.rs`](https://github.com/DioxusLabs/dioxus/blob/6fb42d6b6444db1606b198111ce5cc4eb26fb058/packages/subsecond/subsecond/src/lib.rs#L67), and that the program crashes [if it meets a type with another layout](https://github.com/DioxusLabs/dioxus/blob/6fb42d6b6444db1606b198111ce5cc4eb26fb058/packages/subsecond/subsecond/src/lib.rs#L94).

| | Patch a copy | Only what changed, and a table | Two parts |
|---|---|---|---|
| What stays from one edit to the next | The program, and where everything is in it | The last full build, and the table | The library. Of the part that changes, nothing. |
| Where it can be wrong | In every table, and in each kind of edit that it learns | In each static, type and generic that two versions share | In [what a program can notice of being in two parts](../../crates/chispa-link/src/lib.rs). We look for that before linking. |
| What it costs while it runs | A jump more for each function that changed, or a table for every call | A table for every call | The same, but only for calls to the library |
| What macOS has to check at the first launch | All of the copy: 230 ms for 30 MB | The tiny library: 80 ms | The part that changes: 90 ms for 2 MB |

*The last row is arithmetic with [the rule for first launches](#the-first-launch), for a terminal that is not exempt.*

With two parts there is little left to save. Patching the part that changes would save copying and signing a few megabytes, 1 or 2 ms for each program. The third way would save up to 10 ms of its first launch. *Both are estimated.* For that we would keep an index of where each function is, and a second way to be wrong. So [we patch nothing](../decisions.md).

**Nothing wears out, so nobody has to tidy up.** A patched program needs a full link from time to time, because its spare room ends. Here the part that changes is always new, the library is linked again when something in it changes, and stock Rust links everything when it confirms.

**We would look at this again if** linking the part that changes cannot meet [the gate of Phase 4](../roadmap.md#phase-4-patch).

### Rules for whoever writes one of these files

1. **Always a new file.** Write it, and rename it into place. macOS [remembers the signature of a file](https://developer.apple.com/documentation/security/updating-mac-software) and may reject one that was modified after it was seen.
2. **Flush what was written through memory** before anybody runs it, or the system may compare the signature with old pages. Roc has [the call that is needed](https://github.com/roc-lang/roc/blob/34a1cb187a9d767e2b4f487fa06269fedb60a60f/src/cli/link_output.zig#L343).
3. **The unwind tables are sections of `__TEXT`,** and the segment that lists them is `__TEXT` too. macOS 26 goes by the name that the section has, and macOS 15 by the segment (*claimed*, by rustd). With another one everything works until there is a panic, and not on every Mac.
4. **Anything unusual is a full link,** with the reason in the output.
5. **[The checker](../rfcs/0000-image-checker.md) decides** during development, on every file. When we trust it, on a sample.

## Signature

Every program on Apple silicon must be signed. A signature without identity is enough, and linkers add it. It holds one hash per page, so whoever patches a file only needs new ones for the pages that changed. That is elegant and nearly useless: hashing everything takes milliseconds.

## The first launch

The first time macOS sees a program, it checks it for malware. The most careful public measurement we found is [the Vango project's](https://github.com/kixel-ai/rust2/blob/main/bench/build/README.md#macos-first-launch), on macOS 27.2.1 and an M5 Pro. It gives a simple rule: **about 80 ms, plus 5 ms for each MB.**

| A new program | First launch | With the terminal exempt |
|---|---|---|
| Empty | 87 ms | 2 ms |
| 150 MB | 895 ms | 5 ms |
| A real one of 139 MB, with debug information | 792 ms | 14 ms |
| A small one that uses 150 MB in a library macOS already knows | 85 ms | |

On [our own Mac](../../experiments/0022-the-first-launch/README.md#one-program), an M3 Max with macOS 27.0, it is some 150 ms and 5.6 for each MB (*an indication*). Older reports point the same way: [0.48 to 3.88 s with the check and 0.06 to 0.14 without](https://nnethercote.github.io/2025/09/04/faster-rust-builds-on-mac.html) for build scripts on an Intel laptop, and [about 180 ms against 9](https://github.com/rust-lang/cargo/pull/15908) for an empty program on an M2.

The second one adds that the scanner works one program at a time, so that several agents would wait in one queue. On our Mac that is not so: 16 new programs that started at once had all ended in 178 ms (*an indication*). `cargo test` starts one after another, and then they took 2.5 s.

### macOS can look before

macOS looks through a program when somebody starts it, and whoever has started it waits. But it also looks when somebody asks whether a file may be loaded as a library. That is what Apple's loader asks for every library, and it can be asked about a program too. macOS goes on when whoever asked has ended, and the launch finds a program that is known already.

So **Chispa asks about each new program with tests as soon as it is there.** It does the same for the programs that those tests start, and for the library of each macro, which is a new file for macOS also if it comes from our cache. Behind plain `cargo` it does so too, if `RUSTC_WRAPPER` is Chispa. Everybody gets it ([D42](../decisions.md)). After an edit in hexyl, `cargo test` with our cache [waits a third less](../../experiments/0022-the-first-launch/README.md#after-an-edit) than before, and `chispa test` a fifth less (*indications*).

- **Nothing is looked at less.** It is the same look, by the same system, with its own rules. Only the moment is another one.
- **It does not help where a program starts as soon as it is linked,** such as `cargo run`, a build script or an example in the documentation.
- **Apple does not say that asking has this effect.** If a new macOS does it in another way, a first launch takes as long as it did, and nothing else is worse.

### A terminal that is exempt

There is an official way out, meant for developers: allow the terminal in *Privacy & Security → Developer Tools*. Programs started from it are not scanned. It is a security decision and belongs to you. `chispa doctor` tells you which situation you are in; it will never change it.

Do not assume that your agents are exempt because your terminal is. In the same report, an agent started by a background service paid the full price, even with its application on the list. Finding out who is really exempt is part of [WP-106](../../DELEGATION.md#wp-106-first-launch-without-the-queue).

One consequence for our design: programs inherit the permission from whoever starts them, and a daemon started by the system may not have it. So **the tests that you wait for are launched by the command you typed.** Those of a confirmation run behind, from a process that your command left there. Nobody has checked yet which permissions macOS gives it.

## Fewer new files

macOS charges for each new file, so the best saving is not to make it.

- **Dependencies in a library** that rarely changes. In the table above, 150 MB add about 800 ms inside the program and nothing in a library that macOS already knew. That is [WP-401](../../DELEGATION.md#wp-401-link-less), again.
- **One test program instead of thirty.** Cargo builds a program for each file in `tests/`, and every one is linked, signed and checked. Projects can join them by hand, and [we do not do it for them](#one-test-program-instead-of-thirty).

We had planned a third way: a process that stays alive and loads only the new tests. The Vango project measured that too, and it saves nothing. macOS checks a new library exactly like a new program. It is no longer in the plan.

Even a build that changes nothing makes a new file today. On a Mac, Cargo copies the finished program again, and macOS [checks it again](https://github.com/rust-lang/cargo/issues/17467): about 130 ms for a tiny one. On our Mac the first launch of such a copy takes [26 to 29 ms](../../experiments/0022-the-first-launch/README.md#one-program), if macOS knows the program that it was made from (*an indication*). Cargo [stopped copying](https://github.com/rust-lang/cargo/pull/17847) in December, and it should reach stable Rust with 1.102, in February 2027. Test programs were never copied, so nothing changes for them.

### One test program instead of thirty

By the rule above, `cargo test` waits about 4 seconds for thirty new programs of 10 MB, because it starts one after another (*estimated*). If [macOS has looked before](#macos-can-look-before), most of that wait is gone, and nobody has to join anything. When Cargo joined the files of its own tests, they compiled [three times faster and took five times less disk](https://matklad.github.io/2021/02/27/delete-cargo-integration-tests.html). So we looked whether [`quick`](verdicts.md#which-one-first) could do it for its provisional answers, without touching the project. **It will not.** These are indications, from 24 December 2026, with the versions that the projects had that week.

**It helps few projects.** We asked Cargo how many test programs there are above a library in 34 public projects, taking the library with most of them. If each package joined its files, the middle one would go from 28 programs to 19. In 8 of the 34 more than half would go away: in tokio 262 would be 12, in serde 24 would be 4. In 17 it would be less than one in ten, because their programs are in many packages, and the files of two packages cannot be joined.

**What it saves is small.** In bat, on Linux with 4 processors, we joined 8 files by hand. After an edit inside a function `chispa test` took 10.9 to 11.3 seconds instead of 11.5 to 12.2, in three tries of each. Everything was linked one second earlier, and then the longest tests decided, as before. In tokio, which has most to win, we do not know: 190 of its 191 files compile together, but 32 of them have a test that fails when they share a process, and what we joined of the rest had not ended once after ten minutes. And an edit in one test file of serde took 1.3 seconds instead of 0.13, because all the files are compiled again.

**What it changes cannot be hidden.** Of 177 files in 34 packages, 112 compiled when somebody put them together as modules. The others say `crate::`, bring their own harness, or have attributes that only count at the top of a crate. And in those that compile:

- the name of each test gets longer, and so does everything made of it: filters, `--exact`, `module_path!()`, snapshots of insta, the targets of tracing. A test of rayon starts its own program with the name of another test, and does not find it;
- they share a process. In rayon a test that wants to be the first to start the threads was too late. Running each one in its own process mends that, and on a Mac it costs a launch for each test.

**One wrong answer costs more than all of it.** If stock Rust contradicts `quick` once, `quick` is off in that repository until somebody trusts it again.

What helps every project is already there or on its way: [linking less](#link-less), not running [what nothing has touched](sharing.md#results-of-tests), and programs that macOS [has looked through before](#macos-can-look-before) somebody starts them. We would look at it again if Cargo offered it, or if a new way to check programs made each file cost much more. You can [do it by hand](../slow-builds.md#6-and-after-compiling).

## How it earns trust

All of this is for programs in two parts. The first four have begun, in [the tests of `chispa-link`](../../crates/chispa-link/tests/cargo/boundaries.rs) and in [four projects on one Mac](../../experiments/0018-our-own-linker/README.md#are-they-the-same-programs), where nobody has started a program from a debugger yet. The fifth has run on one Mac: [207 commits and small edits of four projects](../../experiments/0024-real-commits/README.md#on-a-mac), with 1,346 programs in two parts, and nothing was wrong because of them (*an indication*).

1. **The checker,** on every image, against the table above.
2. **Comparison** with a full link of the same objects: same functions, same code in each one, references to the same targets.
3. **Execution:** the project's tests, a panic that goes through both parts, a debugger session with a script.
4. **Repetition:** thousands of links in a row with the same file name, launching after each one.
5. **Replay** of real histories, with a full link next to each one in two parts.

## Open questions

- How much does an edit spend linking and launching on a Mac, with the three workloads? There are [estimates](../estimates.md), and [indications for ripgrep](../../experiments/0018-our-own-linker/README.md#after-an-edit).
- How long is the queue when several agents launch new programs at once?
- Would a permanent linker process gain anything over starting a fast one each time?
