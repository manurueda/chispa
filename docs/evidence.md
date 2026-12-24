# Evidence

Every figure and claim that the plan depends on, with where it comes from and [its label](../CONTRIBUTING.md#rules-for-claims-and-numbers). Checked on **23 December 2026** unless it says otherwise.

Estimates and models live in [their own page](estimates.md). If something here is wrong or old, [tell us](https://github.com/manurueda/chispa/issues/new/choose).

## What we measured

| Claim | Where |
|---|---|
| Two worktrees of one commit share 4 of 15 Cargo artifacts by default, and 12 of 15 when paths are neutralised. The other 3 are right to differ. | [Experiment 0001](../experiments/0001-worktree-artifacts/README.md) |
| A cloned target directory whose timestamps are kept can produce a program with the other worktree's path | [Experiment 0001](../experiments/0001-worktree-artifacts/README.md#cloning-a-warm-target-directory-into-the-new-worktree) |
| One look at a Mac with several agents working: 9 `cargo` and 27 `rustc` alive, load average 123 on 16 cores, 10 GB compressed, 6.0 of 7.0 GB of swap in use | An [indication](../CONTRIBUTING.md#rules-for-claims-and-numbers): an M3 Max with 48 GB, 23 December 2026, 18:32. We did not keep the output. It shows that it happens, not how often. |

We have **no measured timings of our own yet**. Phase 0 starts them. The few that these documents give are [indications](../CONTRIBUTING.md#rules-for-claims-and-numbers), and none is on this page.

## Rust and Cargo

| Claim | Label | Source |
|---|---|---|
| 55% of the people who answered wait more than ten seconds for a rebuild. More than 3,700 answers. | published | [Compiler performance survey, 2025](https://blog.rust-lang.org/2025/09/10/rust-compiler-performance-survey-2025-results/) |
| The parallel front end is the default on nightly since 14 November 2026, with two threads. Debug builds from nothing 14.2% faster on average, incremental ones 3 to 5%. | published | [Rust blog](https://blog.rust-lang.org/2026/11/16/enabling-parallel-frontend-on-nightly/) |
| With it, "the produced order of diagnostics might not be deterministic", and sometimes the program is not reproducible | published | The same page |
| rustc itself compiled some safe code wrongly when optimising, from 1.94 to 1.96.0. Fixed in 1.96.1. | published | [rust#158206](https://github.com/rust-lang/rust/issues/158206) |
| It does again since 1.99, at `opt-level` 2 and 3, because of a step that LLVM 23 has on by default. With `-C llvm-args=-enable-dfa-jump-thread=false` it does not. LLVM mended it on 16 December 2026, and 1.100.1 does not have that. | published | [rust#165528](https://github.com/rust-lang/rust/issues/165528), [llvm#241067](https://github.com/llvm/llvm-project/pull/241067) |
| Rust 1.102 changes the trait solver, "the largest single change to Rust since version 1.0" | published | [rust#164209](https://github.com/rust-lang/rust/pull/164209) |
| Reading, expanding macros and resolving names cover the whole crate each time | code | [rustc guide](https://rustc-dev-guide.rust-lang.org/overview.html#queries) |
| If one function of a codegen unit changes, the whole unit is compiled again | code | [rustc guide](https://rustc-dev-guide.rust-lang.org/queries/incremental-compilation-in-detail.html) |
| "Relink, don't rebuild" would give gains of 6.7 to 34.7 times, *calculated, not measured*. It has a draft and is blocked on funding. | published | [Goal](https://goals.rust-lang.org/2026/relink-dont-rebuild.html), [state](https://github.com/rust-lang/goals/issues/843#issuecomment-7012291062) |
| Cargo rebuilds dependents even if a rebuilt crate came out the same | code | [cargo#17439](https://github.com/rust-lang/cargo/issues/17439) |
| Worktrees that share a build directory can run each other's code without notice | published | [cargo#17312](https://github.com/rust-lang/cargo/issues/17312) |
| Cargo can share identical files between projects on nightly; caching compiled units is explicitly left for later | code | [cargo#17512](https://github.com/rust-lang/cargo/pull/17512) |
| `trim-paths` becomes stable in Rust 1.101 | code | [Cargo reference](https://doc.rust-lang.org/nightly/cargo/reference/profiles.html#trim-paths) |
| A resident rustc was proposed on 15 December 2026. Its author estimates about 25% less for an incremental check of ripgrep. | published | [compiler-team#1059](https://github.com/rust-lang/compiler-team/issues/1059) |
| Ways for macros to declare what they read are still unstable | code | [rust#99515](https://github.com/rust-lang/rust/issues/99515) |

## Shared build caches

| Claim | Label | Source |
|---|---|---|
| kache compiles each thing once for the whole machine and starts jobs by measured memory and macOS's own pressure level | code | [Scheduler](https://github.com/kunobi-ninja/kache/blob/v2.5.1/src/scheduler.rs), [pressure](https://github.com/kunobi-ninja/kache/blob/v2.5.1/src/scheduler/pressure.rs), version 2.5.1 |
| It continues without a permit when its waiting allowance, 30 minutes, runs out, and does not share compiles that keep incremental state | code | [Limits](https://github.com/kunobi-ninja/kache/blob/v2.5.1/docs/how-it-works/limits.mdx) |
| Each extra worktree went from 99 s and 8.2 GB to 14 s and 2.0 GB | published | [One user's report](https://docspring.com/blog/posts/rust-git-worktrees-kache/), M2 Pro, version 2.1.1 |
| kache reused in one checkout what a build script printed in another | published | [kache#1420](https://github.com/kunobi-ninja/kache/issues/1420) |
| kache served artifacts of an old nightly after an update | published | [kache#1406](https://github.com/kunobi-ninja/kache/issues/1406) |
| sccache served old database migrations after a file was renamed | published | [A project that hit it](https://github.com/intent-hq/intentd/pull/3876) |
| zccache served an old linked program | published | [zccache#2212](https://github.com/forge-ci/zccache/issues/2212) |
| mbx reused libraries built for another version of macOS, because rustc reads that variable and does not report it | published | [mbx#1089](https://github.com/jdx/mr-boxington/pull/1089) |
| By default sccache does not cache what needs a linker, nor merges identical compiles in flight | code | [Its documentation](https://github.com/mozilla/sccache/blob/v0.22.0/docs/Rust.md), [request](https://github.com/mozilla/sccache/issues/2702) |
| mbx predicted 9 GB for each of four links that needed 15, on Windows | published | [mbx#1339](https://github.com/jdx/mr-boxington/issues/1339) |
| A remote cache let authors of pull requests poison it (not a Rust tool) | published | [CVE-2025-36852](https://nvd.nist.gov/vuln/detail/CVE-2025-36852) |
| In kache 2.5.1, once a crate has been edited, the compiles that follow take no permit. Fixed in its code, not released. | code | [Limits](https://github.com/kunobi-ninja/kache/blob/v2.5.1/docs/how-it-works/limits.mdx), [kache#2318](https://github.com/kunobi-ninja/kache/pull/2318) |
| On a Mac, a test restored by kache read the files of another worktree in silence. Fixed. | published | [kache#1914](https://github.com/kunobi-ninja/kache/issues/1914) |
| kache could restore text from a build script that mixes the new path with values computed from the old one, and the program is wrong with no error. Fixed on 15 December, after version 2.5.1. | published | [kache#2225](https://github.com/kunobi-ninja/kache/issues/2225) |
| Low-priority compiles held kache's permits and the ones somebody was waiting for took 30 minutes to start. Fixed. | published | [kache#1771](https://github.com/kunobi-ninja/kache/issues/1771) |
| With mbx 2.5.1, two worktrees with macros of their own that share a store can stop compiling. Visible, not silent. Fixed in its code, not released. | published | [mbx#1317](https://github.com/jdx/mr-boxington/issues/1317), [mbx#1329](https://github.com/jdx/mr-boxington/pull/1329) |
| sccache documents several cases in which it gives an old result | code | [Its documentation](https://github.com/mozilla/sccache/blob/v0.22.0/docs/Rust.md) |
| If mbx cannot reach its pool, it compiles without a permit: "the pool is a courtesy, never a dependency" | code | [Scheduler](https://github.com/jdx/mr-boxington/blob/v2.5.1/crates/mbx/src/scheduler.rs) |
| Corgi compiles on a Mac inside a sandbox that denies by default, keeps the tests that passed, and shares the processor among its own processes if asked | code | [Sandbox](https://github.com/zed-industries/corgi/blob/main/src/sandbox/macos.rs), [README](https://github.com/zed-industries/corgi), [capacity](https://github.com/zed-industries/corgi/blob/main/src/build/capacity.rs) |
| The first edit in a new worktree took 1.15 to 5.14 times as long as Cargo with kache 2.2.0, and 1.20 to 3.22 with mbx, on Linux | claimed | [Trucker, a competitor](https://github.com/alfredjeanlab/trucker#trucker-vs-alternatives) |
| Building 100 projects in 12 worktrees at once on an M2 Ultra: 76 minutes with Cargo, 73 with sccache, 13 with Mitts. Processor: 20.3, 8.0 and 2.7 hours. | claimed | [Mitts, by its author](https://github.com/alex09x/mitts#performance) |
| Five agents testing at once on a 14-core Mac: without a limit 39 to 45 s and every run of one tool failed; with a queue 39 to 40 s and all passed; with four processes each and no queue, 36 s and all passed (JavaScript) | claimed | [loadmaster, by its author](https://github.com/ktanaka101/loadmaster) |

## Fast compilers

| Claim | Label | Source |
|---|---|---|
| **Ohm**, a fork of the Rust toolchain by Astral, replays recorded work sessions 2.30 times faster than stock Rust | claimed | [Its README](https://github.com/astral-experiments/ohm). Measured [on Linux x86-64](https://github.com/astral-experiments/ohm/blob/main/scripts/benchmark_results/sessions.json). |
| With that optimisation off and on, Ohm takes 4.93 and 2.16 s to check a dependent after a private change. With and without the state of another worktree, its first build on a Mac takes 3.59 and 23.95 s. This compares Ohm with itself, not with Rust. | claimed | [Its optimisations](https://github.com/astral-experiments/ohm/blob/main/docs/optimizations.md) |
| Ohm "may be unsound". It asks to "use the normal Rust toolchain as the authoritative source of truth". | code | [README](https://github.com/astral-experiments/ohm), [architecture](https://github.com/astral-experiments/ohm/blob/main/docs/architecture.md) |
| Ohm has given wrong answers with rustc's own front end: a program that prints 2 instead of 1, and a type error that disappears. Its authors wrote both reports, and both are open. The source of release 1.100.0-18 has a patch for each, and nobody has run it to check. | published | [ohm-rust#475](https://github.com/astral-experiments/ohm-rust/issues/475), [ohm-cargo#673](https://github.com/astral-experiments/ohm-cargo/issues/673) |
| Ohm always rebuilds the crates whose assembly it does not recognise. In October it learned `libm`, `zeroize` and `num-bigint` on Intel, and `zmij` and `zlib-rs` on ARM. | code | [ohm#216](https://github.com/astral-experiments/ohm/pull/216), [ohm-rust#755](https://github.com/astral-experiments/ohm-rust/pull/755) |
| **Forge**, a back end for rustc with a shared cache, passes 99.53% of the rustc tests that LLVM passes, on an M4 Pro | claimed | [Its test report](https://github.com/0xtlt/forge/blob/main/docs/rustc-tests.md) |
| The released Forge (0.2.3) can generate wrong code on Apple silicon, also from safe Rust in debug builds. Fixed on 20 and 22 December, not released. | published | [forge#1687](https://github.com/0xtlt/forge/pull/1687), [forge#1746](https://github.com/0xtlt/forge/pull/1746) |
| Forge does not speed up a debug edit (ripgrep, M4 Pro: 0.423 and 0.420 s). It does with `--release`: 3.021 to 0.809 s. | claimed | [Its benchmarks](https://github.com/0xtlt/forge/blob/main/docs/benchmarks.md) |
| Until 21 December, `blaze test` could report as passed a test whose macro had failed | published | [blaze#3347](https://github.com/indexable-inc/blaze/issues/3347) |
| **Blaze** rebuilds ripgrep in 62 ms after a one-function edit (Cargo: 1.18 s), just in 43 ms (1.51 s), helix in 82 ms (6.84 s), nushell in 323 ms (7.20 s), bun in 486 ms (10.63 s) and bevy in 884 ms (22.81 s) | claimed | [Its README](https://github.com/indexable-inc/blaze). Linux on ARM64, 16 cores, October 2026, an earlier version of the compiler. |
| The same on a Mac: ripgrep 126 ms (993 ms), fd 109 (630), nushell 454 ms (1.81 s), bun 362 ms (7.55 s). Peak memory about 12 times that of Cargo: 2.9 GB for ripgrep, 12.5 for nushell, 26.1 for bun. | claimed | [Its benchmarks](https://github.com/indexable-inc/blaze/blob/4d5d4804035d8fc79bece393f76215b61fb09262/docs/benchmarks.md) of October. M5 Max, busy, median of three, an earlier version of the compiler. |
| With a real project of nine crates, Blaze "never finishes on macOS". In a test crate, `blaze run` took 66 s after changing a constant, against 0.57 s with Cargo. | published | [blaze#4503](https://github.com/indexable-inc/blaze/issues/4503), an M3 Pro, 19 December 2026. Open. Its author has since measured 0.83 and 2.55 s for that crate on an M5 Max. |
| Another real project stopped with 183 and 149 errors in two November versions of Blaze, on an M5 Pro | published | [Vango's benchmark](https://github.com/kixel-ai/rust2/blob/main/bench/build/README.md) |
| Blaze's new front end says nothing about 2,278 of the 21,146 errors that rustc reports in its own tests | claimed | [blaze#4799](https://github.com/indexable-inc/blaze/pull/4799), 22 December 2026 |
| Blaze lists "Every crate" under *Not yet*, and asks to "keep testing with the project's own Rust toolchain in CI" | code | [README](https://github.com/indexable-inc/blaze), [guide](https://github.com/indexable-inc/blaze/blob/main/packages/site-web/guides/toolchain.md) |
| Blaze gave wrong results in silence after an edit to a closure (fixed) | published | [blaze#906](https://github.com/indexable-inc/blaze/issues/906) |
| **rustd** on a Mac: ripgrep 0.40 s against 0.67 with LLVM, 2.08 against 1.43 with Cranelift; fd 0.24 against 0.42; hyperfine 0.34 against 0.35 | claimed | [Its documentation](https://github.com/DioxusLabs/rustd/blob/main/docs/cargo.md). One run each, on a virtual machine. |
| rustd has no borrow checker, is pinned to Rust 1.99.0 and does not run tests yet. "It has been wrong: a fuzzer found twenty-one problems, most of them miscompiles." | code | [Its README](https://github.com/DioxusLabs/rustd#status) |
| rustd has had no changes on its main branch since 21 October 2026, and a report of wrong code has no answer since 11 December. Its author wrote "tbd on maintaining it". | published | [Commits](https://github.com/DioxusLabs/rustd/commits/main), [report](https://github.com/DioxusLabs/rustd/issues/29), [comment](https://news.ycombinator.com/item?id=50473288) |

More about Blaze, and what we can take from it, in [our analysis](blaze.md).

### Has somebody already done it?

We looked for a tool that gives a fast provisional answer, confirms it with stock rustc in the background and reports contradictions. **We did not find one,** which is not proof that it does not exist. These came closest:

| Project | What it did | What happened | Source |
|---|---|---|---|
| Vango | Ran tests first and finished rustc's analysis afterwards | Removed. It "could pass borrow-invalid code", and analysing afterwards "cost more than checking first". | [rust2#1934](https://github.com/kixel-ai/rust2/pull/1934) |
| rustd | Ran `cargo check` beside every build | Removed, "so nothing competes with it for the CPU" | [Commit](https://github.com/DioxusLabs/rustd/commit/a8db50ab), [README](https://github.com/DioxusLabs/rustd#status) |
| Relax | Checks borrows while the program already runs, with its own checker | Still does | [README](https://github.com/makepad/relax) |
| Ohm | Asks people to check the final result with normal Rust | By hand | [Contributing](https://github.com/astral-experiments/ohm/blob/main/CONTRIBUTING.md) |
| kache, mbx | Can compile again and compare with what the cache gave | For caches, when asked | [kache](https://github.com/kunobi-ninja/kache/blob/main/src/verify_compare.rs), [mbx](https://github.com/jdx/mr-boxington/blob/main/docs/how-it-works.md) |

The first two are the best evidence against our idea. [What we do differently](architecture/verdicts.md#others-have-tried).

## Back ends

| Claim | Label | Source |
|---|---|---|
| One crate, one job, processor time: LLVM 13.30 s, TPDE 12.02, an experimental direct generator 12.42, Cranelift 12.79. With 16 jobs, waiting time: 2.38, 2.33, 2.34, 2.41 | published | [MaskRay](https://lobste.rs/c/vwujqy), 9 December 2026. Crate and machine not stated. |
| TPDE generates code 8 to 24 times faster than unoptimised LLVM, counting only that stage. 18.96 times on an M1 with Linux. | published | [Paper](https://arxiv.org/abs/2505.22610) |
| Cranelift makes an incremental build of Zed 5% faster without debug information and 12% with line tables, on 16 cores | published | [Rust goal, 2026](https://goals.rust-lang.org/2026/improve-cg_clif-performance.html) |
| A resident process that kept Cranelift's output per function gained 4 to 14% on one core and lost up to 5% on 16 | published | [Upstream report](https://github.com/rust-lang/goals/issues/639#issuecomment-6270355648) |
| With Cranelift, panics on Apple silicon can skip destructors | published | [cg_clif#1721](https://github.com/rust-lang/rustc_codegen_cranelift/issues/1721) |
| `-Zllvm-tpde` exists in rustc, on Linux only | code | [rust#164108](https://github.com/rust-lang/rust/pull/164108) |
| Rustlantis found 22 new bugs in Rust compilers, 12 of them in LLVM | published | [Its author](https://www.ralfj.de/blog/2024/11/25/rustlantis.html) |

## macOS

| Claim | Label | Source |
|---|---|---|
| macOS scans a program the first time it runs. rustc's own tests went from 9 min 42 s to 3 min 33 s without it. | published | [Nicholas Nethercote](https://nnethercote.github.io/2025/09/04/faster-rust-builds-on-mac.html), September 2025 |
| First launch of an empty program on an M2: about 180 ms with the scan, 9 without. The scanner takes one at a time. | published | [cargo#15908](https://github.com/rust-lang/cargo/pull/15908) |
| On macOS 27.2.1 and an M5 Pro, the first launch costs about 80 ms plus 5 ms per MB: 86 ms for an empty program, 732 ms for a real one of 128 MB. With the terminal exempt, 14 ms. | published | [Vango's benchmark](https://github.com/kixel-ai/rust2/blob/main/bench/build/README.md#macos-first-launch), December 2026 |
| Moving 150 MB from the program to a library that macOS already knew took the first launch from 859 to 85 ms. Loading new code into a process that was already running saved nothing. | published | The same |
| An agent started by a background service was scanned even with its application exempt | published | The same |
| The terminal can be exempted, and programs started from it inherit that | published | [nextest's guide](https://nexte.st/docs/installation/macos/) |
| macOS remembers signatures by file, so a modified program must be a new file | code | [Apple](https://developer.apple.com/documentation/security/updating-mac-software) |
| Hashing 157 MB to sign it takes 7 ms on an M5 Max | published | [mold#1697](https://github.com/rui314/mold/pull/1697) |
| Apple's linker takes 109 to 161% more than Wild, LLD 203 to 320% more, on an M4 Mac mini. *Very preliminary.* | claimed | [Wild](https://github.com/wild-linker/wild/blob/main/benchmarks/mac-mini-m4.md) |
| No general linker links incrementally on arm64 macOS | code | [Wild](https://github.com/wild-linker/wild/blob/main/libwild/src/incremental.rs), [LLD](https://lld.llvm.org/MachO/index.html), [Zig](https://codeberg.org/ziglang/zig/issues/37868) |
| `rustd` and Roc patch arm64 Mach-O files | code | [rustd](https://github.com/DioxusLabs/rustd/blob/main/docs/platforms.md), [Roc](https://github.com/roc-lang/roc/pull/12867) |
| Work with background priority stays on the efficiency cores | published | [Eclectic Light](https://eclecticlight.co/2025/05/09/what-is-quality-of-service-and-how-does-it-matter/) |
| File events are advice and can be dropped | code | [Apple](https://developer.apple.com/library/archive/documentation/Darwin/Conceptual/FSEvents_ProgGuide/UsingtheFSEventsFramework/UsingtheFSEventsFramework.html) |
| `sandbox-exec` is deprecated, and Bazel and Swift's package manager use it | code | [Bazel](https://bazel.build/docs/sandboxing), [SwiftPM](https://github.com/swiftlang/swift-package-manager/blob/main/Sources/Basics/Sandbox.swift) |

## Hardware

| Claim | Label | Source |
|---|---|---|
| A round trip to the GPU takes 84 µs at best and 230 to 247 µs normally, on an M4 | published | [Vx](https://github.com/vx-lang/Vx/issues/3626) |
| After two idle seconds an M4 Max GPU took 17.8 ms for a job that the processor did in 1.4 | published | [BLAKE3 fork](https://github.com/servil-software-factory/BLAKE3/pull/170) |
| The median source of 25 popular crates is 0.31 MB | published | [Analysis of crates.io](https://johal.in/crates-io-crate-tarball-anatomy) |
| Vector instructions read source at 1.11 GB/s on one M4 core | published | [Omega](https://github.com/CathedralOS/Omega/pull/10732) |
| On an M4 Pro, processor and GPU read memory at the same speed, about 250 GB/s | published | [TU Munich](https://db.in.tum.de/~beischl/papers/Evaluating_Apple_Silicon_for_Data_Processing.pdf) |
| A compiler written for the GPU gained more from its flat design than from the GPU | published | [Co-dfns](https://scholarworks.iu.edu/dspace/items/3ab772c9-92c9-4f59-bd95-40aff99e8c7a) |

## What the first draft got wrong

Chispa began as a private document that planned a new compiler back end and a local daemon. Checking its sources changed the plan. The corrections are here because others may be repeating the same figures.

| It said | What we found |
|---|---|
| Cranelift is 10 to 15% faster | Those are *instructions executed*. In the comparison it links, the waiting time improves by about 10.5% where instructions drop by almost 30%. |
| A new linker and back end made ripgrep 25% faster | True, but [most of it](https://technop.org/blog/tpde/) came from better parallelism in rustc. TPDE adds about 9%. |
| gccrs compiled a library in three minutes | Its public figures contradict each other, so we do not use them |
| A coordinator for several worktrees had to be written | [It existed](architecture/sharing.md#the-other-tools). We wrote ours later, [for other reasons](decisions.md). |
| Incremental signing would save time | Signing the whole program takes milliseconds |
| Research compilers on the GPU and the Neural Engine show the way | They compile a toy language, or neural networks |

None of the timings quoted in that draft had been measured on macOS.
