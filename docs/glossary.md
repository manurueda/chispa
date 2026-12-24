# Glossary

Words this project uses with a precise meaning. If a document uses one differently, that is a bug in the document.

## Chispa's own terms

| Term | Meaning |
|---|---|
| **Verdict** | An answer about one exact version of the source: does it build, do its tests pass. The project's main metric is the time from an edit to its verdict. |
| **Provisional** | A verdict given by a fast engine and not yet confirmed. Enough to go on working, not enough to commit. |
| **Confirmed** | A verdict that stock rustc agrees with, on the same snapshot. |
| **Contradicted** | A verdict that stock rustc disagrees with. |
| **Engine** | Anything that can turn a snapshot into an answer: stock Cargo, our own `quick`, Ohm, Forge, Blaze or rustc with Cranelift. |
| **Adapter** | What lets Chispa talk to one engine: a few lines inside Chispa, or [a small program](adding-an-engine.md) beside it. |
| **Ledger** | The record of how often each engine agreed with rustc, for each repository. |
| **Referee** | The tool that replays edits through an engine or a cache, looking for answers that differ from a clean build. |
| **Shadow copy** | A second copy of a worktree where confirmations run without disturbing you. |
| **Stock rustc** | The version that the project pins, unmodified, with any settings that rustc itself offers. |
| **Snapshot** | An immutable view of a workspace at one instant: file contents, configuration and toolchain. Every request names the snapshot it wants an answer for. |
| **Task** | One unit of work with known inputs and outputs. For a shared cache it is one rustc invocation. |
| **Task key** | A hash of everything that can influence a task's result. Same key, same result. |
| **Lookup key** | The part of the task key known before the task runs. It finds candidates; the recorded inputs decide whether one of them really matches. |
| **Record** | What the store remembers about a finished task: its inputs, its outputs by content hash, its diagnostics and what it cost. |
| **Store** | The local collection of immutable blobs and records shared by all worktrees of one user. |
| **Path-neutral** | Compiled so that the worktree's location does not appear in the output. |
| **Single flight** | When several clients ask for the same task at the same time, it runs once and everybody gets the result. |
| **Admission** | Deciding whether a ready task may start now, given free memory and cores. |
| **Permit** | What a compiler holds while it runs, so that all the builds of the machine together fit in it. |
| **Relink** | Linking the programs again after an edit that other crates cannot see, without compiling those crates. |
| **Under review** | A worktree with the code of somebody else. It takes what the others have compiled, and they get nothing from it. |
| **Oracle** | A clean build of the same snapshot with stock rustc. It is right by definition. |
| **Gate** | The written condition for leaving a phase. |
| **Stop condition** | The written condition for abandoning one. |

## Compiler terms

| Term | Meaning |
|---|---|
| **HIR, THIR, MIR** | rustc's successive representations of a program. MIR, the last before code generation, is a control-flow graph per function; borrow checking runs on it. |
| **Query** | A function inside rustc whose result is memoised and whose dependencies are tracked. rustc's incremental compilation is built on queries. |
| **Red-green marking** | rustc's way of deciding what to recompute: a query is green if all its inputs are unchanged, or if recomputing them gave the same result. |
| **Early cutoff** | Stopping the propagation of a change when a recomputed result turns out equal to the old one. |
| **Monomorphisation** | Compiling a separate copy of a generic function for each set of concrete types. |
| **CGU** | Codegen unit: the group of functions handed to the back end together. Changing one function recompiles its whole unit. |
| **Interner** | A table that keeps one copy of each distinct type or string so that comparing them is comparing pointers. In rustc it lives as long as one compilation. |
| **`.rmeta` / `.rlib`** | A crate's metadata, and an archive with metadata plus object code. Dependents need the first to type-check and the second to link. |
| **SVH** | Strict version hash: identifies the exact version of a crate's interface and contents. |
| **Dep-info** | The `.d` file where rustc lists the source files it read and the environment variables it looked at with `env!`. |
| **Pipelining** | Starting to compile a crate as soon as its dependencies' metadata is ready, before their object code is. |
| **Jobserver** | A pool of tokens, inherited from GNU make, that limits how many threads a tree of build processes uses. |

## macOS terms

| Term | Meaning |
|---|---|
| **Mach-O** | The format of executables, libraries and object files on macOS. |
| **Ad-hoc signature** | A code signature with no identity behind it. Every arm64 executable needs at least this. |
| **CodeDirectory** | The part of a signature that lists one hash per page of the file. |
| **Compact unwind** | Apple's dense table for unwinding the stack, with DWARF as a fallback for complicated functions. |
| **Debug map** | Entries in an executable that point to the object files holding its debug information. |
| **Chained fixups** | The modern encoding of pointers that the loader has to adjust, stored inside the data pages themselves. |
| **Range-extension thunk** | A small piece of code the linker inserts when a branch target is farther than ±128 MB. |
| **Copy-on-write clone** | A file copy that shares its blocks with the original until one of them is written. APFS does this with `clonefile`. |
| **QoS class** | Quality of service: the hint that tells the scheduler how urgent a thread is, and so which kind of core it prefers. |
| **Physical footprint** | The memory macOS charges to a process, including compressed pages. |
| **XProtect** | The malware scanner that can inspect an executable the first time it runs. |
