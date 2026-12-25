# Architecture

Chispa sits between the person or agent who edits and the compilers that answer. It asks a fast engine first, asks stock rustc to confirm behind it, and never lets the two be confused. It also shares what is compiled between all the worktrees of a person.

This is the map. Each part has a chapter with the reasons, the rules and what we do not know yet. The [presentation](https://manurueda.github.io/chispa/) tells the same story in slides.

**What is built, on 24 December 2026:** the command, the confirmation behind it, a first fast engine of our own and the shared cache. They have tests, and we have started to use them on this repository. The [table of chapters](#the-chapters) says what is still only a plan.

```mermaid
flowchart TB
  subgraph who["Who asks"]
    P["You"]
    A1["Agent in worktree 1"]
    A2["Agent in worktree 2"]
  end
  subgraph chispa["Chispa: what we write"]
    S["Snapshots<br/>which exact source is this about?"]
    O["Scheduler<br/>what runs now, what waits?"]
    C["Comparison<br/>do both answers agree?"]
    L[("Ledger<br/>how often was each engine right?")]
  end
  subgraph engines["Engines"]
    F["Fast<br/>quick, which is ours, or<br/>Ohm, Forge, rustc with Cranelift"]
    R["Stock rustc and Cargo"]
  end
  K[("Shared cache<br/>chispa-cache")]
  P & A1 & A2 --> S --> O
  O -- "first" --> F
  O -- "behind" --> R
  F -- "provisional" --> C
  R -- "confirms" --> C
  C --> L
  L -- "which engine to trust" --> O
  F & R <--> K
```

## Principles

1. **The reference is stock rustc.** The version your project pins, unmodified. Everything else is an opinion until rustc confirms it.
2. **Reuse before writing.** If a tool does it, we adopt it. If it nearly does it, we improve it there. We write only what nobody offers. The shared cache is the exception, and [D21](../decisions.md) says why.
3. **Say what you do not know.** "I cannot tell" is a valid answer everywhere. A guess is a bug.
4. **Fall back to what works.** If anything of ours fails, plain Cargo runs. Removing Chispa changes nothing in your project.
5. **Count everything.** Work done in the background is work. Times without the correctness of the result are not results.
6. **Nothing that needs special permissions.** No root, no system extension, no account.

## The chapters

| Chapter | The question it answers | Phase | Today |
|---|---|---|---|
| [Fast answers, confirmed](verdicts.md) | How can we use engines that are fast and not yet proven? | 2 | Works |
| [Sharing work between worktrees](sharing.md) | How do several agents avoid compiling the same thing? | 1 | Works |
| [The other caches](other-caches.md) | Is there one that does it better than ours? | 1 | Read, not run |
| [Identity and keys](identity-and-keys.md) | When may a result from elsewhere be used here? | 1 | Works for whole crates. The rest is a plan. |
| [Correctness](correctness.md) | What does "right" mean, and how do we check it? | All | Works. What is about new back ends and patched images is a plan. |
| [Untrusted code](untrusted-code.md) | What can a macro, a script or a strange branch do? | All | Works, except the sandbox |
| [The back end](back-end.md) | Is it worth generating code faster? | 3 | A plan |
| [The image](image.md) | Why does linking and launching take so long on a Mac? | 4 | The checker works, and so does linking less, for fast answers. The rest is a plan. |
| [The front end](front-end.md) | What does rustc repeat after each edit? | 5 | We [guess](identity-and-keys.md#stopping-early) what an edit shows to other crates, for fast answers. The rest is a plan. |
| [What a rustc keeps, and for how long](rustc-state.md) | Could something of a compile live longer than it? | 5 | An analysis |
| [GPU and Neural Engine](accelerators.md) | Could the rest of the chip help? | 6 | An analysis |

If you read only one, read the first.

## What already exists

The first draft of this project planned to write most of this table. Looking at what appeared during 2026 changed that. State on 25 December 2026: we looked again at each one, at least at what it says of itself, its newest changes and its licence. What we say of the caches comes from reading their code, and we have run none of those yet. We have run Ohm, Forge, Cranelift and Blaze under Chispa, which [asks the first three](../engines.md):

| Project | What it does | How we use it | Licence |
|---|---|---|---|
| [kache](https://github.com/kunobi-ninja/kache) | Shares compiled crates between worktrees, compiles each thing once, limits jobs by memory | We planned to adopt it, and [wrote our own](../decisions.md). It is the one to [compare ours with](sharing.md#what-we-need-from-this-layer). | Apache-2.0 |
| [mbx](https://github.com/jdx/mr-boxington) | The same, without a resident process | The same comparison. A piece of ours [is adapted from it](sharing.md#how-ours-works). | MIT |
| [Corgi](https://github.com/zed-industries/corgi), [Mitts](https://github.com/alex09x/mitts) | Replace Cargo for building: one cache for the whole Mac and one limit for their own processes. Corgi also refuses undeclared reads and does not repeat tests that passed. | Compare with the two above. [What each adds](sharing.md#the-other-tools). | MIT; MIT or Apache-2.0 |
| [Ohm](https://github.com/astral-experiments/ohm) | A fork of rustc and Cargo, by Astral, that repeats less after each edit and shares work between worktrees | [Fast engine](../engines.md#ohm), and a source of ideas for the [front end](front-end.md) | MIT or Apache-2.0 |
| [Forge](https://github.com/0xtlt/forge) | A new back end for rustc, with a shared cache | [Fast engine](../engines.md#forge), only for `check` because of [wrong code](verdicts.md#engines) | MIT or Apache-2.0 |
| [Blaze](https://github.com/indexable-inc/blaze) | A new Rust compiler, very fast by its own account | Its ideas, and perhaps some of its parts: [our analysis](../blaze.md). As an engine, [not for now](../engines.md#blaze-and-why-chispa-does-not-ask-it). | MIT or Apache-2.0 |
| [rustd](https://github.com/DioxusLabs/rustd) | A resident daemon that compiles only the functions that changed | Nothing for now, because [nobody maintains it](../decisions.md) | MIT or Apache-2.0 |
| [Cranelift for rustc](https://github.com/rust-lang/rustc_codegen_cranelift) | Generates code faster, with the real front end | [Fast engine](../engines.md#rustc-with-cranelift). Help [a fix for its panics](https://github.com/rust-lang/rustc_codegen_cranelift/pull/1716) on macOS. | MIT or Apache-2.0 |
| [TPDE](https://github.com/tpde2/tpde) | Generates code faster still, on Linux | Nothing for now: [others are taking it to macOS](../roadmap.md#what-happens-to-its-81-tasks) | Apache-2.0 with exception |
| [Wild](https://github.com/wild-linker/wild) | A fast linker written in Rust | Help it finish macOS | MIT or Apache-2.0 |
| [mold](https://github.com/rui314/mold) | A fast linker, now in Rust too. It [links for macOS](https://github.com/rui314/mold/blob/7a88ce3f815e630f912d5d078120aeaf47fa635e/README.md?plain=1#L20). | As a reference: [what it knows](image.md#what-other-linkers-know) | MIT |
| [nextest](https://github.com/nextest-rs/nextest) | Runs tests, one process each | Its approach to running and timing tests | MIT or Apache-2.0 |
| [Rustlantis](https://github.com/cbeuw/rustlantis), [ABI Cafe](https://github.com/Gankra/abi-cafe) | Find wrong code in compilers | Run them on Apple silicon. Nobody has changed ABI Cafe since June 2025. | MIT or Apache-2.0 |
| [Cargo](https://github.com/rust-lang/cargo/issues/5931) | Is designing a cache for the whole user account | Follow, help, and retire what it replaces | MIT or Apache-2.0 |

How far each effort is, inside the Rust project too, and who does it: [what others are doing](../upstream.md).

**Not found in any of them:** a fast provisional answer that stock rustc confirms in the background, with contradictions reported. That is the gap. Two projects did something close to it and removed it. [Why, and what we do differently](verdicts.md#others-have-tried).

Apache-only code cannot simply be copied into a project that also offers the MIT licence, so improvements to kache go to kache. [What we reuse and how](../blaze.md#how-we-reuse) has the rules.

## Crates

They are in [`crates/`](../../crates), and none of them is published yet. Together they have more than 160,000 lines, and there are more of tests than of program.

| Crate | What it does | Package |
|---|---|---|
| `chispa` | The command, and the process that confirms behind it | [WP-204](../../DELEGATION.md#wp-204-the-chispa-command) |
| `chispa-snapshot` | Names a version of the source and keeps shadow copies | [WP-203](../../DELEGATION.md#wp-203-snapshots-and-shadow-copies) |
| `chispa-engine` | The interface that engines implement, the rules that each one must pass, the adapters, and `quick` | [WP-202](../../DELEGATION.md#wp-202-engine-interface-with-stock-cargo-as-the-first-engine) |
| `chispa-verdict` | Keeps the verdicts, compares two answers, counts trust and decides when to confirm | [WP-205](../../DELEGATION.md#wp-205-confirm-at-the-right-moment), [WP-206](../../DELEGATION.md#wp-206-contradictions) |
| `chispa-cache` | The shared cache. Cargo runs it in the place of rustc. | [WP-101](../../DELEGATION.md#wp-101-a-shared-cache) |
| `chispa-store` | Files by the name of what is in them, for all the worktrees of a person | [WP-101](../../DELEGATION.md#wp-101-a-shared-cache) |
| `chispa-edge` | Reads in the source whether an edit changes a crate, or what it shows to the others, for [relinks](identity-and-keys.md#stopping-early) | [WP-502](../../DELEGATION.md#wp-502-help-finish-relink-dont-rebuild) |
| `chispa-link` | Links the programs of fast answers in two parts, and again without rustc | [WP-401](../../DELEGATION.md#wp-401-link-less) |
| `chispa-ld` | A linker for the smaller of those parts, on a Mac with an Apple processor. It knows nothing else | [WP-401](../../DELEGATION.md#wp-401-link-less) |
| `chispa-witness` | Writes down what a test program looks at, so that one that passed does not have to run again | [WP-211](../../DELEGATION.md#wp-211-run-only-the-tests-that-matter) |
| `chispa-reach` | Says which tests of a program can reach what an edit has changed, by what is in its object files | [WP-211](../../DELEGATION.md#wp-211-run-only-the-tests-that-matter) |
| `chispa-permits` | Says who may start something heavy now, and with how many threads | [WP-105](../../DELEGATION.md#wp-105-one-pool-of-threads-for-the-whole-mac) |
| `chispa-process` | Runs a program to its end, or stops it with all that it has started. It also has what several crates do with files, and has macOS [look through a new program](image.md#macos-can-look-before) before somebody starts it | |
| `chispa-toolchain` | Says which compiler somebody gets behind rustup, and what it loads from outside of its toolchain | [WP-101](../../DELEGATION.md#wp-101-a-shared-cache) |
| `chispa-update` | Gets the newest release, and takes it only if [the author of this one](../rfcs/0000-updates.md) has signed it | [WP-905](../../DELEGATION.md#wp-905-releases-and-versions) |
| `chispa-referee` | Replays edits through any engine or cache and compares with stock rustc | [WP-104](../../DELEGATION.md#wp-104-the-referee) |
| `chispa-bench` | Runs scenarios and measures them by the [protocol](../benchmark-protocol.md) | [WP-003](../../DELEGATION.md#wp-003-benchmark-harness) |
| `chispa-trace` | The format of [a recorded session](../recording.md), which cannot say what the session was about | [WP-008](../../DELEGATION.md#wp-008-traces-of-real-agent-sessions) |
| `chispa-image` | Reads, checks and compares Mach-O files | [WP-403](../../DELEGATION.md#wp-403-image-checker) |
| `chispa-vandal` | Damages files on purpose, for the tests of the others | [WP-901](../../DELEGATION.md#wp-901-threat-model-and-security-tests) |

`chispa-cache`, `chispa-referee`, `chispa-bench`, `chispa-trace` and `chispa-image` are useful to other projects without the rest.

## One edit, from start to end

1. You save a file. Nothing of ours runs, unless you have asked for [answers before the question](../rfcs/0000-command-line.md#answers-before-the-question).
2. `chispa test` names the snapshot: `7f3a`.
3. The ledger says that `quick` has agreed with stock Rust 412 times in this repository and never differed. Chispa asks `quick`.
4. It answers. Chispa checks that no file changed meanwhile, and prints *passed, provisional*. You go on.
5. A process has stayed behind. After a pause, it brings a shadow copy to `7f3a` and asks stock Cargo there, through the shared cache and with low priority. Then it ends.
6. Cargo agrees. The verdict becomes *confirmed*, and the ledger counts 413. Your commit hook lets the commit through.

**[The same edit with the code open](tour.md)**, step by step, with the function that does each thing.

If it had disagreed, the next command that you typed in that worktree would have said so, and both answers would have been kept. Chispa would not have asked that engine again in that repository, until there is a new version of it or you say that you trust it. The figures in this example are invented.

## Where things live

| What | Where | If you delete it |
|---|---|---|
| Verdicts, the ledger, what confirming has cost, what waits to be confirmed, what nobody has heard yet, the commits that went past the guard, in which directories Cargo builds, and what [a recording](../recording.md#before-you-give-it-to-somebody) needs to go on | On a Mac, `~/Library/Application Support/chispa`. On Linux, `~/.local/state/chispa`. | Trust starts from zero, nobody confirms what was waiting or tells what was wrong, and [what Cargo leaves](../rfcs/0000-command-line.md#what-cargo-leaves) is not known until somebody builds there again |
| Compiled results, shadow copies and permits | On a Mac, `~/Library/Caches/chispa`. On Linux, `~/.cache/chispa`. | It is all compiled and copied again |
| What `quick` and the other engines build | `chispa`, inside the project's target directory. If Git does not ignore that place or it is on another disk, with the shadow copies. | It is built again. `cargo clean` deletes it too. |
| Notes of the cache and of `quick` | Small files next to what Cargo builds, in a folder `chispa` there or in one called `….memory.chispa`, with names such as `….chispa`, and `plans-8` | The next build looks at everything again. `cargo clean` deletes them too. |
| The build scripts of downloaded packages | Next to a small program that takes their place, with the name `real-build-script` | That program says that the script is missing, and the build stops. `cargo clean` puts it right. |
| What it takes to link a program of `quick` again | `….link`, next to the program | The program does not start if the cache has been emptied too, and is made again. `cargo clean` deletes it. |
| A second name for each thing that `quick` builds | `….kept`, next to it or in that folder | What nothing has touched may be linked and run once more. `cargo clean` deletes it too. |
| Everything that is only for a worktree [under review](untrusted-code.md#worktrees-under-review) | `review`, in the first two directories, with one folder for each worktree | That worktree starts again. The others notice nothing. |
| What the tests of `chispa test` write for a moment | `/tmp/chispa-` and eight digits, one for each worktree, or inside your `TMPDIR` | The tests make it again |
| The rest of your project | Untouched, except for what is in the directory of Git: two optional commit hooks, from `chispa guard install` to `chispa guard remove`, and a file called `chispa-review`, from `chispa review` to `chispa review end` | |

[Some variables](../rfcs/0000-command-line.md#where-it-keeps-things) put the first two in another place, and others say how much room there is for the second and the third.

### What goes away by itself

While you work, somebody looks once an hour for what nobody needs any more, and takes it away. It is whoever confirms behind. If you only use the cache with Cargo nobody confirms anything, so there the cache starts a process for it.

| What | When it goes |
|---|---|
| Everything about a worktree: its diary, its shadow copy, what the engines have built for it, and its own home if it was under review | When the worktree is gone. If only its disk is away, it stays. |
| Compiled results, shadow copies and what the engines build | What was used longest ago, when there is [no room for it](../rfcs/0000-command-line.md#how-much-room-it-takes) |
| Verdicts, reports, the record of each engine, the tests in doubt and the commits that went past the guard | 90 days after the last word about them. An engine that was wrong stays on record until somebody trusts it again. |
| What it has cost to confirm | After two months at most |
| An answer that nobody has read | After a day |
| In which target directory somebody builds | When that is gone |
| What tests have left in the temporary directory of their worktree | Three days after the last tests there |
| What somebody was writing, or deleting, when they were killed | After a day, or an hour |
| Our own libraries and links in the cache | When nobody has used them for 30 days, or when the program that they lead to is gone |
| Logs and journals | Each has a size, and then it starts again |
| The notes of the cache in your target directories | With `cargo clean` |
| What Cargo builds in them | Never by itself, because it is in your projects. `chispa clean` lists [what nobody needs any more](../rfcs/0000-command-line.md#what-cargo-leaves), and `chispa clean --yes` deletes it. If somebody stops that in the middle, the next one goes on. |
| What [the cache was wrong about](../rfcs/0000-command-line.md#if-the-cache-was-wrong) | Never by itself, because a person has to look at it. It is small. |
| The commit hooks, and that a worktree is under review | With `chispa guard remove` and `chispa review end` |
