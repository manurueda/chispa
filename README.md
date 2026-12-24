# Chispa

**Fast Rust answers you can trust, on a Mac.**

New Rust compilers answer in a fraction of a second, and nobody can yet say how often they are right. Stock rustc is right and makes you wait. Chispa asks the fast one first, confirms with rustc behind, and always tells you which of the two you are looking at.

It is for people who run several coding agents on one Mac, each in its own Git worktree, and spend the day waiting for `cargo`.

**[See the presentation](https://manurueda.github.io/chispa/)** · [Take a piece of work](DELEGATION.md) · [Checklist](CHECKLIST.md) · [Architecture](docs/architecture/README.md)

> **Status: the first version works, and it is very young.** You can [try it](#try-it) on a Mac with an Apple processor. It has tests, and its cache has compiled a private app with a million lines of Rust. Nobody but us has tried it, and nobody at all on Linux outside those tests. There is no release, and what it stores can change from one day to the next. The fast compilers are not connected for real yet, so today the fast engine is [ours](#what-you-gain-today): stock Rust, with less to do.

## The idea

```mermaid
flowchart LR
  E["You or an agent<br/>edit"] --> F["Fast engine"]
  F -- "first" --> P["Passed, provisional"]
  P --> G["You keep working"]
  E --> R["Stock rustc,<br/>when there is room"]
  R -- "later" --> C["Confirmed"]
  R -- "or" --> X["Contradicted: the next<br/>command tells you"]
```

- **Provisional** answers let you go on. They are not enough to commit.
- **Confirmed** means that the exact version your project pins, unmodified, agrees.
- **Contradicted** means that the fast one was wrong. There is a report for its authors, and you decide whether to send it.

## Try it

You need Git and [rustup](https://rustup.rs). It installs the version of Rust that Chispa is built with, and your projects go on with theirs.

```sh
git clone https://github.com/manurueda/chispa
cd chispa
cargo install --path crates/chispa --locked
```

Then, in a project of yours:

```sh
chispa doctor     # looks for problems in this Mac's setup, and changes nothing
chispa test       # like `cargo test`, with the same arguments
chispa wait       # until stock Rust has confirmed the answer
```

If the branch is not yours, run `chispa review` in its worktree before anything else. Then your other worktrees [do not get what it compiles](docs/architecture/untrusted-code.md#worktrees-under-review). It still runs as you, so code that may be hostile belongs in a virtual machine.

`chispa check`, `clippy` and `build` go straight to stock Rust. [The command line](docs/rfcs/0000-command-line.md) has the rest. If Chispa cannot work somewhere, it says why and runs plain Cargo. And `cargo` itself goes on as before.

### What you gain today

- **A new worktree** does not compile what another one has compiled already. That is our [shared cache](docs/architecture/sharing.md). It works with [Rust 1.78 to 1.100](docs/supported.md), and not with a newer one until we have looked at it. To use it with plain Cargo too, set `RUSTC_WRAPPER=chispa`.
- **Tests that nothing has touched** do not run again to give you a provisional answer. The others run at the same time.
- **Several builds at once** take turns for the cores and the memory of the Mac. Their compilers do, and [the tests do not](docs/architecture/sharing.md#why-tests-do-not-ask).
- **Stock Rust confirms behind,** in a copy of your files, while you go on editing.

What you do not gain yet is a faster compiler. That needs the engines of others, and nobody has run them under Chispa.

## With coding agents

Put this where your agent reads its instructions:

> Run `chispa test --json` instead of `cargo test`. It ends with one line of JSON on standard output. Read `alarms` first: they are earlier answers that were wrong. Then do what `next` says. A `provisional_pass` is enough to go on working, and not to commit. Before you commit, `chispa wait --json` waits until it is confirmed. When you finish a step and have something else to do, `chispa wait --timeout 0` has it confirmed meanwhile.

Two hooks help, and nothing installs them for you:

- **The guard.** `chispa guard install` puts it before each `git commit` in that repository, in all its worktrees. It lets a commit through when stock Rust has run the tests of exactly what is staged, and they pass. If nobody has asked yet, it asks then, which can take a while. `git commit --no-verify` skips it, and then `chispa explain` lists that commit if stock Rust had not confirmed it. [What else gets past it](docs/rfcs/0000-command-line.md#the-guard).
- **Answers before the question.** Have your agent run `chispa ahead` after each edit, in the worktree. When the edits stop for a moment, Chispa repeats the last question that somebody asked there, so the answer is often ready when the agent asks. **This means that your last command runs again by itself after each edit, tests included.** Do not use it if your tests do things that should not happen often. In Claude Code, it goes in `.claude/settings.json`:

```json
{
  "hooks": {
    "PostToolUse": [
      { "matcher": "Edit|Write", "hooks": [{ "type": "command", "command": "chispa ahead" }] }
    ]
  }
}
```

## Removing it

```sh
chispa guard remove       # in each repository where you installed the guard
chispa review end         # in each worktree that is under review
cargo uninstall chispa
rm -rf ~/Library/Caches/chispa ~/Library/"Application Support"/chispa
```

Take away the `chispa ahead` hook and `RUSTC_WRAPPER` too, if you set them. If something was still working behind, it sees that its directories are gone, and ends. It may write there while `rm` works, which then says that a directory is not empty. Do it again. What is left is inside the target directories of your projects, and `cargo clean` removes it. What your own tests wrote in `/tmp/chispa-…` goes away with the rest of `/tmp`. On Linux the two directories are `~/.cache/chispa` and `~/.local/state/chispa`. [What is in each one](docs/architecture/README.md#where-things-live).

If you only want to start again: `chispa cache clear` empties the shared cache.

## Going back to an older version

Nothing has been released yet, so an older version is an older commit. This is also the way to a newer one. The releases, when there are any, [will keep themselves up to date](docs/rfcs/0000-updates.md), and then you will need `CHISPA_UPDATE=off` to stay with an older one.

```sh
chispa guard remove       # in each repository where you installed the guard
git checkout COMMIT       # in your copy of this repository
cargo install --path crates/chispa --locked
chispa guard install      # in those repositories, if you want it
```

You do not have to stop anything first. Whatever was working behind finishes or gives up, and nothing is confirmed by halves.

If the older one says that a file is from another version, delete what the newer one has confirmed. Every engine loses the trust that it had earned.

```sh
rm -rf ~/Library/"Application Support"/chispa
```

If the [changelog](CHANGELOG.md) says that the newer one gave wrong answers, delete that and also what it has compiled. Then run `cargo clean` in your projects.

```sh
rm -rf ~/Library/Caches/chispa
```

Nothing of yours is in either of them. [On Linux](#removing-it) they have other names.

## What we write and what we reuse

| We reuse | We write |
|---|---|
| Cargo and rustc, untouched | The command that decides what runs, when to confirm and what to tell you |
| Fast compilers: Ohm, Forge, [Blaze](docs/blaze.md), rustc with Cranelift | The referee that finds where they are wrong, and the record of how often each one was right |
| What kache, mbx and trucker had shown to be possible | A [cache](docs/architecture/sharing.md) for all the worktrees of one person |

Chispa has about 121,000 lines of Rust: 45,000 of program, 51,000 of tests, and the rest are comments and empty lines. Your project does not change a line. It is one variable, or a line of Cargo's configuration.

The first draft of this project planned to write a compiler back end, a cache and a linker. Then we looked at what 2026 had brought, and dropped all three. [What changed](docs/evidence.md#what-the-first-draft-got-wrong). The cache came back, and [this is why](docs/decisions.md).

## How much faster?

### What works today, before and after

The processor time that it took to compile all the tests of [Dardo](https://github.com/manurueda/dardo), another project of ours, with about 220,000 lines of Rust. Each edit adds a function to a crate that 25 others use:

| | Cargo alone | Cargo with our cache |
|---|---|---|
| The first worktree, from nothing | 368 s | 364 s |
| A second worktree, from nothing | 365 s | **37 s** |
| The first edit there | 84 s | 100 s |
| The next edit there | 85 s | 88 s |
| The same first edit, in the first worktree | 84 s | 76 s |
| A second worktree of a private app for Mac, with a million lines of Rust | 2,400 s | **218 s** |

- **These are [indications](CONTRIBUTING.md#rules-for-claims-and-numbers), not a benchmark.** We measured each one once, on 24 December 2026, on a Mac with 16 cores that was doing other things, with 8 jobs at a time and without debug information. [A real benchmark](docs/benchmark-protocol.md) is still to be done.
- **The wait** went from 63 s to 12 for the second worktree, and from about 13 s to between 16 and 18 after an edit. But the Mac had about twice as much to do when we measured the second column, so compare the processor time.
- **For the private app,** which we did not measure in the same way, the first column is what it took the first time with the cache. Without it, its tests alone needed 2% less.
- **An edit is not faster yet,** and [the first one in a new worktree](docs/architecture/sharing.md#the-first-edit-in-a-new-worktree) is slower.
- **It is only the cache.** What `chispa test` saves by not running tests again is not here.
- **Disk.** A worktree needed 5.6 GB of its own with Cargo alone, and from 2.0 to 3.8 with the cache. The cache was another 4.5, so two worktrees took about the same, and each one more takes less. It grows up to 30, unless `CHISPA_CACHE_LIMIT` says something else.

And when several agents work at once on a Mac with 16 cores:

| | Cargo alone | With Chispa |
|---|---|---|
| Threads that compile at once | Up to 16 for each agent | 16 for all of them, and at least one each |
| Memory | Nobody looks at it | A compiler starts when there is room for it |

[That is by design](docs/architecture/sharing.md#threads), and not measured. It covers what goes through Chispa, and neither the tests nor other programs.

### What we expect of the fast compilers

From saving a file to a running test, in a medium project on an M3 Max, [we estimate](docs/estimates.md):

| | Likely | Range |
|---|---|---|
| Stock Rust | 4.1 s | 1.7 to 11 |
| Stock Rust, well tuned | 2.5 s | 1 to 6.5 |
| A fast compiler, provisional | 0.2 to 0.6 s | 0.06 to 2.5 |

These are estimates, and they leave out the time your tests take to run. Replacing them with measurements is [Phase 0](docs/roadmap.md#phase-0-measure).

## Take part

There are **63 packages of work and about 600 tasks**, and six packages can start today. Several need no knowledge of compilers. Each one says why it matters, what to deliver and how you know you are done, so a person or a coding agent can take it without asking us anything.

1. Look at [what is ready](DELEGATION.md#ready-to-start-today).
2. Read [how we work](CONTRIBUTING.md).
3. Say that you are taking it.

Or read the part you believe least and [tell us why](https://github.com/manurueda/chispa/issues/new?template=design-challenge.yml).

## Licence

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), whichever you prefer. Chispa is independent: it is not part of the Rust Project, nor endorsed by it, by Apple or by any of the projects mentioned here.

*Chispa* is Spanish for *spark*.
