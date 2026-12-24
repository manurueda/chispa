# The front end

The front end reads the source, expands macros, resolves names, checks types and borrows. It is where Rust gives its guarantees, and with a small edit in a large crate it is often where the time goes.

Nobody can speed it up from outside. So our plan for Phase 5 is modest and collaborative: measure what is repeated, help upstream finish what it has already designed, and leave written what stands in the way of the rest.

## What rustc repeats

rustc already has incremental compilation. It records which results depend on which, and after an edit it recomputes only what changed. But some things fall outside:

| Work | After a one-line edit |
|---|---|
| Start the process, load the compiler | Again, always |
| Read the metadata of dependencies | Again, on demand |
| Read, parse, expand macros, resolve names | [Again, for the whole crate](https://rustc-dev-guide.rust-lang.org/overview.html#queries) |
| Type and borrow checking | Only what depends on the change |
| Save the state for next time | Again, [all of it](https://rustc-dev-guide.rust-lang.org/queries/incremental-compilation-in-detail.html) |
| Crates that depend on this one | Again, even if nothing they can see changed |

[WP-501](../../DELEGATION.md#wp-501-where-the-front-end-spends-an-edit) puts figures on each row.

## The ladder

Four ways to repeat less, from the cheapest to the most ambitious. Each one is worth climbing only if the previous one was not enough.

| Step | Idea | What it avoids | State |
|---|---|---|---|
| 1 | **Stop changes at the crate's edge** | Rebuilding dependents | [Designed upstream](https://goals.rust-lang.org/2026/relink-dont-rebuild.html), waiting for money. [Ohm](https://github.com/astral-experiments/ohm/blob/main/docs/optimizations.md), a fork, already does it. We do [a guess of it](identity-and-keys.md#stopping-early), for provisional answers only. |
| 2 | **Remember macro expansions** | Running macros again | Experimental upstream, for derives |
| 3 | **A process that is already warm** | Starting and reading metadata | [Proposed upstream](https://github.com/rust-lang/compiler-team/issues/1059) on 15 December 2026 |
| 4 | **Keep the whole state between edits** | Nearly everything in the table | Nobody has done it with rustc |

## Stop changes at the crate's edge

Change the inside of a private function, and today every crate that depends on yours is built again. If rustc computed a hash of only what others can see, those crates would not need it. They would just be linked again.

Upstream calls it *relink, don't rebuild*. It estimates gains between 6.7 and 34.7 times on some workspaces, [*calculated, not measured*](https://goals.rust-lang.org/2026/relink-dont-rebuild.html). There is a draft, and it is [blocked on funding](https://github.com/rust-lang/goals/issues/843#issuecomment-7012291062). We think it is the best use of anybody's time or money on this page, and [WP-502](../../DELEGATION.md#wp-502-help-finish-relink-dont-rebuild) is about helping its authors, not about doing it again.

Ohm, a fork of the toolchain, [has a working version](https://github.com/astral-experiments/ohm/blob/main/docs/optimizations.md). In the case it publishes, checking a dependent after a private change took 4.93 seconds with this turned off and 2.16 with it on. Those are its authors' figures, and the same authors warn that Ohm ["may be unsound"](https://github.com/astral-experiments/ohm). It shows that the idea works and gives a second implementation to compare with. That is why, of the engines of others, Ohm is [the first that we want to try](verdicts.md#which-one-first).

The hard part is defining *what others can see*: generic functions, functions that may be inlined, constants, types hidden behind `impl Trait` and automatic traits all leak through the edge. Positions do too: in the upstream draft, a private line added above a public function [counts as a change](https://github.com/rust-lang/rust/pull/156940).

## Macros

A macro is a program that runs inside the compiler. rustc runs it again in every compile, because it cannot know whether the macro read a file, a variable or the clock. rustc has an experimental cache for derives, [which warns that it may give stale results](https://doc.rust-lang.org/nightly/unstable-book/compiler-flags/cache-proc-macros.html).

Knowing what each macro reads solves it, and we want to know that anyway [for the shared cache](untrusted-code.md#watching-what-a-compile-reads). So [WP-504](../../DELEGATION.md#wp-504-remember-what-macros-produced) builds on WP-103.

## Why rustc forgets

rust-analyzer lives for days and answers after each keystroke. rustc is born and dies with each crate. The difference is deep:

| In rustc | Why it prevents keeping state |
|---|---|
| Types and names are kept once in [tables that belong to a session](https://doc.rust-lang.org/nightly/nightly-rustc/rustc_span/struct.SessionGlobals.html) and compared by address | An address means nothing to the next session |
| Results live in [memory that is freed all at once](https://rustc-dev-guide.rust-lang.org/memory.html) | One surviving result keeps everything alive |
| Some intermediate results are consumed when used | They cannot be asked for a second time |
| Positions in files are part of many results | A new line moves everything below it |
| Macros run in the same process | A leak or a crash stays |

None of this is a mistake: it makes a single compile fast. It does mean that a rustc that remembers is a redesign to be done inside the project and with its people. By analogy we estimate **12 to 72 person-months**. We are not starting it. [WP-505](../../DELEGATION.md#wp-505-what-keeps-rustc-from-staying-alive) writes the map that whoever starts it will need.

### What others learned

- **Go's language server** kept everything in memory and later [moved most of it to disk](https://go.dev/blog/gopls-scalability), saving about 75% of its memory.
- **Microsoft's C# compiler server** can be [killed at any time without consequences](https://github.com/dotnet/roslyn/blob/main/docs/compilers/Compiler%20Server.md).
- **Kotlin's compiler daemon** warns that [silent fallback](https://kotlinlang.org/docs/compiler-execution-strategy.html) can make results differ from one machine to another.
- **rustd** keeps one database for all the worktrees of a repository. It takes [1.3 GB for ripgrep and 9.4 GB for a larger project](https://github.com/DioxusLabs/rustd/blob/main/docs/cargo.md).

The last figure is the one that worries us. With 48 GB and eight agents, a compiler that remembers everything for each worktree does not fit.

## One brain

While you edit, rust-analyzer understands your code, and then rustc understands it again. Each has its own memory, and with several worktrees there are several of each. The two projects have been sharing pieces for years: they already use [the same trait solver](https://rustc-dev-guide.rust-lang.org/solve/sharing-crates-with-rust-analyzer.html).

[WP-506](../../DELEGATION.md#wp-506-one-brain-for-the-editor-and-the-build) looks for the next small step, such as making the checks that rust-analyzer launches go through the shared cache.

## A front end from scratch

The most radical option is to write a new one, as Blaze and gccrs are doing. We estimate **120 to 600 person-months** to match rustc: gccrs planned three weeks for name resolution and [needed nearly three years](https://lwn.net/Articles/1095553/). Coding agents have made demonstrations much cheaper. They have not yet made it cheap to be *right* on every crate.

We will not write one. We would rather help the ones that exist to show, day after day, how often they agree with rustc. That is [what this project is for](verdicts.md).

## Open questions

- For a small edit on a Mac, how much is redundant work and how much is necessary?
- Can a process that has already read the metadata be copied safely on macOS?
- How many edits in real histories leave a crate's interface unchanged?
