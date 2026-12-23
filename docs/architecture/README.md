# Architecture

Chispa is a thin layer between the person or agent who edits and the compilers that answer. It asks a fast engine first, asks stock rustc to confirm behind it, and never lets the two be confused.

This is the map. Each part has a chapter with the reasons, the rules and what we do not know yet. **Nothing here is built.** The [presentation](https://manurueda.github.io/chispa/) tells the same story in slides.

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
  subgraph engines["Engines: what we reuse"]
    F["Fast<br/>Ohm, Forge, Blaze, rustc with Cranelift"]
    R["Stock rustc and Cargo"]
  end
  K[("Shared cache<br/>kache or another")]
  P & A1 & A2 --> S --> O
  O -- "first" --> F
  O -- "behind" --> R
  F -- "provisional" --> C
  R -- "confirms" --> C
  C --> L
  L -- "which engine to trust" --> O
  R <--> K
```

## Principles

1. **The reference is stock rustc.** The version your project pins, unmodified. Everything else is an opinion until rustc confirms it.
2. **Reuse before writing.** If a tool does it, we adopt it. If it nearly does it, we improve it there. We write only what nobody offers.
3. **Say what you do not know.** "I cannot tell" is a valid answer everywhere. A guess is a bug.
4. **Fall back to what works.** If anything of ours fails, plain Cargo runs. Removing Chispa changes nothing in your project.
5. **Count everything.** Work done in the background is work. Times without the correctness of the result are not results.
6. **Nothing that needs special permissions.** No root, no system extension, no account.

## The chapters

| Chapter | The question it answers | Phase |
|---|---|---|
| [Fast answers, confirmed](verdicts.md) | How can we use engines that are fast and not yet proven? | 2 |
| [Sharing work between worktrees](sharing.md) | How do several agents avoid compiling the same thing? | 1 |
| [Identity and keys](identity-and-keys.md) | When may a result from elsewhere be used here? | 1 |
| [Correctness](correctness.md) | What does "right" mean, and how do we check it? | All |
| [Untrusted code](untrusted-code.md) | What can a macro, a script or a strange branch do? | All |
| [The back end](back-end.md) | Is it worth generating code faster? | 3 |
| [The image](image.md) | Why does linking and launching take so long on a Mac? | 4 |
| [The front end](front-end.md) | What does rustc repeat after each edit? | 5 |
| [GPU and Neural Engine](accelerators.md) | Could the rest of the chip help? | 6 |

If you read only one, read the first.

## What already exists

The first draft of this project planned to write most of this table. Looking at what appeared during 2026 changed that. State on 23 December 2026:

| Project | What it does | How we use it | Licence |
|---|---|---|---|
| [kache](https://github.com/kunobi-ninja/kache) | Shares compiled crates between worktrees, compiles each thing once, limits jobs by memory | Adopt, and fill its gaps ([WP-101](../../DELEGATION.md#wp-101-choose-and-adopt-a-shared-cache)) | Apache-2.0 |
| [mbx](https://github.com/jdx/mr-boxington) | The same, without a resident process | Second option | MIT |
| [Corgi](https://github.com/zed-industries/corgi), [Mitts](https://github.com/alex09x/mitts) | Replace Cargo for building: one cache for the whole Mac and one limit for their own processes. Corgi also refuses undeclared reads and does not repeat tests that passed. | Compare with the two above. [What each adds](sharing.md#what-we-need-from-this-layer). | MIT; MIT or Apache-2.0 |
| [Ohm](https://github.com/astral-experiments/ohm) | A fork of rustc and Cargo, by Astral, that repeats less after each edit and shares work between worktrees | The first fast engine to try, and a source of ideas for the [front end](front-end.md) | MIT or Apache-2.0 |
| [Forge](https://github.com/0xtlt/forge) | A new back end for rustc, with a shared cache | Fast engine | MIT or Apache-2.0 |
| [Blaze](https://github.com/indexable-inc/blaze) | A new Rust compiler, very fast by its own account | Fast engine. Several of its parts too: [our analysis](../blaze.md) | MIT or Apache-2.0 |
| [rustd](https://github.com/DioxusLabs/rustd) | A resident daemon that compiles only the functions that changed | Fast engine for building, if somebody maintains it again. It does not run tests yet. | MIT or Apache-2.0 |
| [Cranelift for rustc](https://github.com/rust-lang/rustc_codegen_cranelift) | Generates code faster, with the real front end | Fast engine; fix its panics on macOS | MIT or Apache-2.0 |
| [TPDE](https://github.com/tpde2/tpde) | Generates code faster still, on Linux | Help it reach macOS | Apache-2.0 with exception |
| [Wild](https://github.com/wild-linker/wild) | A fast linker written in Rust | Help it finish macOS | MIT or Apache-2.0 |
| [nextest](https://github.com/nextest-rs/nextest) | Runs tests, one process each | Its approach to running and timing tests | MIT or Apache-2.0 |
| [Rustlantis](https://github.com/cbeuw/rustlantis), [ABI Cafe](https://github.com/Gankra/abi-cafe) | Find wrong code in compilers | Run them on Apple silicon | See each project |
| [Cargo](https://github.com/rust-lang/cargo/issues/5931) | Is designing a cache for the whole user account | Follow, help, and retire what it replaces | MIT or Apache-2.0 |

**Not found in any of them:** a fast provisional answer that stock rustc confirms in the background, with contradictions reported. That is the gap. Two projects did something close to it and removed it. [Why, and what we do differently](verdicts.md#others-have-tried).

Apache-only code cannot simply be copied into a project that also offers the MIT licence, so improvements to kache go to kache. [What we reuse and how](../blaze.md#how-we-reuse) has the rules.

## Crates

None exists yet. Each one arrives with the package that first needs it.

| Crate | What it does | Arrives with |
|---|---|---|
| `chispa-bench` | Runs scenarios and measures them by the [protocol](../benchmark-protocol.md) | [WP-003](../../DELEGATION.md#wp-003-benchmark-harness) |
| `chispa-referee` | Replays edits through any engine or cache and compares with stock rustc | [WP-104](../../DELEGATION.md#wp-104-the-referee) |
| `chispa-engine` | The interface that engines implement, and the tests an adapter must pass | [WP-202](../../DELEGATION.md#wp-202-engine-interface-with-stock-cargo-as-the-first-engine) |
| `chispa-snapshot` | Names a version of the source and keeps shadow copies | [WP-203](../../DELEGATION.md#wp-203-snapshots-and-shadow-copies) |
| `chispa` | The command and its daemon | [WP-204](../../DELEGATION.md#wp-204-the-chispa-command-and-its-daemon) |
| `chispa-image` | Reads and checks Mach-O files | [WP-403](../../DELEGATION.md#wp-403-image-checker) |

`chispa-bench`, `chispa-referee` and `chispa-image` are useful to other projects without the rest.

## One edit, from start to end

1. You save a file. The daemon notices, or finds out when you ask.
2. `chispa test` names the snapshot: `7f3a`.
3. The ledger says that Ohm has agreed with rustc 412 times on this crate and never differed. Chispa asks Ohm.
4. Ohm answers. Chispa checks that no file changed meanwhile, and prints *passed, provisional*. You go on.
5. You stop typing for a few seconds. Chispa brings a shadow copy to `7f3a` and asks stock Cargo, through the shared cache, when memory allows.
6. Cargo agrees. The verdict becomes *confirmed*, and the ledger counts 413. Your commit hook lets the commit through.

If it had disagreed, you would have been told at once, both answers would have been kept, and that crate would go back to stock rustc until somebody understood why. The figures in this example are invented.

## Where things live

| What | Where | If you delete it |
|---|---|---|
| Socket and daemon state | A private directory of your user | The daemon starts again |
| Verdicts and ledger | Your user's application data | Trust starts from zero |
| Shadow copies | Your user's caches directory | They are created again |
| Compiled artifacts | The shared cache's own directory | They are compiled again |
| Your project | Untouched, except an optional commit hook that you install | |
