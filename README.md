# Chispa

**Fast Rust answers you can trust, on a Mac.**

New Rust compilers answer in a fraction of a second, and nobody can yet say how often they are right. Stock rustc is right and makes you wait. Chispa asks the fast one first, confirms with rustc behind, and always tells you which of the two you are looking at.

It is for people who run several coding agents on one Mac, each in its own Git worktree, and spend the day waiting for `cargo`.

**[See the presentation](https://manurueda.github.io/chispa/)** · [Read the documentation](docs/README.md) · [Take a piece of work](DELEGATION.md)

> **Status: the first version works, and it is very young.** You can [try it](#try-it) on a Mac with an Apple processor. Nobody but us has, there is no release, and what it stores can change from one day to the next. The fast compilers of others have only run on Linux, so today the fast engine is [ours](#what-you-gain-today): stock Rust, with less to do.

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

At the end of each command you read something like this:

```text
$ chispa test
PROVISIONAL  passed, 6 tests (1 from before), says quick 1.100.1
Keep working. Do not commit, push or release until it is confirmed.
$ chispa wait
CONFIRMED  passed, 6 tests, says stock 1.100.1
```

## What you gain today

- **A new worktree** does not compile what another one has compiled already. That is our [shared cache](docs/architecture/sharing.md). It works with [Rust 1.78 to 1.101](docs/supported.md), and not with a newer one until we have looked at it. [kache, mbx and trucker](docs/architecture/sharing.md#the-other-tools) had shown that it was possible.
- **Tests that nothing has touched** do not run again to give you a provisional answer. The others run at the same time. After an edit in a program whose tests take longer than a second, only [those that can get to it](docs/architecture/sharing.md#only-the-tests-that-reach-what-has-changed) run.
- **Stock Rust confirms behind,** in a copy of your files, while you go on editing. All the tests run again there.
- **Several builds at once** take turns for the cores and the memory of the Mac, [by design](docs/architecture/sharing.md#threads). Their compilers do, and [the tests do not](docs/architecture/sharing.md#why-tests-do-not-ask). On Linux that [kept memory free and made no wait shorter](experiments/0013-several-agents/README.md#what-we-conclude), and on a Mac nobody has measured it.
- **What old worktrees leave on your disk** can go. What is ours goes [by itself](docs/architecture/README.md#what-goes-away-by-itself). What Cargo has left is yours, so `chispa clean` only lists it, and deletes it if you add `--yes`.

What you do not gain is a faster compiler. For that there are [the engines of others](docs/engines.md). If you have one, it can answer first, and that page says what it gains and what it loses.

### What works today, before and after

**How long you wait for `cargo test`,** in seconds, on a Mac with 16 cores. [hexyl](https://github.com/sharkdp/hexyl) has 2,400 lines of Rust, and [ripgrep](https://github.com/BurntSushi/ripgrep) 50,000:

| | `cargo test` | The same, with our cache | `chispa test` |
|---|---:|---:|---:|
| **hexyl.** A second worktree with the same source | 3.21 | 0.63 | **0.05** |
| The first edit there | 1.16 | 0.94 | 1.05 |
| An edit inside a function | 1.16 | 0.77 | **0.65** |
| An edit that others see | 1.17 | 0.78 | **0.56** |
| **ripgrep.** A second worktree with the same source | 12.0 | 5.4 | **0.05** |
| The first edit there | 6.9 | 6.2 | **2.4** |
| An edit inside a function | 6.1 | 5.5 | **2.3** |
| An edit that others see | 7.4 | 6.1 | **2.6** |

- **What `chispa test` says first is provisional.** Until stock Rust had confirmed it, you waited 1.0 to 1.8 times as long as with `cargo test` after an edit, and the processor worked up to twice as much.
- **These are [indications](CONTRIBUTING.md#rules-for-claims-and-numbers), not a benchmark.** They are of 25 December 2026, with four rounds in hexyl and one in ripgrep, on a Mac that was not quiet. [Here are all the edits](experiments/0022-the-first-launch/README.md#after-an-edit).
- **[The first real benchmark](docs/figures.md) is of Linux,** where an edit gains less. It has what is slower with us first. On a Mac it is still to be done.

**What a larger project takes of the machine.** This is the processor time that it took to compile all the tests of [Dardo](https://github.com/manurueda/dardo), another project of ours, with about 220,000 lines of Rust. Each edit adds a function to a crate that 25 others use:

| | Cargo alone | Cargo with our cache |
|---|---|---|
| The first worktree, from nothing | 368 s | 364 s |
| A second worktree, from nothing | 365 s | **37 s** |
| The first edit there | 84 s | 100 s |
| The next edit there | 85 s | 88 s |
| The same first edit, in the first worktree | 84 s | 76 s |

- **An edit takes no less work,** and [the first one in a new worktree](docs/architecture/sharing.md#the-first-edit-in-a-new-worktree) took more.
- **These are indications too.** We measured each one once, on 24 December 2026, on the same Mac while it was doing other things, with 8 jobs at a time and without debug information.
- **The wait** went from 63 s to 12 for the second worktree, and from about 13 s to between 16 and 18 after an edit. But the Mac had about twice as much to do when we measured the second column, so compare the processor time. It was also a day before Chispa had macOS [look through new programs](docs/architecture/image.md#macos-can-look-before) before they start.
- **It is only the cache.** What `chispa test` saves by not running tests again is not here.
- **Disk.** A worktree needed 5.6 GB of its own with Cargo alone, and from 2.0 to 3.8 with the cache. The cache was another 4.5, so two worktrees took about the same, and each one more takes less. It grows up to 30, unless `CHISPA_CACHE_LIMIT` says something else. What `chispa test` builds, and its copies of your files, have [another limit](docs/rfcs/0000-command-line.md#how-much-room-it-takes): 50 GB for all your projects.

## Try it

You need Git and [rustup](https://rustup.rs). There is no release yet, so you build it. rustup installs the version of Rust that this needs, and your projects go on with theirs.

```sh
git clone https://github.com/manurueda/chispa
cd chispa
cargo install --path crates/chispa --locked
```

When there is a release, this will be enough. It [keeps itself up to date](docs/rfcs/0000-updates.md), and [you can check where it comes from](docs/releasing.md#what-anybody-can-check):

```sh
curl -fLO https://github.com/manurueda/chispa/releases/latest/download/chispa-aarch64-apple-darwin
chmod +x chispa-aarch64-apple-darwin
mv chispa-aarch64-apple-darwin ~/.cargo/bin/chispa
```

Then, in a project of yours:

```sh
chispa doctor
chispa test
chispa wait
```

`doctor` looks for problems in this Mac's setup, and changes nothing. `test` is like `cargo test`, with the same arguments. `wait` ends when stock Rust has confirmed the answer.

- **Your project does not change a line,** and `cargo` goes on as before. If Chispa cannot work somewhere, it says why and runs plain Cargo.
- **To share what plain `cargo` compiles too,** as in the table, set `RUSTC_WRAPPER=chispa`. It is also for [your editor and other tools](docs/supported.md#tools-that-call-cargo) that call Cargo.
- **If the branch is not yours,** run `chispa review` in its worktree before anything else. Then your other worktrees [do not get what it compiles](docs/architecture/untrusted-code.md#worktrees-under-review). It still runs as you, so code that may be hostile belongs in a virtual machine.

`chispa check`, `clippy` and `build` go straight to stock Rust. [The command line](docs/rfcs/0000-command-line.md) has the rest.

### With coding agents

[A few lines for your agent](docs/agents.md) tell it to go on working with a provisional answer, to look first at whether an earlier one was wrong, and to commit only what stock Rust has confirmed. Two hooks help. One stops a commit that nobody has confirmed, and the other has the answer ready before your agent asks. If you run several at once, [this page](docs/several-agents.md) goes from nothing to working.

## Removing it

First, `chispa guard remove` in each repository where you installed the guard, and `chispa review end` in each worktree that is under review. Then:

```sh
cargo uninstall chispa
rm -rf ~/Library/Caches/chispa ~/Library/"Application Support"/chispa
```

If it was a release, `rm ~/.cargo/bin/chispa` goes in the place of the first one. Take away `RUSTC_WRAPPER` and the hook of your agent too, if you set them. If `rm` says that a directory is not empty, something was still working there: do it again. What is left is in the target directories of your projects, where `cargo clean` removes it, and in `/tmp`, where the tests of each worktree had a folder called `chispa-` and eight digits. The system empties `/tmp`, and you can delete those now. On Linux [the two directories have other names](docs/architecture/README.md#where-things-live).

To go back to an older version instead, [follow these steps](docs/versions.md#going-back-to-an-older-version).

## Take part

What helps most is a project where Chispa [gives a wrong answer](https://github.com/manurueda/chispa/issues/new?template=problem.yml), or where it is [slower than Cargo](docs/slow-builds.md).

There are also **63 packages of work**, and several need no knowledge of compilers. Each one says why it matters, what to deliver and how you know you are done, so a person or a coding agent can take it without asking us anything. Look at [what is ready](DELEGATION.md#ready-to-start-today), read [how we work](CONTRIBUTING.md), and say that you are taking it.

Or read the part you believe least and [tell us why](https://github.com/manurueda/chispa/issues/new?template=design-challenge.yml).

## Licence

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), whichever you prefer. Chispa is independent: it is not part of the Rust Project, nor endorsed by it, by Apple or by any of the projects mentioned here.

*Chispa* is Spanish for *spark*.
