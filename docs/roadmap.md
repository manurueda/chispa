# Roadmap

Seven phases, in the order in which they are worth most if the project stops halfway. There are no dates: nobody is paid to keep them, and invented dates help nobody.

Every phase has a **reason to start**, a **gate** to pass and a **reason to stop**, all written before it begins. The thresholds are **targets** chosen by judgement. Changing one needs a pull request that says why, *before* the result is known.

```mermaid
flowchart LR
  P0["0 Measure"] --> P1["1 Share"]
  P0 --> P2["2 Answer fast,<br/>confirm behind"]
  P1 --> P2
  P2 --> P3["3 Generate"]
  P2 --> P4["4 Patch"]
  P2 --> P5["5 Remember"]
  P0 -.-> P6["6 Research"]
```

| If we stop after | What remains |
|---|---|
| Phase 0 | A tuned recipe, an honest comparison of the fast compilers, and a benchmark anybody can repeat |
| Phase 1 | Several agents on one Mac without fighting, and a referee that finds wrong results in any cache or compiler |
| Phase 2 | Fast answers that can be trusted |
| Phases 3 to 5 | Improvements that live in Cranelift, TPDE, Wild and rustc, with or without us |

By our [estimates](estimates.md#what-each-thing-would-cost), phases 0 to 2 are within reach of a few volunteers. Phases 3 to 5 are contributions to projects that already exist.

**We have not kept to the order.** Much of the code of phases 1 and 2, and some of phases 4 and 5, was written on 23 and 24 December 2026, before Phase 0 had measured anything. None of the gates has moved, and Phase 3 [does not start](#what-the-gate-says-so-far). If the measurements say that a phase should not have started, its code goes.

## Phase 0: Measure

**Start:** now.

| Gate | Target | Our estimate today |
|---|---|---|
| The benchmark agrees with itself | Two runs of the same setup differ by less than 3% | |
| There is a tuned recipe | Each setting has its measured effect | 4.1 s down to 2.5 s for a medium project |
| Worktrees repeat each other's work | At least half of the processor time of a fresh worktree is the same | 89% (77 to 97%) |
| A fast engine works on a Mac | One of them builds and tests a public workload, three times sooner than the tuned recipe | Likely for small projects, unknown for large ones |
| Not every edit needs confirming | At least three edits between two moments that matter | Unknown |
| Building is what costs | More processor time goes to building the tests than to running them | |

**Do worktrees repeat each other's work?** On Linux, yes. In [three public projects](../experiments/0019-shared-work/README.md) the same commit is all the same without paths, and after a pull request 54 to 97% is. A week later it can be as little as 9%. Our cache saves 57% or more in the first two cases (*indications*). [On a Mac](../experiments/0019-shared-work/README.md#on-a-mac) it saves 52 to 94% after a pull request, and 84 in the middle one (*an indication*, one build each while others worked there). So these three projects pass this gate.

**Stop everything if** the tuned recipe alone gives an answer in under a second for a medium project. Publish it and go home happy.

**Skip Phase 2 for now if** no fast engine can build any of the workloads on a Mac. The referee, the shared cache and the upstream work are still worth it.

**Start with [running fewer tests](../DELEGATION.md#wp-211-run-only-the-tests-that-matter) if** running them costs more than building them. A compiler that took no time at all would not help those projects.

### What the gates say

**Go on with phases 1 and 2, and not with 3.** Three gates are passed, one nearly, one only in one project of three, and one needs people. All of it is from public projects, from 23 to 26 December 2026, and what is from a Mac is an [indication](../CONTRIBUTING.md#rules-for-claims-and-numbers), because others were at work on it.

| Gate | What we have measured | Passed? |
|---|---|---|
| The benchmark agrees with itself | On Linux, two halves of the same run are [0.5 to 1% apart](../experiments/0002-first-figures/README.md#does-it-agree-with-itself) in the step in the middle, with ten blocks. In the worst one it is 2% with plain Cargo, and 6% with `chispa test`. | Yes, on Linux |
| There is a tuned recipe | [Two lines](tuned-stock.md), and what each setting gives. After an edit it is 1 to 35% less waiting on Linux, and [nothing on a Mac](tuned-stock.md#on-a-mac) if the edit is small. | Yes |
| Worktrees repeat each other's work | After a pull request [54 to 97%](../experiments/0019-shared-work/README.md) on Linux, and [on a Mac](../experiments/0019-shared-work/README.md#on-a-mac) our cache saved 84% in the middle one | Yes |
| A fast engine works on a Mac | `quick` builds and tests hexyl and ripgrep. After an edit its answer comes [1.8 and 2.9 times sooner](../experiments/0022-the-first-launch/README.md#after-an-edit) than Cargo's, and the target was three. | **Nearly,** in one of two |
| Not every edit needs confirming | Nobody knows. Somebody has to [record how they work](recording.md). | **Unknown** |
| Building is what costs | [In hexyl](../experiments/0021-baselines/README.md#on-a-mac), yes: its tests take 0.2 s of processor there. In ripgrep and wasm-tools they take 8 and 35, as much as building them after an edit or more. | **In one of three** |

**What follows from it:**

- **Sharing is what is certain.** It saves work, it is right or it is not used, and nobody waits for a confirmation.
- **To run fewer tests is worth more than to build them faster** in two of the three projects, so that came first: [`chispa test`](rfcs/0000-command-line.md) only runs those that an edit can change.
- **The fast engine has to prove itself.** It makes the wait shorter and the processor work more, 1.1 to 2.5 times [on Linux](figures.md), until somebody knows how many answers need no confirmation. The [figures of people](../DELEGATION.md#wp-212-phase-2-trial-and-decision) decide whether it stays.
- **Nothing says stop.** The limit was a second with the recipe alone. On Linux an edit takes [4 seconds in ripgrep and 15 in wasm-tools](../experiments/0021-baselines/README.md#where-the-time-goes) with it and all their tests. And Cargo has no cache [for all worktrees](upstream.md) yet.

**What it could still turn around:** people who confirm nearly every edit, or a Cargo with such a cache.

**What each part gives,** next to the recipe alone. They cannot be added up:

| Part | After an edit | In a new worktree | What it costs |
|---|---|---|---|
| The recipe alone | On Linux 1 to 35% less waiting. On a Mac nothing, if the edit is small. | On Linux 14 to 24% less waiting for the first build | The variables in a debugger |
| Phase 1, sharing | On Linux nothing. On a Mac up to [a third less](../experiments/0022-the-first-launch/README.md#after-an-edit), because macOS has seen the programs before. | [57% or more](../experiments/0019-shared-work/README.md) of the processor's work on Linux, and 84% on a Mac in the middle one | Room for its store |
| Phase 2, answering first | On Linux [5 to 9% less](figures.md) in hexyl and 27 to 53% in ripgrep. On a Mac 1.8 and 2.9 times sooner. | At once, if the source is the same | 1.1 to 2.5 times the processor's work, and twice the disk |
| Phase 3, generating | [5% less](#what-the-gate-says-so-far) in one large crate | | It does not start |
| Phase 4, patching | On a Mac our linker takes [2 to 23 ms](../experiments/0018-our-own-linker/README.md#result) for what changes in a program, and Apple's 29 to 88. That is in the figures of phase 2. | | It only knows one case |
| Phase 5, remembering | rustc repeats [39 to 90%](../experiments/0016-what-rustc-repeats/README.md) of what it had done in `cargo check`, and that is the most there is to win | | It is for upstream |

## Phase 1: Share

**Start if** worktrees really repeat work.

| Gate | Target | Our estimate today |
|---|---|---|
| More work per hour with eight clients | At least 1.5 times that of the tuned recipe | 2.4 times (1.3 to 4.5) |
| A fresh worktree | At most half the time | 45 s down to 10 s |
| The machine survives | Swap does not grow during the test | |
| Nothing wrong | No wrong result in 30,000 comparisons | |

**Stop if** Cargo ships its own cache for the whole account and it passes the same gate. Recommend it, and offer the referee to its authors.

## Phase 2: Answer fast, confirm behind

**Start if** a fast engine works on a Mac and not every edit needs confirming.

| Gate | Target | Our estimate today |
|---|---|---|
| Provisional answer, medium project | Half of them within 1 s, 95% within 3 s | 0.2 to 0.6 s in the likely case |
| Processor time per edit | At most 60% of the tuned recipe's | About 46% confirming every fifth edit |
| Never confused | No provisional answer shown as confirmed, no commit let through | |
| Contradictions | Fewer than 2 in 100 answers after the first month, each one with a cause | Unknown. 5 in 100 is our guess for the start. |
| People keep it | Four of five still use it after four weeks | |

**Stop if** confirming costs more than it saves, or if people turn it off.

**Retire it with honours if** an engine agrees with rustc for months. Then confirmation belongs in CI.

## Phase 3: Generate

**Start if** generating code is at least 15% of the wait after Phase 2. Our estimate for a medium project is 17%.

**Generating** is what another back end would replace: building the representation that LLVM reads (IR), and LLVM itself. What rustc tells the crates above, linking and signing have their own phases. Choosing which functions to generate does not count either, because every back end has to wait for it.

| Gate | Target |
|---|---|
| Accepted upstream | Every contribution is merged, or handed over with a note |
| Worth it | At least 10% less waiting on one public workload, with released versions |
| Right | No new kind of wrong code in a month of random programs |

**Stop if** the maintainers do not want the help, or if the fast engines have made it irrelevant.

### What the gate says so far

**It opens in one crate of four projects, by little, and Phase 3 does not start.** The back end that exists saves less there than this phase has to. All of these are [indications](../CONTRIBUTING.md#rules-for-claims-and-numbers), from 24 and 26 December 2026.

**During what part of the wait LLVM is at work,** after changes like those of people. That is about the most that any other back end could save:

| The middle one of | Linux | Mac | Linux, with all the debug information | Mac, with all of it |
|---|---|---|---|---|
| Nine edits of hexyl | 4% | 5% | 4% | 4% |
| Nine edits of ripgrep | 5% | 5% | 6% | 11% |
| Nine edits of wasm-tools | 1% | 6% | 1% | 7% |
| 20 commits in the largest crate of helix | 13% | **14 and 16%** | 23% | 32% |

*Rust 1.100.1, one job at a time. On the Mac others were at work: it said 14% with a load average of 29, and 16% half an hour later with 13. From [experiment 0003](../experiments/0003-rustc-after-an-edit/README.md).*

The gate asks for 15% on a Mac, without debug information. So three projects are far from it, and the last row is there, more or less.

**What Cranelift really saves in that last row.** It is the only other back end that rustup has:

| Debug information | Wait, Linux | Wait, Mac | Processor, Linux | Processor, Mac |
|---|---|---|---|---|
| None | 5% less | 3 and 11% less | 7% less | 3 and 4% less |
| Only the lines | 10% less | 4% less | 12% less | 7% less |
| All of it | 37% less | 36% less | 44% less | 42% less |

*The middle one of the same 20 commits, with a nightly of 23 December 2026. Without debug information we measured twice on the Mac. The work of others moves its waits from 62% less to 80% more, so there the processor time says more. From [experiment 0005](../experiments/0005-cranelift-after-an-edit/README.md#after-the-changes-of-people).*

This phase is only worth it from 10% less waiting. With all the debug information there is far more to win, but Cranelift [describes no variables](architecture/back-end.md#the-candidates), and that is much of what it saves. Whoever can do without them gets the same from [a setting](tuned-stock.md#debug-information), with the compiler that they have: on Linux LLVM takes 12.7 seconds with only the lines, and Cranelift 12.9 with all of it. Both together give another 10% there. So it helps some, in crates as large as this one, and they can have it [without this phase](engines.md#rustc-with-cranelift).

**What would change it:** a back end that people can install, and that makes those 20 commits 10% shorter on a Mac without debug information. [One command](../experiments/0005-cranelift-after-an-edit/README.md#run-it) says so, in ten minutes.

**What we had got wrong.** For some hours of 24 December 2026 these documents said that the gate had said no, because generating was 0.3 to 5.5% of rustc's time in three edits. Those edits changed a number, and no line of the file moved. People add and take away lines. When the same edit also adds one, generating goes from 2 to 13% of rustc's time in `helix-term`, and with all the debug information from 2 to 44%. We saw it when [experiment 0003](../experiments/0003-rustc-after-an-edit/README.md) tried both kinds of edits.

It is not only generating. In `globset` the front end has three times the work when a line moves, and in `helix-term` two to three times. Types are checked again in functions that nobody touched, and in `globset` borrows too. We do not know yet why. No back end makes that shorter, and it is one more reason for [Phase 5](#phase-5-remember).

**The first three edits** are the best case, because nothing moves in them. This is where the time of all the runs of rustc went:

| | helix, [in the crate](https://github.com/helix-editor/helix/blob/ffcec2edeb996a0169ca50e5d3e707cf1a1fb4b4/helix-core/src/wrap.rs) under almost all the others | helix, [in the one at the top](https://github.com/helix-editor/helix/blob/ffcec2edeb996a0169ca50e5d3e707cf1a1fb4b4/helix-term/src/commands.rs) | ripgrep, [in `globset`](https://github.com/BurntSushi/ripgrep/blob/496a9db8afade4e21334133af92fabff15f7cf4e/crates/globset/src/glob.rs) |
|---|---|---|---|
| Machine, all of them GitHub's | Mac: M1, macOS 26 | The same | Linux, arm64 |
| Linking | 32% | 40% | 43% |
| Front end | 25% | 17% | 33% |
| Choosing which functions to generate, and naming them | 20% | 21% | 7% |
| What it keeps for the next time | 18% | 14% | 9% |
| What it tells the crates above | 5% | 5% | 3% |
| **Generating** | **0.3%** | **2.5%** | **5.5%** |

*One edit each, Rust 1.100.1, `debug = 0`, one job at a time, from rustc's own profiler.*

**With Chispa most of those runs do not happen.** It [links the programs above again without rustc](rfcs/0000-shared-cache.md#linking-without-the-compiler) if their own code is the same. What is left is the edited crate and its own tests: on the Mac 2.1 of the 20.3 seconds of the first edit, and 4.7 of the 7.0 of the second. There generating is 0.5 and 3.5%. All that is neither that nor linking is 83 and 72%.

What is weak about all of it:

- They are 47 changes in four projects, and only 20 of them in a large crate. The Mac was busy, and the less others did there, the more of the wait was LLVM's.
- In a tiny project that we made up, where all of this takes 0.14 s on Linux, generating was 19%.
- We wrote down what *generating* means after we had seen these figures, and this page asks for the opposite. **It matters:** if choosing the functions counted, the two edits on the Mac would say 20 and 24%, and the gate would say yes. We leave it out because this phase is about back ends, and none of them makes that shorter. The time is real, and it is for [Phase 5](#phase-5-remember).

**What others measured points both ways.** All of it is *claimed* by whoever did the work.

- With all the debug information, in one edit of Cargo on Linux, generating is [5%](https://github.com/rust-lang/rust/pull/167948), without the link.
- After a debug edit in ripgrep, Forge needs [0.420 s and Cargo 0.423](https://github.com/0xtlt/forge/blob/f5d90ad3ef52f108c407f0822528f3aba1004685/docs/benchmarks.md?plain=1#L181).
- In [the benchmarks of Cranelift's maintainer](https://github.com/rust-lang/goals/issues/639#issuecomment-6270355648), generating is **18 to 34%** of rustc's time in the incremental builds of four projects, on Linux. That is above our 15%. The report does not say what was edited, or if choosing counts.
- The same report says how little it helps. With one core and a cache for each function, generating took 46% less in one of the projects, and all of its build 13% less. With sixteen cores no build got faster. Its author does not think that it is worth finishing.

**With optimisations a back end does pay** (*claimed*). After an edit with `--release`, Forge needs [0.809 s and Cargo 3.021](https://github.com/0xtlt/forge/blob/f5d90ad3ef52f108c407f0822528f3aba1004685/docs/benchmarks.md?plain=1#L182). Ohm cuts large groups of functions, which no setting of stock Rust does, and an edit at `opt-level = 1` takes [33 and 46% less](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/docs/optimizations.md?plain=1#L657) in two projects. This phase is about tests without them, which is what `cargo test` builds.

In a whole build there is more to gain: for ripgrep, TPDE reported [3 to 4%](https://github.com/rust-lang/rust/pull/164108) when it was merged, and [16%](https://github.com/rust-lang/goals/issues/802#issuecomment-6966564285) with four threads and changes that are still open. But what other worktrees have built already comes from the shared cache.

**More threads are no answer for several agents.** Upstream is making the choosing parallel, in [one change that is merged](https://github.com/rust-lang/rust/pull/166685) and [one that is open](https://github.com/rust-lang/rust/pull/166732), for whoever builds with `-Zthreads`. When four agents keep all the cores busy, one more thread for one of them is one less for another. Only less work helps: fewer runs of rustc, smaller links, tests that do not run again. That is in phases 1, 2 and 4.

### What happens to its 81 tasks

**19 are done.** What they found is in [the back end](architecture/back-end.md), and in experiments [0003](../experiments/0003-rustc-after-an-edit/README.md), [0004](../experiments/0004-panics-with-cranelift/README.md), [0005](../experiments/0005-cranelift-after-an-edit/README.md) and [0012](../experiments/0012-groups-of-functions/README.md).

**7 stay,** because a person has to write to somebody, or to hear them:

| Tasks | Why |
|---|---|
| 302.1, 302.2, 302.4: panics with Cranelift on a Mac | [A fix of 48 lines](https://github.com/rust-lang/rustc_codegen_cranelift/pull/1716) has had no answer since October. Without it a panic cleans up nothing, so a test that fails leaves its locks taken. With it, [the cost in time](https://github.com/rust-lang/rustc_codegen_cranelift/issues/1567#issuecomment-4459022981) is all that keeps this from being on by default, says its maintainer. |
| 301.10, 307.1, 308.2 | What we have measured and read is of use to those who work on it |
| 308.7 | We say no, and others can say what they think of it |

**56 go.** These were for a back end that somebody writes or recommends, and nobody here will:

| Tasks | Why |
|---|---|
| 301.1, 301.8, 302.8 to 302.12, 303.5, 303.9 to 303.11, 304.3 to 304.10, all of WP-305, 309.2, 309.4 | The phase does not start. Until somebody recommends another back end for every day, stock Rust finds what it does wrong, because it confirms every answer. |
| 301.5 | Here Forge [only checks](engines.md#forge), and that generates no code |
| 301.7 | With several jobs the runs of rustc overlap, and what counts is how much less one waits. Experiment 0005 measures that. |
| 301.9 | What each one lacks [is written down](architecture/back-end.md#the-candidates) |
| 307.3 | The answer for WP-307 [is no](architecture/back-end.md#below-the-crate) without it |
| 309.1, 309.5 | We have contributed nothing, so there is nothing new to use |

And these made no sense even if the gate had opened everywhere:

| Tasks | Why |
|---|---|
| 301.6, 303.1 to 303.4, 303.6 to 303.8: TPDE on a Mac | The people of LingoDB have done it in [a branch](https://github.com/lingo-db/tpde/tree/5b0ee531e6c789fd7cfd9746f6ec0c54644a818d), with [its tests on an Apple processor](https://github.com/lingo-db/tpde/blob/5b0ee531e6c789fd7cfd9746f6ec0c54644a818d/.github/workflows/ci.yml#L9) and [what works written down](https://github.com/lingo-db/tpde/blob/5b0ee531e6c789fd7cfd9746f6ec0c54644a818d/docs/macos.md?plain=1). They [are sending it upstream](https://github.com/tpde2/tpde/pull/55). |
| 302.5 to 302.7 | The fix that waits for an answer does the first two. The third is there, [behind a switch](https://github.com/rust-lang/rustc_codegen_cranelift/blob/c9046282d12adf36e04cd9f820eafe9582185fca/src/abi/mod.rs#L860). |
| 306.2 to 306.4, 306.7 | They are about debugging with the back ends of others. Our answers with one of those are provisional, and stock Rust makes the program to debug, with all that your project asks for. |
| 307.2, 307.4 to 307.6 | Upstream [has measured it](https://github.com/rust-lang/goals/issues/639#issuecomment-6270355648), and says why it does not pay |
| 308.5 | [The estimate](estimates.md#what-each-thing-would-cost) is there, with what it was compared to, and we [do not write a back end](decisions.md) |

## Phase 4: Patch

**Start if** linking and launching are at least 20% of the wait. Our estimate for a medium project is 23%.

| Gate | Target |
|---|---|
| Link and first launch after a small edit | 200 ms or less on a medium project |
| Reliable | No failure in 10,000 patched programs launched |
| Honest | Everything it does not understand is a full link, and the share is published |

Since 24 December 2026 [we patch no programs](architecture/image.md#patch-instead-of-link). *Patched* means here a program that is linked in two parts, and only one of them again.

**Stop if** linking less and a faster linker already get below 300 ms. The rest is hard to maintain and would gain little.

## Phase 5: Remember

**Start if** rustc's front end is at least 40% of the wait. Our estimate for a medium project is 54%.

**The front end** is here all that rustc does except generating code, linking and signing. So choosing which functions to generate counts, and so do loading and saving what it remembers, and writing what the crates above need.

| Gate | Target |
|---|---|
| Useful upstream | A change that was merged uses something of ours: a measurement, a test, or a wrong result that we found |
| Worth it | At least 15% less waiting on one public workload |

**Stop if** the compiler team says that it does not help them. It is their project.

### What upstream has begun

We planned this phase before we had read what upstream is doing. On 24 December 2026 [we did](architecture/front-end.md), and it has begun without us:

| Part of an edit | Who makes it shorter | How far it is |
|---|---|---|
| Compiling the crates above for nothing | [Relink, don't rebuild](architecture/front-end.md#stop-changes-at-the-crates-edge) | Its reviewer has read it all. It goes in by parts, and nobody does Cargo's. |
| Choosing functions, loading and saving: 38% of rustc's time in [the edit in helix's lowest crate](#what-the-gate-says-so-far) | [An experiment](architecture/front-end.md#load-and-save-less) that writes only what changed | A prototype that works. Its author wants to make it a goal of the project. |
| Loading and saving | [A process that stays](architecture/front-end.md#a-process-that-stays) | Accepted on 25 December 2026, as an experiment |
| Reading, macros and names | In rustc nobody that we found, except [for derives](architecture/front-end.md#macros) | It is most of what remains when the others are in |

**There seems to be a reason to start.** In [our first three edits](#what-the-gate-says-so-far) all of the front end is 68, 57 and 52% of rustc's time. Only reading, macros, names, types and borrows would be 25, 17 and 33%. So it matters what counts, and we wrote it down after we had seen these figures. They are three indications, and not a part of the wait. When lines move as well, the front end can have [two or three times the work](#what-the-gate-says-so-far). The ones that decide are those of [WP-501](../DELEGATION.md#wp-501-where-the-front-end-spends-an-edit). On Linux they are in: after 27 edits in three projects, [39 to 90% of what rustc does in `check`](../experiments/0016-what-rustc-repeats/) it had done already (*indications*).

**With Chispa it is most of what remains.** Our fast answers do not compile the crates above again. What is left of those two edits on the Mac is the edited crate and its own tests, 2.1 and 4.7 seconds of rustc, and there the front end is [83 and 72%](#what-the-gate-says-so-far) of it. So the second row of the table is the one that people with several agents would notice.

**So the plan changes:**

- **We do not plan to write parts of rustc.** The people who know them are at work, and in the parts that this phase is about they take [no code that an assistant wrote](../CONTRIBUTING.md#when-you-write-to-another-project). If they ask somebody for one, that is another matter. The first gate used to be *at least one improvement is on nightly*. That was not in our hands.
- **We try what they make.** They have benchmarks. We have edits like those of an agent, Macs, and [a referee](../crates/chispa-referee/README.md) that looks for wrong results. That is the most useful thing we can do here, and it does not need anybody's permission.
- **State in files, and not in a process.** A file that one worktree leaves is good for all of them, and [our cache shares it today](rfcs/0000-shared-cache.md#what-rustc-remembers). One process for each crate of each worktree does not fit in a Mac with eight agents. So we do not write a daemon. A stock rustc [can be started early](architecture/rustc-state.md#can-a-process-be-copied), but on Linux that saves [only 4 to 5 ms](../experiments/0008-a-compiler-that-waits/) for each compile.
- **No cache of macros of our own.** A stock rustc [has no place for it](architecture/front-end.md#what-a-key-needs), and rustc's own one gains little so far. What we can give is [the list of macros](../experiments/0023-what-macros-read/README.md#result) that read something and do not say it, because our cache sees them.

### What we can offer now

The smallest first. [A person writes it](../CONTRIBUTING.md#when-you-write-to-another-project), whichever it is.

| | What | For whom | What is missing |
|---|---|---|---|
| 1 | Two caches in rustc go [by address](architecture/rustc-state.md#for-the-whole-process). If the process stays, somebody has to empty them. If not, a result can be wrong and nobody hears of it. The rest of that list goes with it. | [The daemon](https://github.com/rust-lang/compiler-team/issues/1059), which promises "no behavioral difference observable" | Nothing |
| 2 | rustc reads for which version of macOS it compiles, and does not report it. So Cargo does not build again when it changes, and [a cache gave libraries for another one](evidence.md#shared-build-caches). | [rust#118204](https://github.com/rust-lang/rust/issues/118204). There is a [note](https://github.com/rust-lang/rust/blob/33686a574337fa6c456e59b2b2acad2fc35d68c5/compiler/rustc_session/src/session.rs#L399) in the very line. The groundwork [is merged](https://github.com/rust-lang/rust/pull/130883). The change itself was [closed in September](https://github.com/rust-lang/rust/pull/129342), only because it had stood still. | A Mac, and one more case in [the test that there is](https://github.com/rust-lang/rust/blob/33686a574337fa6c456e59b2b2acad2fc35d68c5/tests/run-make/apple-deployment-target/rmake.rs) |
| 3 | When rustc remembers what a derive made, it [forgets what the derive declared](architecture/front-end.md#macros) | [rust#151364](https://github.com/rust-lang/rust/issues/151364) | To see it happen. We have only read that rustc says [two kinds of things](https://github.com/rust-lang/rust/blob/33686a574337fa6c456e59b2b2acad2fc35d68c5/compiler/rustc_middle/src/dep_graph/graph.rs#L44) again, and that this is neither. |
| 4 | Edits that look private and are not, as tests. [We make them](../crates/chispa-edge/tests/judge/main.rs), also at random, and ask rustc whether the crate above notices. | *Relink, don't rebuild*, whose reviewer wants [the tests to go in first](https://github.com/rust-lang/rust/pull/156940#issuecomment-7387284297) | Nothing: they [try rustc's hash](../crates/chispa-edge/tests/judge/theirs.rs) too |
| 5 | Our edits and our referee, on the experiment that writes only what changed | [rust#167948](https://github.com/rust-lang/rust/pull/167948) | Nothing. We have done it, and a person has to write what came out. |
| 6 | On APFS a hard link takes [twice as long](../experiments/0026-copies-instead-of-names/#result) as a clone, and rustc makes two for each piece of code that is as it was. With clones, stock Cargo takes 23% less processor time in the middle of 27 edits. Cargo makes clones there already. | [rust#64291](https://github.com/rust-lang/rust/issues/64291), open since 2019. It says that hard links are slow, and nobody has said there that a clone is not. | Nothing. A person has to write what came out. |

### What happens to its tasks

**What stays,** the most useful first:

| | Tasks | Why |
|---|---|---|
| 1 | Try what upstream has: 502.6. *Done: 502.3, 502.5, 502.10 and 503.10.* | Nobody else tries it with edits like ours, or looks for wrong results in it. |
| 2 | Where an edit waits in rustc: WP-501. *Done on Linux and [on a Mac](../experiments/0016-what-rustc-repeats/#on-a-mac).* | Somebody of the compiler team has to read it |
| 3 | What it costs to start a rustc: 503.2, 503.6 and 503.9, on a Mac | On Linux [it is little](../experiments/0008-a-compiler-that-waits/), and they end there. On a Mac it is [about a tenth of a check](../experiments/0008-a-compiler-that-waits/#on-a-mac) (*modelled*). |
| 4 | Macros: 504.2. *Done: 504.1.* | The list is good for us, for upstream and for every other cache |
| 5 | rust-analyzer next to the agents: WP-506 | It understands the same code once more, and its checks take cores |

What asks somebody for something is [for a person](../CONTRIBUTING.md#when-you-write-to-another-project), who can begin with [these six](#what-we-can-offer-now).

**Two wait:** 502.8 until the authors of a part ask for it, and 503.8 until upstream's process that stays can be tried.

**Four are dropped:** 504.3 and 504.5 to 504.7. They were the pieces of a cache of macros of our own.

## Phase 6: Research

**Start** whenever somebody is curious. Nothing waits for it.

Each package ends with a verdict. **Stop** when [the rule](architecture/accelerators.md#the-rule) says no, and publish the arithmetic.

On 24 December 2026 we looked at its three packages again:

- **[WP-601](../DELEGATION.md#wp-601-when-does-an-accelerator-pay) is over, and the answer is no.** In [the table of verdicts](architecture/accelerators.md#the-rule) everything fails because the work is small or has the wrong shape. Only for hashing does the speed count, and there [ten cores already read 21 GB in a second](architecture/accelerators.md#what-the-evidence-says) (*published*). So nobody has to measure how fast the graphics cores of our Mac are.
- **[WP-602](../DELEGATION.md#wp-602-flat-data-and-vector-instructions) is over: there is too little to win.** On Linux, no part that reads or hashes many bytes without vector instructions [takes 1% of an edit](../experiments/0016-what-rustc-repeats/#what-reads-or-hashes-many-bytes) (*indications*). [Ohm's list](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/docs/optimizations.md) has 28 improvements, and none is of this kind.
- **[WP-603](../DELEGATION.md#wp-603-predict-what-a-compile-will-need) is over: the simplest rule wins.** [Our turns](../crates/chispa-permits/src/lib.rs) go by the memory that the same work took the last times. [With what rustc's benchmarks publish](architecture/sharing.md#threads) that falls short by little, and a better guess would start nothing earlier. Whether that keeps eight agents from filling a Mac is for [WP-102](../DELEGATION.md#wp-102-benchmark-with-several-agents-at-once) to measure.

## How phases change

Phases 0 to 2 are planned in detail. The others are a best guess, made before measuring anything. Each phase ends with a package that applies the gate, writes down the decision and rewrites the next phase. It is normal for that to delete packages.
