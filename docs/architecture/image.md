# The image: linking, signing, launching

After the compiler has done its part, somebody has to put the pieces together in one file, sign it, start it and run the tests. For a large project and a small edit these steps can take longer than compiling. On a Mac they have rules of their own.

The work is Phase 4. The order matters: **link less, link faster, patch, and only then avoid launching.**

## Where the time goes

| Step | What happens | What it depends on |
|---|---|---|
| Link | Reads every object and library, places the code, resolves references, writes the tables | Size of the whole program, not of the edit |
| Sign | A hash for every page of the file | Size of the program. [7 ms for 157 MB](https://github.com/rui314/mold/pull/1697) on an M5 Max: negligible |
| First launch | macOS may scan a program it has never seen | Number of *new* programs |
| Load | The system maps the file and adjusts pointers | Number of libraries and pointers |
| Tests | Your code | |

## Link less

The cheapest link has little to do. If the dependencies live in one dynamic library that rarely changes, each edit links only your code.

Bevy tells its users to do exactly that, and calls it [the most impactful compilation time decrease](https://bevy.org/learn/quick-start/getting-started/setup/#dynamic-linking). It needs no new tools. What is missing is a way to do it for any project without editing its manifests, and an account of what breaks: duplicated statics, crates that cannot be dynamic libraries, different inlining. That is [WP-401](../../DELEGATION.md#wp-401-link-less), and it comes first because it may make the rest unnecessary.

## Linkers

Extra time compared with Wild 0.11.0, on an M4 Mac mini, in three programs. **Published** by [the Wild project](https://github.com/wild-linker/wild/blob/main/benchmarks/mac-mini-m4.md), which calls it *very preliminary*:

| Linker | State on arm64 macOS | Extra time |
|---|---|---|
| Wild | Off by default. No debug information yet. | |
| mold, development version | Returned in October 2026, not released | +19% to +35% |
| Apple `ld` | What everybody uses | +109% to +161% |
| LLD | Not the default for Rust on macOS | +203% to +320% |

None of them links incrementally on a Mac. Wild has an incremental mode, but [only for x86-64 Linux](https://github.com/wild-linker/wild/blob/main/libwild/src/incremental.rs). Since Wild is written in Rust, welcomes contributions and is already the fastest there, it is where our work goes ([WP-402](../../DELEGATION.md#wp-402-linkers-that-work-on-a-mac)).

## What must stay true

A Mach-O file is a set of tables that describe each other. Whoever writes or patches one must keep all of this right:

| Part | Rule | If it breaks |
|---|---|---|
| Segments | Fixed order, 16 KB pages, last one read-only | The loader refuses the file |
| Branches | Reach ±128 MB; beyond that they need an intermediate jump | Wrong code runs |
| Pointers to adjust | One chain per page in the modern format, or a list in the older one | Crash at launch |
| Unwind table | Sorted by address, complete | A panic ends the program without cleaning up |
| Symbols | Local, defined and external ones, in groups | Tools stop working |
| Debug map | Path *and time* of each object file | [The debugger ignores that object](https://github.com/llvm/llvm-project/blob/main/lldb/source/Plugins/SymbolFile/DWARF/SymbolFileDWARFDebugMap.cpp), usually with a warning nobody reads |
| Identifier | Changes when the content changes | Crash reports and debuggers mix up versions |
| Signature | Every page matches its hash | The system kills the program |

`chispa-image` ([WP-403](../../DELEGATION.md#wp-403-image-checker)) checks these rules on any file, whoever wrote it. We build it before patching anything, and it is useful to every linker project as it is.

The format of adjusted pointers depends on the oldest macOS version that the program supports. Rust's default, 11.0, produces the older format. From 12.0 on, the newer one, which is harder to patch: the existing tools that patch Mach-O files [fall back to a full link](https://github.com/DioxusLabs/rustd/blob/main/docs/platforms.md) in that case.

## Patch instead of link

After an edit inside one function, a few hundred bytes change in a file of many megabytes. Two projects patch arm64 Mach-O files today: [rustd](https://github.com/DioxusLabs/rustd/blob/main/docs/platforms.md) for Rust, and [Roc](https://github.com/roc-lang/roc/pull/12867) for its own language. No general linker does.

```mermaid
flowchart TB
  F["Full link<br/>records where each function went<br/>and who refers to it"] --> P["Program + index"]
  E["Edit: one function changed"] --> Q{"Does the new code<br/>fit in its place?"}
  P --> Q
  Q -- yes --> R["Replace it"]
  Q -- no --> M["Put it in spare room,<br/>redirect its callers"]
  R --> T["Update unwind table, debug map,<br/>identifier and signature"]
  M --> T
  T --> C{"Checker<br/>accepts it?"}
  C -- yes --> N["Rename over the old file"]
  C -- no --> F
  Q -- "not a kind of change<br/>we understand" --> F
```

There is another way to avoid a link: **layers.** Keep the dependencies in one library, the last full build of your code in another, and put only the changed functions in a third, tiny one. The program starts as a new process, and a table sends each call to the newest version. Nothing is patched, every file is signed normally and each test run starts clean. The price is a table on every call, and one more library for macOS to look at. WP-404 compares both before building either.

Rules for the design:

1. **Always a new file.** Clone the old one, change the clone, rename it into place. macOS [remembers the signature of a file](https://developer.apple.com/documentation/security/updating-mac-software) and may reject one that was modified after it was seen.
2. **Flush what was written through memory** before signing, or the system may compare the signature with old pages. The Roc project documents [the call that is needed](https://github.com/roc-lang/roc/pull/12867).
3. **Anything unusual is a full link,** with the reason in the output. Start with changes inside function bodies. New functions come next, and changes to data later.
4. **The checker decides** during development, on every patch. When we trust it, on a sample.
5. **Tidy up now and then.** Spare room runs out and moved code is slower. A full link in the background fixes both.

## Signature

Every program on Apple silicon must be signed. A signature without identity is enough, and linkers add it. It holds one hash per page, so after a patch only the pages that changed need new ones. That is elegant and nearly useless: hashing everything takes milliseconds. We hash everything until a measurement says otherwise.

## The first launch

The first time macOS sees a program it may scan it for malware. Published figures: build scripts took [0.48 to 3.88 seconds with the scan and 0.06 to 0.14 without](https://nnethercote.github.io/2025/09/04/faster-rust-builds-on-mac.html) on an Intel laptop from 2019; an empty program on an M2 took [about 180 ms the first time against 9](https://github.com/rust-lang/cargo/pull/15908).

The second source adds a detail that matters to us: the scanner works **one program at a time**. A Rust project with 30 test files produces 30 new programs per build. With several agents, they all wait in the same queue, and nothing on screen says so.

There is an official way out, meant for developers: allow the terminal in *Privacy & Security → Developer Tools*. Programs started from it are not scanned. It is a security decision and belongs to you. `chispa doctor` will tell you which situation you are in; it will never change it. We have not found figures for macOS 26 or 27, so [WP-106](../../DELEGATION.md#wp-106-first-launch-without-the-queue) starts by measuring.

One consequence for our design: programs inherit the permission from whoever starts them. A daemon started by the system may not have it. So **tests are launched by the command you typed, never by the daemon.**

## A resident test host

If launching is what hurts, stop launching: keep a process alive with the dependencies loaded, give it a small library with the new tests, and run them there. Tools for hot reloading already load new Rust code into a running program, [with limits](https://docs.rs/subsecond/latest/subsecond/): the layout of data cannot change.

For tests we can do better than hot reloading, because no state has to survive. The host would load the dependencies once and copy itself for each run, so that every run starts clean. Whether macOS allows that safely, once frameworks are involved, is the first question of [WP-406](../../DELEGATION.md#wp-406-tests-in-a-process-that-is-already-running). It is the most speculative item in this phase.

## How it earns trust

1. **The checker,** on every image, against the table above.
2. **Comparison** with a full link of the same objects: same functions, same code in each one, references to the same targets.
3. **Execution:** the project's tests, a panic through patched, moved and new functions, a debugger session with a script.
4. **Repetition:** thousands of patches in a row on the same file name, launching after each one.
5. **Replay** of real histories, with a full link next to every patch.

## Open questions

- How much does an edit spend linking and launching on a Mac, with the three workloads? See [estimates](../estimates.md).
- Does the system scan libraries loaded into a running process?
- Would a permanent linker process gain anything over starting a fast one each time?
