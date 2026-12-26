# The front end

The front end reads the source, expands macros, resolves names, checks types and borrows. It is where Rust gives its guarantees, and with a small edit in a large crate it is often where the time goes.

Nobody can speed it up from outside. So our plan for Phase 5 is modest and collaborative: measure what is repeated, help upstream finish what it has already designed, and leave written what stands in the way of the rest.

## What rustc repeats

rustc already has incremental compilation. It records which results depend on which, and after an edit it recomputes only what changed. But some things fall outside:

| Work | After a one-line edit |
|---|---|
| Start the process, load the compiler | Again, always: [some 4 ms](../../experiments/0008-a-compiler-that-waits/) on Linux and [23 on a Mac](../../experiments/0008-a-compiler-that-waits/#on-a-mac) (*indications*) |
| Read the metadata of dependencies | Again, on demand |
| Read, parse, expand macros, resolve names | [Again, for the whole crate](https://rustc-dev-guide.rust-lang.org/overview.html#queries) |
| Type and borrow checking | Only what depends on the change |
| Save the state for next time | Again, [all of it](https://rustc-dev-guide.rust-lang.org/queries/incremental-compilation-in-detail.html) |
| Crates that depend on this one | Again, even if nothing they can see changed |

**How much that is.** We made [nine kinds of edits in three projects](../../experiments/0016-what-rustc-repeats/), on Linux. In `cargo check`, between 39 and 90% of what rustc did it had done already, and the largest part of that is reading the source again. Of the queries that ran, 1 to 8% gave another answer that we can see (*indications*). [On a Mac](../../experiments/0016-what-rustc-repeats/#on-a-mac) it is much the same, but starting rustc is 16 to 75% of a check, and when there is code to keep, a quarter goes into hard links.

## The ladder

Five ways to repeat less, from the cheapest to the most ambitious. Each one is worth climbing only if the previous one was not enough. This is how they were on 25 December 2026:

| Step | Idea | What it avoids | State |
|---|---|---|---|
| 1 | **Stop changes at the crate's edge** | Rebuilding dependents | [In review upstream](#stop-changes-at-the-crates-edge). [Ohm](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/docs/optimizations.md#1-avoid-rebuilding-dependents-after-private-changes), a fork, already does it. We do [a guess of it](identity-and-keys.md#stopping-early), for provisional answers only. |
| 2 | **Remember macro expansions** | Running macros again | [Experimental upstream](#macros), for derives |
| 3 | **Load and save less** | Reading and writing all that rustc remembers of the crate | [A prototype upstream](#load-and-save-less) |
| 4 | **A process that is already warm** | The same, and starting | [Accepted upstream](#a-process-that-stays), as an experiment |
| 5 | **Keep the whole state between edits** | Nearly everything in the table | [Nobody has done it](#why-rustc-forgets) with rustc |

The most that each one could save of rustc's time in `cargo check`, if it cost nothing and alone, [on Linux](../../experiments/0016-what-rustc-repeats/#the-most-that-each-idea-could-save) (*indications*):

| Step | hexyl | ripgrep | wasm-tools |
|---|---|---|---|
| 1. Not compiling what is above | Nothing: it is one crate | 0 to 54% | 0 to 98% |
| 2. Macros | 0 to 1% | 1 to 2% | 2 to 18% |
| 3. Loading and saving | 7 to 13% | 12 to 20% | 11 to 19% |
| 4. A warm process | 23 to 33% | 12 to 20% | 18 to 30% |
| 5. All that is repeated | 39 to 65% | 53 to 90% | 55 to 86% |

## Stop changes at the crate's edge

Change the inside of a private function, and today every crate that depends on yours is built again. If rustc computed a hash of only what others can see, those crates would not need it. They would just be linked again.

**How often that happens.** Somebody [went through about 200 commits](https://github.com/rust-lang/cargo/issues/14604#issuecomment-4371471225) of five large projects. Of the crates that changed, between 66% (Zed) and 95% (Nushell) had changed nothing that others see. *Claimed* by the author of a tool that skips them, which reads the source and does not see everything. We [counted twelve projects](../../experiments/0015-edits-that-stop-at-the-edge/) with our own rules, which are more careful: a third, from 12% in serde to 63% in Nushell.

**Where it is.** Upstream calls it *relink, don't rebuild*. It estimates gains between 6.7 and 34.7 times on some workspaces, [*calculated, not measured*](https://goals.rust-lang.org/2026/relink-dont-rebuild.html). There is [a draft](https://github.com/rust-lang/rust/pull/156940). On 11 December 2026 its reviewer [had read all of it](https://github.com/rust-lang/rust/pull/156940#issuecomment-7626945659). It goes in by parts: first the hash and the tests, and then it learns to leave out more and more. [A first small one](https://github.com/rust-lang/rust/pull/167253) is in. The person who writes it [still looks for money](https://github.com/rust-lang/goals/issues/843#issuecomment-7012291062). Of [what is missing](https://github.com/rust-lang/rust/issues/158844), this matters most to us:

- Cargo knows nothing of it. Until it does, nobody skips anything.
- An incremental build in which nothing has changed takes about 25% longer.
- Positions count as something that others see. A private line above a public function [is a change](https://github.com/rust-lang/rust/pull/156940).
- A crate cannot use the generic functions that another one has compiled already, so it compiles them again.
- Some errors say less, because rustc leaves out what is private and then cannot name it.

We think it is the best use of anybody's time or money on this page, and [WP-502](../../DELEGATION.md#wp-502-help-finish-relink-dont-rebuild) is about helping its authors, not about doing it again.

**What Ohm does.** Ohm, a fork of the toolchain, [has a working version](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/docs/optimizations.md#1-avoid-rebuilding-dependents-after-private-changes), with Cargo included. Its hash leaves out what is private and keeps the positions that whoever calls can see. If a macro asks for a position in another crate, Cargo compiles the crate that used it every time. A program that only has to be linked again is made [from the objects that it kept](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/docs/optimizations.md#2-relink-executables-without-recompiling-them), after checking each one. In the case it publishes, checking a dependent after a private change took 4.93 seconds with this turned off and 2.16 with it on. Those are its authors' figures, and the same authors warn that Ohm ["may be unsound"](https://github.com/astral-experiments/ohm). It shows that the idea works and gives a second implementation to compare with. That is why Ohm [comes first](verdicts.md#which-one-first) among the engines of others.

**The hard part** is defining *what others can see*: generic functions, functions that may be inlined, constants, types hidden behind `impl Trait` and automatic traits all leak through the edge.

## Macros

A macro is a program that runs inside the compiler. rustc runs it again in every compile, because it cannot know whether the macro read a file, a variable or the clock.

Three do keep what a macro made. None of them sees what it read:

| | It is used again if | What to look out for |
|---|---|---|
| rustc, [with an option of nightly](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/src/doc/unstable-book/src/compiler-flags/cache-proc-macros.md), only for derives | The macro, its input and [their positions](https://github.com/rust-lang/rust/pull/167948) are the same | It warns of stale results. Also, what the macro [declares](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_expand/src/proc_macro_server.rs#L509) is lost when it does not run, so Cargo would not look at it the next time (*code*). |
| [rust-analyzer](https://github.com/rust-lang/rust-analyzer/blob/ccf1f4271bd2c72c4e70e963361b5c093e00cbbf/crates/hir-expand/src/proc_macro.rs#L274) | The macro, its input, the variables of the crate and the directory are the same, and [the positions and the text](https://github.com/rust-lang/rust-analyzer/blob/ccf1f4271bd2c72c4e70e963361b5c093e00cbbf/crates/load-cargo/src/lib.rs#L608) that the macro asked for | What the macro declares does arrive, and [nobody looks at it](https://github.com/rust-lang/rust-analyzer/blob/ccf1f4271bd2c72c4e70e963361b5c093e00cbbf/crates/proc-macro-api/src/bidirectional_protocol/sender.rs#L187) (*code*) |
| Ohm | You have [written its name in a list](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/docs/optimizations.md?plain=1#L825) | It is you who promise that it reads nothing |

The gain so far is small. With rustc's option, checking a crate full of `serde` in which nothing had changed took [some 5.4 s instead of 6](https://github.com/rust-lang/rust/pull/145354) (*claimed*). In those of rustc's own benchmarks that it changed at all, it was [0.7% less work on average](https://github.com/rust-lang/rust/pull/145354#issuecomment-3247054833), and 7.8% at best (*published*, September 2025).

**So we recommend rustc's option to nobody, and Chispa never sets it.** If a derive reads a file or a variable, and that changes, the program can stay as it was, even if the derive has declared it. We have seen it on Linux, with derives of ours and with two that people use. `chispa doctor` says so where somebody has set it. For whoever sets it all the same:

- **Our cache shares nothing.** It does not know the option, and [what it does not understand it does not share](sharing.md#what-ours-does-not-share). What rustc remembers of a macro stays in the worktree where it ran. On a machine of GitHub with Linux, a second worktree of octocrab was ready in 41 s without the option and in 129 s with it (*measured* on 25 December 2026, one build each, an indication).
- **A confirmation does not notice.** Stock Rust compiles with the same option, on top of what it built before. It makes the same mistake as `quick`, so nobody has a doubt, and the confirmed answer can be wrong: we have seen a failure that was none, and a pass of a test that fails from nothing. Only [one in a hundred](verdicts.md#a-clean-build-is-the-judge) begins from nothing.

**What can be done today is to make them run faster.** Cargo compiles macros, and what they use, [without optimising](https://github.com/rust-lang/cargo/blob/6b5fa4792519f6f5da5af5cc67d7f00ae8170532/doc/book/src/reference/profiles.md?plain=1#L492). `opt-level = 1` under `[profile.dev.build-override]` changes that, and it is stable. Not 2 or 3: there [some versions of Rust compile correct code wrongly](../supported.md#versions-of-rust), and a macro writes the code of all the other crates. It costs a longer first build, which a shared cache pays only once. What it gives after an edit is little: 6 to 8% less waiting in a library that is almost only types for `serde`, and nothing in a program with a hundred structures of settings, for a first build that takes 32 and 47% longer ([indications from Linux](../../experiments/0014-settings-of-stock-rust/README.md)). So Chispa does not do it by itself.

### What a key needs

To share crates, it is enough to know [what all the macros of a crate read](untrusted-code.md#watching-what-a-compile-reads), together. To keep each expansion apart, this has to be in its name:

1. **The macro.** The content of its library and of those that it opens, and which of its macros it is.
2. **Its input.** The tokens, which of them are stuck together, and for an attribute, what is between its brackets.
3. **What it asked rustc, with the answers.** A macro can ask for the line, the column, the file and the text of its input. Only what it asked for counts: if it did not ask for the line, it can move.
4. **What it read by itself, with its content.** Files, folders, links and variables, and what it looked for and did not find.

The last two are known only after it has run once. So the name [has two steps](identity-and-keys.md#two-steps-because-inputs-are-known-late), like that of a crate.

Three rules go with it:

- **To use it again is to say again what it said:** its messages, and the files and variables that it declared.
- **What depends on chance, the clock, the network or another program is never kept.**
- **Every position in the result says from which token of the input it comes.** Then the lines are right after a move.

**One thing nobody can see from outside:** what a macro remembers from one call to the next. If it counts its calls in a variable, each expansion depends on those before. Only a new process for each call would avoid that, or a new WebAssembly instance.

We are not writing this cache. A stock rustc has no place for it: whoever calls rustc can give it a crate that is already compiled, and not a macro that is already expanded. If rustc gets one, this is what we would ask of it. If we ever write it, [an RFC](../rfcs/README.md) comes first.

## Load and save less

After an edit, rustc reads what it remembers of the crate, and at the end it writes all of it again. On 20 December 2026 the author of *relink, don't rebuild* published [an experiment](https://github.com/rust-lang/rust/pull/167948) that writes only what changed. From that it also works out several lists that rustc makes again for the whole crate, such as which functions to generate. This is one small edit in Cargo itself, without optimising, on Linux. *Claimed* by its author:

| Processor time, in ms | Today | With the experiment |
|---|---|---|
| Read, expand macros, resolve names | 956 | 964 |
| Load and save what it remembers | 322 | 49 |
| Check types and borrows | 308 | 42 |
| Everything else | 1,260 | 273 |
| **Total** | **2,846** | **1,328** |

It is a proof of concept, written mostly by an assistant, and not meant to be merged. Its author wants to make it a project goal. Rust built [a compiler with it](https://github.com/rust-lang/rust/pull/167948#issuecomment-7906100272) for its benchmarks, `099e342a`, and has [the one just before](https://perf.rust-lang.org/compare.html?start=47a8f579a69d8698076118bb70e11452ce91d6b3&end=099e342adb55536bd409a4ad1007c7ad4cd9ffc7), `47a8f579`. For Linux both can be [downloaded](https://github.com/kennytm/rustup-toolchain-install-master), so whoever wants to try it does not have to build rustc. Rust's own benchmarks agree in the direction: on average it [runs 14% fewer instructions, and takes 11% more memory](https://github.com/rust-lang/rust/pull/167948#issuecomment-7906100272).

It changes our plan in two ways:

- **With several agents, state in files is better than state in a process.** A new worktree can start from a file that another one left, and [our cache does that today](../rfcs/0000-shared-cache.md#what-rustc-remembers). What a process remembers only helps whoever talks to it.
- **The first row is what remains.** It goes from a third of the time to 73%. Remembering macros takes away a part of it. For the rest, resolving names would have to go on from where it was. That is in [Rust's plan for fast builds](https://github.com/rust-lang/goals/blob/cdf6e1e6f4bad39d76262bc2f73bcf0715307847/src/2026/roadmap-fast-builds.md), and we have not found who does it. [A goal that has its money](https://github.com/rust-lang/goals/issues/620) takes that part of rustc to pieces for another reason, and calls it speculative.

## A process that stays

On 15 December 2026 [a daemon was proposed](https://github.com/rust-lang/compiler-team/issues/1059) as an experiment, and ten days later it was accepted: a process for each crate, which keeps in memory what rustc now writes to disk. Its author estimates 25% less for checking ripgrep after an edit, and 23% for Cargo. All of that is loading and saving, which the experiment above does with files. Keeping the metadata of other crates in memory too would add 5%.

We do not build one. A project of fifty crates in eight worktrees would be four hundred processes, and somebody has to decide which ones leave when memory runs out. What we have for the proposal is what the start costs: [4 to 5 ms on Linux](../../experiments/0008-a-compiler-that-waits/), and [20 to 23 on a Mac](../../experiments/0008-a-compiler-that-waits/#on-a-mac), so there it may give more than its author estimates.

## More threads

Since 14 November 2026 nightly reads and checks a crate with two threads. Stable uses one, and has no option to change it. Rust will watch it [for a few months](https://blog.rust-lang.org/2026/11/16/enabling-parallel-frontend-on-nightly/) before it does the same with stable. *Published* there, mostly as averages:

| Less waiting with | 2 threads | 4 | 8 |
|---|---|---|---|
| `check` of one crate, from nothing | 22% | 38% | 44% |
| Debug build of one crate, from nothing | 14% | 29% | 36% |
| `check` of Cargo and all it uses, on 8 cores | 4% | 13% | 16% |

After an edit it is 3 to 5%. We tried it with stable Rust and the option of nightly, on 4 cores with Linux. Eight threads made `check` after an edit [from 19% shorter to 9% longer](../../experiments/0016-what-rustc-repeats/#one-two-and-eight-threads), and took 15 to 59% more processor time (*indications*). What is still open:

- Expanding macros, resolving names and lowering the syntax use one thread. That is just what rustc repeats after every edit. The last one had several for a day in December, and [builds got slower](https://github.com/rust-lang/rust/pull/166977).
- Between checking and LLVM much still waits for one thread. Choosing what to compile [has begun to use several](https://github.com/rust-lang/rust/pull/166685), and [more of it](https://github.com/rust-lang/rust/pull/166732) and [making the code for LLVM](https://github.com/rust-lang/rust/pull/166135) are open. Their authors say that both together build ripgrep's last crate in half the time. *Claimed*, and only for a compiler that uses several threads.
- It gains little beyond eight threads, and takes more memory.
- Messages can come out in another order, and some programs are not the same twice. Our [referee](../../crates/chispa-referee/README.md) does not look at the order of messages.

**With several agents, do not expect much.** The third row says why: when there are other crates to compile, the cores are already busy.

## One front end for `check`, build and test

`cargo check`, `cargo clippy` and `cargo test` do much of the same work with your own crates, and none of them uses what another one did. [A goal of 2026](https://github.com/rust-lang/goals/issues/641) wants to change that in twelve months, and has part of its money. Ohm does it already. By its own figures [the first check after a build](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/docs/optimizations.md#3-reuse-builds-during-checks) of uv takes 9 seconds instead of 56. [In a loop of edits](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/docs/optimizations.md#4-reuse-checks-during-builds) it gains nothing: 5.80 seconds, and 5.72 without it. *Claimed.*

So we wait. With a shared cache, that first check is there as soon as one worktree has done it.

## Why rustc forgets

rust-analyzer lives for days and answers after each keystroke. rustc is born and dies with each crate. What it finds out is in memory that is freed all at once, and everything in there points to the rest by address. A new line moves the position of all that is below it. And macros run in the same process, so a leak or a crash stays.

**[What a rustc keeps, and for how long](rustc-state.md)** is the whole list, with what could stay from one compile to the next and what could not. It also says why a rustc that has read the metadata cannot be copied on macOS.

None of this is a mistake: it makes a single compile fast. It does mean that a rustc that remembers is a redesign to be done inside the project and with its people. By analogy we estimate **12 to 72 person-months**. We are not starting it.

### What others learned

- **rust-analyzer** gets everything out of one database, and a change [stops whoever is computing](https://github.com/rust-lang/rust-analyzer/blob/ccf1f4271bd2c72c4e70e963361b5c093e00cbbf/docs/book/src/contributing/architecture.md#cancellation). It writes nothing to disk, although [people have asked since 2020](https://github.com/rust-lang/rust-analyzer/issues/4712), so each start begins from nothing.
- **Go's language server** kept everything in memory and later [moved most of it to disk](https://go.dev/blog/gopls-scalability), saving about 75% of its memory.
- **Microsoft's C# compiler server** can be [killed at any time without consequences](https://github.com/dotnet/roslyn/blob/main/docs/compilers/Compiler%20Server.md).
- **Kotlin's compiler daemon** goes to another way of compiling when it cannot be reached, and its guide warns that doing so [in silence](https://kotlinlang.org/docs/compiler-execution-strategy.html) can give builds that are not the same each time.
- **rustd** keeps one database for all the worktrees of a repository. It takes [1.3 GB for ripgrep and 9.4 GB for a larger project](https://github.com/DioxusLabs/rustd/blob/main/docs/cargo.md).

The last figure is the one that worries us. With 48 GB and eight agents, a compiler that remembers everything for each worktree does not fit.

## One brain

While you edit, rust-analyzer understands your code, and then rustc understands it again. Each has its own memory, and with several worktrees there are several of each.

**They share code, and not what they find out.** rust-analyzer is built with [eight crates of rustc](https://github.com/rust-lang/rustc-dev-guide/blob/1401453ed913ed28a2e7439798005821757a97d5/src/solve/sharing-crates-with-rust-analyzer.md?plain=1), and the trait solver is one of them. The plan is [to move more there](https://github.com/rust-lang/rustc-dev-guide/blob/1401453ed913ed28a2e7439798005821757a97d5/src/solve/sharing-crates-with-rust-analyzer.md?plain=1#L257). We have found no plan for one to use what the other already knows about your program. *Code*, looked at on 24 December 2026.

**One rust-analyzer for several worktrees** does not exist yet. One of its maintainers [has proposed](https://github.com/rust-lang/rust-analyzer/issues/22765) a single process for all the editors and agents of a toolchain. What nobody has settled is who decides what an open file says. A smaller step is written and [waits for a review](https://github.com/rust-lang/rust-analyzer/pull/23544): two checkouts that are open in the same process would have their dependencies only once. For one project that is 1.9 GB instead of 3.1 (*claimed*). Whoever wants to help would do best to start there.

**What we do** is that nobody compiles for the second time what the editor has checked. [Its checks go through our cache](../supported.md#rust-analyzer), and an agent that asks the same question in a terminal finds the answer there. So an agent needs no rust-analyzer of its own to know what is wrong. With eight worktrees opened at once, the first check took [14 s instead of 68](../../experiments/0006-rust-analyzer-in-each-worktree/README.md), and after an edit 3.6 s with us and without us. A day before, on another machine, it was 26 s instead of 80, and 5.8 instead of 4.1 after an edit (*indications*, on Linux).

## A front end from scratch

The most radical option is to write a new one, as Blaze and gccrs are doing. We estimate **120 to 600 person-months** to match rustc: gccrs planned three weeks for name resolution and [needed nearly three years](https://lwn.net/Articles/1095553/). Coding agents have made demonstrations much cheaper. They have not yet made it cheap to be *right* on every crate.

We will not write one. We would rather help the ones that exist to show, day after day, how often they agree with rustc. That is [what this project is for](verdicts.md).

## Open questions

- For a small edit on a Mac, how much is redundant work and how much is necessary?
- How many edits in real histories leave a crate's interface unchanged? [The one figure that we have](#stop-changes-at-the-crates-edge) comes from a tool that guesses it.
- What does a rustc cost on a Mac that has nothing to do? On Linux it takes [some 9 ms](../../experiments/0008-a-compiler-that-waits/), and one that starts early saves 4 or 5 of them (*indications*).
