# 0002: How long do people wait for `cargo test`, and what does it take?

**Label:** measured in hexyl and ripgrep, and an [indication](../../CONTRIBUTING.md#rules-for-claims-and-numbers) in helix, on 24 December 2026, as [the protocol](../../docs/benchmark-protocol.md) says. Rust 1.100.1 on Linux, on virtual machines of GitHub with 4 processors.

## Why it matters

Chispa is there to make that wait shorter. Until somebody measures it, nobody knows whether it does, or for whom it is worse.

- **Question:** how long do people wait for `cargo test`, and what does it take, with plain Cargo and with Chispa?
- **What depends on it:** what Chispa says about itself in public, and what has to be mended first.
- **What would change our mind:** a step that takes longer, or much more of the machine, with Chispa than with plain Cargo.

## What is compared

| Name in the tables | What somebody types |
|---|---|
| `cargo-test` | `cargo test`. The others are compared with it. |
| `chispa-test` | `chispa test`, and `chispa wait` as soon as it has answered |
| `cargo-test-with-our-cache` | `cargo test`, with `RUSTC_WRAPPER=chispa` in the environment |

All of them with the debug information that Cargo leaves in a `dev` build, and not with [stock tools, tuned](../../docs/benchmark-protocol.md#what-counts-as-the-baseline), for which [the recipe](../../docs/tuned-stock.md) had just been written. `--debug none` measures the same with `CARGO_PROFILE_DEV_DEBUG=0`, which is near it, and we have not run that yet.

## The projects

[`projects.json`](projects.json) has them, each one at a commit, with what has to be there before its tests can run. This is how they were chosen:

1. Everybody can fetch them, and their licence is free. None of their code is in this repository.
2. They have a `Cargo.lock`, and need no library that has to be installed.
3. All their tests pass with plain Cargo on a clean machine, without a network. That left out `just` 1.60.0, with a test that fails on GitHub's Linux, and `hickory-dns`, whose tests look for names on the network.
4. Many small commits come right after the one that we start from. So the edits are edits that somebody made, and nobody chose them because they compile fast.
5. They fit on the disk of a Mac of GitHub, several times over. That left out `rust-analyzer`, `nushell` and `jj`.
6. From the smallest to the largest there is a factor of 40 in lines of code, and of 5 in packages.

| | Lines of Rust | Packages of its own | Packages in the lock file | Licence |
|---|--:|--:|--:|---|
| [hexyl](https://github.com/sharkdp/hexyl) | 2,380 | 1 | 73 | MIT or Apache-2.0 |
| [ripgrep](https://github.com/BurntSushi/ripgrep) | 50,250 | 11 | 60 | MIT or Unlicense |
| [helix](https://github.com/helix-editor/helix) | 96,096 | 14 | 333 | MPL-2.0 |

*Lines that are not blank, with comments and tests.*

Some tests of helix want its grammars for Rust, Ruby and C++. `measure.py` fetches them, builds them once and puts them where helix looks for the settings of its user, because some of those tests change `HELIX_RUNTIME` themselves. A block of helix takes some 20 minutes, so it has fewer steps: nobody edits what still fails, and there are no two or four worktrees at once.

## What happens in a block

Each block is a life for each setup: it starts without a worktree, without anything built and with an empty cache, and one step follows the other as they do for somebody who works. The order of the setups is random in each block. A step starts when nothing of ours works any more, also behind.

| Step | What it is |
|---|---|
| The first build | A new clone, and nobody has compiled any of it. What the projects depend on is already fetched. |
| Nothing has changed | The same command again |
| A second worktree with the same source | `git worktree add`, and the same command there |
| The first edit there | That worktree has never compiled an edit |
| An edit inside a function | One line or a few, and nothing that other crates see |
| Others see it | A new method, a new case or a new name, with whatever uses it |
| Only the tests | An edit in the tests, inside a library or in `tests/` |
| A test that fails | The test comes before the code that it needs, as whoever writes the test first has it. Cargo stops there. |
| Another edit, and it still fails | |
| The mend | The code that was missing, and everything passes again |
| A test that fails in `tests/` | The same in the program whose tests take longest, and then its mend. Only ripgrep has this step, and the tables here are from before. |
| Two more new worktrees at once | Each one with an edit that nobody has compiled |
| Four worktrees at once | Each one with another edit, as four agents would have them, if all of them also wait for stock Rust |

**Nothing here was measured on a Mac.** It needs a quiet one for itself, for hours, and we have not had one. [Experiment 0022](../0022-the-first-launch/README.md#after-an-edit) has the edits of this one on a Mac that was not quiet, with few blocks.

Each worktree has a temporary directory of its own, with every setup. The tests of ripgrep use a fixed name there, and in two worktrees at once some of them failed, also with plain Cargo.

`measure.py` makes a patch of each edit from the history of the project. It checks that the tests fail where the table says so and nowhere else.

## How each figure is made

[`chispa-bench`](../../crates/chispa-bench/src/lib.rs) measures, as [the protocol](../../docs/benchmark-protocol.md) says.

- **Until the answer:** from the moment the edit is in place until the command ends.
- **Until stock Rust confirms it:** from the same moment until `chispa wait` ends. Plain Cargo is stock Rust, so there both are the same.
- **Processor time:** what the whole machine worked from one step to the next, once everything is quiet again, without what the harness itself used. So all that somebody left behind is in it, and also what the system does by itself: the tables say how much that is.
- **Memory:** the highest sum of what all the processes had at the same time.
- **Disk:** how much less was free at the end of the step than before the life began.

A figure is the median of all the blocks, with the quartiles after it. A ratio has the interval that holds it in 95 of 100 tries, choosing whole blocks. It is only called a difference if the interval leaves out 1 and it is at least 5%.

## Result

Ten blocks of hexyl and ripgrep and five of helix, on 24 December 2026, with Chispa as of `c78282d63`. No answer was wrong, no sample was noisy, and nothing was swapped.

**[The page with the figures](../../docs/figures.md)** has one table for each project, with what is slower first. Every step with every figure and its interval is in [`hexyl.md`](results/hexyl.md), [`ripgrep.md`](results/ripgrep.md) and [`helix.md`](results/helix.md). The worst of it:

| With `chispa test` | hexyl | ripgrep |
|---|---|---|
| Wait for the first edit in a second worktree | 1.26 s and not 0.531, 2.36 times (2.24 to 2.38) | 7.17 s and not 5.45, 1.32 times (1.30 to 1.34) |
| Four at once, the last one to have its answer | 1.77 s and not 1.43, 1.24 times (1.21 to 1.28) | 18.6 s and not 17.4, 1.07 times (1.03 to 1.11) |
| Processor time of that first edit | 7.42 s and not 1.30, 5.71 times | 44.0 s and not 12.5, 3.53 times (3.51 to 3.55) |
| Processor time of the four at once | 10.6 s and not 5.03, 2.11 times | 140 s and not 66.1, 2.12 times |
| Disk at the end | 2.80 GB and not 1.28, 2.19 times | 11.2 GB and not 4.58, 2.44 times |

And the best of it, after an edit inside a function: 0.91 to 0.94 times the wait in hexyl, and 0.47 to 0.66 in ripgrep.

In helix, with five blocks, the first edit in a second worktree takes 51.6 s and not 43.1 (1.20 times), and a test that fails says so after 14.4 s and not 11.1 (1.30 times). The other edits take 0.43 to 0.61 times as long, and the first build 0.90. At the end the disk has 28.9 GB and not 12.7.

### Does it agree with itself?

[`halves.py`](halves.py) cuts the blocks of a run into two halves, in every way there is, and compares the middle one of each half. What the same setup says twice should be the same:

| | Blocks | The step in the middle | The worst step, plain Cargo | The worst step, `chispa test` |
|---|---:|---:|---:|---:|
| hexyl | 10 | 0.5 to 1.0% apart | 2.1% | 3.7% |
| ripgrep | 10 | 0.6 to 1.0% | 2.0% | 6.3% |
| helix | 5 | 1.4 to 2.6% | 2.9% | 6.0% |

So a difference below some 3% is none here. A whole run has twice the blocks of a half, and should say it better.

### With the next Rust

Before Rust 1.102, on Linux, the first edit in a new worktree [makes all the objects of a program again](https://github.com/rust-lang/rust/pull/166074), whatever rustc remembers. Is that all that is lost there? We asked in ripgrep on 25 December 2026, with both versions in each block, on one machine (AMD EPYC 9V74). It is an [indication](../../CONTRIBUTING.md#rules-for-claims-and-numbers), with five blocks. Each ratio is against plain Cargo with the same version.

| The first edit in a second worktree | Rust 1.100.1 | Rust 1.102.0-beta.2 |
|---|---|---|
| `cargo test` | 6.12 s (6.06 to 6.19) | 5.88 s (5.87 to 5.89) |
| `chispa test` | 7.77 s (7.77 to 7.80), 1.27 times (1.25 to 1.32) | 5.17 s (5.17 to 5.18), 0.88 times (0.84 to 0.90) |
| `cargo test` with our cache | 7.88 s (7.88 to 7.89), 1.29 times (1.26 to 1.32) | 6.10 s (6.07 to 6.22), 1.04 times (1.02 to 1.06), no difference shown |
| Processor time with `cargo test` | 14.0 s | 13.8 s |
| Processor time with `chispa test`, and its confirmation | 47.6 s, 3.40 times (3.33 to 3.48) | 31.9 s, 2.30 times (2.29 to 2.31) |

So in ripgrep nothing is left of the longer wait. What is left is the processor of the confirmation, as after any other edit. It says nothing of hexyl, which loses its time in another way: with macros.

**Nobody has this yet.** Chispa does not accept 1.102, and with a version that it does not know its cache shares nothing. For this we raised that number in a copy, and `measure.py` had a setup for each version. The samples are in [`ripgrep-beta.jsonl`](results/ripgrep-beta.jsonl).

## What we conclude

- `chispa test` makes most waits shorter where there are several crates and the tests take a while, and hardly any where there is one small crate.
- It is not free: about twice the processor after an edit, and more than twice the disk. Whoever pays for the processor, as on GitHub, or has little battery left, has to know.
- The first edit in a new worktree is what has to be mended first. It is what every new agent does.
- Our cache by itself is good for new worktrees and nothing else.

## What it does not show

- **What happens while somebody goes on typing.** Each step begins when everything is quiet, and that favours Chispa: whoever asks again after two seconds finds the machine busy with the confirmation. Only the steps with several worktrees at once have something of that.
- **How soon an answer is confirmed when nobody asks.** `chispa wait` comes right after each answer. That is the shortest that a confirmation can be. By itself Chispa waits for a pause.
- **How it is in general.** These are three projects and some small edits. The edits are real, but we took those that apply on top of each other and whose tests pass, or fail on purpose.
- **How it is on another machine.** GitHub's are virtual and have 4 processors. They say nothing of a Mac: Chispa [does less on Linux](../../docs/supported.md#machines).
- **Short peaks of memory.** The harness looks every 10 to 50 milliseconds, and between two looks it can be more.
- **Who used the disk.** It is how much less was free, whoever wrote it. On a Mac, a clone of a file takes no room until somebody changes it, and that is how it counts here too.
- Nothing about `cargo check`, `clippy` or `nextest`, and nothing about other caches.

## The samples

[`results`](results/) has a file for each project, as the harness wrote it. Its first line says what was measured: machine, system, versions, and the number that decides every order. Then comes a line for each sample, also those that do not count because they warmed the machine up. The commit of the harness there, `7c846ccf`, is Chispa as of `c78282d63` with the script and the projects of this folder on top. Both are of the copy in which we worked, and this repository has neither.

Next to each file `measure.py` leaves a directory that ends in `.kept`, with what Chispa wrote down in each step: `03-chispa-test-04-journal` is why each crate was compiled or not in the fourth step of block 3, how long that took and in which directory. `tests` instead of `journal` is the same for the test programs. Those are 10 MB, so they are not here. They have the paths of the machine as they are: look before you publish yours.

It also leaves `together.md`, which adds up two steps in each block: asking in a new worktree, and the first edit there. That is the last table of each file here. To make the other tables again from the samples:

```console
cargo run --release -p chispa-bench -- report experiments/0002-first-figures/results/ripgrep.jsonl --out tables.md
```

## Run it

```console
python3 experiments/0002-first-figures/measure.py hexyl ripgrep
```

It needs the network at the beginning, some 40 GB of disk on Linux, and hours with nothing else on the machine. `--help` says how to measure less. On a Mac this one has fewer steps, and should take some 40 minutes. We have not run it. The ones that we have run there are in [experiment 0022](../0022-the-first-launch/README.md).

```console
python3 experiments/0002-first-figures/measure.py ripgrep --debug usual --setups plain,chispa --edits inside-3,seen-1,new-1
```

The [workflow `bench`](../../.github/workflows/bench.yml) does the same on a machine of GitHub.

**Where the variable `CI` is set, take it away** if you build by hand. Since 1.99, Cargo compiles nothing incrementally there, [even if it is empty](https://github.com/rust-lang/cargo/pull/17220), and GitHub sets it. Then every edit takes longer than for anybody at home, with plain Cargo and with Chispa. `measure.py` takes it away, and builds a small crate first to see that it is enough. Do not set `CARGO_INCREMENTAL=1` instead: that turns it on for `release` too, and nobody has that either.
