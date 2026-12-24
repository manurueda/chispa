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
| **Snapshot** | One version of the source, named by what its files contain. Every verdict says which one it is about. |
| **Environment** | What is around the source and can change an answer: the toolchain, the linker, the configuration, the variables, and files that Git ignores. |
| **Task** | One unit of work with known inputs and outputs. For a shared cache it is one rustc invocation. |
| **Lookup key** | A hash of everything that is known before a task runs. It finds candidates; the recorded inputs decide whether one of them really matches. |
| **Record** | What the store remembers about a finished task: its inputs, its outputs by content hash, its diagnostics and what it cost. |
| **Store** | The local collection of immutable blobs and records shared by all worktrees of one user. |
| **Path-neutral** | Compiled so that the worktree's location does not appear in the output. |
| **Permit** | What a compiler holds while it runs, so that all the builds of the machine together fit in it. |
| **Relink** | Linking the programs again after an edit that other crates cannot see, without compiling those crates. |
| **Under review** | A worktree with the code of somebody else. It takes what the others have compiled, and they get nothing from it. |
| **Oracle** | A clean build of the same snapshot with stock rustc. It is right by definition. |
| **Gate** | The written condition for leaving a phase. |
| **Stop condition** | The written condition for abandoning one. |

## Compiler terms

| Term | Meaning |
|---|---|
| **MIR** | The last form that a program has inside rustc before code generation: a control-flow graph per function. Borrow checking runs on it. |
| **Query** | A function inside rustc whose result is memoised and whose dependencies are tracked. rustc's incremental compilation is built on queries. |
| **Monomorphisation** | Compiling a separate copy of a generic function for each set of concrete types. |
| **`.rmeta` / `.rlib`** | A crate's metadata, and an archive with metadata plus object code. Dependents need the first to type-check and the second to link. |
| **Dep-info** | The `.d` file where rustc lists the source files it read and the environment variables it looked at with `env!`. |
| **Jobserver** | A pool of tokens, inherited from GNU make, that limits how many threads a tree of build processes uses. |

## macOS terms

| Term | Meaning |
|---|---|
| **Mach-O** | The format of executables, libraries and object files on macOS. |
| **Debug map** | Entries in an executable that point to the object files holding its debug information. |
| **Copy-on-write clone** | A file copy that shares its blocks with the original until one of them is written. APFS does this with `clonefile`. |
| **Physical footprint** | The memory macOS charges to a process, including compressed pages. |
