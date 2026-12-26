# Estimates

What we expected, before measuring anything. **Everything on this page is estimated or modelled, unless it says published or indication.** Nothing was compiled or timed to write the estimates.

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

### What the system takes at least

The same stages with nothing in them: an empty library, the smallest program. *[Indications](../experiments/0010-floors/README.md)* from two virtual machines with Linux and from an M3 Max where others were at work, the middle of 100 samples. They are not for a medium project, so they replace nothing in the table above. They say what no design can go below if it does things in this way.

| Stage | Linux, x86-64 | Linux, arm64 | Mac | Likely above, for A |
|---|---:|---:|---:|---|
| Notice the change, with events | 0.03 ms | 0.03 ms | 11 ms | |
| Cargo with nothing to do, 18 packages, through rustup | 64 ms | 74 ms | 73 ms | 200 ms |
| rustup's part of that | 17 ms | 21 ms | 8 ms | |
| Start rustc and end | 4.7 ms | 6.4 ms | 24 ms | part of 1070 ms |
| An empty library, to object code | 10 ms | 16 ms | 31 ms | |
| Link, with the linker that comes by default | 20 ms | 89 ms | 46 ms, with the signature | 700 ms |
| Sign | | | | 30 ms: only on a Mac |
| First launch | 0.5 ms | 0.9 ms | 134 ms | 250 ms: a Mac looks at the program first, and Linux does not |

Cargo, the smallest program and its launch add up to 99 and 188 ms on Linux, and to 290 on the Mac (*modelled*). So an answer in 100 ms needs [a way without Cargo](rfcs/0000-engine-interface.md#when-quick-does-without-cargo), a program that [macOS has looked through before](architecture/image.md#macos-can-look-before), few crates in a row and a fast linker, before anybody talks of compiling faster. [What each floor means for us](../experiments/0010-floors/README.md#what-we-conclude).

### Against what Linux says

*[Indications](../experiments/0021-baselines/README.md)* from three public projects on Linux with 4 processors. Not one of them is our small or medium project, and the estimates are for a Mac, so the tables stay as they are. This is how far off they look:

| | Estimate, low / **likely** / high | On Linux |
|---|---|---|
| Building after a small edit, tuned (B). Small project. | 0.35 / **0.7** / 2 s | 0.5 to 0.6 s in ripgrep, with 50,000 lines and all its tests |
| The same, medium project | 1 / **2.5** / 6.5 s | 1.0 to 1.3 s in wasm-tools, with 186,000 lines and all its tests: half of the likely value |
| Linking, of the wait | 17% | 64 to 70% of rustc's work in hexyl and ripgrep. **Four times as much.** They link one program for each file of tests, and we had counted one in all. |
| The front end | 54% | 19% there |
| Generating code | 17% | 5 to 6% there. More if a line moves. |
| One rustc, the largest | 0.15 / **0.5** / 2.3 GB | 0.4, 0.4 and 1.8 GB |
| One link, the largest | 0.15 / **0.5** / 2 GB | 0.2, 0.3 and 1.4 GB |

What we had not estimated is what weighs most: in ripgrep and wasm-tools, running the tests takes 85 and 91% of the wait after that edit.

### Ceilings

If a stage takes a share *s* of the wait and becomes free, the whole gets at most 1 / (1 − *s*) times faster.

| Stage made free | Share | Best case |
|---|---|---|
| Generate code | 17% | 1.20 times |
| Link | 17% | 1.20 times |
| First launch | 6% | 1.06 times |
| All of the front end | 54% | 2.2 times |

*Our first [indications](roadmap.md#what-the-gate-says-so-far) say that it depends on the edit. If no line moves, generating code is 0.3 to 5.5% of rustc's time, and linking 32 to 43%. After changes like those of people, LLVM is at work during 1 to 6% of the wait in three projects, and 13 to 16% in the largest crate of a fourth. All that is without debug information. They are a few places, so the table stays as it is.*

No single stage gets us from seconds to tenths of a second. That is why engines that remember are so interesting, and why this project does not start by writing a back end.

### Where the figures come from

| Row | Basis |
|---|---|
| rustc's stages | Published profiles of ripgrep, eza and cargo on [perf.rust-lang.org](https://perf.rust-lang.org), per line of code: about 50 ms per 1,000 lines for the edited crate and 35 for part of the ones that depend on it. They come from a Linux machine and are not rescaled. |
| Cargo | Builds with nothing to do: published values between [0.1](https://mittsbuild.com/the-hundred/) and [0.5 s](https://goals.rust-lang.org/2026/relink-dont-rebuild.html) |
| Link | Apple's linker on an M4 Mac mini: [99 to 275 ms](https://github.com/wild-linker/wild/blob/main/benchmarks/mac-mini-m4.md) for three programs. Larger projects on Linux with Wild: [0.8 and 1.3 s](https://goals.rust-lang.org/2026/relink-dont-rebuild.html) |
| First launch | An empty program on an M2: [120 to 180 ms scanned, 3 to 9 without](https://github.com/rust-lang/cargo/pull/15908). On macOS 27, [80 ms plus 5 ms for each MB](https://github.com/kixel-ai/rust2/blob/main/bench/build/README.md#macos-first-launch), so 250 ms is a program of about 35 MB. On [an M3 Max with macOS 27.0](../experiments/0022-the-first-launch/README.md#one-program) it was 150 ms and 5.6 for each MB (*an indication*), and then it is one of 18 MB. |
| D | rustd's own figures: [0.21 to 2.08 s](https://github.com/DioxusLabs/rustd/blob/main/docs/cargo.md) for three small projects on a Mac |
| E | Blaze's own figures: [43 to 884 ms](https://github.com/indexable-inc/blaze) for six projects on Linux, and [109 to 454 ms](https://github.com/indexable-inc/blaze/blob/4d5d4804035d8fc79bece393f76215b61fb09262/docs/benchmarks.md) for four on a Mac. Other people's reports on a Mac are [much worse](blaze.md#on-a-mac-today). |

As a check: Blaze measured stock Cargo at 6.8 to 7.2 s for two medium projects, and 10.6 to 22.8 s for two large ones, on its Linux machine. Our likely values for A are lower because we assume faster cores. They could be wrong by a factor of two.

## Eight agents at once

Medium project.

| Question | Low / **likely** / high | Based on |
|---|---|---|
| Processor time that a fresh worktree repeats | 77 / **89** / 97% | Dependencies are about 70% of the work, and almost all of it is shared. [Measured since](#what-a-fresh-worktree-repeats) |
| The same for a single edit | 0 / **5** / 20% | Each edit is new |
| Fresh worktree, without shared cache | 25 / **45** / 110 s | Published: [99 s](https://docspring.com/blog/posts/rust-git-worktrees-kache/) on an M2 Pro |
| Fresh worktree, with it | 4 / **10** / 35 s | Published: 14 s, same source |
| Work done in an ordinary hour, against tuned | 1.3 / **2.4** / 4.5 times | Assumes 17 edits, 2 branch updates and half a cold build per agent and hour |

**With what we have measured** the last row is too high. *Modelled* for ripgrep, which is smaller than our medium project, from [its times on a Mac](../experiments/0021-baselines/README.md#on-a-mac) and [those of its edits](../experiments/0014-settings-of-stock-rust/mac/ripgrep.json). In an hour, one agent makes the processor work for:

| Seconds of processor | Tuned | With our cache |
|---|---:|---:|
| 17 edits, 7.9 each | 134 | 134 |
| 2 branch updates, 5.4 each, and half a build from nothing, of 47 | 34 | 5, [84% less](../experiments/0019-shared-work/README.md#on-a-mac) |
| All the tests each time, 8.3 | 162 | 162 |

So with the tests it is 1.1 times the work, and 1.2 without them. Sharing gives nothing in an edit, and we had thought that edits were a smaller part of the hour. What people do can be another thing: more agents, more worktrees, and tests that [do not run again](architecture/sharing.md) because nothing that they look at has changed.

A warning from elsewhere: in one test on a Mac, sccache cut the processor time [from 20.3 to 8.0 hours, and the waiting time only from 76 to 73 minutes](https://github.com/alex09x/mitts#performance). Mitts, the tool of the person who ran the test, got 2.7 hours and 13 minutes. Saving work is not the same as saving time, and how it is saved matters.

### What a fresh worktree repeats

*[Indications](../experiments/0019-shared-work/README.md)* from three public projects on Linux, one build each. They are not our medium project. [On a Mac](../experiments/0019-shared-work/README.md#on-a-mac) our cache saves more.

| The other worktree has | The same without paths | What our cache saves |
|---|---:|---:|
| The same commit | 100% | 68 to 92% |
| The commit before a pull request, 16 pairs | 54 to 97%, the middle one 76% | 57 to 87%, the middle one 68% |
| A commit of a week ago, nine pairs | 9 to 100%, the middle one 63% | nothing to 87%, the middle one 48% |

So 89% is too much for what a worktree gets after a pull request, by some 20 points with our cache on Linux. Dependencies were 51, 70 and 92% of the work, and not always the same ones a week later.

The table above does not count [the first edit in a new worktree](architecture/sharing.md#the-first-edit-in-a-new-worktree), which some caches make slower.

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

**With what we have measured** it is not as good. [On a Mac](../experiments/0022-the-first-launch/README.md#after-an-edit) the processor worked 1.5 to 2.1 times as long as with Cargo in hexyl if every edit was confirmed, and 0.8 to 1.4 in ripgrep. Without one confirmation the engine by itself is up to 1.1 of Cargo, and up to 0.4. So with one in five it would be 0.7 to 1.3 in hexyl, and at most 0.6 in ripgrep (*modelled*), and [the gate asks for 0.6](roadmap.md#phase-2-answer-fast-confirm-behind).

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
| TPDE on macOS | 3 / **6** / 12 | No: [others are doing it](roadmap.md#what-happens-to-its-81-tasks) |
| Cranelift: panics, debugging, vector instructions | 4 / **8** / 16 | Not for now, except to [help a fix for panics](roadmap.md#what-happens-to-its-81-tasks) |
| Incremental linking on macOS, inside Wild | 6 / **12** / 24 | No: we [link less instead](architecture/image.md#patch-instead-of-link) |
| The same, from scratch | 18 / **36** / 60 | No |
| Our own back end | 12 / **30** / 60 | No |
| A rustc that stays alive | 12 / **36** / 72 | No: we have [mapped the obstacles](architecture/rustc-state.md) |
| A front end from scratch | 120 / **300** / 600 | No |

Some of the comparisons behind it: Apple support in LLD was [planned in February 2020](https://discourse.llvm.org/t/contributing-lld-for-mach-o/54629) and [useful in January 2021](https://discourse.llvm.org/t/making-ld64-lld-default-to-the-new-mach-o-port/57346). Wild needed seven months to [link itself on a Mac](https://github.com/wild-linker/wild/releases/tag/0.11.0), with three. The upstream goal for Cranelift asks for [$65,000 for four person-months](https://goals.rust-lang.org/2026/improve-cg_clif-performance.html). gccrs planned three weeks for name resolution and [needed nearly three years](https://lwn.net/Articles/1095553/).

The verdict layer (Phase 2) has nothing similar to compare with. We guess 4 / **9** / 18.

Coding agents wrote a first version of the harness, the referee, the cache and the verdict layer in two days, on 23 and 24 December 2026. That does not replace these figures. They are for something that has been tried on real projects and measured. The cache and the verdict layer have, in [three projects](figures.md) and [eight more](../experiments/0017-projects-nobody-had-tried/README.md), and on a Mac only while others were at work on it.

## The ones most likely to be wrong

| Estimate | The cheapest way to find out | Package |
|---|---|---|
| D and E on a Mac, for medium and large projects | Ten edits on one real repository | WP-011 |
| How much of the work belongs to crates that depend on the edited one | Count them for the last 200 commits, without compiling | WP-007 |
| First launch by size of the program, on your Mac | [A script](../experiments/0022-the-first-launch/README.md) that takes some minutes. We have run it on one. | WP-106 |
| Link time | Repeat one saved link command | WP-402 |
| How many edits rustc rejects after an engine accepted them | Run saved edits of agents through `cargo check` | WP-011, WP-008 |
