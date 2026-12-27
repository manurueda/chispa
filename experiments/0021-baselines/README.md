# 0021: What does stock Rust take, and where does the time go?

**Label:** measured on 25 December 2026 on two machines of GitHub with Linux (x86-64, 4 processors, 16 GB) and stock Rust 1.100.1, five rounds after one that does not count. The machines are virtual and the rounds are few, so all of it is an [indication](../../CONTRIBUTING.md#rules-for-claims-and-numbers). [A Mac](#on-a-mac) came a day later, while others were at work on it. Nothing of ours was in use.

## Why it matters

What we do first depends on where the time goes with the tools that everybody has. This is the baseline for [WP-006](../../DELEGATION.md#wp-006-baselines-of-the-public-workloads). Several experiments had measured a part of it. This one measures what was missing, and has [all the answers in one place](#where-the-time-goes).

**What would change our mind:** if a build from nothing did not wait for processors, sharing work between worktrees would matter less than making the slowest crates faster.

## Method

[`baselines.py`](baselines.py) takes the three [pinned workloads](../../workloads/README.md), with what `cargo` does if nobody tells it anything, so with all the debug information. In each round:

1. **From nothing:** `target` is deleted, and `cargo test --no-run --timings`. What the packages come from is on the disk already.
2. **Nothing to do**, and then **the tests**, with `cargo test`.
3. **E10, E11 and E12:** the edit and `cargo test --no-run`, then back to how it was and the same again.
4. **From nothing, `--release`:** `cargo build --release --timings`, without the tests.

Before the rounds there is one build that nobody times. In it our script goes in front of rustc and of the linker, and asks the system for the most memory that each of them has had.

**What a build from nothing waits for.** Cargo writes down which compile let each other one start. So we begin with the one that ended last, and go back to whatever let it start, and so on. That chain is the *path*. If a crate was ready and did not start, it was waiting for a processor.

```sh
python3 scripts/workloads.py fetch ~/workloads ripgrep
python3 experiments/0021-baselines/baselines.py ripgrep ~/workloads
python3 experiments/0021-baselines/baselines.py tables experiments/0021-baselines/results/*.json
python3 experiments/0021-baselines/baselines.py tables experiments/0021-baselines/results/mac/*.json
```

## Result

Seconds until it ends: the middle one of five, and the two that hold the middle half. hexyl and ripgrep ran [on one machine](https://github.com/manurueda/chispa/actions/runs/51733499172) (Intel Xeon Platinum 8573C) and wasm-tools [on another](https://github.com/manurueda/chispa/actions/runs/51735185152) (AMD EPYC 9V45), so do not compare it with the other two.

| | hexyl | ripgrep | wasm-tools |
|---|---:|---:|---:|
| From nothing | 7.53 (7.50 to 7.55) | 16.0 (16.0 to 16.0) | 81.8 (81.3 to 84.0) |
| From nothing, `--release` | 12.5 (12.4 to 12.5) | 24.4 (24.4 to 24.5) | 82.0 (81.7 to 82.1) |
| Nothing to do | 0.036 (0.036 to 0.038) | 0.036 (0.035 to 0.037) | 0.18 (0.17 to 0.23) |
| Running the tests | 0.076 (0.076 to 0.078) | 4.36 (4.32 to 4.40) | 16.3 (16.1 to 16.3) |
| E10: another feature | 2.44 (2.37 to 2.49) | 3.93 (3.93 to 3.96) | 32.9 (32.6 to 33.3) |
| … and back | 0.037 (0.036 to 0.037) | 0.63 (0.62 to 0.63) | 0.13 (0.13 to 0.13) |
| E11: another branch | 0.55 (0.52 to 0.57) | 1.65 (1.64 to 1.65) | 5.30 (5.18 to 5.54) |
| … and back | 0.57 (0.56 to 0.57) | 1.63 (1.62 to 1.64) | 5.53 (5.46 to 5.60) |
| E12: another version of a dependency | 3.96 (3.94 to 4.01) | 12.4 (12.3 to 12.5) | 57.9 (56.2 to 58.4) |
| … and back | 0.036 (0.035 to 0.036) | 0.63 (0.62 to 0.93) | 0.22 (0.21 to 0.38) |

The processor time of each is in what `tables` says.

- **Another version of one dependency** costs 53 to 78% of a build from nothing. To go back costs nearly nothing, because Cargo still has the old one.
- **To go to another branch and back costs twice**, because both have the same names in `target` and Cargo only keeps the last one.

### What a build from nothing waits for

The round in the middle of the five:

| | Processors at work, of 4 | The path itself | Ready, and waiting for a processor | What takes most on the path |
|---|---:|---:|---:|---|
| hexyl | 3.8 | 54% | 45% | `regex-automata` 1.9 s, `regex-syntax` 1.3 s |
| ripgrep | 3.8 | 45% | 55% | `regex-automata` 4.8 s, `regex-syntax` 1.3 s |
| wasm-tools | 3.9 | 32% | 68% | `wit-parser` 6.0 s, `wasmparser` 5.1 s, the tests of `wit-parser` 4.3 s |
| hexyl, `--release` | 1.6 | 99% | 1% | The program 5.9 s, `clap_builder` 4.5 s |
| ripgrep, `--release` | 3.8 | 49% | 51% | The program 6.4 s, `ignore` 4.7 s |
| wasm-tools, `--release` | 3.8 | 14% | 86% | The program 7.2 s, its library 4.1 s |

With 4 processors a build of the tests from nothing waits mostly for processors, and the larger the project, the more. Only hexyl with `--release` is a chain, and there no more processors would help. With 12 or 16 the path weighs more. How much, this does not say: with more processors, another path decides.

### Memory

The most that one of them had at once, in a build of the tests from nothing:

| | The largest rustc | The largest link |
|---|---|---|
| hexyl | 383 MiB, `regex-automata` | 182 MiB, its tests of the program |
| ripgrep | 415 MiB, `regex-automata` | 301 MiB, `rg` |
| wasm-tools | 1,723 MiB, `cranelift-codegen` | 1,370 MiB, the tests `linking` |

### On a Mac

An M3 Max with 16 processors, 48 GB and macOS 27.0, on 26 December 2026, with the lowest priority. Others were at work: the load average was 18, 88 and 44 when each project began. So the waits are too long, and the processor time says more. Five rounds, and three in wasm-tools. Seconds, the middle ones:

| | hexyl, wait | Processor | ripgrep, wait | Processor | wasm-tools, wait | Processor |
|---|---:|---:|---:|---:|---:|---:|
| From nothing | 3.3 | 20 | 6.4 | 47 | 31 | 242 |
| From nothing, `--release` | 20 | 16 | 9.5 | 68 | 34 | 261 |
| Nothing to do | 0.060 | 0.053 | 0.062 | 0.057 | 0.18 | 0.17 |
| Running the tests | 0.74 | 0.21 | 7.6 | 8.3 | 19 | 35 |
| E10: another feature | 1.7 | 4.6 | 1.8 | 9.5 | 15 | 85 |
| E11: another branch | 0.50 | 2.2 | 0.98 | 5.4 | 3.2 | 15 |
| E12: another version of a dependency | 2.6 | 6.8 | 5.2 | 30 | 34 | 156 |

To go back from E10 and E12 takes about as long there as nothing to do, and 0.57 s in ripgrep. To go back from E11 costs the same as to go.

**What a build from nothing waits for** is another thing there:

| | Processors at work, of 16 | The path itself | Ready, and waiting for a processor | What takes most on the path |
|---|---:|---:|---:|---|
| hexyl | 6.1 | 94% | 5% | `clap_builder` 1.2 s |
| ripgrep | 7.3 | 97% | 2% | The program 1.8 s, `ignore` 1.5 s |
| wasm-tools | 7.9 | 97% | 3% | `cranelift-codegen` 8.2 s, `wasmtime` 5.3 s, a script that runs 4.5 s |

With `--release` it is 98 and 99%. So a build that is alone on such a Mac is a chain of crates, one after another, and half of the processors have nothing to do.

**A new worktree** takes as long as from nothing, though all the packages are there. On 27 December, with 4 jobs and three rounds in turns, in seconds. The load average was 9 when it began and 11 when it ended ([the data](results/mac-worktree/)):

| | hexyl | ripgrep | wasm-tools |
|---|---:|---:|---:|
| From nothing | 4.63 | 9.45 | 53.0 |
| In a new worktree | 4.66 | 9.47 | 53.0 |

The processor works for as long too: 18, 40 and 218 to 220 seconds in both.

**Memory:** the largest rustc had 218, 249 and 1,276 MiB, and the largest link 91, 165 and 621. The links take about half of what they do on Linux: Apple's linker does not copy the debug information.

## Where the time goes

The three largest costs after a small edit, E1, which changes a value inside a function. The shares of the wait are from [0017](../0017-projects-nobody-had-tried/tests.md), with `line-tables-only`. How rustc's work divides is from [0003](../0003-rustc-after-an-edit/README.md#after-the-edits-of-our-workloads), with all the debug information.

| | Running the tests | Building them | Inside of the build |
|---|---:|---:|---|
| hexyl | 21% (0.07 s) | 79% (0.26 s) | Linking 70%, the front end 19%, code 6% |
| ripgrep | **85%** (3.53 s) | 15% (0.61 s) | Linking 64%, the front end 19%, code 5% |
| wasm-tools | **91%** (13.6 s) | 9% (1.3 s) | Nobody has divided it |

So the three largest are running the tests, linking and the front end. In ripgrep and wasm-tools the first one is more than all the others together, also in processor time. For wasm-tools we only know how [`cargo check`](../0016-what-rustc-repeats/README.md#where-the-time-of-check-goes) divides.

| Question | Where |
|---|---|
| E1 to E9 in the three workloads, building and running | [0017](../0017-projects-nobody-had-tried/tests.md) |
| What rustc does after each edit | [0003](../0003-rustc-after-an-edit/README.md#after-the-edits-of-our-workloads) for `test`, [0016](../0016-what-rustc-repeats/README.md#where-the-time-of-check-goes) for `check` |
| What Cargo takes by itself | "Nothing to do", above. What the system takes at least: [0010](../0010-floors/README.md#result) |
| A new worktree, with stock Rust and with ours | [0002](../0002-first-figures/README.md#result): as long as from nothing with stock Rust, and [on a Mac](#on-a-mac) too |
| Several at once | [0013](../0013-several-agents/README.md#result), 1, 2, 4 and 8 in ripgrep |
| The same with better settings | [0014](../0014-settings-of-stock-rust/README.md#result) |

## What we conclude

- **After a small edit, whoever has slow tests gains most by [not running those that cannot change](../../docs/architecture/sharing.md#only-the-tests-that-reach-what-has-changed).** No compiler helps with that.
- **Then comes linking,** and not generating code.
- **Work that is not done again is worth more than faster crates** when a worktree is new: with 4 processors, most of the wait is for processors.
- **On a Mac with 16 that is not so** for one build alone, and we had written that this would change our mind. It changes the reason. The cache takes the crates of the chain away too, and [a second worktree](../0022-the-first-launch/README.md#after-an-edit) of ripgrep took 5.4 seconds there and not 12. And with several agents at once, the processors do run out.
- **One large link takes over 1 GB.** Four of them at once would leave little of 16 GB, and that is why a [job asks before it starts](../../docs/architecture/sharing.md#threads).

## What it does not show

- **A Mac that does nothing else.**
- **How long it takes to fetch the packages,** or a disk that is cold: all of it was read just before.
- **Small peaks of rustc.** We ask every 5 ms, and what it takes in the last ones can be missing.
- **Tuned stock Rust from nothing,** or E10 to E12 with it.
- **Two, four or eight at once in hexyl and wasm-tools.**
