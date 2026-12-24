# Estimates

What we expect, before measuring anything. **Everything on this page is estimated or modelled, unless it says published.** Nothing was compiled or timed to write it.

Each figure has a range: low, *likely* and high. When a measurement replaces one, we keep the old value next to it and say how far off it was.

## What is being estimated

One small edit, inside a private function, in a crate that others depend on. One test program is requested. The clock starts when the file is saved and stops when the test starts running. An M3 Max with nothing else to do.

**What this leaves out:** the time your tests take to run. In a project with heavy tests it can be most of the wait, and nothing on this page makes it shorter. [WP-006](../DELEGATION.md#wp-006-baselines-of-the-public-workloads) measures it and [WP-211](../DELEGATION.md#wp-211-run-only-the-tests-that-matter) is about running fewer.

| Project | Own code | Dependencies |
|---|---|---|
| Small | 20,000 lines | 100 |
| Medium | 150,000 lines | 400 |
| Large | 600,000 lines | 900 |

| Setup | Is |
|---|---|
| **A. Stock** | Cargo and rustc as installed |
| **B. Tuned** | The same tools with the best settings, a terminal exempt from scanning, and large crates split |
| **C. Tuned and shared** | B with a cache shared between worktrees |
| **D. Resident engine** | A process that stays alive and compiles only what changed, like rustd |
| **E. New compiler** | Written for this from the start, like Blaze |

## From saving to a running test

Seconds: low / **likely** / high.

| Project | A. Stock | B. Tuned | C. Tuned and shared | D. Resident engine | E. New compiler |
|---|---|---|---|---|---|
| Small | 0.5 / **1.2** / 3 | 0.35 / **0.7** / 2 | 0.4 / **0.8** / 2.2 | 0.12 / **0.3** / 2.1 | 0.03 / **0.07** / 0.3 |
| Medium | 1.7 / **4.1** / 11 | 1 / **2.5** / 6.5 | 1 / **2.6** / 7 | 0.2 / **0.6** / 2.5 | 0.06 / **0.2** / 0.8 |
| Large | 4 / **13** / 42 | 2.5 / **8.2** / 24 | 2.6 / **8.4** / 25 | 0.4 / **1.2** / 6 | 0.2 / **0.7** / 2.5 |

What it says:

- **Tuning is the best buy.** It saves 1.6 of 4.1 seconds without any risk of being wrong. About one second of that comes from splitting large crates and the rest from settings.
- **Sharing does not speed up one edit.** It pays with several worktrees, below.
- **The big jump needs an engine that remembers.** That is also where being wrong becomes possible.

How sure we are: medium for A and B, low for D, very low for E. D assumes that crates which depend on the edited one are skipped when nothing they can see has changed. rustc does not do that yet. Without it, D would take about 1.3 s for the medium project.

## One edit, stage by stage

Medium project. Milliseconds: low / **likely** / high. A, B and C differ from each other mainly in the first rows.

| Stage | A. Stock | B. Tuned | D. Resident engine | E. New compiler |
|---|---|---|---|---|
| Notice the change | | | 3 / **15** / 60 | 2 / **10** / 50 |
| Cargo or its equivalent | 100 / **200** / 600 | the same | 20 / **40** / 200 | 1 / **5** / 25 |
| Start rustc, read metadata and previous state | 350 / **1070** / 2700 | 250 / **680** / 1700 | 15 / **50** / 400 | 10 / **50** / 200 |
| Read, expand macros, resolve names | 230 / **780** / 2100 | 150 / **475** / 1300 | 25 / **80** / 500 | 4 / **15** / 70 |
| Check types and borrows | 130 / **370** / 1000 | 80 / **230** / 650 | 20 / **60** / 400 | 6 / **25** / 120 |
| Generate code | 220 / **700** / 2400 | 100 / **335** / 1300 | 20 / **70** / 700 | 8 / **30** / 150 |
| Link | 350 / **700** / 1600 | 250 / **500** / 1200 | 60 / **180** / 900 | 8 / **35** / 200 |
| Sign | 8 / **30** / 80 | the same | the same | 0 / **15** / 60 |
| First launch | 120 / **250** / 1000 | 5 / **15** / 50 | 5 / **15** / 50 | 3 / **10** / 50 |
| Test starts | 5 / **20** / 50 | the same | the same | 3 / **10** / 40 |

In the stock setup, rustc's front end (the three rows from starting rustc to checking) takes **54%**, generating code 17%, linking 17% and the first launch 6%.

### Ceilings

If a stage takes a share *s* of the wait and becomes free, the whole gets at most 1 / (1 − *s*) times faster.

| Stage made free | Share | Best case |
|---|---|---|
| Generate code | 17% | 1.20 times |
| Link | 17% | 1.20 times |
| First launch | 6% | 1.06 times |
| All of the front end | 54% | 2.2 times |

No single stage gets us from seconds to tenths of a second. That is why engines that remember are so interesting, and why this project does not start by writing a back end.

### Where the figures come from

| Row | Basis |
|---|---|
| rustc's stages | Published profiles of ripgrep, eza and cargo on [perf.rust-lang.org](https://perf.rust-lang.org), per line of code: about 50 ms per 1,000 lines for the edited crate and 35 for part of the ones that depend on it. They come from a Linux machine and are not rescaled. |
| Cargo | Builds with nothing to do: published values between [0.1](https://mittsbuild.com/the-hundred/) and [0.5 s](https://goals.rust-lang.org/2026/relink-dont-rebuild.html) |
| Link | Apple's linker on an M4 Mac mini: [99 to 275 ms](https://github.com/wild-linker/wild/blob/main/benchmarks/mac-mini-m4.md) for three programs. Larger projects on Linux with Wild: [0.8 and 1.3 s](https://goals.rust-lang.org/2026/relink-dont-rebuild.html) |
| First launch | An empty program on an M2: [120 to 180 ms scanned, 3 to 9 without](https://github.com/rust-lang/cargo/pull/15908). On macOS 27, [80 ms plus 5 ms for each MB](https://github.com/kixel-ai/rust2/blob/main/bench/build/README.md#macos-first-launch), so 250 ms is a program of about 35 MB. |
| D | rustd's own figures: [0.21 to 2.08 s](https://github.com/DioxusLabs/rustd/blob/main/docs/cargo.md) for three small projects on a Mac |
| E | Blaze's own figures: [43 to 884 ms](https://github.com/indexable-inc/blaze) for six projects on Linux, and [109 to 454 ms](https://github.com/indexable-inc/blaze/blob/4d5d4804035d8fc79bece393f76215b61fb09262/docs/benchmarks.md) for four on a Mac. Other people's reports on a Mac are [much worse](blaze.md#on-a-mac-today). |

As a check: Blaze measured stock Cargo at 6.8 to 7.2 s for two medium projects, and 10.6 to 22.8 s for two large ones, on its Linux machine. Our likely values for A are lower because we assume faster cores. They could be wrong by a factor of two.

## Eight agents at once

Medium project.

| Question | Low / **likely** / high | Based on |
|---|---|---|
| Processor time that a fresh worktree repeats | 77 / **89** / 97% | Dependencies are about 70% of the work, and almost all of it is shared |
| The same for a single edit | 0 / **5** / 20% | Each edit is new |
| Fresh worktree, without shared cache | 25 / **45** / 110 s | Published: [99 s](https://docspring.com/blog/posts/rust-git-worktrees-kache/) on an M2 Pro |
| Fresh worktree, with it | 4 / **10** / 35 s | Published: 14 s, same source |
| Work done in an ordinary hour, against tuned | 1.3 / **2.4** / 4.5 times | Assumes 17 edits, 2 branch updates and half a cold build per agent and hour |

A warning from elsewhere: in one test on a Mac, sccache cut the processor time [from 20.3 to 8.0 hours, and the waiting time only from 76 to 73 minutes](https://github.com/alex09x/mitts#performance). Mitts, the tool of the person who ran the test, got 2.7 hours and 13 minutes. Saving work is not the same as saving time, and how it is saved matters.

This table does not count [the first edit in a new worktree](architecture/sharing.md#the-first-edit-in-a-new-worktree), which some caches make slower.

## What confirming costs

Processor seconds per edit on the medium project, with a fast engine that answers every edit and stock rustc confirming only some.

| Confirm | Low / **likely** / high |
|---|---|
| No engine, stock rustc every time (today) | 3.1 / **6.3** / 22 |
| Every edit | 3.4 / **7.1** / 24 |
| Every 3rd | 1.6 / **3.5** / 12 |
| Every 5th | 1.2 / **2.9** / 10 |
| Every 10th | 0.9 / **2.2** / 7.6 |

It assumes 0.8 processor seconds for the engine, 6 for a confirmation, growing as more edits pile up, and 5 of every 100 edits rejected later by rustc. All of that is guessed. The conclusion is robust, though: confirming every edit costs more than today, and confirming one in five costs about half.

Confirm more rarely and more edits are built on something that may be wrong. With the same guess, a confirmation would find a problem 5% of the time if it covers one edit, 14% with three, 23% with five and 40% with ten. We would choose three to five, and always before a commit.

## Memory

| | Low / **likely** / high |
|---|---|
| One rustc | 0.15 / **0.5** / 2.3 GB |
| One link | 0.15 / **0.5** / 2 GB |
| A resident engine, per repository | **1.3** GB for ripgrep and **9.4** for a larger project, published by [rustd](https://github.com/DioxusLabs/rustd/blob/main/docs/cargo.md) |
| A new compiler, at its peak | **2.9** GB for ripgrep, **12.5** for nushell and **26.1** for bun, published by [Blaze](https://github.com/indexable-inc/blaze/blob/4d5d4804035d8fc79bece393f76215b61fb09262/docs/benchmarks.md) |

With 20 GB for builds, of which 2 stay free, 36 typical jobs fit but only 7 of the worst ones. Usually the 16 cores run out first. Now and then memory does, and then everything stops. That is why jobs should start according to the memory that *each one* used last time, and not a fixed number.

Eight resident engines do not fit, and neither do two large builds with Blaze at once. Whatever stays alive must be shared by all the worktrees of a repository, and engines have to ask for memory like everybody else.

## What each thing would cost

Person-months, by comparison with similar projects, assuming that coding agents write much of the code. Low / **likely** / high.

| Piece | Person-months | Do we do it? |
|---|---|---|
| Benchmark harness | 1 / **2** / 4 | Yes |
| Referee and other checks | 2 / **6** / 12, and then upkeep | Yes |
| Improve an existing cache | 2 / **5** / 10 | Only what we learn with ours, offered there |
| Write our own cache and coordinator | 8 / **14** / 24 | Yes, [since 23 December 2026](decisions.md). Before, no: it existed. |
| TPDE on macOS | 3 / **6** / 12 | Its first steps, upstream |
| Cranelift: panics, debugging, vector instructions | 4 / **8** / 16 | Its first steps, upstream |
| Incremental linking on macOS, inside Wild | 6 / **12** / 24 | Prototype, upstream |
| The same, from scratch | 18 / **36** / 60 | No |
| Our own back end | 12 / **30** / 60 | No |
| A rustc that stays alive | 12 / **36** / 72 | No: we map the obstacles |
| A front end from scratch | 120 / **300** / 600 | No |

Some of the comparisons behind it: Apple support in LLD was [planned in February 2020](https://discourse.llvm.org/t/contributing-lld-for-mach-o/54629) and [useful in January 2021](https://discourse.llvm.org/t/making-ld64-lld-default-to-the-new-mach-o-port/57346). Wild needed seven months to [link itself on a Mac](https://github.com/wild-linker/wild/releases/tag/0.11.0), with three. The upstream goal for Cranelift asks for [$65,000 for four person-months](https://goals.rust-lang.org/2026/improve-cg_clif-performance.html). gccrs planned three weeks for name resolution and [needed nearly three years](https://lwn.net/Articles/1095553/).

The verdict layer (Phase 2) has nothing similar to compare with. We guess 4 / **9** / 18.

Coding agents wrote a first version of the harness, the referee, the cache and the verdict layer in two days, on 23 and 24 December 2026. That does not replace these figures. They are for something that has been tried on real projects and measured, and none of the four has.

## The ones most likely to be wrong

| Estimate | The cheapest way to find out | Package |
|---|---|---|
| D and E on a Mac, for medium and large projects | Ten edits on one real repository | WP-011 |
| How much of the work belongs to crates that depend on the edited one | Count them for the last 200 commits, without compiling | WP-007 |
| First launch by size of the program, on your Mac | Launch copies of 30, 110 and 300 MB, twice | WP-106 |
| Link time | Repeat one saved link command | WP-402 |
| How many edits rustc rejects after an engine accepted them | Run saved edits of agents through `cargo check` | WP-011, WP-008 |
