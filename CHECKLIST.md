# Checklist

Everything there is to do, in small steps. For what each package is for, when it is finished and how to take it, read [DELEGATION.md](DELEGATION.md).

## How to use it

- A task is about a day of somebody's attention or less. If it turns out bigger, split it in the pull request.
- Tick a box in the same pull request that finishes the task: `- [x]`. If something is missing it stays open, with a word about what.
- Numbers never change. A task that stops making sense is ticked and marked *dropped*, with the reason.
- New tasks go at the end of their package, with the next number.
- Later phases are a best guess. Each phase ends by [rewriting the next one](docs/roadmap.md) with what was learned.

`python3 scripts/check_docs.py --list-ready` counts the tasks and says which packages can start now.

## Summary

| Phase | What for | Packages |
|---|---|---|
| [Phase 0: Measure](#phase-0-measure) | Know where the time goes and what already exists, before writing anything big. | 12 |
| [Phase 1: Share](#phase-1-share) | Several agents on one Mac without fighting: a shared cache, proof that it is right, and what it still lacks. | 7 |
| [Phase 2: Answer fast, confirm behind](#phase-2-answer-fast-confirm-behind) | The heart of the project: a provisional answer from a fast engine, confirmed by stock rustc. | 12 |
| [Phase 3: Generate](#phase-3-generate) | Generate code faster, by helping Cranelift and TPDE on Apple silicon. | 9 |
| [Phase 4: Patch](#phase-4-patch) | Link less, link faster, then patch the program instead of building it again. | 7 |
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
- [ ] **001.7** Add a job for `cargo fmt --check`, `cargo clippy -D warnings` and `cargo test` on Linux. *It runs, and it has not been green yet.*
- [ ] **001.8** Add the same job on an Apple silicon runner. *It runs, and it has not been green yet.*
- [x] **001.9** Add `cargo deny` for licences and advisories, with the allowed licences listed
- [ ] **001.10** Protect `main`: pull requests only, green checks required, no force pushes
- [x] **001.11** Document the development setup in `CONTRIBUTING.md`: tools, versions, first command
- [ ] **001.12** Check the whole path as an outsider: fork, change a line, open a pull request, see it go green

### WP-002 Workloads and edits, pinned

- [ ] **002.1** Write the selection criteria: size, number of dependencies, use of macros, native code, licence
- [ ] **002.2** Choose the small workload and pin commit, lockfile and features
- [ ] **002.3** Choose the medium workload and pin it
- [ ] **002.4** Choose the large workload and pin it
- [ ] **002.5** Add the primary benchmarks of `rustc-perf` that match our edits, for comparison with upstream
- [ ] **002.6** Record for each one: lines of own code, crates, build scripts, procedural macros, native libraries
- [ ] **002.7** Write patches E1 to E4 for every workload
- [ ] **002.8** Write patches E5 to E8 for every workload
- [ ] **002.9** Write patches E9 to E12 for every workload
- [ ] **002.10** Write a script that fetches sources and dependencies once, so that benchmarks run offline
- [ ] **002.11** Add a check that every patch still applies
- [ ] **002.12** Describe how somebody adds a private workload without publishing its name

### WP-003 Benchmark harness

- [x] **003.1** Define the scenario file: workload, edit, mode, setups, number of blocks
- [x] **003.2** Capture the environment header, and prove with a test that no serial number, user name or home path gets in
- [x] **003.3** Record the linker and its version, the SDK and the oldest macOS supported, and mark results made with a linker that is not Apple's
- [x] **003.4** Refuse to start when the load average, low power mode or battery make results meaningless; add `--noisy`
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
- [ ] **003.20** Measure and document the harness's own overhead. *Each run measures it. There is no figure yet from a quiet machine.*

### WP-004 Tuned stock recipe

- [ ] **004.1** Measure debug information levels: full, line tables only, none
- [ ] **004.2** Measure the linkers that work on arm64 macOS, with their versions
- [ ] **004.3** Measure the parallel front end at 1, 2, 4 and 8 threads
- [ ] **004.4** Measure Cranelift for development builds, with aborting panics in tests
- [ ] **004.5** Measure the effect of exempting the terminal under *Developer Tools*
- [ ] **004.6** Measure an optimised `build-override` for macro-heavy projects
- [ ] **004.7** Measure separating the build directory from the target directory
- [ ] **004.8** Measure the shared caches on fresh worktrees, and list what each one refuses to cache
- [ ] **004.9** Measure stripping unused features and duplicate dependency versions
- [ ] **004.10** Try combinations, because the effects do not add up
- [ ] **004.11** Write the recipe as copy-and-paste configuration with a rollback
- [ ] **004.12** Publish it, and offer the findings to the Cargo build performance guide

### WP-005 Floors of the operating system

- [ ] **005.1** Start and exit a trivial process
- [ ] **005.2** First and second launch of a freshly linked binary, with and without the *Developer Tools* exemption
- [ ] **005.3** Start rustc and exit, directly and through the rustup proxy
- [ ] **005.4** Compile an empty library to metadata, and to object code
- [ ] **005.5** Compile and link the smallest program
- [ ] **005.6** Run the linker alone on small, medium and large inputs
- [ ] **005.7** Hash with SHA-256 and with BLAKE3, one thread and several, on small and large buffers
- [ ] **005.8** Clone a file, clone a tree file by file, and copy the same bytes
- [ ] **005.9** Publish a small file with no sync, `fsync`, a write barrier and a full flush
- [ ] **005.10** Round trip over a Unix socket, idle and under load
- [ ] **005.11** Time from saving a file to the file event arriving, with several watchers
- [ ] **005.12** Load an extra dynamic library into a running process and call it
- [ ] **005.13** Submit an empty GPU command and wait for it
- [ ] **005.14** No-op `cargo build` on each workload, split into Cargo's own phases
- [ ] **005.15** Write the conclusions: which floors are fixed, which can be avoided and how

### WP-006 Baselines of the public workloads

- [ ] **006.1** Run cold, no-op and release modes for all workloads
- [ ] **006.2** Run edits E1 to E12 for all workloads
- [ ] **006.3** Break small edits down with Cargo timings and rustc self-profiling
- [ ] **006.4** Separate Cargo's own time from rustc's and the linker's
- [ ] **006.5** Separate building the tests from running them, because no compiler helps with the second
- [ ] **006.6** Measure the peak footprint of the largest rustc and the largest link
- [ ] **006.7** Measure 1, 2, 4 and 8 concurrent clients on separate worktrees
- [ ] **006.8** Measure a fresh worktree with a warm registry and an empty target directory
- [ ] **006.9** Find the critical path of a cold build and what limits it
- [ ] **006.10** Compare our estimates with the results and explain the gaps
- [ ] **006.11** Publish the report and the raw data
- [ ] **006.12** Repeat the headline numbers on a second Apple chip

### WP-007 How much work do worktrees share?

- [ ] **007.1** Write a `RUSTC_WRAPPER` that records arguments, inputs, outputs and CPU time without changing anything
- [ ] **007.2** Record builds of the same commit in several worktrees
- [ ] **007.3** Record builds of worktrees that differ by one real pull request
- [ ] **007.4** Record builds of worktrees that differ by a week of history
- [ ] **007.5** Compute the shareable fraction by CPU time under three keys: as they come, path-neutral, ideal
- [ ] **007.6** List every reason two equal compiles got different keys, with its weight
- [ ] **007.7** Repeat experiment 0001 on crates with native code, assembly and unusual build scripts
- [ ] **007.8** List the registry crates whose macros or build scripts read undeclared inputs
- [ ] **007.9** Estimate the store size after a week of work on each workload
- [ ] **007.10** Write the conclusion, with the overhead per compile at which sharing stops paying

### WP-008 Traces of real agent sessions

- [ ] **008.1** Look at the sessions that Ohm replays in its benchmark, and reuse their format if it fits
- [x] **008.2** Define the trace format: time, client, kind of edit, size, crate index, command, result
- [ ] **008.3** Write the recorder as a wrapper, with an obvious on and off switch
- [ ] **008.4** Write the redaction step and its tests
- [ ] **008.5** Record people working alone
- [ ] **008.6** Record several agents working in parallel
- [ ] **008.7** Measure how many builds are superseded before they finish
- [ ] **008.8** Measure how often agents build things nobody changed
- [ ] **008.9** Map each recorded edit to one of E1 to E12
- [ ] **008.10** Replay a trace on a public workload and check the rhythm
- [ ] **008.11** Publish the traces with a data sheet: how, when, what is missing

### WP-009 Upstream map

- [ ] **009.1** Turn the current notes into one table: effort, status, date, link, owner, relation to us
- [ ] **009.2** Read the discussion on Cargo's user-wide cache and write down what it already decided
- [ ] **009.3** Read the results of the Cranelift daemon experiment and why it did not pay off
- [ ] **009.4** Read the state of the parallel front end and its open problems
- [ ] **009.5** Read the state of the interface-hash work (relink, don't rebuild)
- [ ] **009.6** Ask the Cargo team what it plans for several builds on one machine
- [ ] **009.7** Ask the compiler performance group, and the authors of the fast compilers and caches, what they would want from an outside project
- [ ] **009.8** List five changes we could offer upstream now, smallest first
- [ ] **009.9** Review the page every month and record what changed

### WP-010 Phase 0 report and decision

- [ ] **010.1** Fill in the gate table with measured values
- [ ] **010.2** Recalculate what sharing and fast answers can save, with the measured shares
- [ ] **010.3** Compare what the tuned recipe achieves alone with what each later phase could add
- [ ] **010.4** List the assumptions that turned out wrong
- [ ] **010.5** Propose go, change or stop, with the reason
- [ ] **010.6** Open it for comments and answer every one
- [ ] **010.7** Record the decision and update the roadmap
- [ ] **010.8** Rewrite the Phase 1 packages with what was learned

### WP-011 First look at the fast compilers

- [ ] **011.1** Read what each project says it cannot do yet, and start from there
- [ ] **011.2** Read the independent benchmark that already exists, and reuse its method where it fits
- [ ] **011.3** Choose twenty popular crates with good tests, small and large
- [ ] **011.4** Build and test each one with stock Rust, as the reference
- [ ] **011.5** Do the same with Ohm and with Forge, which keep rustc's front end. Take a version of Forge later than 0.2.3, which can generate wrong code on Apple silicon
- [ ] **011.6** Do the same with rustc and Cranelift
- [ ] **011.7** Do the same with Blaze
- [ ] **011.8** Decide whether rustd deserves the time, since nobody seems to maintain it
- [ ] **011.9** Build twice with nothing changed, and list what each engine rebuilds anyway
- [ ] **011.10** Apply edits E1 to E9 and measure the time to a verdict
- [ ] **011.11** Feed each engine the programs that rustc's own tests expect to be refused, and count the ones it accepts
- [ ] **011.12** Record memory and disk used, with one worktree and with four
- [ ] **011.13** Classify every difference: too permissive, too strict, wrong behaviour, not supported
- [ ] **011.14** Report wrong results to their authors
- [ ] **011.15** Publish the report with the date and versions in the title

### WP-012 What we reuse from Blaze and others

- [ ] **012.1** Check the reuse table against the current code of each project
- [ ] **012.2** Introduce the project to the authors of Blaze and ask what they would rather keep stable
- [ ] **012.3** Ask the authors of kache and Wild the same
- [x] **012.4** Write the rule for copied code: where it lives, its notice, its origin and its version. *[Here](docs/blaze.md#how-we-reuse)*
- [ ] **012.5** Try the build-script report of Blaze on the workloads, as a list of what scripts read
- [ ] **012.6** Extract the sandbox profile for tests and scripts, and document what it allows
- [ ] **012.7** Take the method of its comparison tools: programs that must be refused, seeded edits, reduction with two judges
- [ ] **012.8** Take its rule for skipping tests, and write down when it is valid
- [ ] **012.9** Study its Mach-O writer as a reference for the image checker
- [ ] **012.10** List what we decided not to reuse, and why
- [ ] **012.11** Review the table every quarter

## Phase 1: Share

Several agents on one Mac without fighting: a shared cache, proof that it is right, and what it still lacks.

### WP-101 A shared cache

- [ ] **101.1** Turn the requirements of the sharing layer into a list of yes-or-no checks
- [ ] **101.2** Check kache against the list
- [ ] **101.3** Check mbx against the list
- [ ] **101.4** Check sccache against the list
- [ ] **101.5** Check Ohm against the list, and whether its sharing works together with kache or replaces it
- [ ] **101.6** Check Corgi and Mitts, which replace Cargo for building, and trucker and crateshare, which carry the incremental state to a new worktree
- [ ] **101.7** Check what Cargo's own shared storage does today and what its design plans
- [ ] **101.8** Note licence, activity, number of maintainers and what happens if the project stops
- [ ] **101.9** Send each project our findings and correct what we got wrong
- [ ] **101.10** Write the setup guide for several agents on one Mac. *The [README](README.md#with-coding-agents) has the short version.*
- [x] **101.11** Write the exit guide: how to remove it and be sure nothing is left
- [x] **101.12** Record the choice, and the conditions that would reverse it
- [x] **101.13** Write the store: private, with every file whole or absent and checked before it is used, and with a limit
- [x] **101.14** Write what takes the place of rustc: the same results in every worktree, and one compile for all who want the same
- [x] **101.15** Start the first edit in a new worktree from what rustc remembers in another one
- [x] **101.21** For a fast answer, compile only the crate that was edited, and link without rustc, also in a worktree where nobody has built anything
- [x] **101.16** Keep the worktrees under review apart from the others
- [ ] **101.17** Share programs, macros and build scripts on Linux too. *With Cargo older than 1.100 they are shared on Macs.*
- [ ] **101.18** Try it on large public projects
- [x] **101.19** Compile again some of what a confirmation takes from the cache, chosen at random, and compare. *One in a hundred. [What it does not check](docs/architecture/correctness.md#shadow-checks)*
- [x] **101.20** Test that removing it leaves nothing behind. *[The test](crates/chispa/tests/leaving.rs) runs what the README says, also while something works behind. On a Mac, and with the program in a directory of its own instead of the one of `cargo install`.*

### WP-102 Benchmark with several agents at once

- [ ] **102.1** Study the benchmarks that Ohm and Vango publish, and take from them what fits
- [ ] **102.2** Write the scenario: worktrees, edits from traces, think time, duration
- [ ] **102.3** Add each tool to the harness as a setup
- [ ] **102.4** Run closed-loop and open-loop load at 1, 2, 4 and 8 clients
- [ ] **102.5** Record peak footprint, compressor and swap for the whole machine
- [ ] **102.6** Record how long each request waits and why
- [ ] **102.7** Compare every result with a clean build and count wrong ones
- [ ] **102.8** Measure fresh worktrees: time and disk for each extra one
- [ ] **102.9** Measure the first and the second edit in a new worktree apart from the rest: some caches make the first one slower
- [ ] **102.10** Measure what happens when one client starts a huge link
- [ ] **102.11** Measure recovery after killing clients, and whoever confirms behind
- [ ] **102.12** Have the maintainers review the setups
- [ ] **102.13** Publish data, method and conclusions

### WP-103 Observed inputs on macOS

- [x] **103.1** Write a fixture of misbehaving macros and build scripts, one per kind of hidden input. *They are in [`macros.rs`](crates/chispa-cache/tests/cargo/macros.rs), [`scripts.rs`](crates/chispa-cache/tests/cargo/scripts.rs) and [`hidden.rs`](crates/chispa-cache/tests/cargo/scripts/hidden.rs), with the kinds that we do not notice.*
- [ ] **103.2** Study how Blaze does it: the sandbox, the small library it inserts, and its kinds of read (file, state, listing, absent)
- [ ] **103.3** Study how Corgi does it with stock rustc: which reads it grants, which projects it breaks, and what they had to declare
- [x] **103.4** Prototype interposing the file and environment functions of libc in rustc
- [x] **103.5** Record successful reads, failed lookups and directory listings
- [x] **103.6** Record environment reads made by macros, which never appear in dep-info
- [ ] **103.7** Follow child processes, and list which ones cannot be followed. *What a macro makes after it starts a program is not shared. For build scripts there is [a list](docs/architecture/sharing.md#what-build-scripts-do), made from what the scripts of 60 packages do.*
- [ ] **103.8** Compare what was observed with what dep-info says, on real projects
- [ ] **103.9** Publish the list of popular crates that read undeclared inputs
- [ ] **103.10** Measure the overhead per compile
- [ ] **103.11** Prototype denying undeclared reads to build scripts with a sandbox profile
- [x] **103.12** Decide what to do when something cannot be observed: do not share, or share only in the same worktree
- [ ] **103.13** Write the proposal and discuss it with the cache projects
- [ ] **103.14** Offer the finding upstream as an argument for declared macro inputs

### WP-104 The referee

- [x] **104.1** Define the interface to a system under test: build, test, clean, version
- [ ] **104.2** Read the comparison tools inside Blaze, and take over what is not tied to its compiler
- [x] **104.3** Implement the edit operators, including the ones that shadow a file or change only an undeclared input
- [x] **104.4** Generate sequences at random and from Git history
- [ ] **104.5** Compare at levels L1, L2 and L3, choosing the strictest that applies. *By behaviour, and by bytes where they mean something. Not symbol by symbol.*
- [x] **104.6** Compare diagnostics and exit codes, not only artifacts. Diagnostics as a set: the parallel front end may change their order
- [x] **104.7** Shrink failing sequences automatically
- [x] **104.8** Inject faults: kill, full disk, flipped bits, simultaneous builds
- [ ] **104.9** Reproduce known bugs from the evidence page to validate the referee
- [x] **104.10** Run it against stock incremental rustc as a control
- [x] **104.11** Run it against our shared cache. *It finds [four differences, all of them in the bytes and all known](crates/chispa-referee/README.md#what).*
- [ ] **104.12** Automate nightly runs in CI. *[It is written](.github/workflows/referee.yml), and it has not run yet.*
- [x] **104.13** Write how to add a new system to the referee
- [ ] **104.14** Put the wrong results that a reviewer found by hand back into our cache, one at a time, and measure how long the referee takes to find each. *It finds nine of the ten with one step each, and [the table](crates/chispa-referee/README.md#what-it-finds-and-how-fast) says why it cannot find the other one. How long a hunt takes to get there by chance is not measured for all of them yet.*

### WP-105 One pool of threads for the whole Mac

- [ ] **105.1** Count runnable threads with several agents today, as evidence that the problem exists
- [ ] **105.2** Study the existing shared jobservers and why each one is limited. Corgi and Mitts have one for their own processes
- [ ] **105.3** Try `mbx reserve` around test programs, simulators and other languages, and note what it does not cover
- [ ] **105.4** Find out which programs a build starts without going through Cargo, and bring them in. *Test programs and documentation tests ask for no permit, [on purpose](docs/architecture/sharing.md#why-tests-do-not-ask). Nobody has looked yet at what build scripts run.*
- [x] **105.5** Test that Cargo and rustc behave with an inherited named-pipe jobserver on macOS. *It [is not safe](docs/architecture/sharing.md#threads).*
- [x] **105.6** Give each client its own channel, so that its tokens can be written off when it dies
- [x] **105.7** Reserve a minimum per client so that nobody starves
- [x] **105.8** Favour the client a person is waiting for
- [ ] **105.9** Check interaction with the parallel front end of rustc
- [ ] **105.10** Check native build scripts that call `make` or `cmake`
- [ ] **105.11** Measure one, four and eight clients with and without it
- [x] **105.12** Propose it to the recommended cache instead of shipping a separate daemon. *Dropped: it is part of our own cache, and there is no daemon ([D21 and D22](docs/decisions.md)).*

### WP-106 First launch without the queue

- [ ] **106.1** Repeat the published measurement on another Mac, with its own script
- [ ] **106.2** Measure first launches in parallel, with and without the exemption
- [x] **106.3** Find how a process can tell whether it is exempt
- [ ] **106.4** Find which parent processes pass the exemption on: terminals, `tmux`, editors, agents, launchd
- [ ] **106.5** Find out why an agent started by a background service was not exempt in the published report
- [ ] **106.6** Measure whether copying or cloning a scanned binary triggers a new scan
- [x] **106.7** Write `chispa doctor` with this check first
- [ ] **106.8** Write the guidance, including the risks
- [ ] **106.9** Offer the finding to Cargo and to the agents' projects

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

- [ ] **202.1** Compare what stock Cargo, rustc with Cranelift, rustd and Blaze accept and print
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
- [ ] **204.11** Measure what the command adds to a build that has nothing to do
- [x] **204.12** Write install and uninstall instructions, and test both

### WP-205 Confirm at the right moment

- [x] **205.1** Implement the triggers: request, pause, checkpoint, age, risk, history. *The checkpoint is `chispa wait --timeout 0`.*
- [x] **205.2** Keep only the newest snapshot of each worktree in the queue
- [x] **205.3** Cancel a confirmation that was overtaken, unless it is nearly done
- [x] **205.4** Give priority to answers somebody is waiting for
- [x] **205.5** Limit simultaneous confirmations by memory and by observed pressure. *[The rules](docs/architecture/verdicts.md#sharing-one-machine) are simple and their numbers are guesses.*
- [x] **205.6** Let a fast answer interrupt or slow down a running confirmation
- [ ] **205.7** Simulate policies on recorded traces before trying them on people. *The simulation exists. Its traces are invented.*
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
- [x] **206.8** Reduce a failing case automatically where possible. *The command, not the source.*
- [x] **206.9** Write the report with a preview and a list of everything it contains
- [ ] **206.10** Agree with each engine's authors on how they want to receive them
- [ ] **206.11** Publish an anonymous summary of trust, for those who opt in

### WP-207 Adapter: Ohm, Forge and Cranelift

- [ ] **207.1** Write down which versions of Rust each engine supports, and what to do when the project pins another
- [ ] **207.2** Ask each engine which version it really used, and record that one: Forge may ignore `rust-toolchain.toml`
- [ ] **207.3** Check on Apple silicon that a build with nothing changed rebuilds nothing, also with crates that contain assembly
- [ ] **207.4** Start with Ohm: select it, run it, and map its messages. *There is an adapter. Nobody has run it with the real one.*
- [ ] **207.5** Compare it with its own optimisations turned off, to know which part was wrong when something is
- [ ] **207.6** Do the same with Forge. *There is an adapter, only for `check`. Nobody has run it with the real one.*
- [ ] **207.7** Do the same with Cranelift: recognise tests that need unwinding, unsupported intrinsics and assembly, and leave them to rustc. *There is an adapter. Nobody has run it with the real one.*
- [x] **207.8** Give each engine its own target directory. *[Where they are](docs/rfcs/0000-command-line.md#where-it-keeps-things). Only stock builds where `cargo` does.*
- [ ] **207.9** Start confirming these engines as often as any other, and let the ledger lower it. *The rules are the same for all of them. Nobody has run these.*
- [ ] **207.10** Pass the test kit with the three
- [ ] **207.11** Measure against tuned stock
- [ ] **207.12** Show the results to their authors before publishing them
- [ ] **207.13** Document when each one is worth using

### WP-208 Adapter: Blaze

- [ ] **208.1** Start from the open reports about macOS, and see what works today
- [ ] **208.2** Pin a release and verify its checksum
- [ ] **208.3** Map its exit codes and messages to the interface
- [ ] **208.4** Compare its command line with its session protocol, and choose one
- [ ] **208.5** Map its own test cache: which results were reused and why
- [ ] **208.6** Record which standard library it used, since it does not follow the project's toolchain
- [ ] **208.7** Handle programs that its sandbox refuses
- [ ] **208.8** Account for its cache on disk
- [ ] **208.9** Pass the test kit
- [ ] **208.10** Measure against tuned stock on macOS
- [ ] **208.11** Share findings with its authors before publishing them

### WP-209 Adapter: rustd

- [ ] **209.1** Ask its authors about their plans
- [ ] **209.2** Check which projects build on macOS with its pinned toolchain
- [ ] **209.3** Find out what running tests with it would take, or limit it to checking and building
- [ ] **209.4** Map its refusals to *cannot tell*
- [ ] **209.5** Keep its daemon within the limits Chispa gives it
- [ ] **209.6** Pass the test kit
- [ ] **209.7** Measure memory and time with one, four and eight worktrees
- [ ] **209.8** Decide: keep, wait or drop

### WP-210 Made for agents

- [x] **210.1** Freeze the JSON output with a version and a compatibility promise. *[What stays as it is](docs/versions.md#what-stays-as-it-is)*
- [x] **210.2** Implement `chispa wait --confirmed` with a time limit. *It is `chispa wait --timeout SECONDS`, and it always confirms.*
- [x] **210.3** Implement `chispa guard` as a commit hook, with an explicit way to override it that leaves a trace. *The way is `git commit --no-verify`, and `chispa explain` lists those commits.*
- [ ] **210.4** Offer the same operations through the Model Context Protocol
- [x] **210.5** Deliver late contradictions with the next answer
- [ ] **210.6** Write the instructions for agents, and test them with at least three. *Written, in the [README](README.md#with-coding-agents). Not tested.*
- [ ] **210.7** Measure how agents behave: builds per step, waiting, ignored warnings
- [ ] **210.8** Shorten the output: agents pay for every word they read
- [ ] **210.9** Recognise worktrees made by agents, and clean up after them. *What is ours about a worktree goes with it, or when there is no room. The worktree itself stays, because [nothing says that nobody wants it](docs/rfcs/0000-command-line.md#how-much-room-it-takes).*

### WP-211 Run only the tests that matter

- [x] **211.1** Start with the simple rule: tests of crates that depend on the edited one
- [ ] **211.2** Study how Corgi remembers the tests that passed, and what it counts as unchanged
- [x] **211.3** Remember which tests passed with exactly the same program, arguments and files, and do not run those again
- [ ] **211.4** List the slowest tests of each workload: a few often take most of the time, and making them faster helps every run
- [ ] **211.5** Study the rule Blaze uses: a test may be skipped if all the code it can reach is unchanged and it touches nothing outside
- [ ] **211.6** Record which functions each test runs, with coverage counters
- [x] **211.7** Record which files and variables each test program reads (on Macs with Apple processors)
- [ ] **211.8** Select by function, and compare with the simple rule
- [x] **211.9** Always select tests that failed last time
- [ ] **211.10** Replay history and count the tests that would have been missed
- [ ] **211.11** Use the engine's own selection when it has one, and check it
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

### WP-301 Back ends compared on Apple silicon

- [ ] **301.1** Fix versions: nightly toolchain, Cranelift component, Forge, TPDE branch
- [ ] **301.2** Measure what share of each edit is code generation, with LLVM
- [ ] **301.3** Compute the ceiling: the same edit with code generation at zero cost
- [ ] **301.4** Measure Cranelift with debug information off, line tables and full
- [ ] **301.5** Measure Forge in the same way, with its cache off, and list the wrong results its own issues mention
- [ ] **301.6** Build the experimental macOS branch of TPDE and record what works
- [ ] **301.7** Measure code generation with one core and with all of them
- [ ] **301.8** Measure how slower code affects the time the tests take
- [ ] **301.9** List refused crates, missing intrinsics and wrong results
- [ ] **301.10** Publish, and send each project its own results first

### WP-302 Cranelift: panics that clean up on Apple silicon

- [ ] **302.1** Read the fix that is waiting for review since October (rustc_codegen_cranelift pull request 1716), test it on a Mac and tell its author what you found
- [ ] **302.2** Read the open issues, and ask the maintainer what is missing and what would be welcome
- [ ] **302.3** Write the smallest programs that show each failure
- [ ] **302.4** Propose that unsupported unwinding stops the program with a message
- [ ] **302.5** Emit unwind tables in the form that macOS expects
- [ ] **302.6** Register or link them so that the system's unwinder finds them
- [ ] **302.7** Generate cleanup code for destructors
- [ ] **302.8** Test panics that cross functions compiled by LLVM and by Cranelift, in both directions
- [ ] **302.9** Test panics inside destructors, across threads and through foreign functions
- [ ] **302.10** Enable the tests that upstream skips on macOS
- [ ] **302.11** Measure what the tables cost in time and size
- [ ] **302.12** Update the documentation upstream

### WP-303 TPDE on Mach-O

- [ ] **303.1** Ask the authors about the state of the macOS branch and what they would accept
- [ ] **303.2** Rebase the branch and list what fails
- [ ] **303.3** Write Mach-O objects: sections, symbols, relocations
- [ ] **303.4** Follow Apple's calling convention where it differs from the standard one
- [ ] **303.5** Access thread-local variables the way macOS does
- [ ] **303.6** Emit unwind information that the linker accepts
- [ ] **303.7** Avoid the reserved register `x18` and keep the frame pointer valid
- [ ] **303.8** Run the project's own tests on Apple silicon in its continuous integration
- [ ] **303.9** Enable the rustc flag on macOS, with fallback to LLVM
- [ ] **303.10** Add line tables, or document that there are none
- [ ] **303.11** Measure against LLVM and Cranelift on the workloads

### WP-304 Two back ends in one program

- [ ] **304.1** Read what ABI Cafe already covers on arm64 macOS
- [ ] **304.2** List what is not covered: Rust convention, closures, trait objects, async, variadics
- [ ] **304.3** Test arguments and results of every size and alignment, including those on the stack
- [ ] **304.4** Test small integers, which Apple's convention extends in the caller
- [ ] **304.5** Test panics that cross the boundary, in both directions
- [ ] **304.6** Test thread-local variables shared between both sides
- [ ] **304.7** Test stack depth, alignment and probes
- [ ] **304.8** Test vector types, and record which ones are refused
- [ ] **304.9** Generate random signatures and compare
- [ ] **304.10** Offer the suite upstream

### WP-305 Random programs against every back end

- [ ] **305.1** Run Rustlantis on Apple silicon and fix what does not work
- [ ] **305.2** Compare optimisation levels and back ends
- [ ] **305.3** Add programs that panic at every possible step, to test cleanup
- [ ] **305.4** Filter with Miri everything that has undefined behaviour
- [ ] **305.5** Reduce failures automatically
- [ ] **305.6** Group failures that have the same cause
- [ ] **305.7** Run rustc's own suite for Cranelift on arm64 macOS, which upstream does only on Linux
- [ ] **305.8** Automate nightly runs and publish a summary
- [ ] **305.9** Agree with each project on how to report

### WP-306 Debug information you can use

- [ ] **306.1** Write a session script for `lldb` that checks lines, steps, traces and variables
- [ ] **306.2** Run it on each back end and record what works
- [ ] **306.3** Fix or report missing line numbers
- [ ] **306.4** Describe variables that live on the stack
- [ ] **306.5** Check macOS's debug map: object paths and times must match, or the debugger ignores them
- [ ] **306.6** Check that remapped paths still open the right file
- [ ] **306.7** Make the one-command rebuild with full information
- [ ] **306.8** Measure the cost of each level

### WP-307 Reuse machine code function by function

- [ ] **307.1** Read the upstream experiment and talk to its author
- [ ] **307.2** Reproduce it with one core and with all of them
- [ ] **307.3** Measure how many functions really change per edit, from recorded traces
- [ ] **307.4** Measure the cost to hash, look up, load and place one function
- [ ] **307.5** Compare with the cost of compiling it again with each back end
- [ ] **307.6** Find what does not scale: locks, memory, input and output, or lost parallelism
- [ ] **307.7** Try splitting code into smaller groups instead, which needs no cache
- [ ] **307.8** Write the conclusion, including a no

### WP-308 Study: straight from MIR to ARM64

- [ ] **308.1** Compute what is left to save after the best existing back end
- [ ] **308.2** Read the student project that connects MIR to TPDE, and talk to its author
- [ ] **308.3** List what a first version must support to build one real project
- [ ] **308.4** List what it would inherit from rustc and what it would have to write
- [ ] **308.5** Estimate cost with three comparable projects
- [ ] **308.6** Describe how it would be tested and who would maintain it
- [ ] **308.7** Recommend, hold the comment period and record the decision

### WP-309 Phase 3 decision

- [ ] **309.1** List every contribution and its state
- [ ] **309.2** Measure the workloads again with released versions, not our branches
- [ ] **309.3** Fill in the gates
- [ ] **309.4** Ask the upstream maintainers what they would like next
- [ ] **309.5** Update the tuned recipe with what is now worth using
- [ ] **309.6** Record the decision and rewrite the next phase

## Phase 4: Patch

Link less, link faster, then patch the program instead of building it again.

### WP-401 Link less

- [ ] **401.1** Write down how Bevy does it, and what breaks
- [x] **401.2** Generate the wrapper crate automatically from the dependency list. *There is no such crate: [`chispa-link`](crates/chispa-link/src/lib.rs) puts together the object files that rustc has made.*
- [x] **401.3** Handle duplicated statics, thread-locals and allocators
- [x] **401.4** Handle crates that cannot be dynamic libraries. *They do not have to be.*
- [x] **401.5** Set library paths so that tests and programs find it
- [ ] **401.6** Measure link time, launch time and size
- [ ] **401.7** Measure how often the library must be rebuilt in real histories
- [x] **401.8** Check the interaction with the shared cache. *It is part of it.*
- [ ] **401.9** Document it as part of the tuned recipe

### WP-402 Linkers that work on a Mac

- [ ] **402.1** Ask the Wild project which macOS pieces they want help with
- [ ] **402.2** Set up a comparison of Apple's linker, LLD, mold's development version and Wild
- [ ] **402.3** Compare the outputs with the image checker, and not only the times
- [ ] **402.4** Contribute debug information for Mach-O
- [ ] **402.5** Contribute what is missing for thread-local variables
- [ ] **402.6** Test unwinding, including through system libraries
- [ ] **402.7** Test universal expectations: signature, stack size, minimum system version, privacy settings
- [ ] **402.8** Run the workloads and their tests
- [ ] **402.9** Measure one thread, several, and several links at the same time
- [ ] **402.10** Publish the results and update the tuned recipe

### WP-403 Image checker

- [x] **403.1** Read headers, segments, symbols, relocations and fixups with an existing library where possible
- [ ] **403.2** Collect the rules from the loader's source and from the writers of Blaze, Wild and mold. *From the sources of Apple and LLVM. Those of Blaze, Wild and mold have not been read.*
- [x] **403.3** Check order, alignment and permissions of segments
- [x] **403.4** Check branch ranges and extension thunks
- [x] **403.5** Check unwind tables: sorted, complete, pointing at functions
- [x] **403.6** Check the exports, the symbol table groups and the string table
- [x] **403.7** Check the signature page by page
- [x] **403.8** Check the debug map against object files
- [x] **403.9** Compare two images function by function, ignoring addresses
- [x] **403.10** Write broken files for each rule
- [x] **403.11** Fuzz the reader: it must never crash on a bad file
- [ ] **403.12** Offer it to the linker projects

### WP-404 Patch instead of link

- [ ] **404.1** Read how rustd and Roc patch Mach-O files today, and what they refuse
- [ ] **404.2** Compare with the alternative: fixed layers plus a small library with the changed functions, in a new process
- [ ] **404.3** Discuss the design with the Wild project before writing code
- [ ] **404.4** Record, in a full link, where each function went and who refers to it
- [ ] **404.5** Leave spare room next to code, and choose how much with data
- [ ] **404.6** Replace a function that fits in its place
- [ ] **404.7** Move a function that does not fit, and redirect its callers
- [ ] **404.8** Add new functions, constants and strings
- [ ] **404.9** Start from a copy-on-write clone and replace the old file with a rename
- [ ] **404.10** Detect every case that needs a full link
- [ ] **404.11** Decide when to do a full link anyway, to clean up
- [ ] **404.12** Replay histories, checking each result against a full link

### WP-405 Unwinding, debugging and signing a patched image

- [ ] **405.1** Rebuild the unwind table for the changed range, keeping it sorted
- [ ] **405.2** Handle functions whose unwinding needs the older, larger format
- [ ] **405.3** Update the debug map with the path and time of the new objects
- [ ] **405.4** Give the image a new identifier, and check who depends on the old one
- [ ] **405.5** Hash again only the pages that changed, and compare with hashing everything
- [ ] **405.6** Flush written pages so that the kernel sees what was signed
- [ ] **405.7** Test launch after launch with the same name
- [ ] **405.8** Test crash reports, and profilers such as `sample` and Instruments
- [ ] **405.9** Support the newer encoding of pointers, or force the older one and say so

### WP-406 One test program instead of thirty

- [ ] **406.1** Count the test programs of popular projects, and how many are built after one edit
- [ ] **406.2** Write down what changes when several test files become one: names, features, global state
- [ ] **406.3** Generate the single program without touching the project
- [ ] **406.4** Handle helper modules, macros and attributes at the top of each file
- [ ] **406.5** Leave alone the tests that bring their own harness
- [ ] **406.6** Keep the names that people and tools already use
- [ ] **406.7** Compare results with a normal run
- [ ] **406.8** Measure, and decide whether it is worth having
- [ ] **406.9** If it is, offer the idea to Cargo

### WP-407 Phase 4 decision

- [ ] **407.1** Measure the workloads again with released tools
- [ ] **407.2** Report the fallback rate and its causes
- [ ] **407.3** Fill in the gates
- [ ] **407.4** Hand over or close every open branch
- [ ] **407.5** Update the tuned recipe
- [ ] **407.6** Record the decision and rewrite the next phase

## Phase 5: Remember

Less repeated work in rustc's front end, together with the people who own it.

### WP-501 Where the front end spends an edit

- [ ] **501.1** Profile `check` with no change, to know the fixed cost
- [ ] **501.2** Profile edits E1 to E9
- [ ] **501.3** Measure starting the process, reading metadata and loading the previous state
- [ ] **501.4** Measure parsing, macro expansion and name resolution, which always cover the whole crate
- [ ] **501.5** Count queries that ran again and gave the same result
- [ ] **501.6** Measure saving the state at the end
- [ ] **501.7** Repeat with one, two and eight threads
- [ ] **501.8** Estimate the ceiling of each idea in the architecture page
- [ ] **501.9** Review the conclusions with the compiler team

### WP-502 Help finish “relink, don't rebuild”

- [ ] **502.1** Read the goal, the draft, the discussion and what Ohm did
- [ ] **502.2** Ask the authors what would help most
- [ ] **502.3** Build the draft and measure it on the workloads
- [ ] **502.4** Count, in real histories, how many edits leave the interface unchanged
- [ ] **502.5** Write tests for the dangerous cases: inlining, generics, constants, opaque types
- [ ] **502.6** Run the referee on it
- [ ] **502.7** Help to find funding, with our measurements as the argument
- [ ] **502.8** Implement the parts that the authors hand over
- [ ] **502.9** Follow it until it is on nightly

### WP-503 A compiler that is already warm

- [ ] **503.1** Read the upstream proposal and offer our measurements
- [ ] **503.2** Measure an empty compile, to know the fixed cost of a process
- [ ] **503.3** Prototype a process that loads the compiler and waits
- [ ] **503.4** Prototype one that has also read the metadata of the dependencies
- [ ] **503.5** Study whether copying a process is safe on macOS once it has threads or frameworks
- [ ] **503.6** Measure memory with one, four and eight worktrees
- [ ] **503.7** List global state in rustc that would leak between compiles
- [ ] **503.8** Compare results with normal rustc, using the referee
- [ ] **503.9** Write the conclusion for each step of the ladder

### WP-504 Remember what macros produced

- [ ] **504.1** Try the upstream option, and measure its gain and its mistakes
- [ ] **504.2** Classify the macros of the workloads: pure, reads files, reads variables, uses the network, random
- [ ] **504.3** Run macros in a separate process that can be observed
- [ ] **504.4** Define the key: the macro, its input, and what it read
- [ ] **504.5** Treat positions apart from content, so that a moved line does not invalidate
- [ ] **504.6** Compare each cached expansion with a fresh one in shadow mode
- [ ] **504.7** Measure the gain on edits in macro-heavy crates
- [ ] **504.8** Help to stabilise declared inputs for macros, with our list as evidence

### WP-505 What keeps rustc from staying alive

- [ ] **505.1** Read how a session is created and destroyed
- [ ] **505.2** List global tables: symbols, positions, macro contexts
- [ ] **505.3** List arenas and what points into them
- [ ] **505.4** List intermediate results that are consumed and cannot be asked for again
- [ ] **505.5** Study what a snapshot with small changes on top would need
- [ ] **505.6** Study cancelling a compile halfway without leaving broken state
- [ ] **505.7** Learn from the systems that did it: rust-analyzer, Roslyn, Kotlin, gopls
- [ ] **505.8** Discuss it with the compiler team
- [ ] **505.9** Publish the map and the three first changes

### WP-506 One brain for the editor and the build

- [ ] **506.1** Measure memory and processor use of rust-analyzer per worktree
- [ ] **506.2** Measure how often it runs `cargo check` and what that repeats
- [ ] **506.3** Make the checks it launches go through the shared cache, and measure
- [ ] **506.4** Study one rust-analyzer for several worktrees, as rustd does
- [ ] **506.5** Read the plan for shared libraries between both projects
- [ ] **506.6** Give agents diagnostics without a second build
- [ ] **506.7** Choose one improvement with the maintainers, and deliver it

### WP-507 Phase 5 decision

- [ ] **507.1** Measure the workloads again with released tools
- [ ] **507.2** Fill in the gates
- [ ] **507.3** Ask the compiler team what was useful
- [ ] **507.4** Hand over or close every open branch
- [ ] **507.5** Record the decision and rewrite the plan

## Phase 6: Research

The rest of the chip. Nothing waits for this.

### WP-601 When does an accelerator pay?

- [ ] **601.1** Measure the round trip of an empty command, warm and after two seconds idle
- [ ] **601.2** Measure hashing on the GPU and on all cores, from 64 KB to 256 MB
- [ ] **601.3** Measure the size of what each stage of a build really processes
- [ ] **601.4** Apply the rule to lexing, hashing, linking and signing
- [ ] **601.5** Say what would have to change for the verdict to change
- [ ] **601.6** Publish the page and the calculator

### WP-602 Flat data and vector instructions

- [ ] **602.1** List the parts of a build that read or hash many bytes
- [ ] **602.2** Measure the share of each one in the workloads
- [ ] **602.3** Check which already use vector instructions
- [ ] **602.4** Prototype the most promising one
- [ ] **602.5** Measure its effect on a whole build
- [ ] **602.6** Offer it upstream if it passes the threshold

### WP-603 Predict what a compile will need

- [ ] **603.1** Record memory and time per compile with the shared cache
- [ ] **603.2** Try the simplest rules: last value, maximum, high percentile
- [ ] **603.3** Try a small model with crate size, dependencies and options
- [ ] **603.4** Simulate schedules with each predictor
- [ ] **603.5** Measure the damage of wrong predictions
- [ ] **603.6** Offer the best one upstream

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
- [ ] **901.8** Try to escape the build-script sandbox: files, network, child processes, the shared store
- [x] **901.9** Test symbolic links, hard links and path tricks inside a worktree. *[What happens with each one](docs/architecture/untrusted-code.md#links-and-odd-names-in-a-worktree)*
- [x] **901.10** Write the procedure for a security release. *[From the report to the version that everybody has](docs/releasing.md#a-release-for-security). Nobody has followed it yet.*
- [ ] **901.11** Turn on private reporting, secret scanning and dependency alerts in the repository. *Only the alerts are missing.*
- [ ] **901.12** Repeat the review before every release that changes a boundary

### WP-902 Compatibility and upstream drift

- [x] **902.1** Define what *supported* means for rustc, Cargo, macOS, Xcode and chips. *[The definition and the table](docs/supported.md). A test compares its numbers with the code.*
- [ ] **902.2** Run the smoke suite on the current stable, beta and nightly every week
- [ ] **902.3** Run it when a new Xcode or macOS version appears
- [x] **902.4** Detect unknown compiler versions at run time and bypass. *Then each part [does without what it knows by heart](docs/rfcs/0000-command-line.md#with-a-rust-that-we-do-not-know), and `chispa doctor` says it.*
- [ ] **902.5** Pin the version of each engine and cache, and test a new one before recommending it
- [ ] **902.6** Track changes to Cargo's build directory layout, which is not a stable interface
- [ ] **902.7** Publish the table, with the date of each check
- [ ] **902.8** Test the most used Cargo tools: nextest, clippy, Miri, rust-analyzer, cross-compiling to iOS
- [x] **902.9** Write the deprecation policy for old toolchains. *[It is here](docs/supported.md#when-we-leave-an-old-version). Nobody has used it yet.*

### WP-903 Continuous tracking of speed and correctness

- [ ] **903.1** Find a dedicated Apple silicon machine, and document how it is kept quiet
- [ ] **903.2** Run a short suite on every merge and the full one every night
- [ ] **903.3** Store results in a format that outlives the dashboard
- [ ] **903.4** Detect change points instead of comparing with yesterday
- [ ] **903.5** Alert with the suspicious range of commits
- [ ] **903.6** Track wrong results, store size and memory along with time
- [ ] **903.7** Track upstream too: what stable and nightly gained on their own
- [ ] **903.8** Publish the dashboard
- [ ] **903.9** Review thresholds every quarter

### WP-904 Community and onboarding

- [ ] **904.1** Turn on Discussions, with a welcome post that says what the project is and is not. *They are on, without the post.*
- [ ] **904.2** Keep at least five issues labelled *good first issue* that really are
- [ ] **904.3** Watch one newcomer set up the project and fix whatever stopped them
- [ ] **904.4** Write a guided tour of the architecture with a worked example
- [ ] **904.5** Write how to profile a slow build and send us the result
- [ ] **904.6** Triage new issues every week: label, size, next step or close with a reason
- [ ] **904.7** Free claimed packages that have been silent for 14 days
- [ ] **904.8** Write a short progress note every month, including what went wrong
- [ ] **904.9** Invite the first area leads
- [ ] **904.10** Review this plan every quarter and delete what stopped making sense
- [ ] **904.11** Translate the entry documents if there is demand and somebody to maintain them
- [ ] **904.12** Present the results, good or bad, where Rust compiler people will see them

### WP-905 Releases and versions

- [x] **905.1** Write the versioning policy: program, protocol, engine interface and stored verdicts. *[What a version promises](docs/versions.md)*
- [ ] **905.2** Automate builds for Apple silicon in CI
- [ ] **905.3** Sign and notarise the binaries
- [ ] **905.4** Publish hashes and build provenance
- [x] **905.5** Test upgrade and downgrade while somebody confirms behind. *[The tests](crates/chispa/tests/versions.rs) play the other version, because there is only one yet. When there are two, they should run both.*
- [x] **905.6** Keep a changelog written for users. *[This one](CHANGELOG.md). Nothing has been released yet.*
- [x] **905.7** Write the rollback procedure and rehearse it once. *[The steps](README.md#going-back-to-an-older-version), and a test that follows them. With the first two versions, somebody should do it by hand.*
- [ ] **905.8** Decide where it is distributed: GitHub, Homebrew, crates.io
- [ ] **905.9** Define a release checklist with the correctness gates
- [x] **905.10** Let a signed program put its next version in its own place. *[How, and whom it believes](docs/rfcs/0000-updates.md). Somebody should try it with the first two releases.*

### WP-906 Evidence upkeep

- [ ] **906.1** Check external links every month and archive the important ones
- [ ] **906.2** Search for figures without a label and fix them
- [ ] **906.3** Update each estimate when a measurement replaces it
- [ ] **906.4** Keep a list of our wrong predictions and why they were wrong
- [ ] **906.5** Re-read the sources of the ten most important claims every quarter
- [ ] **906.6** Update the presentation when a headline figure changes
