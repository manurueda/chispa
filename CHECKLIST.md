# Checklist

Everything there is to do, in small steps. For what each package is for, when it is finished and how to take it, read [DELEGATION.md](DELEGATION.md).

## How to use it

- A task is about a day of somebody's attention or less. If it turns out bigger, split it in the pull request.
- Tick a box in the same pull request that finishes the task: `- [x]`. If something is missing it stays open, with a word about what.
- Numbers never change. A task that stops making sense is ticked and marked *dropped*, with the reason.
- New tasks go at the end of their package, with the next number.
- Later phases are a best guess. Each phase ends by [rewriting the next one](docs/roadmap.md) with what was learned.

`python3 scripts/check_docs.py --list-ready` counts the tasks, the dropped ones apart from those that are done, and says which packages can start now.

## Summary

| Phase | What for | Packages |
|---|---|---|
| [Phase 0: Measure](#phase-0-measure) | Know where the time goes and what already exists, before writing anything big. | 12 |
| [Phase 1: Share](#phase-1-share) | Several agents on one Mac without fighting: a shared cache, proof that it is right, and what it still lacks. | 7 |
| [Phase 2: Answer fast, confirm behind](#phase-2-answer-fast-confirm-behind) | The heart of the project: a provisional answer from a fast engine, confirmed by stock rustc. | 12 |
| [Phase 3: Generate](#phase-3-generate) | Generate code faster, by helping Cranelift and TPDE on Apple silicon. *It does not start.* | 9 |
| [Phase 4: Patch](#phase-4-patch) | Link less and link faster. In spite of its name, nobody patches a program. | 7 |
| [Phase 5: Remember](#phase-5-remember) | Less repeated work in rustc's front end, together with the people who own it. | 7 |
| [Phase 6: Research](#phase-6-research) | The rest of the chip. Nothing waits for this. | 3 |
| [Always on](#always-on) | Work that never belongs to one phase. | 6 |

## Phase 0: Measure

Know where the time goes and what already exists, before writing anything big.

### WP-001 Rust workspace and continuous integration

- [x] **001.1** Create the public repository with licences, conduct, governance and security policy
- [x] **001.2** Write the presentation, the architecture, the roadmap and this plan
- [x] **001.3** Add issue forms, a pull request template and a check for links and task numbers
- [x] **001.4** Add `Cargo.toml` with a workspace, shared lints (`unsafe_op_in_unsafe_fn`, `missing_docs` on public crates) and release settings
- [x] **001.5** Pin the toolchain in `rust-toolchain.toml` and write down the policy for moving it
- [x] **001.6** Add the first crate, `chispa-bench`, as a library plus a thin binary
- [x] **001.7** Add a job for `cargo fmt --check`, `cargo clippy -D warnings` and `cargo test` on Linux
- [ ] **001.8** Add the same job on an Apple silicon runner. *[It is there](.github/workflows/mac.yml) for whoever has no Mac, a maintainer starts it, and it has not been green yet. No change waits for it ([D36](docs/decisions.md)).*
- [x] **001.9** Add `cargo deny` for licences and advisories, with the allowed licences listed
- [ ] **001.10** Protect `main`: pull requests only, green checks required, no force pushes
- [x] **001.11** Document the development setup in `CONTRIBUTING.md`: tools, versions, first command
- [ ] **001.12** Check the whole path as an outsider: fork, change a line, open a pull request, see it go green

### WP-002 Workloads and edits, pinned

- [x] **002.1** Write the selection criteria: size, number of dependencies, use of macros, native code, licence *[Here](workloads/README.md#how-we-choose-them)*
- [x] **002.2** Choose the small workload and pin commit, lockfile and features
- [x] **002.3** Choose the medium workload and pin it
- [x] **002.4** Choose the large workload and pin it
- [x] **002.5** Add the primary benchmarks of `rustc-perf` that match our edits, for comparison with upstream. *Dropped: they were here, and nobody has measured anything with them. `rustc-perf` only measures the compiler, and only the last crate.*
- [x] **002.6** Record for each one: lines of own code, crates, build scripts, procedural macros, native libraries
- [x] **002.7** Write patches E1 to E4 for every workload
- [x] **002.8** Write patches E5 to E8 for every workload
- [x] **002.9** Write patches E9 to E12 for every workload
- [x] **002.10** Write a script that fetches sources and dependencies once, so that benchmarks run offline
- [x] **002.11** Add a check that every patch still applies
- [x] **002.12** Describe how somebody adds a private workload without publishing its name *[Here](workloads/README.md#add-one-of-your-own-without-saying-its-name)*

### WP-003 Benchmark harness

- [x] **003.1** Define the scenario file: workload, edit, mode, setups, number of blocks
- [x] **003.2** Capture the environment header, and prove with a test that no serial number, user name or home path gets in
- [x] **003.3** Record the linker and its version, the SDK and the oldest macOS supported, and mark results made with a linker that is not Apple's
- [x] **003.4** Refuse to start when other work, low power mode or battery make results meaningless; add `--noisy`
- [x] **003.5** Own the target directories: create, clean and delete them itself, never the user's
- [x] **003.6** Run setups in randomised blocks with a recorded seed
- [x] **003.7** Measure wall, user and system time over the whole process tree, including daemons
- [x] **003.8** Sample the physical footprint of the process tree and keep the peak
- [x] **003.9** Record swap, compressor and thermal state before and after each sample
- [x] **003.10** Apply and revert edit patches, restoring timestamps the way an editor would leave them
- [x] **003.11** Time first and second launch of the produced test binary separately
- [x] **003.12** Implement closed-loop clients with think time taken from a trace
- [x] **003.13** Implement open-loop arrivals on a schedule
- [x] **003.14** Compare each result with a clean build and mark wrong ones
- [x] **003.15** Write one JSON object per sample, with a schema and a version
- [x] **003.16** Compute medians, interquartile ranges and bootstrap intervals over blocks
- [x] **003.17** Render a report with every sample plotted and the table behind it
- [x] **003.18** Test the statistics on synthetic data with a known answer
- [x] **003.19** Handle interruption, a failed build and a full disk without losing earlier samples
- [x] **003.20** Measure and document the harness's own overhead. *[Less than 0.1 ms for each command](docs/benchmark-protocol.md#what-gets-recorded), and each run measures it again.*

### WP-004 Tuned stock recipe

- [x] **004.1** Measure debug information levels: full, line tables only, none *[On Linux](experiments/0014-settings-of-stock-rust/README.md) they matter after each edit, and [on a Mac](experiments/0014-settings-of-stock-rust/README.md#on-a-mac) mostly in the first build.*
- [x] **004.2** Measure the linkers that work on arm64 macOS, with their versions *The two that people have already, [Apple's and LLD](experiments/0010-floors/README.md#larger-programs). Wild and mold are for 402.2.*
- [x] **004.3** Measure the parallel front end at 1, 2, 4 and 8 threads *After an edit: [on Linux](experiments/0016-what-rustc-repeats/#one-two-and-eight-threads), with 4 cores and without 4 threads, and [on a Mac](experiments/0016-what-rustc-repeats/#on-a-mac) with 16 (indications).*
- [x] **004.4** Measure Cranelift for development builds, with aborting panics in tests *[After the changes of people](experiments/0005-cranelift-after-an-edit/README.md#after-the-changes-of-people) 5% less waiting on Linux, and 10% with only the lines. [What tests say](experiments/0004-panics-with-cranelift/README.md) if a panic ends the program. It is [not in the recipe](docs/engines.md#rustc-with-cranelift), because it needs a nightly.*
- [ ] **004.5** Measure the effect of exempting the terminal under *Developer Tools*
- [x] **004.6** Measure an optimised `build-override` for macro-heavy projects, with [`opt-level = 1`](docs/architecture/front-end.md#macros) only *[On Linux](experiments/0014-settings-of-stock-rust/README.md): 6 to 8% less waiting in one project, nothing in the other. [On a Mac](experiments/0014-settings-of-stock-rust/README.md#on-a-mac) nothing in the first one either.*
- [x] **004.7** Measure separating the build directory from the target directory *[On Linux](experiments/0014-settings-of-stock-rust/README.md), and [on a Mac](experiments/0014-settings-of-stock-rust/README.md#what-we-conclude): in one project, no difference.*
- [ ] **004.8** Measure the shared caches on fresh worktrees, and list what each one refuses to cache
- [x] **004.9** Measure stripping unused features and duplicate dependency versions *[On Linux](experiments/0014-settings-of-stock-rust/README.md#result): one project without its default features gains nothing after an edit, and older versions of packages are 0 to 4% of the first build of four.*
- [x] **004.10** Try combinations, because the effects do not add up *[Lines, none below and macros at 1](experiments/0014-settings-of-stock-rust/README.md), on Linux and on a Mac.*
- [x] **004.11** Write the recipe as copy-and-paste configuration with a rollback *[The page](docs/tuned-stock.md)*
- [ ] **004.12** Publish it, and offer the findings to the Cargo build performance guide. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*

### WP-005 Floors of the operating system

- [x] **005.1** Start and exit a trivial process *[On Linux and on a Mac](experiments/0010-floors/README.md#result), like the ones below, where others were at work*
- [ ] **005.2** First and second launch of a freshly linked binary, with and without the *Developer Tools* exemption *[Without it](experiments/0010-floors/README.md#on-a-mac), 134 and 2 ms. Only the owner of a Mac can turn it on.*
- [x] **005.3** Start rustc and exit, directly and through the rustup proxy
- [x] **005.4** Compile an empty library to metadata, and to object code
- [x] **005.5** Compile and link the smallest program
- [x] **005.6** Run the linker alone on small, medium and large inputs *[The smallest](experiments/0010-floors/README.md#result), and [three larger ones](experiments/0010-floors/README.md#larger-programs), on Linux and on a Mac.*
- [x] **005.7** Hash with SHA-256 and with BLAKE3, one thread and several, on small and large buffers
- [x] **005.8** Clone a file, clone a tree file by file, and copy the same bytes
- [x] **005.9** Publish a small file with no sync, `fsync`, a write barrier and a full flush
- [x] **005.10** Round trip over a Unix socket, idle and under load *Under load only on Linux: on the Mac the other processors were not ours.*
- [x] **005.11** Time from saving a file to the file event arriving, with several watchers
- [x] **005.12** Load an extra dynamic library into a running process and call it
- [x] **005.13** Submit an empty GPU command and wait for it
- [x] **005.14** No-op `cargo build` on each workload, split into Cargo's own phases *[On Linux and on a Mac](experiments/0010-floors/README.md#what-cargo-does-when-there-is-nothing-to-do): most of it is finding out what there is to build.*
- [x] **005.15** Write the conclusions: which floors are fixed, which can be avoided and how *[Here](experiments/0010-floors/README.md#what-we-conclude), and [in the estimates](docs/estimates.md#what-the-system-takes-at-least)*

### WP-006 Baselines of the public workloads

- [x] **006.1** Run cold, no-op and release modes for all workloads *[On Linux](experiments/0021-baselines/README.md#result), and [on a Mac](experiments/0021-baselines/README.md#on-a-mac) that was busy.*
- [x] **006.2** Run edits E1 to E12 for all workloads *On Linux: [E1 to E9](experiments/0017-projects-nobody-had-tried/tests.md) and [E10 to E12](experiments/0021-baselines/README.md#result). On a Mac: [E1 to E9](experiments/0016-what-rustc-repeats/README.md#on-a-mac), by what rustc does, and [E10 to E12](experiments/0021-baselines/README.md#on-a-mac).*
- [x] **006.3** Break small edits down with Cargo timings and rustc self-profiling *On Linux: [`test`](experiments/0003-rustc-after-an-edit/README.md#after-the-edits-of-our-workloads) in two of the three and [`check`](experiments/0016-what-rustc-repeats/README.md#where-the-time-of-check-goes) in all. [On a Mac](experiments/0016-what-rustc-repeats/README.md#on-a-mac), both in all three.*
- [x] **006.4** Separate Cargo's own time from rustc's and the linker's *On Linux: Cargo by itself is [0.04 to 0.18 s](experiments/0021-baselines/README.md#result), and linking [47 to 72% of rustc's work](experiments/0003-rustc-after-an-edit/README.md#after-the-edits-of-our-workloads) after E1 to E9 in hexyl and ripgrep, with debug information. [On a Mac](experiments/0021-baselines/README.md#on-a-mac) Cargo by itself is 0.06 to 0.18 s, and [linking](experiments/0016-what-rustc-repeats/README.md#on-a-mac) 16 to 51%.*
- [x] **006.5** Separate building the tests from running them, because no compiler helps with the second *[Here](experiments/0017-projects-nobody-had-tried/tests.md), on Linux and as an indication.*
- [x] **006.6** Measure the peak footprint of the largest rustc and the largest link *In wasm-tools, 1.7 and 1.3 GiB [on Linux](experiments/0021-baselines/README.md#memory), and 1.2 and 0.6 [on a Mac](experiments/0021-baselines/README.md#on-a-mac).*
- [ ] **006.7** Measure 1, 2, 4 and 8 concurrent clients on separate worktrees *[On Linux](experiments/0013-several-agents/README.md#result), only in ripgrep. [On a Mac](experiments/0022-the-first-launch/README.md#after-an-edit) only two and four, with an edit each (an indication).*
- [x] **006.8** Measure a fresh worktree with a warm registry and an empty target directory *[On Linux](docs/figures.md), in hexyl, ripgrep and helix: as long as from nothing. [On a Mac](experiments/0021-baselines/README.md#on-a-mac) it is so too, in our three projects (an indication).*
- [x] **006.9** Find the critical path of a cold build and what limits it *With 4 processors, [the processors](experiments/0021-baselines/README.md#what-a-build-from-nothing-waits-for). On a Mac with 16, [the path itself](experiments/0021-baselines/README.md#on-a-mac).*
- [x] **006.10** Compare our estimates with the results and explain the gaps *[With what Linux says](docs/estimates.md#against-what-linux-says), and for [an hour of work](docs/estimates.md#eight-agents-at-once) and [confirming](docs/estimates.md#what-confirming-costs) with what a Mac does.*
- [x] **006.11** Publish the report and the raw data *[For Linux and for a Mac](experiments/0021-baselines/README.md) that was busy.*
- [ ] **006.12** Repeat the headline numbers on a second Apple chip *A Mac is missing.*

### WP-007 How much work do worktrees share?

- [x] **007.1** Write a `RUSTC_WRAPPER` that records arguments, inputs, outputs and CPU time without changing anything. *It is the shared cache. [Its journal](crates/chispa-cache/src/journal.rs) says of each compile whether it was there already, what it cost, and which argument or input was not the same.*
- [x] **007.2** Record builds of the same commit in several worktrees. *On Linux, as all of [experiment 0019](experiments/0019-shared-work/README.md). It has a recorder of its own: the journal does not say what another key would have found, and on Linux it has no build scripts.*
- [x] **007.3** Record builds of worktrees that differ by one real pull request. *16 of them, on Linux.*
- [x] **007.4** Record builds of worktrees that differ by a week of history. *Nine pairs, on Linux.*
- [x] **007.5** Compute the shareable fraction by CPU time under three keys: as they come, path-neutral, ideal. *[On Linux](experiments/0019-shared-work/README.md#how-much-is-the-same).*
- [x] **007.6** List every reason two equal compiles got different keys, with its weight. *`chispa cache --json` lists them, with their processor time. On Linux, 78 of the 84 compiles and scripts of ripgrep were there for a second worktree. Of the rest, two crates were not because on Linux we cannot see what macros do, and four short runs because something did not say what it writes. [The three workloads, on Linux](experiments/0019-shared-work/README.md#what-breaks-the-rest) and [on a Mac](experiments/0019-shared-work/README.md#on-a-mac).*
- [x] **007.7** Repeat experiment 0001 on crates with native code, assembly and unusual build scripts. *[On Linux](experiments/0019-shared-work/README.md#experiment-0001-again-with-c-and-assembly) and [on a Mac](experiments/0019-shared-work/README.md#on-a-mac), whose linker writes other paths.*
- [x] **007.8** List the registry crates whose macros or build scripts read undeclared inputs. *[Popular ones, on a Mac](experiments/0023-what-macros-read/README.md#result). One more that we know: the macro of wasmtime until version 50 [keeps the path of its `OUT_DIR`](experiments/0019-shared-work/README.md#what-breaks-the-rest).*
- [x] **007.9** Estimate the store size after a week of work on each workload. *[0.4, 6.8 and 8.7 GB](experiments/0019-shared-work/README.md#how-large-the-store-gets), on Linux, with the busiest week of each history.*
- [x] **007.10** Write the conclusion, with the overhead per compile at which sharing stops paying. *[For Linux](experiments/0019-shared-work/README.md#what-it-costs-and-when-it-stops-paying).*

### WP-008 Traces of real agent sessions

- [x] **008.1** Look at the sessions that Ohm replays in its benchmark, and reuse their format if it fits. *[It does not](docs/recording.md#why-it-is-not-the-format-of-ohm).*
- [x] **008.2** Define the trace format: time, client, kind of edit, size, crate index, command, result. *It says which source it was about, and not what the edit was: 008.9.*
- [x] **008.3** Write the recorder as a wrapper, with an obvious on and off switch. *It is no wrapper. `chispa` itself records while [a variable](docs/recording.md#turn-it-on-and-off) is set, and what plain `cargo` does is not there.*
- [x] **008.4** Write the redaction step and its tests. *There is nothing to take out afterwards, because it never gets in. [A test](crates/chispa/tests/recording.rs) looks for it.*
- [ ] **008.5** Record people working alone
- [ ] **008.6** Record several agents working in parallel
- [ ] **008.7** Measure how many builds are superseded before they finish
- [ ] **008.8** Measure how often agents build things nobody changed
- [x] **008.9** Map each recorded edit to one of E1 to E12. *Dropped: nobody has recorded anything yet, and what [the rules](docs/architecture/verdicts.md#when-to-confirm) need does not have it. How often an edit stays in its crate was counted in [real commits](experiments/0015-edits-that-stop-at-the-edge/README.md).*
- [x] **008.10** Replay a trace on a public workload and check the rhythm. *Dropped: nobody has recorded a session. What the harness takes from one is [how long people wait](docs/benchmark-protocol.md#several-clients-at-once).*
- [ ] **008.11** Publish the traces with a data sheet: how, when, what is missing

### WP-009 Upstream map

- [x] **009.1** Turn the current notes into one table: effort, status, date, link, owner, relation to us. *[Here](docs/upstream.md)*
- [x] **009.2** Read the discussion on Cargo's user-wide cache and write down what it already decided. *[Here](docs/architecture/other-caches.md#cargos-own). Not what was said on Zulip.*
- [x] **009.3** Read the results of the Cranelift daemon experiment and why it did not pay off. *[Here](docs/architecture/back-end.md#below-the-crate)*
- [x] **009.4** Read the state of the parallel front end and its open problems. *[Here](docs/architecture/front-end.md#more-threads)*
- [x] **009.5** Read the state of the interface-hash work (relink, don't rebuild). *[Here](docs/architecture/front-end.md#stop-changes-at-the-crates-edge)*
- [ ] **009.6** Ask the Cargo team what it plans for several builds on one machine. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*
- [ ] **009.7** Ask the compiler performance group, and the authors of the fast compilers and caches, what they would want from an outside project. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*
- [x] **009.8** List five changes we could offer upstream now, smallest first. *[Here](docs/roadmap.md#what-we-can-offer-now). Nobody has sent any.*
- [ ] **009.9** Review the page every month and record what changed. *[How](docs/upstream.md#once-a-month) is written. The first time is in January 2027.*

### WP-010 Phase 0 report and decision

- [x] **010.1** Fill in the gate table with measured values *[Here](docs/roadmap.md#what-the-gates-say).*
- [x] **010.2** Recalculate what sharing and fast answers can save, with the measured shares. *[Here](docs/estimates.md#eight-agents-at-once), as a model. A [recording](docs/recording.md) says how often somebody asks after an edit, and [real commits](experiments/0015-edits-that-stop-at-the-edge/README.md) how often one stays in its crate.*
- [x] **010.3** Compare what the tuned recipe achieves alone with what each later phase could add *[Part by part](docs/roadmap.md#what-the-gates-say).*
- [x] **010.4** List the assumptions that turned out wrong. *[These have](docs/evidence.md#what-we-have-got-wrong-since-then), and this is how it stands with [the four that everything rests on](docs/risks.md#the-four-assumptions-that-hold-everything-up).*
- [x] **010.5** Propose go, change or stop, with the reason *[Go on with phases 1 and 2, and not with 3](docs/roadmap.md#what-the-gates-say).*
- [ ] **010.6** Open it for comments and answer every one
- [ ] **010.7** Record the decision and update the roadmap
- [ ] **010.8** Rewrite the Phase 1 packages with what was learned

### WP-011 First look at the fast compilers

- [x] **011.1** Read what each project says it cannot do yet, and start from there. *[In short](docs/architecture/verdicts.md#engines), and [with the sources](docs/evidence.md#fast-compilers)*
- [x] **011.2** Read the independent benchmark that already exists, and reuse its method where it fits. *It is Vango's: [what we take from it](docs/benchmark-protocol.md#what-we-take-from-the-benchmarks-of-others).*
- [x] **011.3** Choose twenty popular crates with good tests, small and large. *[These](experiments/fast-compilers/README.md#the-twenty-crates).*
- [x] **011.4** Build and test each one with stock Rust, as the reference. *On Linux, twice each, with [one script](experiments/fast-compilers/README.md) for this and the next ones.*
- [x] **011.5** Do the same with Ohm and with Forge, which keep rustc's front end. Take a version of Forge later than 0.2.3, which can generate wrong code on Apple silicon. *On Linux. No release of Forge was later than 0.2.3 on 25 December 2026, so we compiled what its authors had.*
- [x] **011.6** Do the same with rustc and Cranelift. *On Linux.*
- [x] **011.7** Do the same with Blaze. *On Linux. It is why Chispa [does not ask it](docs/engines.md#blaze-and-why-chispa-does-not-ask-it).*
- [x] **011.8** Decide whether rustd deserves the time, since nobody seems to maintain it. *Not now ([D28](docs/decisions.md)).*
- [x] **011.9** Build twice with nothing changed, and list what each engine rebuilds anyway. *On Linux. What Blaze builds again is not known, because it does not say.*
- [x] **011.10** Apply edits E1 to E9 and measure the time to a verdict. *On Linux, in hexyl and ripgrep, and E1, E3, E4 and E7 in wasm-tools. The figures wait for their authors.*
- [x] **011.11** Feed each engine the programs that rustc's own tests expect to be refused, and count the ones it accepts. *On Linux, [some 7,000 of them](docs/engines.md#what-we-have-tried): none accepts one that its own Rust refuses.*
- [x] **011.12** Record memory and disk used, with one worktree and with four. *The same.*
- [x] **011.13** Classify every difference: too permissive, too strict, wrong behaviour, not supported. *In our notes, until their authors have seen it.*
- [ ] **011.14** Report wrong results to their authors. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*
- [ ] **011.15** Publish the report with the date and versions in the title

### WP-012 What we reuse from Blaze and others

- [x] **012.1** Check the reuse table against the current code of each project. *[Blaze's](docs/blaze.md#what-we-can-reuse) on 24 December 2026, and [the others](docs/architecture/README.md#what-already-exists) on the 25th.*
- [ ] **012.2** Introduce the project to the authors of Blaze and ask what they would rather keep stable. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*
- [ ] **012.3** Ask the authors of kache and Wild the same. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*
- [x] **012.4** Write the rule for copied code: where it lives, its notice, its origin and its version. *[Here](docs/blaze.md#how-we-reuse)*
- [x] **012.5** Try the build-script report of Blaze on the workloads, as a list of what scripts read. *Dropped: it says what a script [was allowed to read](docs/blaze.md#what-we-can-reuse), and not what it read. Our cache writes that down itself.*
- [x] **012.6** Extract the sandbox profile for tests and scripts, and document what it allows. *[What it allows](docs/blaze.md#what-its-sandbox-allows). We copy it when something uses it (103.11).*
- [x] **012.7** Take the method of its comparison tools: programs that must be refused, seeded edits, reduction with two judges. *[The referee](crates/chispa-referee/README.md) has the edits and the reduction, and [a script](experiments/fast-compilers/README.md#run-it) the programs.*
- [x] **012.8** Take its rule for skipping tests, and write down when it is valid. *[Here](docs/blaze.md#when-a-test-may-be-skipped). Only the idea.*
- [x] **012.9** Study its Mach-O writer as a reference for the image checker. *[What it knows](docs/blaze.md#what-its-mach-o-writer-knows)*
- [x] **012.10** List what we decided not to reuse, and why. *[Of Blaze](docs/blaze.md#what-we-leave), and [of the caches](docs/decisions.md)*
- [ ] **012.11** Review the table every quarter

## Phase 1: Share

Several agents on one Mac without fighting: a shared cache, proof that it is right, and what it still lacks.

### WP-101 A shared cache

- [x] **101.1** Turn the requirements of the sharing layer into a list of yes-or-no checks. *[The list](docs/architecture/sharing.md#what-we-need-from-this-layer). Ours has tests for it, which nobody can run with another tool.*
- [x] **101.2** Check kache against the list. *[Here](docs/architecture/other-caches.md), by reading. The same goes for the next five.*
- [x] **101.3** Check mbx against the list
- [x] **101.4** Check sccache against the list
- [x] **101.5** Check Ohm against the list, and whether its sharing works together with kache or replaces it. *With kache or ours, it shares nothing.*
- [x] **101.6** Check Corgi and Mitts, which replace Cargo for building, and trucker and crateshare, which carry the incremental state to a new worktree
- [x] **101.7** Check what Cargo's own shared storage does today and what its design plans
- [x] **101.8** Note licence, activity, number of maintainers and what happens if the project stops. *[Here](docs/architecture/other-caches.md#who-is-behind-each-one)*
- [ ] **101.9** Send each project our findings and correct what we got wrong. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes. mbx closes what somebody finds only by reading its code.*
- [x] **101.10** Write the setup guide for several agents on one Mac. *[Here](docs/several-agents.md). A job has typed its boxes on Linux, and nobody on a Mac yet.*
- [x] **101.11** Write the exit guide: how to remove it and be sure nothing is left
- [x] **101.12** Record the choice, and the conditions that would reverse it
- [x] **101.13** Write the store: private, with every file whole or absent and checked before it is used, and with a limit
- [x] **101.14** Write what takes the place of rustc: the same results in every worktree, and one compile for all who want the same
- [x] **101.15** Start the first edit in a new worktree from what rustc remembers in another one
- [x] **101.21** For a fast answer, compile only the crate that was edited, and link without rustc, also in a worktree where nobody has built anything
- [x] **101.16** Keep the worktrees under review apart from the others
- [ ] **101.17** Share programs, macros and build scripts on Linux too. *They are if the GCC of the distribution links them, with Cargo 1.100 or later. What uses a macro of yours, and all above it, waits for [somebody who watches macros there](docs/rfcs/0000-shared-cache.md#watching-macros-on-linux).*
- [x] **101.18** Try it on large public projects. *On [eight more](experiments/0017-projects-nobody-had-tried/README.md), on Linux: the cache gave no wrong result, and `chispa test` one wrong first answer, in nushell, that the confirmation contradicted. On a Mac nobody has tried them.*
- [x] **101.19** Compile again some of what a confirmation takes from the cache, chosen at random, and compare. *One in a hundred. [What it does not check](docs/architecture/correctness.md#shadow-checks)*
- [x] **101.20** Test that removing it leaves nothing behind. *[The test](crates/chispa/tests/leaving.rs) runs what the README says, also while something works behind.*

### WP-102 Benchmark with several agents at once

- [x] **102.1** Study the benchmarks that Ohm and Vango publish, and take from them what fits. *[Here](docs/benchmark-protocol.md#what-we-take-from-the-benchmarks-of-others). The harness does not do it yet.*
- [ ] **102.2** Write the scenario: worktrees, edits from traces, think time, duration
- [ ] **102.3** Add each tool to the harness as a setup
- [ ] **102.4** Run closed-loop and open-loop load at 1, 2, 4 and 8 clients. *[Edits with up to 4 clients, and builds from nothing with up to 8](experiments/0013-several-agents/README.md), with Cargo and with ours. Not with the tools of others.*
- [ ] **102.5** Record peak footprint, compressor and swap for the whole machine
- [x] **102.6** Record how long each request waits and why. *[On Linux](experiments/0013-several-agents/README.md#what-each-one-waits-for): from nothing up to 13 s for somebody who compiles the same, up to 3.5 s for a turn, and hardly anything after an edit.*
- [ ] **102.7** Compare every result with a clean build and count wrong ones
- [ ] **102.8** Measure fresh worktrees: time and disk for each extra one
- [x] **102.9** Measure the first and the second edit in a new worktree apart from the rest: some caches make the first one slower. *[On Linux](experiments/0013-several-agents/README.md#the-first-edit-in-a-new-worktree) ours takes 12.0 s and Cargo 26.1, if the edit comes before any build. If it comes after one, ours is slower in that edit with Rust 1.100, and no longer with the beta of 1.102. Not with the caches of others.*
- [x] **102.10** Measure what happens when one client starts a huge link. *[On Linux](experiments/0013-several-agents/README.md#somebody-starts-a-huge-link), with one and with two at once.*
- [x] **102.11** Measure recovery after killing clients, and whoever confirms behind. *[On Linux](experiments/0013-several-agents/README.md#somebody-is-killed), one try each.*
- [ ] **102.12** Have the maintainers review the setups. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*
- [ ] **102.13** Publish data, method and conclusions

### WP-103 Observed inputs on macOS

- [x] **103.1** Write a fixture of misbehaving macros and build scripts, one per kind of hidden input. *They are in [`macros.rs`](crates/chispa-cache/tests/cargo/macros.rs), [`scripts.rs`](crates/chispa-cache/tests/cargo/scripts.rs) and [`hidden.rs`](crates/chispa-cache/tests/cargo/scripts/hidden.rs), with the kinds that we do not notice.*
- [x] **103.2** Study how Blaze does it: the sandbox, the small library it inserts, and its kinds of read (file, state, listing, absent). *[Here](docs/blaze.md#what-we-can-reuse)*
- [x] **103.3** Study how Corgi does it with stock rustc: which reads it grants, which projects it breaks, and what they had to declare. *[Here](docs/architecture/untrusted-code.md#what-refusing-costs-in-corgi)*
- [x] **103.4** Prototype interposing the file and environment functions of libc in rustc
- [x] **103.5** Record successful reads, failed lookups and directory listings
- [x] **103.6** Record environment reads made by macros, which never appear in dep-info
- [x] **103.7** Follow child processes, and list which ones cannot be followed. *Those of a test [are followed](docs/architecture/sharing.md#results-of-tests), but not the programs of the system. What a macro makes after it starts one is not shared. For build scripts there is [a list](docs/architecture/sharing.md#what-build-scripts-do), made from what the scripts of 60 packages do.*
- [x] **103.8** Compare what was observed with what dep-info says, on real projects. *[With 47 popular macros and 41 build scripts](experiments/0023-what-macros-read/README.md), one by one, and the 331 crates below them that can use a macro.*
- [x] **103.9** Publish the list of popular crates that read undeclared inputs. *[Here](experiments/0023-what-macros-read/README.md#result)*
- [x] **103.10** Measure the overhead per compile *[About a millisecond](experiments/0023-what-macros-read/README.md#what-it-costs-to-look) for each crate (an indication).*
- [x] **103.11** Prototype denying undeclared reads to build scripts with a sandbox profile. *[Here](experiments/0025-scripts-in-a-sandbox/README.md). It breaks one of 67 packages.*
- [x] **103.12** Decide what to do when something cannot be observed: do not share, or share only in the same worktree
- [ ] **103.13** Write the proposal and discuss it with the cache projects. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*
- [ ] **103.14** Offer the finding upstream as an argument for declared macro inputs. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*

### WP-104 The referee

- [x] **104.1** Define the interface to a system under test: build, test, clean, version
- [x] **104.2** Read the comparison tools inside Blaze, and take over what is not tied to its compiler. *They are read. Two things of theirs stay there. Random edits in the text of a program try whoever reads that text. A cache only takes a hash of it, so for us each kind of file has a knob, and [`chispa-edge`](crates/chispa-edge/tests/judge/main.rs), which does read it, has its own edits at random. And our workspace is small already: what a report has to make shorter is the steps.*
- [x] **104.3** Implement the edit operators, including the ones that shadow a file or change only an undeclared input
- [x] **104.4** Generate sequences at random and from Git history. *At random. What a real project does from one commit to the next is for `try_project.py` of experiment 0017, which compares every message, every test and every file with those of stock.*
- [x] **104.5** Compare at levels L1, L2 and L3, choosing the strictest that applies. *By behaviour always, and by bytes where they mean something. Symbol by symbol only made sense for incremental builds, and [there it would say nothing new](crates/chispa-referee/README.md#what-it-does-not-see).*
- [x] **104.6** Compare diagnostics and exit codes, not only artifacts. Diagnostics as a set: the parallel front end may change their order
- [x] **104.7** Shrink failing sequences automatically
- [x] **104.8** Inject faults: kill, full disk, flipped bits, simultaneous builds
- [x] **104.9** Reproduce known bugs from the evidence page to validate the referee. *[One of Cargo and one of sccache](crates/chispa-referee/README.md#in-what-others-have-published), with the commands that show them.*
- [x] **104.10** Run it against stock incremental rustc as a control
- [x] **104.11** Run it against our shared cache. *It finds [four differences, all of them in the bytes and all known](crates/chispa-referee/README.md#what).*
- [ ] **104.12** Automate nightly runs in CI. *[It is written](.github/workflows/referee.yml), and [one command](scripts/hunt.sh) does the same anywhere. It has not run at night yet.*
- [x] **104.13** Write how to add a new system to the referee
- [x] **104.14** Put the wrong results that a reviewer found by hand back into our cache, one at a time, and measure how long the referee takes to find each. *It finds [all ten](crates/chispa-referee/README.md#what-it-finds-and-how-fast) with one step each, and nine of them by chance too, in 3 seconds to 10 minutes. The other one needs a disk that writes whole seconds, and luck.*

### WP-105 One pool of threads for the whole Mac

- [x] **105.1** Count runnable threads with several agents today, as evidence that the problem exists. *30 for 4 processors, with eight agents and plain Cargo [on Linux](experiments/0013-several-agents/README.md#nothing-is-built).*
- [x] **105.2** Study the existing shared jobservers and why each one is limited. *[Here](docs/architecture/sharing.md#why-one-pool-for-all-does-not-exist)*
- [ ] **105.3** Try `mbx reserve` around test programs, simulators and other languages, and note what it does not cover. *[With `chispa reserve`](docs/architecture/sharing.md#threads), on Linux: Rust's test programs, `make`, Node, Python, Go and containers. Nobody has tried a simulator.*
- [x] **105.4** Find out which programs a build starts without going through Cargo, and bring them in. *They are known, and we bring none in. Test programs and documentation tests ask for no permit [on purpose](docs/architecture/sharing.md#why-tests-do-not-ask): with one, most waits were longer. What build scripts start [has the threads of its own Cargo](docs/architecture/sharing.md#what-build-scripts-do).*
- [x] **105.5** Test that Cargo and rustc behave with an inherited named-pipe jobserver on macOS. *It [is not safe](docs/architecture/sharing.md#threads).*
- [x] **105.6** Give each client its own channel, so that its tokens can be written off when it dies
- [x] **105.7** Reserve a minimum per client so that nobody starves
- [x] **105.8** Favour the client a person is waiting for
- [x] **105.9** Check interaction with the parallel front end of rustc. *[Nothing breaks and nothing is gained](experiments/0013-several-agents/README.md#each-compiler-with-several-threads-of-its-own) with 4 threads for each compiler, on Linux with 4 processors.*
- [x] **105.10** Check native build scripts that call `make` or `cmake`. *[Both work](crates/chispa-cache/tests/cargo/made.rs), each worktree gets its own library, and `make` keeps to the threads of Cargo. Such scripts [run in every worktree](docs/architecture/sharing.md#what-build-scripts-do).*
- [x] **105.11** Measure one, four and eight clients with and without it. *[On Linux](experiments/0013-several-agents/README.md#result) it shortens no wait. Nobody has measured it on a Mac, nor when memory is short.*
- [x] **105.12** Propose it to the recommended cache instead of shipping a separate daemon. *Dropped: it is part of our own cache, and there is no daemon ([D21 and D22](docs/decisions.md)).*

### WP-106 First launch without the queue

- [ ] **106.1** Repeat the published measurement on another Mac, with its own script. *[With ours](experiments/0022-the-first-launch/README.md#one-program), an M3 Max takes some 150 ms and 5.6 for each MB. With theirs it is missing.*
- [ ] **106.2** Measure first launches in parallel, with and without the exemption. *[Without it](experiments/0022-the-first-launch/README.md#several-programs-at-once), 16 at once take little more than one. With it is missing.*
- [x] **106.3** Find how a process can tell whether it is exempt
- [ ] **106.4** Find which parent processes pass the exemption on: terminals, `tmux`, editors, agents, launchd
- [ ] **106.5** Find out why an agent started by a background service was not exempt in the published report
- [x] **106.6** Measure whether copying or cloning a scanned binary triggers a new scan. *[A short one](experiments/0022-the-first-launch/README.md#one-program): 26 to 29 ms and not 154. A second name triggers none.*
- [x] **106.7** Write `chispa doctor` with this check first
- [ ] **106.8** Write the guidance, including the risks. *[For a terminal](docs/architecture/image.md#a-terminal-that-is-exempt) it is there. For agents and services it waits for 106.4 and 106.5.*
- [ ] **106.9** Offer the finding to Cargo and to the agents' projects, above all that [macOS can look before](docs/architecture/image.md#macos-can-look-before). *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*

### WP-107 Phase 1 trial and decision

- [ ] **107.1** Recruit at least three people who run several agents on one Mac
- [ ] **107.2** Install the recommended setup and record a week without it and a week with it
- [ ] **107.3** Collect every failure, surprise and complaint
- [ ] **107.4** Compute the gates
- [ ] **107.5** Decide which of the remaining costs matters most to them
- [ ] **107.6** Publish the report and hold the comment period
- [ ] **107.7** Record the decision and rewrite the next phase

## Phase 2: Answer fast, confirm behind

The heart of the project: a provisional answer from a fast engine, confirmed by stock rustc.

### WP-201 RFC: what a verdict is

- [x] **201.1** Write the state machine with every transition and its cause
- [x] **201.2** Define which builds count as stock rustc, including the shared cache and tuned settings
- [x] **201.3** Define equality of two results: tests by name, errors by code and place, exit status
- [x] **201.4** Define how unstable tests are recognised and what they do to a verdict
- [x] **201.5** Write the JSON messages, with versions and room to grow
- [x] **201.6** Write twenty example situations with their right classification
- [x] **201.7** Decide what a missing or late confirmation means for a commit
- [ ] **201.8** Hold the comment period and record the decision

### WP-202 Engine interface, with stock Cargo as the first engine

- [x] **202.1** Compare what stock Cargo, rustc with Cranelift, rustd and Blaze accept and print. *[Here](docs/rfcs/0000-engine-interface.md#what-each-one-accepts-and-prints), without rustd ([D28](docs/decisions.md)).*
- [x] **202.2** Write the RFC of the interface: describe, answer, cannot tell, stop. *A draft, which nobody has discussed yet.*
- [x] **202.3** Implement the types and the line-by-line JSON transport
- [x] **202.4** Implement the stock adapter for check, test and build
- [x] **202.5** Read test results without depending on unstable output formats, or say which ones and why
- [x] **202.6** Stop an engine and everything it started, without leaving orphans
- [x] **202.7** Pass limits: threads, memory, time. *Only threads. [Nobody could use the others](docs/rfcs/0000-engine-interface.md#what-we-considered-instead).*
- [x] **202.8** Write the test kit: rules, fixtures and a fake engine that misbehaves on request
- [x] **202.9** Write the guide *Adding an engine*

### WP-203 Snapshots and shadow copies

- [x] **203.1** Define what is in a snapshot: tracked, modified, untracked, ignored, submodules, symbolic links
- [x] **203.2** Include the linker, the SDK and the variables that change the result, such as `MACOSX_DEPLOYMENT_TARGET`
- [x] **203.3** Name a snapshot from Git's own index where possible, hashing only what changed
- [x] **203.4** Watch for file events, and look at everything again when the system says it lost some. *Dropped: every command looks at all the files, so nobody has to watch ([D22](docs/decisions.md)).*
- [x] **203.5** Detect changes during a run by comparing file states before and after
- [x] **203.6** Create the shadow copy with copy-on-write clones, file by file
- [x] **203.7** Update it to a snapshot changing only what differs, including deletions and permissions
- [x] **203.8** Check that Cargo in the shadow copy rebuilds what it should and nothing else
- [x] **203.9** Handle paths: `CARGO_MANIFEST_DIR`, relative path dependencies outside the worktree, absolute paths in tests
- [x] **203.10** Handle renames, branch switches and interrupted Git operations
- [x] **203.11** Test on a volume without copy-on-write. *With disk images, which are only made when somebody asks: `cargo test -p chispa-snapshot volumes -- --ignored`, and the same for `chispa-store`.*
- [x] **203.12** Limit the disk used by shadow copies and clean up after deleted worktrees. *Together with what `quick` builds: [50 GB](docs/rfcs/0000-command-line.md#how-much-room-it-takes), and what was used longest ago goes first.*

### WP-204 The `chispa` command

- [x] **204.1** Design the command line in an RFC, with output for people and for programs. *A draft, which nobody has discussed yet.*
- [x] **204.2** Start the daemon on demand, one per user, and end it when idle. *Dropped: there is no daemon ([D22](docs/decisions.md)).*
- [x] **204.3** Restrict the socket to its owner and check who is calling. *Dropped: there is no socket ([D22](docs/decisions.md)).*
- [x] **204.4** Agree on versions between client and daemon; replace an old daemon cleanly. *Dropped: there is no daemon to agree with ([D22](docs/decisions.md)).*
- [x] **204.5** Record verdicts so that each one is complete or absent
- [x] **204.6** Show the state of each verdict in a way that cannot be overlooked
- [x] **204.7** Fall back to plain Cargo when anything of ours fails, and say so once
- [x] **204.8** Add `chispa explain`: why this engine, why this wait, what was compared
- [x] **204.9** Add `chispa doctor`: tools found, versions, exemptions, disk, a linker or SDK that is not Apple's, a version of Rust known to compile wrongly, common problems
- [x] **204.10** Pass through arguments for test filters, features, packages and targets
- [x] **204.11** Measure what the command adds to a build that has nothing to do. *[16 to 18 ms](docs/rfcs/0000-command-line.md#evidence) with ten small crates on the Linux of GitHub, and nobody has measured it on a Mac.*
- [x] **204.12** Write install and uninstall instructions, and test both. *They are in the [README](README.md#try-it). [A test](crates/chispa/tests/leaving.rs) follows those for removing it. `cargo install` is tested [on Linux](.github/workflows/referee.yml). On 26 December 2026 we followed all of it by hand on a Mac, and nothing was left that the README does not name. [A release](docs/releasing.md#what-nobody-has-tried) was only tried on Linux.*

### WP-205 Confirm at the right moment

- [x] **205.1** Implement the triggers: request, pause, checkpoint, age, risk, history. *The checkpoint is `chispa wait --timeout 0`.*
- [x] **205.2** Keep only the newest snapshot of each worktree in the queue
- [x] **205.3** Cancel a confirmation that was overtaken, unless it is nearly done
- [x] **205.4** Give priority to answers somebody is waiting for
- [x] **205.5** Limit simultaneous confirmations by memory and by observed pressure. *[The rules](docs/architecture/verdicts.md#sharing-one-machine) are simple and their numbers are guesses.*
- [x] **205.6** Let a fast answer interrupt or slow down a running confirmation
- [ ] **205.7** Simulate policies on recorded traces before trying them on people. *[The simulation](crates/chispa-verdict/src/policy.rs) takes a recorded one, and nobody has recorded any. Its own are invented.*
- [ ] **205.8** Pick defaults from the simulation, and explain them in the documentation. *Picked with those traces, so they are a guess.*
- [x] **205.9** Report the cost: CPU spent confirming, and what it found. *`chispa engines` adds it up for the last 30 days, and `chispa explain` says it for each answer.*
- [ ] **205.10** Test sleep, wake, battery and low power mode

### WP-206 Contradictions

- [x] **206.1** Match tests by name between two runs, including generated names
- [x] **206.2** Match compiler errors by code and place, accepting different words
- [x] **206.3** Detect unstable tests by repeating, and remember them
- [x] **206.4** Classify: too permissive, too strict, different behaviour, not comparable
- [x] **206.5** Implement the ledger, with counts and an upper limit for the error rate
- [x] **206.6** Lower or raise the frequency of confirmation from the ledger
- [x] **206.7** Stop using an engine for a crate after a contradiction, until it is resolved or updated. *We do it for the whole repository.*
- [x] **206.8** Reduce a failing case automatically where possible. *Dropped: we did it for the command and not for the source, and it was a process behind, a lock and a priority for a report that nobody has had to write yet. The report has the command that was asked, and whoever sends it can ask for less.*
- [x] **206.9** Write the report with a preview and a list of everything it contains
- [ ] **206.10** Agree with each engine's authors on how they want to receive them. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*
- [x] **206.11** Publish an anonymous summary of trust, for those who opt in. *Dropped: Chispa sends nothing to anybody. What it writes about a contradiction [stays on your machine](docs/architecture/verdicts.md#comparing-two-answers), and a person sends it, or not, after having read it.*

### WP-207 Adapter: Ohm, Forge and Cranelift

- [x] **207.1** Write down which versions of Rust each engine supports, and what to do when the project pins another. *[Here](docs/engines.md#which-rust-answers)*
- [x] **207.2** Ask each engine which version it really used, and record that one: Forge may ignore `rust-toolchain.toml`. *It does, so we tell it which Rust to use.*
- [ ] **207.3** Check on Apple silicon that a build with nothing changed rebuilds nothing, also with crates that contain assembly. *Stock Rust, our cache and `quick` rebuild none of 45 packages, with ring, blake3, psm and zstd among them. The engines of others are missing.*
- [x] **207.4** Start with Ohm: select it, run it, and map its messages
- [x] **207.5** Compare it with its own optimisations turned off, to know which part was wrong when something is. *Dropped: it went with 206.8. [By hand](docs/engines.md#ohm) it is one option.*
- [x] **207.6** Do the same with Forge. *Only for `check`, until there is a release without [its wrong code](docs/engines.md#forge).*
- [x] **207.7** Do the same with Cranelift: recognise tests that need unwinding, unsupported intrinsics and assembly, and leave them to rustc. *Nothing says why a test failed, so [no failure counts](docs/engines.md#rustc-with-cranelift).*
- [x] **207.8** Give each engine its own target directory. *[Where they are](docs/rfcs/0000-command-line.md#where-it-keeps-things). Only stock builds where `cargo` does.*
- [x] **207.9** Start confirming these engines as often as any other, and let the ledger lower it. *The rules are the same for all of them.*
- [x] **207.10** Pass the test kit with the three. *[A job](.github/workflows/engines.yml) has to do it again every week, and it has not run yet.*
- [x] **207.11** Measure against tuned stock. *On Linux, after small edits in ripgrep and hexyl. The figures wait for 207.12, and nobody has measured on a Mac.*
- [ ] **207.12** Show the results to their authors before publishing them. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*
- [x] **207.13** Document when each one is worth using. *[Here](docs/engines.md#when-one-is-worth-it)*

### WP-208 Adapter: Blaze

- [x] **208.1** Start from the open reports about macOS, and see what works today. *Dropped: [D41](docs/decisions.md).*
- [x] **208.2** Pin a release and verify its checksum. *It was done, and went with the adapter ([D41](docs/decisions.md)), as what follows.*
- [x] **208.3** Map its exit codes and messages to the interface. *Those of `check`. Gone.*
- [x] **208.4** Compare its command line with its session protocol, and choose one. *The command line: the release that we knew had no other. Gone.*
- [x] **208.5** Map its own test cache: which results were reused and why. *Dropped: [D41](docs/decisions.md).*
- [x] **208.6** Record which standard library it used, since it does not follow the project's toolchain. *It was in every verdict. Gone.*
- [x] **208.7** Handle programs that its sandbox refuses. *It could not tell, and stock Rust answered. Gone.*
- [x] **208.8** Account for its cache on disk. *We only wrote down where it is. Gone.*
- [x] **208.9** Pass the test kit. *Only the part about checking. Gone.*
- [x] **208.10** Measure against tuned stock on macOS. *Dropped: [D41](docs/decisions.md).*
- [x] **208.11** Share findings with its authors before publishing them. *Dropped: [D41](docs/decisions.md). What we found goes to them with 011.14.*

### WP-209 Adapter: rustd

- [x] **209.1** Ask its authors about their plans. *Dropped: nobody maintains rustd ([D28](docs/decisions.md)).*
- [x] **209.2** Check which projects build on macOS with its pinned toolchain. *Dropped: nobody maintains rustd ([D28](docs/decisions.md)).*
- [x] **209.3** Find out what running tests with it would take, or limit it to checking and building. *Dropped: nobody maintains rustd ([D28](docs/decisions.md)).*
- [x] **209.4** Map its refusals to *cannot tell*. *Dropped: nobody maintains rustd ([D28](docs/decisions.md)).*
- [x] **209.5** Keep its daemon within the limits Chispa gives it. *Dropped: nobody maintains rustd ([D28](docs/decisions.md)).*
- [x] **209.6** Pass the test kit. *Dropped: nobody maintains rustd ([D28](docs/decisions.md)).*
- [x] **209.7** Measure memory and time with one, four and eight worktrees. *Dropped: nobody maintains rustd ([D28](docs/decisions.md)).*
- [x] **209.8** Decide: keep, wait or drop. *Drop, until somebody maintains it again. Then it gets the same first look as the others ([D28](docs/decisions.md)).*

### WP-210 Made for agents

- [x] **210.1** Freeze the JSON output with a version and a compatibility promise. *[What stays as it is](docs/versions.md#what-stays-as-it-is)*
- [x] **210.2** Implement `chispa wait --confirmed` with a time limit. *It is `chispa wait --timeout SECONDS`, and it always confirms.*
- [x] **210.3** Implement `chispa guard` as a commit hook, with an explicit way to override it that leaves a trace. *The way is `git commit --no-verify`, and `chispa explain` lists those commits.*
- [x] **210.4** Offer the same operations through the Model Context Protocol. *Dropped: an agent that builds has a terminal, and there one command gives it [one line of JSON](docs/versions.md#what-stays-as-it-is). It would be a second way to say the same, which somebody has to keep.*
- [x] **210.5** Deliver late contradictions with the next answer
- [ ] **210.6** Write the instructions for agents, and test them with at least three. *[Written](docs/agents.md). Not tested.*
- [ ] **210.7** Measure how agents behave: builds per step, waiting, ignored warnings
- [x] **210.8** Shorten the output: agents pay for every word they read. *What was printed twice after a failure is printed once, `-q` leaves out the tests that passed, and names are short. In a workspace of ours with 60 tests, on Linux on GitHub, one test that fails is 283 words where it was 413, and 207 with `-q`. If all 20 of a crate fail it is 634 where it was 1144. The JSON line has 496 bytes when all is well, and had 592. One run, so that is an indication.*
- [ ] **210.9** Recognise worktrees made by agents, and clean up after them. *What is ours about a worktree goes with it, or when there is no room. What Cargo has left of it, [`chispa clean`](docs/rfcs/0000-command-line.md#what-cargo-leaves) deletes when somebody says so. The worktree itself stays, because [nothing says that nobody wants it](docs/rfcs/0000-command-line.md#how-much-room-it-takes).*

### WP-211 Run only the tests that matter

- [x] **211.1** Start with the simple rule: tests of crates that depend on the edited one
- [x] **211.2** Study how Corgi remembers the tests that passed, and what it counts as unchanged. *[Here](docs/architecture/sharing.md#results-of-tests)*
- [x] **211.3** Remember which tests passed with exactly the same program, arguments and files, and do not run those again
- [x] **211.4** List the slowest tests of each workload: a few often take most of the time, and making them faster helps every run. *[Here](experiments/0017-projects-nobody-had-tried/tests.md), an indication from one Linux machine and three rounds. In the two larger workloads the tests take longer than the build after most edits, so what saves most is not running the tests that an edit cannot reach.*
- [x] **211.5** Study the rule Blaze uses: a test may be skipped if all the code it can reach is unchanged and it touches nothing outside. *[When it is valid](docs/blaze.md#when-a-test-may-be-skipped), and [our rule](docs/architecture/sharing.md#only-the-tests-that-reach-what-has-changed) has the same idea.*
- [x] **211.6** Record which functions each test runs, with coverage counters. *Dropped: [the object files](docs/architecture/sharing.md#only-the-tests-that-reach-what-has-changed) say what a test can reach. Counters only say what it did the last time, and an edit can change that. They also need a build of their own, which is slower.*
- [x] **211.7** Record which files and variables each test program reads (on Macs with Apple processors)
- [x] **211.8** Select by function, and compare with the simple rule. *[In real commits it leaves out from 1 to 53 more tests of each 100](experiments/0020-tests-left-out/). Only on Macs with Apple processors, where nobody has measured it.*
- [x] **211.9** Always select tests that failed last time
- [x] **211.10** Replay history and count the tests that would have been missed. *[None](experiments/0020-tests-left-out/), in 77 commits and with 256 mutants, on Linux.*
- [x] **211.11** Use the engine's own selection when it has one, and check it. *It says [`cached`](docs/adding-an-engine.md) for each test that it did not run, and stock runs them all. Today only `quick` has one.*
- [x] **211.12** Explain every skipped test in `chispa explain`

### WP-212 Phase 2 trial and decision

- [ ] **212.1** Recruit at least five people with different projects, some working with agents
- [ ] **212.2** Record a week with their usual setup and three with Chispa
- [ ] **212.3** Count provisional answers, confirmations, contradictions and how each was handled
- [ ] **212.4** Measure the CPU saved or spent
- [ ] **212.5** Interview everybody, especially those who stopped
- [ ] **212.6** Fill in the gates
- [ ] **212.7** Decide which remaining cost to attack, or whether to stop here
- [ ] **212.8** Record the decision and rewrite the next phases

## Phase 3: Generate

Generate code faster, by helping Cranelift and TPDE on Apple silicon.

**This phase does not start:** [the back end that exists saves too little](docs/roadmap.md#what-the-gate-says-so-far). [Which of its tasks stay, and why the others go](docs/roadmap.md#what-happens-to-its-81-tasks).

### WP-301 Back ends compared on Apple silicon

- [x] **301.1** Fix versions: nightly toolchain, Cranelift component, Forge, TPDE branch. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **301.2** Measure what share of each edit is code generation, with LLVM. *After changes like those of people it is [5 or 6% of the wait](experiments/0003-rustc-after-an-edit/README.md#on-a-mac) in three projects on a Mac, and 14 to 16% in the largest crate of a fourth, without debug information*
- [x] **301.3** Compute the ceiling: the same edit with code generation at zero cost. *[The same shares](docs/roadmap.md#what-the-gate-says-so-far) are the most that anybody could save*
- [x] **301.4** Measure Cranelift with debug information off, line tables and full. *[After 20 commits](experiments/0005-cranelift-after-an-edit/README.md#after-the-changes-of-people) in the largest crate of helix, on Linux and on a Mac*
- [x] **301.5** Measure Forge in the same way, with its cache off, and list the wrong results its own issues mention. *Dropped: here [it only checks](docs/engines.md#forge), which generates no code. Its wrong results are there.*
- [x] **301.6** Build the experimental macOS branch of TPDE and record what works. *Dropped: LingoDB's branch [says what works](https://github.com/lingo-db/tpde/blob/5b0ee531e6c789fd7cfd9746f6ec0c54644a818d/docs/macos.md?plain=1).*
- [x] **301.7** Measure code generation with one core and with all of them. *Dropped: with several jobs the runs of rustc overlap, and what counts is how much less one waits. [Experiment 0005](experiments/0005-cranelift-after-an-edit/README.md) measures that.*
- [x] **301.8** Measure how slower code affects the time the tests take. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **301.9** List refused crates, missing intrinsics and wrong results. *Dropped: what each one lacks [is written down](docs/architecture/back-end.md#the-candidates), and nobody is going to use another one.*
- [ ] **301.10** Publish, and send each project its own results first. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*
- [x] **301.11** Measure an edit with 16, 64 and 256 groups of functions per crate (`codegen-units`) on a Mac: there it costs time to copy the ones that did not change. *[On Linux](experiments/0012-groups-of-functions/README.md): fewer cost far more than a Mac could win back in the largest crate.*

### WP-302 Cranelift: panics that clean up on Apple silicon

- [ ] **302.1** Read the fix that is waiting for review since October (rustc_codegen_cranelift pull request 1716), test it on a Mac and tell its author what you found. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes. Read, and [what it does is here](docs/architecture/back-end.md#cranelift). It has not run on a Mac of ours.*
- [ ] **302.2** Read the open issues, and ask the maintainer what is missing and what would be welcome. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes. Read, and [what is missing is here](docs/architecture/back-end.md#cranelift).*
- [x] **302.3** Write the smallest programs that show each failure. *[Five of them](experiments/0004-panics-with-cranelift/README.md), run on Linux*
- [ ] **302.4** Propose that unsupported unwinding stops the program with a message. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes. [Somebody has proposed it](https://github.com/rust-lang/rustc_codegen_cranelift/issues/1721), without an answer, and does not know that it is the same on Linux.*
- [x] **302.5** Emit unwind tables in the form that macOS expects. *Dropped: [a fix that waits for an answer](https://github.com/rust-lang/rustc_codegen_cranelift/pull/1716) does it.*
- [x] **302.6** Register or link them so that the system's unwinder finds them. *Dropped: [a fix that waits for an answer](https://github.com/rust-lang/rustc_codegen_cranelift/pull/1716) does it.*
- [x] **302.7** Generate cleanup code for destructors. *Dropped: Cranelift has it, [behind a switch](https://github.com/rust-lang/rustc_codegen_cranelift/blob/c9046282d12adf36e04cd9f820eafe9582185fca/src/abi/mod.rs#L860).*
- [x] **302.8** Test panics that cross functions compiled by LLVM and by Cranelift, in both directions. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **302.9** Test panics inside destructors, across threads and through foreign functions. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **302.10** Enable the tests that upstream skips on macOS. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **302.11** Measure what the tables cost in time and size. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **302.12** Update the documentation upstream. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*

### WP-303 TPDE on Mach-O

- [x] **303.1** Ask the authors about the state of the macOS branch and what they would accept. *Dropped: the people of LingoDB have done it, and [are sending it upstream](https://github.com/tpde2/tpde/pull/55).*
- [x] **303.2** Rebase the branch and list what fails. *Dropped: [LingoDB's branch](https://github.com/lingo-db/tpde/tree/5b0ee531e6c789fd7cfd9746f6ec0c54644a818d) is that.*
- [x] **303.3** Write Mach-O objects: sections, symbols, relocations. *Dropped: [LingoDB's branch](https://github.com/lingo-db/tpde/blob/5b0ee531e6c789fd7cfd9746f6ec0c54644a818d/tpde/src/AssemblerMachO.cpp) has it.*
- [x] **303.4** Follow Apple's calling convention where it differs from the standard one. *Dropped: [LingoDB's branch](https://github.com/lingo-db/tpde/blob/5b0ee531e6c789fd7cfd9746f6ec0c54644a818d/tpde/include/tpde/arm64/PlatformConfigDarwin.hpp#L12) has it.*
- [x] **303.5** Access thread-local variables the way macOS does. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **303.6** Emit unwind information that the linker accepts. *Dropped: [LingoDB's branch](https://github.com/lingo-db/tpde/blob/5b0ee531e6c789fd7cfd9746f6ec0c54644a818d/tpde/src/AssemblerMachO.cpp#L47) has it.*
- [x] **303.7** Avoid the reserved register `x18` and keep the frame pointer valid. *Dropped: [LingoDB's branch](https://github.com/lingo-db/tpde/blob/5b0ee531e6c789fd7cfd9746f6ec0c54644a818d/tpde/include/tpde/arm64/PlatformConfigDarwin.hpp#L17) has it.*
- [x] **303.8** Run the project's own tests on Apple silicon in its continuous integration. *Dropped: [LingoDB's branch](https://github.com/lingo-db/tpde/blob/5b0ee531e6c789fd7cfd9746f6ec0c54644a818d/.github/workflows/ci.yml#L9) does it.*
- [x] **303.9** Enable the rustc flag on macOS, with fallback to LLVM. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **303.10** Add line tables, or document that there are none. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **303.11** Measure against LLVM and Cranelift on the workloads. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*

### WP-304 Two back ends in one program

- [x] **304.1** Read what ABI Cafe already covers on arm64 macOS. *[Here](docs/architecture/back-end.md#mixing-back-ends)*
- [x] **304.2** List what is not covered: Rust convention, closures, trait objects, async, variadics. *[Here](docs/architecture/back-end.md#mixing-back-ends). The Rust convention is covered.*
- [x] **304.3** Test arguments and results of every size and alignment, including those on the stack. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **304.4** Test small integers, which Apple's convention extends in the caller. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **304.5** Test panics that cross the boundary, in both directions. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **304.6** Test thread-local variables shared between both sides. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **304.7** Test stack depth, alignment and probes. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **304.8** Test vector types, and record which ones are refused. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **304.9** Generate random signatures and compare. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **304.10** Offer the suite upstream. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*

### WP-305 Random programs against every back end

- [x] **305.1** Run Rustlantis on Apple silicon and fix what does not work. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **305.2** Compare optimisation levels and back ends. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **305.3** Add programs that panic at every possible step, to test cleanup. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **305.4** Filter with Miri everything that has undefined behaviour. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **305.5** Reduce failures automatically. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **305.6** Group failures that have the same cause. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **305.7** Run rustc's own suite for Cranelift on arm64 macOS, which upstream does only on Linux. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **305.8** Automate nightly runs and publish a summary. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **305.9** Agree with each project on how to report. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*

### WP-306 Debug information you can use

- [x] **306.1** Write a session script for `lldb` that checks lines, steps, traces and variables. *[In a program that comes from the cache](crates/chispa-cache/tests/cargo/linked.rs), on Linux, and on a Mac in developer mode*
- [x] **306.2** Run it on each back end and record what works. *Dropped: [only stock Rust builds where `cargo` does](docs/rfcs/0000-command-line.md#where-it-keeps-things), and that is the program to debug.*
- [x] **306.3** Fix or report missing line numbers. *Dropped: [only stock Rust builds where `cargo` does](docs/rfcs/0000-command-line.md#where-it-keeps-things), and that is the program to debug.*
- [x] **306.4** Describe variables that live on the stack. *Dropped: [only stock Rust builds where `cargo` does](docs/rfcs/0000-command-line.md#where-it-keeps-things), and that is the program to debug.*
- [x] **306.5** Check macOS's debug map: object paths and times must match, or the debugger ignores them. *[The image checker](crates/chispa-image/src/rules/debug_map.rs) does, for any program*
- [x] **306.6** Check that remapped paths still open the right file. *They do [from the top of the worktree](docs/supported.md#debuggers), and anywhere else if somebody says where it is.*
- [x] **306.7** Make the one-command rebuild with full information. *Dropped: nothing that you debug has less than your project asks for ([D40](docs/decisions.md)).*
- [x] **306.8** Measure the cost of each level. *[On Linux](docs/tuned-stock.md): with only the lines an edit takes 4 to 31% less, and with nothing 9 to 38% less.*

### WP-307 Reuse machine code function by function

- [ ] **307.1** Read the upstream experiment and talk to its author. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes. Read, and [what it says is here](docs/architecture/back-end.md#below-the-crate).*
- [x] **307.2** Reproduce it with one core and with all of them. *Dropped: [upstream has measured it](https://github.com/rust-lang/goals/issues/639#issuecomment-6270355648), and says why it does not pay.*
- [x] **307.3** Measure how many functions really change per edit, from recorded traces. *Dropped: [the answer is no](docs/architecture/back-end.md#below-the-crate) without it.*
- [x] **307.4** Measure the cost to hash, look up, load and place one function. *Dropped: [upstream has measured it](https://github.com/rust-lang/goals/issues/639#issuecomment-6270355648), and says why it does not pay.*
- [x] **307.5** Compare with the cost of compiling it again with each back end. *Dropped: [upstream has measured it](https://github.com/rust-lang/goals/issues/639#issuecomment-6270355648), and says why it does not pay.*
- [x] **307.6** Find what does not scale: locks, memory, input and output, or lost parallelism. *Dropped: [upstream has measured it](https://github.com/rust-lang/goals/issues/639#issuecomment-6270355648), and says why it does not pay.*
- [x] **307.7** Try splitting code into smaller groups instead, which needs no cache. *[More than 256 groups](experiments/0012-groups-of-functions/README.md#more-than-256-groups) give nothing on Linux.*
- [x] **307.8** Write the conclusion, including a no. *[It is a no](docs/architecture/back-end.md#below-the-crate).*

### WP-308 Study: straight from MIR to ARM64

- [x] **308.1** Compute what is left to save after the best existing back end. *Some 8% of the wait: in the largest crate of helix [LLVM is at work in 13% of it on Linux, and Cranelift saves 5](docs/roadmap.md#what-the-gate-says-so-far). In the others less.*
- [ ] **308.2** Read the student project that connects MIR to TPDE, and talk to its author. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes. Read, and [what it does is here](docs/architecture/back-end.md#a-back-end-of-our-own).*
- [x] **308.3** List what a first version must support to build one real project. *[Here](docs/architecture/back-end.md#a-back-end-of-our-own)*
- [x] **308.4** List what it would inherit from rustc and what it would have to write. *[Here](docs/architecture/back-end.md#a-back-end-of-our-own)*
- [x] **308.5** Estimate cost with three comparable projects. *Dropped: [the estimate](docs/estimates.md#what-each-thing-would-cost) is there, with what it was compared to.*
- [x] **308.6** Describe how it would be tested and who would maintain it. *[Here](docs/architecture/back-end.md#a-back-end-of-our-own). Nobody has offered to maintain it.*
- [ ] **308.7** Recommend, hold the comment period and record the decision. *We recommend [not to write one](docs/architecture/back-end.md#a-back-end-of-our-own), and [not to start the phase](docs/roadmap.md#what-the-gate-says-so-far). Nobody has commented on it yet.*

### WP-309 Phase 3 decision

- [x] **309.1** List every contribution and its state. *Dropped: we have contributed nothing.*
- [x] **309.2** Measure the workloads again with released versions, not our branches. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **309.3** Fill in the gates. *[Here](docs/roadmap.md#what-the-gate-says-so-far)*
- [x] **309.4** Ask the upstream maintainers what they would like next. *Dropped: [the phase does not start](docs/roadmap.md#what-the-gate-says-so-far).*
- [x] **309.5** Update the tuned recipe with what is now worth using. *Dropped: there is nothing new to use. What saves as much is [a setting](docs/tuned-stock.md#debug-information) that it has already.*
- [x] **309.6** Record the decision and rewrite the next phase. *[D29](docs/decisions.md). No other phase waits for this one, so none changes.*

## Phase 4: Patch

Link less and link faster. In spite of its name, [nobody patches a program](docs/architecture/image.md#patch-instead-of-link) here.

### WP-401 Link less

- [x] **401.1** Write down how Bevy does it, and what breaks. *[Here](docs/architecture/image.md#link-less). Ours does it in another way.*
- [x] **401.2** Generate the wrapper crate automatically from the dependency list. *There is no such crate: [`chispa-link`](crates/chispa-link/src/lib.rs) puts together the object files that rustc has made.*
- [x] **401.3** Handle duplicated statics, thread-locals and allocators
- [x] **401.4** Handle crates that cannot be dynamic libraries. *They do not have to be.*
- [x] **401.5** Set library paths so that tests and programs find it
- [x] **401.6** Measure link time, launch time and size. *One busy Mac, so they are indications: [0018](experiments/0018-our-own-linker/README.md#result).*
- [x] **401.7** Measure how often the library must be rebuilt in real histories. *[4, 4 and 19 times in a year](experiments/0019-shared-work/README.md#how-often-what-others-wrote-changes), and once for each new Rust.*
- [x] **401.8** Check the interaction with the shared cache. *It is part of it.*
- [x] **401.9** Document it as part of the tuned recipe. *Dropped: stock Rust has no setting for it. `chispa test` does it by itself, for its fast answers.*

### WP-402 Linkers that work on a Mac

- [ ] **402.1** Ask the Wild project which macOS pieces they want help with. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*
- [ ] **402.2** Set up a comparison of Apple's linker, LLD, mold and Wild. *mold links for macOS [since 24 December 2026](https://github.com/rui314/mold/releases/tag/v3.1.0), as a beta.*
- [ ] **402.3** Compare the outputs with the image checker, and not only the times
- [ ] **402.4** Contribute debug information for Mach-O. *It is missing: Wild [leaves those sections out](https://github.com/wild-linker/wild/blob/7481fb03ad2b580ef04fe8ae261018a8f324ee85/libwild/src/macho.rs#L849). Somebody [has it assigned](https://github.com/wild-linker/wild/issues/2068), so a person asks first.*
- [ ] **402.5** Contribute what is missing for thread-local variables. *Little: [their core is complete](https://github.com/wild-linker/wild/issues/2071), says who wrote it on 2 October 2026, and lists what is left.*
- [ ] **402.6** Test unwinding, including through system libraries
- [ ] **402.7** Test universal expectations: signature, stack size, minimum system version, privacy settings
- [ ] **402.8** Run the workloads and their tests
- [ ] **402.9** Measure one thread, several, and several links at the same time
- [ ] **402.10** Publish the results and update the tuned recipe

### WP-403 Image checker

- [x] **403.1** Read headers, segments, symbols, relocations and fixups with an existing library where possible
- [x] **403.2** Collect the rules from the loader's source and from the writers of Blaze, Wild and mold. *From the sources of Apple and LLVM. [Blaze's](docs/blaze.md#what-its-mach-o-writer-knows) has been read, and [those of Wild and mold](docs/architecture/image.md#what-other-linkers-know).*
- [x] **403.3** Check order, alignment and permissions of segments
- [x] **403.4** Check branch ranges and extension thunks
- [x] **403.5** Check unwind tables: sorted, complete, pointing at functions
- [x] **403.6** Check the exports, the symbol table groups and the string table
- [x] **403.7** Check the signature page by page
- [x] **403.8** Check the debug map against object files
- [x] **403.9** Compare two images function by function, ignoring addresses
- [x] **403.10** Write broken files for each rule
- [x] **403.11** Fuzz the reader: it must never crash on a bad file
- [ ] **403.12** Offer it to the linker projects. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*

### WP-404 Patch instead of link

- [x] **404.1** Read how rustd and Roc patch Mach-O files today, and what they refuse. *[Here](docs/architecture/image.md#patch-instead-of-link), with Blaze*
- [x] **404.2** Compare with the alternative: fixed layers plus a small library with the changed functions, in a new process. *[Here](docs/architecture/image.md#two-parts-instead). We patch nothing ([D31](docs/decisions.md)).*
- [x] **404.3** Discuss the design with the Wild project before writing code. *Dropped: there is no design to discuss.*
- [x] **404.4** Record, in a full link, where each function went and who refers to it. *Dropped: only a patch needs it.*
- [x] **404.5** Leave spare room next to code, and choose how much with data. *Dropped: only a patch needs it.*
- [x] **404.6** Replace a function that fits in its place. *Dropped: [D31](docs/decisions.md).*
- [x] **404.7** Move a function that does not fit, and redirect its callers. *Dropped: [D31](docs/decisions.md).*
- [x] **404.8** Add new functions, constants and strings. *Dropped: [D31](docs/decisions.md).*
- [x] **404.9** Start from a copy-on-write clone and replace the old file with a rename. *Dropped: nothing is cloned. That a new file takes the place of the old one is [a rule for all that we write](docs/architecture/image.md#rules-for-whoever-writes-one-of-these-files).*
- [x] **404.10** Detect every case that needs a full link. *Dropped: for programs in two parts, [`chispa-link`](crates/chispa-link/src/lib.rs) does it.*
- [x] **404.11** Decide when to do a full link anyway, to clean up. *Never: [nothing wears out](docs/architecture/image.md#two-parts-instead).*
- [x] **404.12** Replay histories, checking each result against a full link. *Of programs in two parts: [1,346, on one Mac](experiments/0024-real-commits/README.md#on-a-mac). None was wrong.*

### WP-405 Unwinding, debugging and signing a patched image

- [x] **405.1** Rebuild the unwind table for the changed range, keeping it sorted. *Dropped: the linker makes the table from nothing each time.*
- [x] **405.2** Handle functions whose unwinding needs the older, larger format. *[`a_panic_finds_the_way_out_of_each_function`](crates/chispa-ld/src/tests.rs) looks at the table, and [panics go through both parts](crates/chispa-link/tests/cargo/boundaries.rs).*
- [x] **405.3** Update the debug map with the path and time of the new objects. *The map is new in each link: [`a_program_says_where_debuggers_find_more`](crates/chispa-ld/src/tests.rs). On a Mac `lldb` and `dsymutil` [find the lines with it](experiments/0018-our-own-linker/README.md#are-they-the-same-programs).*
- [x] **405.4** Give the image a new identifier, and check who depends on the old one. *It comes from the content: [`the_same_files_make_the_same_program`](crates/chispa-ld/src/tests.rs). The program is another file each time, so nobody has the old one.*
- [x] **405.5** Hash again only the pages that changed, and compare with hashing everything. *Dropped: hashing everything [takes milliseconds](docs/architecture/image.md#signature).*
- [x] **405.6** Flush written pages so that the kernel sees what was signed. *There is nothing to flush: a program is [written once, in a new file](crates/chispa-link/src/cut.rs), and never through memory. The test of 405.7 starts each one right after.*
- [x] **405.7** Test launch after launch with the same name. *[`a_new_program_is_never_taken_for_the_one_before`](crates/chispa-link/tests/cargo/ours.rs) does it a thousand times, and [1,171 more were right](experiments/0018-our-own-linker/README.md#are-they-the-same-programs).*
- [ ] **405.8** Test crash reports, and profilers such as `sample` and Instruments. *Nobody has: [developer mode was off](experiments/0018-our-own-linker/README.md#what-this-does-not-show) on the only Mac, and turning it on is for its owner.*
- [x] **405.9** Support the newer encoding of pointers, or force the older one and say so. *Always the older one, and [`fixups.rs`](crates/chispa-ld/src/fixups.rs) says so.*

### WP-406 One test program instead of thirty

- [x] **406.1** Count the test programs of popular projects, and how many are built after one edit. *[34 projects](docs/architecture/image.md#one-test-program-instead-of-thirty).*
- [x] **406.2** Write down what changes when several test files become one: names, features, global state. *[What cannot be hidden](docs/architecture/image.md#one-test-program-instead-of-thirty).*
- [x] **406.3** Generate the single program without touching the project. *Dropped: we do not join them ([D35](docs/decisions.md)).*
- [x] **406.4** Handle helper modules, macros and attributes at the top of each file. *Dropped: we do not join them ([D35](docs/decisions.md)).*
- [x] **406.5** Leave alone the tests that bring their own harness. *Dropped: we do not join them ([D35](docs/decisions.md)).*
- [x] **406.6** Keep the names that people and tools already use. *Dropped: we do not join them ([D35](docs/decisions.md)).*
- [x] **406.7** Compare results with a normal run. *Dropped: we do not join them ([D35](docs/decisions.md)).*
- [x] **406.8** Measure, and decide whether it is worth having. *It is not ([D35](docs/decisions.md)).*
- [x] **406.9** If it is, offer the idea to Cargo. *Dropped: it is not.*

### WP-407 Phase 4 decision

- [ ] **407.1** Measure the workloads again with released tools
- [ ] **407.2** Report the fallback rate and its causes
- [ ] **407.3** Fill in the gates
- [ ] **407.4** Hand over or close every open branch
- [ ] **407.5** Update the tuned recipe
- [ ] **407.6** Record the decision and rewrite the next phase

## Phase 5: Remember

Less repeated work in rustc's front end, together with the people who own it.

**Upstream [has begun without us](docs/roadmap.md#what-upstream-has-begun), so we try what it makes and do not write it.** [Which tasks come first, and which are dropped](docs/roadmap.md#what-happens-to-its-tasks).

### WP-501 Where the front end spends an edit

- [x] **501.1** Profile `check` with no change, to know the fixed cost. *[On Linux](experiments/0016-what-rustc-repeats/#where-the-time-of-check-goes), Cargo takes 29 to 171 ms and starts no rustc.* *[On a Mac](experiments/0021-baselines/README.md#on-a-mac) 60 to 180 ms.*
- [x] **501.2** Profile edits E1 to E9. *[On Linux](experiments/0016-what-rustc-repeats/#where-the-time-of-check-goes), in the three projects.* *[On a Mac](experiments/0016-what-rustc-repeats/#on-a-mac) too.*
- [x] **501.3** Measure starting the process, reading metadata and loading the previous state. *[On Linux](experiments/0016-what-rustc-repeats/#where-the-time-of-check-goes), 12 to 33% of rustc's time in `check`.* *[On a Mac](experiments/0016-what-rustc-repeats/#on-a-mac), 23 to 80%.*
- [x] **501.4** Measure parsing, macro expansion and name resolution, which always cover the whole crate. *[On Linux](experiments/0016-what-rustc-repeats/#where-the-time-of-check-goes), 13 to 50% of rustc's time in `check`.* *[On a Mac](experiments/0016-what-rustc-repeats/#on-a-mac), 7 to 45%.*
- [x] **501.5** Count queries that ran again and gave the same result. *[Here](experiments/0016-what-rustc-repeats/#the-most-that-each-idea-could-save). At least 61 to 90% of those that ran in each edit, and at most 92 to 99%.*
- [x] **501.6** Measure saving the state at the end. *[On Linux](experiments/0016-what-rustc-repeats/#where-the-time-of-check-goes), 4 to 10% of rustc's time in `check`.* *[On a Mac](experiments/0016-what-rustc-repeats/#on-a-mac), 2 to 8%.*
- [x] **501.7** Repeat with one, two and eight threads. *[On Linux, with 4 cores](experiments/0016-what-rustc-repeats/#one-two-and-eight-threads), eight threads are from 19% faster to 9% slower.* *[On a Mac](experiments/0016-what-rustc-repeats/#on-a-mac), with 16, from 26% faster to no faster.*
- [x] **501.8** Estimate the ceiling of each idea in the architecture page. *[In that page](docs/architecture/front-end.md#the-ladder), with what we measured on Linux.*
- [ ] **501.9** Review the conclusions with the compiler team. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*
- [x] **501.10** Measure how long rustc takes to choose which functions to generate and to name them. *[On Linux](experiments/0016-what-rustc-repeats/#choosing-which-functions-to-generate-and-naming-them), 2 to 7% of the work of building the tests, linking included. [On a Mac](experiments/0016-what-rustc-repeats/#on-a-mac) it is 1 to 5%, though it was [a fifth of rustc's time](docs/roadmap.md#what-the-gate-says-so-far) in two edits there.*

### WP-502 Help finish “relink, don't rebuild”

- [x] **502.1** Read the goal, the draft, the discussion and what Ohm did. *[Here](docs/architecture/front-end.md#stop-changes-at-the-crates-edge)*
- [ ] **502.2** Ask the authors what would help most. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*
- [x] **502.3** Build the draft and measure it on the workloads. *Done on Linux on 25 December 2026, with ripgrep and wasm-tools. hexyl does not compile with a rustc that new. We built it from its source, because nobody keeps a build of it. What came out is first for its author, and [a person writes it](CONTRIBUTING.md#when-you-write-to-another-project). Cargo does not know the draft yet, so nobody can measure what it saves, only calculate it.*
- [x] **502.4** Count, in real histories, how many edits leave the interface unchanged. *[A third](experiments/0015-edits-that-stop-at-the-edge/), with our rules, which guess it too.*
- [x] **502.5** Write tests for the dangerous cases: inlining, generics, constants, opaque types. *[Twenty edits](crates/chispa-edge/tests/judge/edits.rs) that look private and that the crate above notices.*
- [ ] **502.6** Run the referee on it
- [ ] **502.7** Help to find funding, with our measurements as the argument
- [ ] **502.8** Implement the parts that the authors hand over. *Only with somebody who reviews it, and the query system is where Rust wants [no code from an assistant](CONTRIBUTING.md#when-you-write-to-another-project).*
- [ ] **502.9** Follow it until it is on nightly
- [x] **502.10** Let [the judge of our guess](crates/chispa-edge/tests/judge/main.rs) try rustc's own hash: it makes edits at random, and rustc says whether the crate above notices. *With `CHISPA_EDGE_THEIRS`, and [the script](crates/chispa-edge/tests/judge/theirs.sh) that makes that rustc.*

### WP-503 A compiler that is already warm

- [ ] **503.1** Read the upstream proposal and offer our measurements. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*
- [x] **503.2** Measure an empty compile, to know the fixed cost of a process. *[On Linux, some 9 ms](experiments/0008-a-compiler-that-waits/), and [on a Mac 32](experiments/0008-a-compiler-that-waits/#on-a-mac).*
- [x] **503.3** Prototype a process that loads the compiler and waits. *[It saves 4 to 5 ms for each compile, on Linux](experiments/0008-a-compiler-that-waits/)*
- [x] **503.4** Prototype one that has also read the metadata of the dependencies. *Dropped: a stock rustc has no place to wait there, and it would save [2 ms more at most](experiments/0008-a-compiler-that-waits/), modelled.*
- [x] **503.5** Study whether copying a process is safe on macOS once it has threads or frameworks. *[It is not](docs/architecture/rustc-state.md#can-a-process-be-copied)*
- [x] **503.6** Measure memory with one, four and eight worktrees. *For each one that waits, [5 MB on Linux and 78 for the first](experiments/0008-a-compiler-that-waits/), and [8 on a Mac](experiments/0008-a-compiler-that-waits/#on-a-mac).*
- [x] **503.7** List global state in rustc that would leak between compiles. *[Here](docs/architecture/rustc-state.md#for-the-whole-process), from its code. Nobody has tried it.*
- [ ] **503.8** Compare results with normal rustc, using the referee. *None of ours waits ([D34](docs/decisions.md)). This is for [the one that upstream has accepted](docs/architecture/front-end.md#a-process-that-stays), when there is one to try.*
- [x] **503.9** Write the conclusion for each step of the ladder *For [one that starts before, and one that has read the metadata](experiments/0008-a-compiler-that-waits/#what-we-conclude), and for [one that stays](docs/architecture/front-end.md#a-process-that-stays).*
- [x] **503.10** Try our edits and the referee on [the experiment that writes only what changed](docs/architecture/front-end.md#load-and-save-less), which wants the same without a process that stays. *Done on Linux on 24 December 2026: the edits of ripgrep, some more in helix, another worktree that begins from what the first one remembers, and the referee. What came out is first for its author, and [a person writes it](CONTRIBUTING.md#when-you-write-to-another-project). A Mac is missing, because its compiler is only there for Linux.*

### WP-504 Remember what macros produced

- [x] **504.1** Try the upstream option, and measure its gain and its mistakes. *Done on Linux on 25 December 2026. [We recommend it to nobody](docs/architecture/front-end.md#macros). What came out about rustc is first for its authors, and [a person writes it](CONTRIBUTING.md#when-you-write-to-another-project).*
- [x] **504.2** Classify the macros of the workloads: pure, reads files, reads variables, uses the network, random. *[Those and other popular ones](experiments/0023-what-macros-read/results/table.md), but for the three of wasmtime. All those of the workloads are pure, except `wit-bindgen`, which lists a folder.*
- [x] **504.3** Run macros in a separate process that can be observed. *Dropped: we [observe them inside of rustc](docs/architecture/untrusted-code.md#watching-what-a-compile-reads).*
- [x] **504.4** Define the key: the macro, its input, and what it read. *[Here](docs/architecture/front-end.md#what-a-key-needs)*
- [x] **504.5** Treat positions apart from content, so that a moved line does not invalidate. *Dropped: [the key](docs/architecture/front-end.md#what-a-key-needs) says how, and upstream [is trying it](https://github.com/rust-lang/rust/pull/167948).*
- [x] **504.6** Compare each cached expansion with a fresh one in shadow mode. *Dropped: [we write no such cache](docs/roadmap.md#what-upstream-has-begun).*
- [x] **504.7** Measure the gain on edits in macro-heavy crates. *Dropped: with rustc's own cache it is 504.1, and [we write none](docs/roadmap.md#what-upstream-has-begun).*
- [ ] **504.8** Help to stabilise declared inputs for macros, with our list as evidence. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*

### WP-505 What keeps rustc from staying alive

- [x] **505.1** Read how a session is created and destroyed. *[Here](docs/architecture/rustc-state.md#from-the-beginning-to-the-end)*
- [x] **505.2** List global tables: symbols, positions, macro contexts. *[Here](docs/architecture/rustc-state.md#for-one-compile)*
- [x] **505.3** List arenas and what points into them. *[Here](docs/architecture/rustc-state.md#for-one-compile)*
- [x] **505.4** List intermediate results that are consumed and cannot be asked for again. *[Here](docs/architecture/rustc-state.md#what-can-be-asked-for-only-once)*
- [x] **505.5** Study what a snapshot with small changes on top would need. *[Here](docs/architecture/rustc-state.md#a-snapshot-and-small-changes-on-top)*
- [x] **505.6** Study cancelling a compile halfway without leaving broken state. *[Here](docs/architecture/rustc-state.md#stopping-halfway)*
- [x] **505.7** Learn from the systems that did it: rust-analyzer, Roslyn, Kotlin, gopls. *[Here](docs/architecture/front-end.md#what-others-learned)*
- [ ] **505.8** Discuss it with the compiler team. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*
- [ ] **505.9** Publish the map and the three first changes. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*

### WP-506 One brain for the editor and the build

- [x] **506.1** Measure memory and processor use of rust-analyzer per worktree. *[Experiment 0006](experiments/0006-rust-analyzer-in-each-worktree/README.md), on Linux*
- [x] **506.2** Measure how often it runs `cargo check` and what that repeats. *[Once when it starts and once for each time that you save](experiments/0006-rust-analyzer-in-each-worktree/README.md#result)*
- [x] **506.3** Make the checks it launches go through the shared cache, and measure. *[On Linux](experiments/0006-rust-analyzer-in-each-worktree/README.md#result)*
- [x] **506.4** Study one rust-analyzer for several worktrees, as rustd does. *[Two people are at it](docs/architecture/front-end.md#one-brain)*
- [x] **506.5** Read the plan for shared libraries between both projects. *[Here](docs/architecture/front-end.md#one-brain)*
- [x] **506.6** Give agents diagnostics without a second build. *[The same question as the editor](docs/supported.md#rust-analyzer), and Cargo says them again*
- [ ] **506.7** Choose one improvement with the maintainers, and deliver it. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*

### WP-507 Phase 5 decision

- [ ] **507.1** Measure the workloads again with released tools
- [ ] **507.2** Fill in the gates
- [ ] **507.3** Ask the compiler team what was useful. *[A person writes it](CONTRIBUTING.md#when-you-write-to-another-project), from our notes.*
- [ ] **507.4** Hand over or close every open branch
- [ ] **507.5** Record the decision and rewrite the plan

## Phase 6: Research

The rest of the chip. Nothing waits for this. [What became of each package](docs/roadmap.md#phase-6-research).

### WP-601 When does an accelerator pay?

- [x] **601.1** Measure the round trip of an empty command, warm and after two seconds idle. *Dropped: [no verdict depends on it](docs/roadmap.md#phase-6-research).*
- [x] **601.2** Measure hashing on the GPU and on all cores, from 64 KB to 256 MB. *Dropped: [no verdict depends on it](docs/roadmap.md#phase-6-research).*
- [x] **601.3** Measure the size of what each stage of a build really processes. *Dropped: it is 602.1 and 602.2.*
- [x] **601.4** Apply the rule to lexing, hashing, linking and signing. *[Here](docs/architecture/accelerators.md#the-rule), with the figures of others. Signing is hashing.*
- [x] **601.5** Say what would have to change for the verdict to change. *[Here](docs/architecture/accelerators.md#what-would-change-our-mind)*
- [x] **601.6** Publish the page and the calculator. *[The page](docs/architecture/accelerators.md) is there. Nobody needs the calculator, because the answer is no with any Mac.*

### WP-602 Flat data and vector instructions

- [x] **602.1** List the parts of a build that read or hash many bytes. *[Here](experiments/0016-what-rustc-repeats/#what-reads-or-hashes-many-bytes)*
- [x] **602.2** Measure the share of each one in the workloads. *[On Linux](experiments/0016-what-rustc-repeats/#what-reads-or-hashes-many-bytes)*
- [x] **602.3** Check which already use vector instructions. *[Here](experiments/0016-what-rustc-repeats/#what-reads-or-hashes-many-bytes): copying, comparing and looking for bytes do. Hashing answers does not.*
- [x] **602.4** Prototype the most promising one. *Dropped: [none takes 1% of an edit](experiments/0016-what-rustc-repeats/#what-reads-or-hashes-many-bytes).*
- [x] **602.5** Measure its effect on a whole build. *Dropped: [none takes 1% of an edit](experiments/0016-what-rustc-repeats/#what-reads-or-hashes-many-bytes).*
- [x] **602.6** Offer it upstream if it passes the threshold. *Dropped: [none takes 1% of an edit](experiments/0016-what-rustc-repeats/#what-reads-or-hashes-many-bytes).*

### WP-603 Predict what a compile will need

- [x] **603.1** Record memory and time per compile with the shared cache. *The time is in its journal, and [the last peaks](crates/chispa-permits/src/peaks.rs) are kept for each kind of work.*
- [x] **603.2** Try the simplest rules: last value, maximum, high percentile. *[By arithmetic](docs/architecture/sharing.md#threads), with what rustc's benchmarks publish. To remember the most that something ever took never falls short there. But an edit would ask for 1.6 times what it takes, and not for 1.3, and what went wrong once would count for ever.*
- [x] **603.3** Try a small model with crate size, dependencies and options. *Dropped: a better guess would start nothing earlier. The options that matter tell one kind of work from another.*
- [x] **603.4** Simulate schedules with each predictor. *Dropped: on a Mac with 16 GB, 82 of those 84 kinds of work take less than a core's share, and start at the same moment with any of them.*
- [x] **603.5** Measure the damage of wrong predictions. *Dropped: we know how large they are, and 102.5 measures the memory of the whole machine.*
- [x] **603.6** Offer the best one upstream. *Dropped: there is none to offer.*

## Always on

Work that never belongs to one phase.

### WP-901 Threat model and security tests

- [ ] **901.1** Review the threat model with somebody outside the project
- [x] **901.2** Test that another user of the Mac cannot read what Chispa stores
- [x] **901.3** Test whether a worktree under review can publish to the shared cache, and say so clearly if it can. *A build does not since there is `chispa review`. Code that looks for the cache can, and [the documents say so](docs/architecture/untrusted-code.md#worktrees-under-review).*
- [x] **901.4** Test that a damaged artifact is detected before use in the shared cache
- [x] **901.5** Test that a stored verdict cannot be forged or moved to another snapshot unnoticed
- [x] **901.6** Test that secrets in the environment never reach a stored verdict, a log or a report
- [x] **901.7** Fuzz everything that reads data from outside: stored verdicts, answers of engines, what is in the store and next to the programs, and what Cargo, rustc and Git say. *Each reader has a test with [damaged files](crates/chispa-vandal/src/lib.rs)*
- [x] **901.8** Try to escape the build-script sandbox: files, network, child processes, the shared store *Only [our prototype](experiments/0025-scripts-in-a-sandbox/README.md#can-a-script-get-out) is there. Of nineteen ways four got out, and three rules more shut them.*
- [x] **901.9** Test symbolic links, hard links and path tricks inside a worktree. *[What happens with each one](docs/architecture/untrusted-code.md#links-and-odd-names-in-a-worktree)*
- [x] **901.10** Write the procedure for a security release. *[From the report to the version that everybody has](docs/releasing.md#a-release-for-security). Nobody has followed it yet.*
- [ ] **901.11** Turn on private reporting, secret scanning and dependency alerts in the repository. *Only the alerts are missing.*
- [ ] **901.12** Repeat the review before every release that changes a boundary

### WP-902 Compatibility and upstream drift

- [x] **902.1** Define what *supported* means for rustc, Cargo, macOS, Xcode and chips. *[The definition and the table](docs/supported.md). A test compares its numbers with the code.*
- [x] **902.2** Run the smoke suite on the current stable, beta and nightly every week. *[On Linux](.github/workflows/weekly.yml). On a Mac only [before a version](docs/releasing.md#what-only-a-mac-can-say).*
- [ ] **902.3** Run it when a new Xcode or macOS version appears
- [x] **902.4** Detect unknown compiler versions at run time and bypass. *Then each part [does without what it knows by heart](docs/rfcs/0000-command-line.md#with-a-rust-that-we-do-not-know), and `chispa doctor` says it.*
- [x] **902.5** Pin the version of each engine and cache, and test a new one before recommending it. *[The script that brings the engines](scripts/engine.sh) has the release and the checksum of each. [A job](.github/workflows/engines.yml) tries those and the newest ones, and [a test](crates/chispa/tests/supported.rs) compares [what we say of them](docs/engines.md#what-we-have-tried) with the script. Of the caches of others we have only run sccache, in [one release](crates/chispa-referee/README.md#in-what-others-have-published), and we recommend none.*
- [x] **902.6** Track changes to Cargo's build directory layout, which is not a stable interface. *[A script shows them](docs/new-rust.md) for each new version, with all else that we count on, and [a test](crates/chispa-engine/tests/layout.rs) says what is new and what is gone.*
- [x] **902.7** Publish the table, with the date of each check. *[The table](docs/supported.md#versions-of-rust) has them for Rust, and a test compares them with what we wrote down that day.*
- [x] **902.8** Test the most used Cargo tools: nextest, clippy, Miri, rust-analyzer, cross-compiling to iOS. *[On Linux](docs/supported.md#tools-that-call-cargo), where only `check` can be tried for iOS*
- [x] **902.9** Write the deprecation policy for old toolchains. *[It is here](docs/supported.md#when-we-leave-an-old-version). Nobody has used it yet.*

### WP-903 Continuous tracking of speed and correctness

- [ ] **903.1** Find a dedicated Apple silicon machine, and document how it is kept quiet
- [ ] **903.2** Run a short suite on every merge and the full one every night. *Every change [is counted](docs/benchmark-protocol.md#counting-instead-of-timing). [What runs every night](docs/benchmark-protocol.md#every-night) has been tried by hand, but the workflow has not run yet.*
- [ ] **903.3** Store results in a format that outlives the dashboard. *Lines of JSON, in the branch `nights`. No night has written any there yet.*
- [ ] **903.4** Detect change points instead of comparing with yesterday. *Written, with tests that make up the noise. There are no real nights yet.*
- [ ] **903.5** Alert with the suspicious range of commits. *Written: the workflow fails, and its summary has a link to them. It has not run yet.*
- [ ] **903.6** Track wrong results, store size and memory along with time. *[Written](docs/benchmark-protocol.md#every-night), and it worked by hand. The workflow has not run yet.*
- [ ] **903.7** Track upstream too: what stable and nightly gained on their own. *Written: they answer the same questions, with plain Cargo. It worked by hand, and the workflow has not run yet.*
- [ ] **903.8** Publish the dashboard
- [ ] **903.9** Review thresholds every quarter

### WP-904 Community and onboarding

- [ ] **904.1** Turn on Discussions, with a welcome post that says what the project is and is not. *They are on, without the post.*
- [ ] **904.2** Keep at least five issues labelled *good first issue* that really are
- [ ] **904.3** Watch one newcomer set up the project and fix whatever stopped them
- [x] **904.4** Write a guided tour of the architecture with a worked example. *[The map](docs/architecture/README.md), and [one edit, followed through the code](docs/architecture/tour.md)*
- [x] **904.5** Write how to profile a slow build and send us the result. *[Here](docs/slow-builds.md)*
- [ ] **904.6** Triage new issues every week: label, size, next step or close with a reason
- [ ] **904.7** Free claimed packages that have been silent for 14 days
- [ ] **904.8** Write a short progress note every month, including what went wrong
- [ ] **904.9** Invite the first area leads
- [ ] **904.10** Review this plan every quarter and delete what stopped making sense
- [ ] **904.11** Translate the entry documents if there is demand and somebody to maintain them
- [ ] **904.12** Present the results, good or bad, where Rust compiler people will see them

### WP-905 Releases and versions

- [x] **905.1** Write the versioning policy: program, protocol, engine interface and stored verdicts. *[What a version promises](docs/versions.md)*
- [ ] **905.2** Automate builds for Apple silicon in CI. *[GitHub builds them](.github/workflows/release.yml) when a maintainer asks. It can start for the first time once it is in `main`.*
- [ ] **905.3** Sign and notarise the binaries. *[`release.sh`](scripts/release.sh) does it, and it has not seen a real certificate yet.*
- [ ] **905.4** Publish hashes and build provenance. *`release.sh` publishes the hash, and GitHub says [where the program comes from](docs/releasing.md#what-anybody-can-check). Nothing is published yet.*
- [x] **905.5** Test upgrade and downgrade while somebody confirms behind. *[The tests](crates/chispa/tests/versions.rs) play the other version, because there is only one yet. When there are two, they should run both.*
- [x] **905.6** Keep a changelog written for users. *[This one](CHANGELOG.md). Nothing has been released yet.*
- [x] **905.7** Write the rollback procedure and rehearse it once. *[The steps](docs/versions.md#going-back-to-an-older-version), and a test that follows them. With the first two versions, somebody should do it by hand.*
- [ ] **905.8** Decide where it is distributed: GitHub, Homebrew, crates.io. *On GitHub, and [not on crates.io](docs/versions.md#what-stays-as-it-is). There is [a formula for Homebrew](packaging/homebrew/chispa.rb), and nobody has put it anywhere.*
- [x] **905.9** Define a release checklist with the correctness gates. *[The steps](docs/releasing.md#who-does-what). `release.sh` goes on when all the tests have passed on Linux, when [a Mac](docs/releasing.md#what-only-a-mac-can-say) has found nothing either, and when seven nights of hunting have found nothing.*
- [x] **905.10** Let a signed program put its next version in its own place. *[How, and whom it believes](docs/rfcs/0000-updates.md). Somebody should try it with the first two releases.*

### WP-906 Evidence upkeep

- [ ] **906.1** Check external links every month and archive the important ones. *The first time was on 24 and 25 December 2026: all of them answered, and those that need a copy have one. [How to do it again](docs/upstream.md#once-a-month).*
- [x] **906.2** Search for figures without a label and fix them. *Dropped: done by hand on 24 December 2026, and a script that looks for new ones does not pay. We tried one on 25 December that wants a label in each section with a time, a size or a share: it named 35 sections outside of the experiments, and two had a figure without one. The others have it at the top of the page or in a link, or have limits and settings, which need none. It also misses a new figure next to one that has its label. Whoever reviews a patch looks at that.*
- [ ] **906.3** Update each estimate when a measurement replaces it
- [x] **906.4** Keep a list of our wrong predictions and why they were wrong. *[Here](docs/evidence.md#what-we-have-got-wrong-since-then), after [those of the first draft](docs/evidence.md#what-the-first-draft-got-wrong). Whoever finds another one adds it.*
- [ ] **906.5** Re-read the sources of the ten most important claims every quarter
- [ ] **906.6** Update the presentation when a headline figure changes
