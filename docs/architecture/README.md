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
| [Identity and keys](identity-and-keys.md) | When may a result from elsewhere be used here? | 1 | Works for whole crates. The rest is a plan. |
| [Correctness](correctness.md) | What does "right" mean, and how do we check it? | All | Works. What is about new back ends and patched images is a plan. |
| [Untrusted code](untrusted-code.md) | What can a macro, a script or a strange branch do? | All | Works, except the sandbox |
| [The back end](back-end.md) | Is it worth generating code faster? | 3 | A plan |
| [The image](image.md) | Why does linking and launching take so long on a Mac? | 4 | The checker works, and so does linking less, for fast answers. The rest is a plan. |
| [The front end](front-end.md) | What does rustc repeat after each edit? | 5 | We [guess](identity-and-keys.md#stopping-early) what an edit shows to other crates, for fast answers. The rest is a plan. |
| [GPU and Neural Engine](accelerators.md) | Could the rest of the chip help? | 6 | An analysis |

If you read only one, read the first.

## What already exists

The first draft of this project planned to write most of this table. Looking at what appeared during 2026 changed that. State on 23 December 2026. What we say of the caches and the engines comes from reading them. We have run none of those yet:

| Project | What it does | How we use it | Licence |
|---|---|---|---|
| [kache](https://github.com/kunobi-ninja/kache) | Shares compiled crates between worktrees, compiles each thing once, limits jobs by memory | We planned to adopt it, and [wrote our own](../decisions.md). It is the one to [compare ours with](sharing.md#what-we-need-from-this-layer). | Apache-2.0 |
| [mbx](https://github.com/jdx/mr-boxington) | The same, without a resident process | The same comparison. A piece of ours [is adapted from it](sharing.md#how-ours-works). | MIT |
| [Corgi](https://github.com/zed-industries/corgi), [Mitts](https://github.com/alex09x/mitts) | Replace Cargo for building: one cache for the whole Mac and one limit for their own processes. Corgi also refuses undeclared reads and does not repeat tests that passed. | Compare with the two above. [What each adds](sharing.md#the-other-tools). | MIT; MIT or Apache-2.0 |
| [Ohm](https://github.com/astral-experiments/ohm) | A fork of rustc and Cargo, by Astral, that repeats less after each edit and shares work between worktrees | The first fast engine of others to try, and a source of ideas for the [front end](front-end.md). Its adapter is written. | MIT or Apache-2.0 |
| [Forge](https://github.com/0xtlt/forge) | A new back end for rustc, with a shared cache | Fast engine. Its adapter is written, only for `check` because of [wrong code](verdicts.md#engines). | MIT or Apache-2.0 |
| [Blaze](https://github.com/indexable-inc/blaze) | A new Rust compiler, very fast by its own account | Fast engine. Several of its parts too: [our analysis](../blaze.md) | MIT or Apache-2.0 |
| [rustd](https://github.com/DioxusLabs/rustd) | A resident daemon that compiles only the functions that changed | Fast engine for building, if somebody maintains it again. It does not run tests yet. | MIT or Apache-2.0 |
| [Cranelift for rustc](https://github.com/rust-lang/rustc_codegen_cranelift) | Generates code faster, with the real front end | Fast engine. Its adapter is written. Fix its panics on macOS. | MIT or Apache-2.0 |
| [TPDE](https://github.com/tpde2/tpde) | Generates code faster still, on Linux | Help it reach macOS | Apache-2.0 with exception |
| [Wild](https://github.com/wild-linker/wild) | A fast linker written in Rust | Help it finish macOS | MIT or Apache-2.0 |
| [nextest](https://github.com/nextest-rs/nextest) | Runs tests, one process each | Its approach to running and timing tests | MIT or Apache-2.0 |
| [Rustlantis](https://github.com/cbeuw/rustlantis), [ABI Cafe](https://github.com/Gankra/abi-cafe) | Find wrong code in compilers | Run them on Apple silicon | See each project |
| [Cargo](https://github.com/rust-lang/cargo/issues/5931) | Is designing a cache for the whole user account | Follow, help, and retire what it replaces | MIT or Apache-2.0 |

**Not found in any of them:** a fast provisional answer that stock rustc confirms in the background, with contradictions reported. That is the gap. Two projects did something close to it and removed it. [Why, and what we do differently](verdicts.md#others-have-tried).

Apache-only code cannot simply be copied into a project that also offers the MIT licence, so improvements to kache go to kache. [What we reuse and how](../blaze.md#how-we-reuse) has the rules.

## Crates

They are in [`crates/`](../../crates), and none of them is published yet.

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
| `chispa-witness` | Writes down what a test program looks at, so that one that passed does not have to run again | [WP-211](../../DELEGATION.md#wp-211-run-only-the-tests-that-matter) |
| `chispa-permits` | Says who may start something heavy now, and with how many threads | [WP-105](../../DELEGATION.md#wp-105-one-pool-of-threads-for-the-whole-mac) |
| `chispa-process` | Runs a program to its end, or stops it with all that it has started | |
| `chispa-referee` | Replays edits through any engine or cache and compares with stock rustc | [WP-104](../../DELEGATION.md#wp-104-the-referee) |
| `chispa-bench` | Runs scenarios and measures them by the [protocol](../benchmark-protocol.md) | [WP-003](../../DELEGATION.md#wp-003-benchmark-harness) |
| `chispa-image` | Reads, checks and compares Mach-O files | [WP-403](../../DELEGATION.md#wp-403-image-checker) |
| `chispa-vandal` | Damages files on purpose, for the tests of the others | [WP-901](../../DELEGATION.md#wp-901-threat-model-and-security-tests) |

`chispa-cache`, `chispa-referee`, `chispa-bench` and `chispa-image` are useful to other projects without the rest.

## One edit, from start to end

1. You save a file. Nothing of ours runs, unless you have asked for [answers before the question](../rfcs/0000-command-line.md#answers-before-the-question).
2. `chispa test` names the snapshot: `7f3a`.
3. The ledger says that `quick` has agreed with stock Rust 412 times in this repository and never differed. Chispa asks `quick`.
4. It answers. Chispa checks that no file changed meanwhile, and prints *passed, provisional*. You go on.
5. A process has stayed behind. After a pause, it brings a shadow copy to `7f3a` and asks stock Cargo there, through the shared cache and with low priority. Then it ends.
6. Cargo agrees. The verdict becomes *confirmed*, and the ledger counts 413. Your commit hook lets the commit through.

If it had disagreed, the next command that you typed in that worktree would have said so, and both answers would have been kept. Chispa would not have asked that engine again in that repository, until there is a new version of it or you say that you trust it. The figures in this example are invented.

## Where things live

| What | Where | If you delete it |
|---|---|---|
| Verdicts, the ledger, what confirming has cost, what waits to be confirmed, what nobody has heard yet and the commits that went past the guard | On a Mac, `~/Library/Application Support/chispa`. On Linux, `~/.local/state/chispa`. | Trust starts from zero, and nobody confirms what was waiting or tells what was wrong |
| Compiled results, shadow copies and permits | On a Mac, `~/Library/Caches/chispa`. On Linux, `~/.cache/chispa`. | It is all compiled and copied again |
| What `quick` and the other engines build | `chispa`, inside the project's target directory. If Git does not ignore that place or it is on another disk, with the shadow copies. | It is built again. `cargo clean` deletes it too. |
| Notes of the cache and of `quick` | Small files next to what Cargo builds, with names such as `….chispa`, and `plans-4` | The next build looks at everything again. `cargo clean` deletes them too. |
| The build scripts of downloaded packages | Next to a small program that takes their place, with the name `real-build-script` | That program says that the script is missing, and the build stops. `cargo clean` puts it right. |
| What it takes to link a program of `quick` again | `….link`, next to the program | The program does not start if the cache has been emptied too, and is made again. `cargo clean` deletes it. |
| A second name for each thing that `quick` builds | `….kept`, next to it | What nothing has touched may be linked and run once more. `cargo clean` deletes it too. |
| Everything that is only for a worktree [under review](untrusted-code.md#worktrees-under-review) | `review`, in the first two directories, with one folder for each worktree | That worktree starts again. The others notice nothing. |
| What the tests of `chispa test` write for a moment | `/tmp/chispa-` and eight digits, one for each worktree, or inside your `TMPDIR` | The tests make it again. The system empties `/tmp`. |
| The rest of your project | Untouched, except for what is in the directory of Git: two optional commit hooks, from `chispa guard install` to `chispa guard remove`, and a file called `chispa-review`, from `chispa review` to `chispa review end` | |

[Some variables](../rfcs/0000-command-line.md#where-it-keeps-things) put the first two in another place, and others say how much room there is for the second and the third. What is about worktrees that are gone is deleted once an hour while you work, and so is what was used longest ago if there is no room for it.
