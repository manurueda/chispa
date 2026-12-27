# Work you can take

This document exists so that anybody can pick a piece of this project and finish it without asking for permission or for context. It holds **63 work packages**. Each one says why it matters, what to deliver, how you know it is finished and where people usually go wrong.

It works the same for a person, a team or a coding agent.

- [Take one in five steps](#take-one-in-five-steps)
- [Ready to start today](#ready-to-start-today)
- [Giving work to somebody else](#giving-work-to-somebody-else)
- [Handing work over](#handing-work-over)
- [All the packages](#all-the-packages)

## Take one in five steps

1. **Choose.** Start with [the ones that are ready](#ready-to-start-today). Look at size and what is useful to know. Not being an expert is fine; not saying so is not.
2. **Claim it.** Comment on its issue, or [open it](https://github.com/manurueda/chispa/issues/new?template=work-package.yml) if it does not exist. One person per package. After 14 days of silence it is free again.
3. **Write your plan in three lines** on the issue: what you will do, how you will prove it works, what you are unsure about. For size L, wait for an answer before you start.
4. **Work in the open.** A draft pull request from the first day. The *Done when* list is the definition of finished. The [checklist](CHECKLIST.md) has the steps.
5. **Close it.** Tick the tasks, link the evidence and say what you learned that changes other packages.

If the package turns out to be a bad idea, saying so with reasons is a finished package.

### Sizes

| Size | Means |
|---|---|
| **S** | One pull request |
| **M** | Two to four pull requests |
| **L** | Needs a design note agreed on the issue, or [an RFC](CONTRIBUTING.md#what-needs-an-rfc-first), before the code |

Sizes measure scope. How long it takes depends on you.

## Ready to start today

These depend on nothing that is still missing:

| Package | Size | Useful to know |
|---|---|---|
| [WP-001](#wp-001-rust-workspace-and-continuous-integration) Rust workspace and continuous integration | S | Rust, GitHub Actions |
| [WP-007](#wp-007-how-much-work-do-worktrees-share) How much work do worktrees share? | M | Rust, scripting |
| [WP-009](#wp-009-upstream-map) Upstream map | S | Reading, asking good questions |
| [WP-012](#wp-012-what-we-reuse-from-blaze-and-others) What we reuse from Blaze and others | M | Reading Rust, Zig and C; licences |
| [WP-104](#wp-104-the-referee) The referee | L | Rust, testing, scripting |
| [WP-204](#wp-204-the-chispa-command) The `chispa` command | L | Rust, process design. What is left is to install it on a Mac and to remove it. |
| [WP-901](#wp-901-threat-model-and-security-tests) Threat model and security tests | M | Security review, macOS sandboxing |
| [WP-904](#wp-904-community-and-onboarding) Community and onboarding | M | Writing, patience, triage |

`python3 scripts/check_docs.py --list-ready` prints this list from the current state of the checklist.

**If you would rather finish something than start it:** much of phases 1 and 2 was written in two days, on 23 and 24 December 2026, before the measurements of Phase 0. Those packages say what there is under *So far*. Their open tasks in the [checklist](CHECKLIST.md) say what is missing, and you can take one without waiting for the packages that come before.

**If you only have an afternoon:** take one task instead of a package. 001.12 can be done by anybody who has never seen the project, 106.4 by whoever has a Mac, and 906.5 by reading.

## Giving work to somebody else

A package can be passed on whole, to a person or to an agent. Send this, filled in:

```markdown
Take WP-___ of https://github.com/manurueda/chispa

Read first: its section in DELEGATION.md, its tasks in CHECKLIST.md, and what it says under "Start with".
You may decide: ___
Ask before: changing anything that CONTRIBUTING.md says needs an RFC, and ___
Deliver: a draft pull request with ___, by ___
I will review: ___
```

For a coding agent, add these five lines. They prevent the mistakes we expect most:

```markdown
Work only on this package. Write down other problems you find; do not fix them.
Do not report a figure without its label, as CONTRIBUTING.md says.
Do not say that something works without showing the command and its output.
If a "Done when" condition cannot be met, stop and explain why. Do not change the condition to fit the result.
Do not write to other projects. Leave notes with their links, and a person writes to them.
```

**Who reviews.** Somebody who did not do the work. For packages in *correctness* and *security*, two people.

## Handing work over

To stop halfway is normal. Leave this note on the issue, and the next person starts where you stopped:

```markdown
## Handoff: WP-___
**State:** what works, what does not, where the code is (branch, commit)
**Tasks finished:** ___
**Next step:** the first thing I would do tomorrow
**Tried and discarded:** what, and why it did not work
**Doubts:** what I am not sure about
**To reproduce:** commands, versions, machine
```

The line that saves most time is *tried and discarded*.

## All the packages

| Phase | Packages |
|---|---|
| [Phase 0: Measure](#phase-0-measure) | [001](#wp-001-rust-workspace-and-continuous-integration), [002](#wp-002-workloads-and-edits-pinned), [003](#wp-003-benchmark-harness), [004](#wp-004-tuned-stock-recipe), [005](#wp-005-floors-of-the-operating-system), [006](#wp-006-baselines-of-the-public-workloads), [007](#wp-007-how-much-work-do-worktrees-share), [008](#wp-008-traces-of-real-agent-sessions), [009](#wp-009-upstream-map), [010](#wp-010-phase-0-report-and-decision), [011](#wp-011-first-look-at-the-fast-compilers), [012](#wp-012-what-we-reuse-from-blaze-and-others) |
| [Phase 1: Share](#phase-1-share) | [101](#wp-101-a-shared-cache), [102](#wp-102-benchmark-with-several-agents-at-once), [103](#wp-103-observed-inputs-on-macos), [104](#wp-104-the-referee), [105](#wp-105-one-pool-of-threads-for-the-whole-mac), [106](#wp-106-first-launch-without-the-queue), [107](#wp-107-phase-1-trial-and-decision) |
| [Phase 2: Answer fast, confirm behind](#phase-2-answer-fast-confirm-behind) | [201](#wp-201-rfc-what-a-verdict-is), [202](#wp-202-engine-interface-with-stock-cargo-as-the-first-engine), [203](#wp-203-snapshots-and-shadow-copies), [204](#wp-204-the-chispa-command), [205](#wp-205-confirm-at-the-right-moment), [206](#wp-206-contradictions), [207](#wp-207-adapter-ohm-forge-and-cranelift), [208](#wp-208-adapter-blaze), [209](#wp-209-adapter-rustd), [210](#wp-210-made-for-agents), [211](#wp-211-run-only-the-tests-that-matter), [212](#wp-212-phase-2-trial-and-decision) |
| [Phase 3: Generate](#phase-3-generate) | [301](#wp-301-back-ends-compared-on-apple-silicon), [302](#wp-302-cranelift-panics-that-clean-up-on-apple-silicon), [303](#wp-303-tpde-on-mach-o), [304](#wp-304-two-back-ends-in-one-program), [305](#wp-305-random-programs-against-every-back-end), [306](#wp-306-debug-information-you-can-use), [307](#wp-307-reuse-machine-code-function-by-function), [308](#wp-308-study-straight-from-mir-to-arm64), [309](#wp-309-phase-3-decision) |
| [Phase 4: Patch](#phase-4-patch) | [401](#wp-401-link-less), [402](#wp-402-linkers-that-work-on-a-mac), [403](#wp-403-image-checker), [404](#wp-404-patch-instead-of-link), [405](#wp-405-unwinding-debugging-and-signing-a-patched-image), [406](#wp-406-one-test-program-instead-of-thirty), [407](#wp-407-phase-4-decision) |
| [Phase 5: Remember](#phase-5-remember) | [501](#wp-501-where-the-front-end-spends-an-edit), [502](#wp-502-help-finish-relink-dont-rebuild), [503](#wp-503-a-compiler-that-is-already-warm), [504](#wp-504-remember-what-macros-produced), [505](#wp-505-what-keeps-rustc-from-staying-alive), [506](#wp-506-one-brain-for-the-editor-and-the-build), [507](#wp-507-phase-5-decision) |
| [Phase 6: Research](#phase-6-research) | [601](#wp-601-when-does-an-accelerator-pay), [602](#wp-602-flat-data-and-vector-instructions), [603](#wp-603-predict-what-a-compile-will-need) |
| [Always on](#always-on) | [901](#wp-901-threat-model-and-security-tests), [902](#wp-902-compatibility-and-upstream-drift), [903](#wp-903-continuous-tracking-of-speed-and-correctness), [904](#wp-904-community-and-onboarding), [905](#wp-905-releases-and-versions), [906](#wp-906-evidence-upkeep) |

## Phase 0: Measure

Know where the time goes and what already exists, before writing anything big. [Gates and stop conditions](docs/roadmap.md#phase-0-measure).

### WP-001 Rust workspace and continuous integration

**Depends on** nothing
**Area** foundations · **Size** S · **Useful to know** Rust, GitHub Actions · [its tasks](CHECKLIST.md#wp-001-rust-workspace-and-continuous-integration)

**Why.** Every later package needs a place to put code and a machine that checks it.

**So far.** The workspace, its lints and the checks are there, and GitHub runs them for every change. Nobody from outside has gone through the whole path.

**Deliver.** A Cargo workspace with the first crate that WP-003 needs, a pinned toolchain, and checks that run on Linux for every pull request, and on macOS before each version and each large change.

**Done when**
- A new contributor can clone, run one command and see the tests pass.
- A pull request that breaks formatting, lints, tests or the documentation check turns red.
- The macOS job runs on Apple silicon and prints the machine it ran on.

**Watch out.** A crate arrives with the package that first uses it, so that nobody maintains empty shells.

**Start with** [docs/architecture/README.md § crates](docs/architecture/README.md#crates), [CONTRIBUTING.md § code](CONTRIBUTING.md#code)

### WP-002 Workloads and edits, pinned

**Depends on** nothing
**Area** benchmarks · **Size** M · **Useful to know** Rust reading, Git, patience · [its tasks](CHECKLIST.md#wp-002-workloads-and-edits-pinned)

**Why.** Results are only comparable if everybody builds the same code and applies the same edits. This package needs no compiler knowledge.

**So far.** [`workloads/`](workloads/README.md) has a small, a medium and a large project with their twelve edits, [a script](scripts/workloads.py) that fetches and checks them, and a workflow that does it when something there changes.

**Deliver.** A manifest that names each public workload at one commit, and one patch per edit E1 to E12 for each of them.

**Done when**
- Every patch applies cleanly to its pinned commit and builds, except those meant to fail.
- Two people who follow the instructions get the same source tree hash.
- Each patch says in one line which part of the compiler it exercises.

**Watch out.** Pick edits that somebody would really make. A patch that touches dead code measures nothing.

**Start with** [benchmark-protocol.md § workloads](docs/benchmark-protocol.md#workloads)

### WP-003 Benchmark harness

**Depends on** [WP-001](#wp-001-rust-workspace-and-continuous-integration), [WP-002](#wp-002-workloads-and-edits-pinned)
**Area** benchmarks · **Size** L · **Useful to know** Rust, statistics, macOS process APIs · [its tasks](CHECKLIST.md#wp-003-benchmark-harness)

**Why.** Hand-made timings are how projects like this fool themselves. The harness applies the protocol so that nobody has to remember it.

**So far.** [`chispa-bench`](crates/chispa-bench/src/lib.rs) does all of it, with tests. On Linux it has taken [our first figures](docs/figures.md) and those of [several agents at once](experiments/0013-several-agents/README.md). On a Mac it has only taken [indications](experiments/0022-the-first-launch/README.md), because the rest needs a quiet one.

**Deliver.** `chispa-bench`: a program that runs a scenario under several setups in randomised blocks, checks the results are right, and writes raw samples and a report.

**Done when**
- One command reproduces a full comparison of S0 and S1 on the small workload.
- It refuses to run on a busy machine unless told to, and then marks every sample.
- Killing it halfway leaves valid data and a clean working tree.
- Its own overhead per sample is measured and reported.

**Watch out.** Wall time of a build includes processes that outlive Cargo, such as a daemon. Count them. Do not use a shell to start the measured command.

**Start with** [benchmark-protocol.md](docs/benchmark-protocol.md)

### WP-004 Tuned stock recipe

**Depends on** [WP-003](#wp-003-benchmark-harness)
**Area** benchmarks · **Size** M · **Useful to know** Rust, Cargo configuration · [its tasks](CHECKLIST.md#wp-004-tuned-stock-recipe)

**Why.** It is the baseline everything else has to beat, and the first thing we can give to people. If it turns out to be good enough, most of this project is unnecessary, and we want to know that first.

**So far.** [The recipe](docs/tuned-stock.md) is written, with [what some of the settings give](experiments/0014-settings-of-stock-rust/README.md) on Linux and on a Mac, and [two linkers](experiments/0010-floors/README.md#larger-programs) (*indications*). The parallel front end is missing.

**Deliver.** A page and a ready-made configuration that make stock Rust builds on Apple silicon as fast as they get, with the measured effect of each setting.

**Done when**
- Every setting has its own measured effect, positive or not, on the three workloads.
- The recipe lists what each setting costs: debugging, memory, nightly features.
- Somebody who has never heard of Chispa can apply it in five minutes and undo it in one.

**Watch out.** Upstream defaults move. In late 2026 nightly changed both the parallel front end and the default debug information, so fix the toolchain and set `debug` explicitly.

**Start with** [docs/architecture/README.md § what already exists](docs/architecture/README.md#what-already-exists), [estimates.md](docs/estimates.md)

### WP-005 Floors of the operating system

**Depends on** [WP-003](#wp-003-benchmark-harness)
**Area** benchmarks · **Size** M · **Useful to know** Rust or C, macOS APIs · [its tasks](CHECKLIST.md#wp-005-floors-of-the-operating-system)

**Why.** A target of 100 ms means nothing if starting a process, linking and launching a new binary already take longer. These floors decide which architectures can work at all.

**So far.** [Experiment 0010](experiments/0010-floors/README.md) measures them on two virtual machines with Linux and on a Mac where others were at work. So what it says are indications, and [what each floor means](experiments/0010-floors/README.md#what-we-conclude) is written down. Missing are a quiet Mac, and one whose terminal is exempt ([the command](experiments/0010-floors/README.md#run-it)).

**Deliver.** An experiment that measures the primitives every design depends on, on a quiet machine.

**Done when**
- Each floor has at least 100 samples and a distribution.
- The latency budget in the estimates is rewritten with measured values.
- The text says which planned component each floor rules out or makes necessary.

**Watch out.** The first launch of a binary depends on whether the terminal is exempt from scanning. Measure both, and never average them.

**Start with** [estimates.md § one edit stage by stage](docs/estimates.md#one-edit-stage-by-stage), [experiments/README.md](experiments/README.md)

### WP-006 Baselines of the public workloads

**Depends on** [WP-003](#wp-003-benchmark-harness), [WP-004](#wp-004-tuned-stock-recipe), [WP-005](#wp-005-floors-of-the-operating-system)
**Area** benchmarks · **Size** M · **Useful to know** Statistics, clear writing · [its tasks](CHECKLIST.md#wp-006-baselines-of-the-public-workloads)

**Why.** It answers the question the whole plan rests on: where does the time go?

**So far.** [Experiment 0021](experiments/0021-baselines/README.md) has it for Linux and [for a Mac](experiments/0021-baselines/README.md#on-a-mac) that was busy, with links to the experiments that had answered a part. A second Mac is missing, and four and eight agents at once on one.

**Deliver.** A baseline report for the three public workloads: every edit, every mode, S0 and S1, with a breakdown by phase.

**Done when**
- The report names the three largest costs for a small edit in each workload.
- It says how much of the processor time goes to building and how much to running the tests.
- Medians, spread and raw data are published.
- Every estimate it replaces is updated, saying how far off it was.

**Watch out.** Self-profiling changes what it measures. Take totals from plain runs and proportions from profiled ones.

**Start with** [estimates.md](docs/estimates.md), [benchmark-protocol.md](docs/benchmark-protocol.md)

### WP-007 How much work do worktrees share?

**Depends on** [WP-002](#wp-002-workloads-and-edits-pinned)
**Area** cache · **Size** M · **Useful to know** Rust, scripting · [its tasks](CHECKLIST.md#wp-007-how-much-work-do-worktrees-share)

**Why.** Sharing between worktrees pays only if the work in them is really the same. The model assumed 50% or 80%, and nobody had measured it.

**So far.** [Experiment 0019](experiments/0019-shared-work/README.md) has done it with the three workloads. After a pull request, 54 to 97% of the work is the same without paths, and our cache saves 57 to 87% on Linux and 52 to 94% on a Mac, where it sees more (*indications*). `chispa cache --json` says how much processor time nobody spent again (`saved_ms`), the rest (`spent_ms`) and each reason. On Linux it does not count build scripts, so there measure the machine too.

**Deliver.** A census of repeated compilation across worktrees, from recorded command lines and hashes, with no timing needed.

**Done when**
- For each workload there is a figure for the share of compile work that is identical, and what broke the identity of the rest.
- Experiment 0001 is repeated on real projects.
- The result feeds the go or no-go rule of Phase 0.

**Watch out.** Count processor time, not crates. A hundred small dependencies can weigh less than one large crate of your own.

**Start with** [experiments/0001-worktree-artifacts/README.md](experiments/0001-worktree-artifacts/README.md), [identity-and-keys.md](docs/architecture/identity-and-keys.md)

### WP-008 Traces of real agent sessions

**Depends on** [WP-001](#wp-001-rust-workspace-and-continuous-integration)
**Area** benchmarks · **Size** M · **Useful to know** Scripting, privacy awareness · [its tasks](CHECKLIST.md#wp-008-traces-of-real-agent-sessions)

**Why.** Benchmarks that repeat one edit forever do not look like work. Recorded traces show how often agents build, how often after an edit, and how often they throw the result away.

**So far.** There is [a format](crates/chispa-trace/src/lib.rs) where a name or a path has no place to go, and whoever sets a variable [records a session](docs/recording.md) with it. Nobody has done it yet.

**Deliver.** A recorder, a format with no private content, and at least three published traces.

**Done when**
- Somebody other than the author has checked that a published trace leaks nothing.
- The report gives the distribution of time between builds.

**Watch out.** Record shapes, not content: times, numbers and a few words. Never source, names, prompts or paths.

**Start with** [benchmark-protocol.md § several clients at once](docs/benchmark-protocol.md#several-clients-at-once)

### WP-009 Upstream map

**Depends on** nothing
**Area** documentation · **Size** S · **Useful to know** Reading, asking good questions · [its tasks](CHECKLIST.md#wp-009-upstream-map)

**Why.** Rust and Cargo move quickly, and several of our ideas have already been tried or are being built upstream. Not knowing that is the most expensive mistake available to us.

**Deliver.** A living page with every effort we depend on or overlap with, inside the Rust project and outside, its status, its owner and what we should offer.

**Done when**
- Every component in the architecture names the upstream work closest to it.
- Each entry has a date and a link to primary evidence.
- Somebody upstream has read the entries about their work and corrected them.

**So far.** [The page](docs/upstream.md) is there, with [how to look at it each month](docs/upstream.md#once-a-month). Nobody upstream has read it.

**Watch out.** Introduce yourself before proposing anything. Maintainers have seen many projects announce that they will fix compile times.

**Start with** [upstream.md](docs/upstream.md), [evidence.md](docs/evidence.md)

### WP-010 Phase 0 report and decision

**Depends on** [WP-004](#wp-004-tuned-stock-recipe), [WP-006](#wp-006-baselines-of-the-public-workloads), [WP-007](#wp-007-how-much-work-do-worktrees-share), [WP-008](#wp-008-traces-of-real-agent-sessions), [WP-009](#wp-009-upstream-map), [WP-011](#wp-011-first-look-at-the-fast-compilers), [WP-012](#wp-012-what-we-reuse-from-blaze-and-others)
**Area** foundations · **Size** S · **Useful to know** Judgement, clear writing · [its tasks](CHECKLIST.md#wp-010-phase-0-report-and-decision)

**Why.** The point of measuring first is to be able to stop. This package turns results into a decision that somebody can disagree with.

**Deliver.** A short report that applies the exit gates and says go, change or stop.

**Done when**
- Each gate has a number, a source and a verdict.
- The report has been open for comments for at least seven days.
- The decision is recorded, including what would reverse it.

**Watch out.** Write the report as if the answer were no. If the case still stands, it is a good case.

**Start with** [roadmap.md](docs/roadmap.md)

### WP-011 First look at the fast compilers

**Depends on** [WP-002](#wp-002-workloads-and-edits-pinned), [WP-004](#wp-004-tuned-stock-recipe)
**Area** benchmarks · **Size** M · **Useful to know** Rust, careful comparison · [its tasks](CHECKLIST.md#wp-011-first-look-at-the-fast-compilers)

**Why.** Several projects say they rebuild between 2 and 83 times faster, with figures of their own and mostly from Linux. The few independent reports we found, one of them on a Mac, are much less kind. The main idea of this project depends on how fast and how right they are on a Mac.

**So far.** [A script](experiments/fast-compilers/README.md) has asked Ohm, Forge, Cranelift and Blaze about twenty popular crates and our own edits, on Linux. What it found stays in our notes until [their authors have seen it](CONTRIBUTING.md#when-you-write-to-another-project). A Mac is missing, and so are the programs that have to be refused.

**Deliver.** A field report on Apple silicon that answers three questions for each engine: what does it build, how often does it disagree with rustc, and would confirmation keep up with eight agents?

**Done when**
- Each engine has a result for the three public workloads and for twenty popular crates, including "does not build".
- Every difference with rustc is classified and has a way to reproduce it.
- The authors have seen the report before it is published.

**Watch out.** Pin versions and write them down: these projects change every day. Run them on code you do not mind sharing, since we have not reviewed what they send or store.

**Start with** [verdicts.md § engines](docs/architecture/verdicts.md#engines), [evidence.md § fast compilers](docs/evidence.md#fast-compilers)

### WP-012 What we reuse from Blaze and others

**Depends on** nothing
**Area** foundations · **Size** M · **Useful to know** Reading Rust, Zig and C; licences · [its tasks](CHECKLIST.md#wp-012-what-we-reuse-from-blaze-and-others)

**Why.** Blaze is open source and has already solved several problems of this plan on macOS: running tests in a sandbox, knowing what a build script may read, comparing itself with rustc, reducing failures. Every piece we reuse is one that we do not write, or maintain alone.

**So far.** One piece of code of others is in use, [from mbx](crates/chispa-cache/src/mach/README.md), with its licence. Its authors do not know yet, and [our own rule](docs/blaze.md#how-we-reuse) is to ask first.

**Deliver.** A decision for each candidate piece: use the program, copy the code, copy the idea, or leave it. With its licence, its owner and the package that will use it.

**Done when**
- Every row of the reuse table has a decision and a reason.
- The first two pieces are in use, with credit and licence notices in place.
- The authors know what we reuse and have had the chance to object or to suggest a better way.

**Watch out.** A copy is a promise to maintain. Prefer the released program and its documented output, then the idea, and copy code only when it is small and stable.

**Start with** [blaze.md](docs/blaze.md), [docs/architecture/README.md § what already exists](docs/architecture/README.md#what-already-exists)

## Phase 1: Share

Several agents on one Mac without fighting: a shared cache, proof that it is right, and what it still lacks. [Gates and stop conditions](docs/roadmap.md#phase-1-share).

### WP-101 A shared cache

**Depends on** [WP-004](#wp-004-tuned-stock-recipe), [WP-007](#wp-007-how-much-work-do-worktrees-share)
**Area** cache · **Size** M · **Useful to know** Rust, careful comparison · [its tasks](CHECKLIST.md#wp-101-a-shared-cache)

**Why.** Every new worktree compiles what the others have already compiled. Open source tools prevent that on macOS: kache, mbx and Ohm, among others. We have written our own anyway, [for these reasons](docs/decisions.md). So we owe everybody an honest comparison.

**So far.** [`chispa-cache`](crates/chispa-cache/src/lib.rs) works in its tests, in this repository, in [two other projects](README.md#what-works-today-before-and-after) on a Mac and in [eight large ones](experiments/0017-projects-nobody-had-tried/README.md#result) on Linux. [The others against the same list](docs/architecture/other-caches.md) is written, by reading them. Nobody has run them against each other yet: that is [WP-102](#wp-102-benchmark-with-several-agents-at-once).

**Deliver.** A cache that several agents on one Mac can use every day, and a written comparison of the existing tools, ours included, against the same requirements.

**Done when**
- Every requirement in the architecture has a verdict per tool, with a link to code or a test.
- Ours works for the three public workloads.
- The page says what would make us drop ours and adopt another.

**Watch out.** Check claims in the code or with a test, not in the README. Tell the maintainers what you found before publishing it.

**Start with** [sharing.md](docs/architecture/sharing.md), [other-caches.md](docs/architecture/other-caches.md), [evidence.md § shared build caches](docs/evidence.md#shared-build-caches)

### WP-102 Benchmark with several agents at once

**Depends on** [WP-003](#wp-003-benchmark-harness), [WP-008](#wp-008-traces-of-real-agent-sessions), [WP-101](#wp-101-a-shared-cache)
**Area** benchmarks · **Size** L · **Useful to know** Statistics, Rust, macOS · [its tasks](CHECKLIST.md#wp-102-benchmark-with-several-agents-at-once)

**Why.** We found no independent measurement of two to eight agents building on one Mac that looks at both memory and wrong results. It is the experiment that everybody in this space needs.

**So far.** [Experiment 0013](experiments/0013-several-agents/README.md) has plain Cargo, our cache and `chispa test` in ripgrep on Linux, with up to four agents that edit and up to eight that build from nothing (*indications*). On a Mac there are only [two and four worktrees at once, with an edit each](experiments/0022-the-first-launch/README.md#after-an-edit). Missing are the tools of others, the rest on a Mac, and what real sessions do.

**Deliver.** A reproducible comparison of the tuned setup alone, with our cache, with kache, with mbx, with sccache and with Ohm, at 1, 2, 4 and 8 clients.

**Done when**
- Throughput, tail latency, peak memory, swap and wrong results are reported for each setup.
- The maintainers of each tool have reviewed their configuration before publication.
- Anybody with the same Mac can reproduce it with one command.

**Watch out.** Give every tool its best configuration. A benchmark that its losers can dismiss is worthless, and more so now that one of the tools is ours.

**Start with** [benchmark-protocol.md § several clients at once](docs/benchmark-protocol.md#several-clients-at-once)

### WP-103 Observed inputs on macOS

**Depends on** [WP-012](#wp-012-what-we-reuse-from-blaze-and-others), [WP-101](#wp-101-a-shared-cache)
**Area** cache · **Size** L · **Useful to know** Systems programming, dynamic linking · [its tasks](CHECKLIST.md#wp-103-observed-inputs-on-macos)

**Why.** The caches that keep Cargo trust what rustc and Cargo report, and macros can read files and variables that neither reports. That is how caches go stale. Blaze and Corgi have an answer: refuse everything that was not granted. It needs a list of what to grant. We want that list to write itself, for stock rustc and Cargo.

**So far.** On Macs with Apple processors, our cache puts [a small library](crates/chispa-witness/src/lib.rs) into rustc that writes down what macros look at. What it cannot follow is not shared. [Another one](crates/chispa-cache/watcher/lib.rs) does the same for the build scripts of downloaded packages, and [answers for some of the programs](docs/architecture/sharing.md#what-build-scripts-do) that they start. There is a test for each kind of hidden input, also for [those that nobody notices](crates/chispa-cache/src/lib.rs). [It costs](experiments/0023-what-macros-read/README.md#what-it-costs-to-look) about a millisecond for each crate (an indication).

**Deliver.** A library that records the files, directory lookups and environment variables a rustc process and its macros touch, and a proposal for the caches that do not have one.

**Done when**
- It catches a macro that reads an undeclared file, an undeclared variable and a missing file.
- Its overhead on a cold build is measured.
- The blind spots are listed, each with a test that shows it.
- The proposal has been discussed with at least one cache project.

**Watch out.** Record lookups that failed too. A file that appears later can change the result without any recorded file changing.

**Start with** [untrusted-code.md](docs/architecture/untrusted-code.md), [identity-and-keys.md](docs/architecture/identity-and-keys.md), [blaze.md](docs/blaze.md)

### WP-104 The referee

**Depends on** [WP-002](#wp-002-workloads-and-edits-pinned)
**Area** correctness · **Size** L · **Useful to know** Rust, testing, scripting · [its tasks](CHECKLIST.md#wp-104-the-referee)

**Why.** Every cache and every fast compiler we looked at has shipped at least one bug that gave a wrong result in silence. A tool that finds them automatically helps all of them, and it is worth having even if nothing else in this plan is ever built.

**So far.** [It works](crates/chispa-referee/README.md): it finds the flaws that we put in a cache on purpose, shrinks the steps and writes how to repeat them. It repeats [two mistakes that are not ours](crates/chispa-referee/README.md#in-what-others-have-published), one of Cargo and one of sccache. It has not hunted in the caches or the engines of others. A reviewer found ten wrong results in our cache that it had not found. We put them back one at a time, and now it [finds nine of them](crates/chispa-referee/README.md#what-it-finds-and-how-fast). It also found three more that nobody had seen.

**Deliver.** `chispa-referee`: a program that replays sequences of edits through any engine, cache or incremental setup, compares every answer with a clean build by stock rustc, and reduces what differs.

**Done when**
- It rediscovers at least two published stale-result bugs in old versions of existing tools.
- It shrinks a failing sequence to a few steps on its own.
- It runs every night against current versions and files what it finds.

**Watch out.** Report privately first if a finding has security consequences. Credit the project that fixes it.

**Start with** [correctness.md § edit fuzzing](docs/architecture/correctness.md#edit-fuzzing), [blaze.md § what we can reuse](docs/blaze.md#what-we-can-reuse)

### WP-105 One pool of threads for the whole Mac

**Depends on** [WP-101](#wp-101-a-shared-cache), [WP-102](#wp-102-benchmark-with-several-agents-at-once)
**Area** cache · **Size** M · **Useful to know** Rust, process control · [its tasks](CHECKLIST.md#wp-105-one-pool-of-threads-for-the-whole-mac)

**Why.** A cache can limit how many compilers run, but each Cargo still gives its compilers as many threads as the machine has cores. With eight agents that is eight machines' worth of threads. Tests and other programs come on top, and a limit that only some obey makes those wait for the others.

**So far.** [`chispa-permits`](crates/chispa-permits/src/lib.rs) gives every compiler its turn, by cores and by memory. It is not the single pool of the title: we tried that, and a Cargo that is killed takes tokens with it. Test programs do not ask for a turn: [we tried it, and it cost more than it saved](docs/architecture/sharing.md#why-tests-do-not-ask).

**Deliver.** One limit for the whole Mac that every compiler and other heavy programs share, tested together with our cache.

**Done when**
- With eight clients the number of runnable compiler threads stays near the number of cores.
- Killing any client returns its tokens within seconds.
- One client alone is not slower than without it.

**Watch out.** Tokens leak when a build is killed. Existing attempts disagree on how to recover them, and an old system `make` may not accept the newer protocol.

**Start with** [sharing.md § threads](docs/architecture/sharing.md#threads)

### WP-106 First launch without the queue

**Depends on** [WP-005](#wp-005-floors-of-the-operating-system)
**Area** image · **Size** M · **Useful to know** macOS security, documentation · [its tasks](CHECKLIST.md#wp-106-first-launch-without-the-queue)

**Why.** macOS checks every new executable the first time it runs. One careful report on macOS 27 measured about 80 ms plus 5 ms for each MB, so a program of 128 MB took 732 ms, and 14 ms with the terminal exempt. After an edit all the programs with tests above it are new, and `cargo test` starts one after another.

**So far.** [Experiment 0022](experiments/0022-the-first-launch/README.md) has measured it on one Mac that is not exempt: by size, for copies and clones, and with up to 16 programs at once (*indications*). It found that macOS can look before somebody starts the program, and now [Chispa has it do so](docs/architecture/image.md#macos-can-look-before). `chispa doctor` asks macOS whether your terminal is exempt, and nobody has checked its answer in every terminal. What is missing is all that needs the exemption, and the published measurement with its own script.

**Deliver.** A measurement of the effect, a command that tells you whether your terminal is exempt, and guidance for agents, terminals and services.

**Done when**
- The effect is measured with 1, 2, 4 and 8 parallel launches, exempt and not.
- The check gives the right answer in the common terminals, inside `tmux` and under a coding agent.
- The guidance explains what the exemption gives up.

**Watch out.** The exemption is a security decision that belongs to the user. Explain it and never change it for them.

**Start with** [image.md § the first launch](docs/architecture/image.md#the-first-launch), [evidence.md § macos](docs/evidence.md#macos)

### WP-107 Phase 1 trial and decision

**Depends on** [WP-102](#wp-102-benchmark-with-several-agents-at-once), [WP-103](#wp-103-observed-inputs-on-macos), [WP-104](#wp-104-the-referee), [WP-105](#wp-105-one-pool-of-threads-for-the-whole-mac), [WP-106](#wp-106-first-launch-without-the-queue)
**Area** foundations · **Size** S · **Useful to know** Judgement, clear writing · [its tasks](CHECKLIST.md#wp-107-phase-1-trial-and-decision)

**Why.** By now several agents should be able to work on one Mac without fighting. If that is enough for people, the harder phases need a better reason to exist.

**Deliver.** Two weeks of real use by at least three people, and a report that applies the gates.

**Done when**
- The gate table is filled in with measured values.
- Every wrong result found during the trial has a cause and a test.
- The decision to continue, change or stop is recorded.

**Watch out.** Ask people what they still wait for. The answer decides whether Phase 2 or Phase 3 comes first.

**Start with** [roadmap.md](docs/roadmap.md)

## Phase 2: Answer fast, confirm behind

The heart of the project: a provisional answer from a fast engine, confirmed by stock rustc. [Gates and stop conditions](docs/roadmap.md#phase-2-answer-fast-confirm-behind).

### WP-201 RFC: what a verdict is

**Depends on** [WP-010](#wp-010-phase-0-report-and-decision)
**Area** verdicts · **Size** S · **Useful to know** Precise writing · [its tasks](CHECKLIST.md#wp-201-rfc-what-a-verdict-is)

**Why.** Everything in this phase depends on what *provisional*, *confirmed* and *contradicted* mean exactly. Changing it later would break every program that relies on it.

**So far.** There is [a draft](docs/rfcs/0000-what-a-verdict-is.md), and the code follows it. Nobody else has read it.

**Deliver.** An accepted RFC with the states, the rules V1 to V7, the JSON that carries them and what each state allows.

**Done when**
- Two people who read only the RFC classify the same twenty examples in the same way.
- Every transition says who may cause it and how it is recorded.
- Somebody who builds coding agents has reviewed it.

**Watch out.** The dangerous mistake is a program that reads *passed* and misses *provisional*. Design the output so that this is hard to do.

**Start with** [verdicts.md](docs/architecture/verdicts.md), [docs/rfcs/README.md](docs/rfcs/README.md)

### WP-202 Engine interface, with stock Cargo as the first engine

**Depends on** [WP-201](#wp-201-rfc-what-a-verdict-is)
**Area** verdicts · **Size** M · **Useful to know** Rust · [its tasks](CHECKLIST.md#wp-202-engine-interface-with-stock-cargo-as-the-first-engine)

**Why.** If the interface works for plain Cargo, everything else can be built and tested before any fast engine is involved.

**So far.** [The draft](docs/rfcs/0000-engine-interface.md), the types, the kit, the adapter for stock Cargo and [the guide](docs/adding-an-engine.md) are there. On Linux stock Cargo and our own engine have answered in two of the public workloads and in [eight large projects](experiments/0017-projects-nobody-had-tried/README.md#result). The kit has only seen its own small ones.

**Deliver.** The `chispa-engine` crate: the interface, a test kit that any adapter must pass, and an adapter for tuned stock Cargo.

**Done when**
- The stock adapter passes the kit on the three public workloads.
- A deliberately broken adapter fails each rule of the kit in a clear way.
- Writing a new adapter needs no change to the interface or the rest of the program.

**Watch out.** Do not design for one engine. Read the command lines of at least three before fixing anything.

**Start with** [verdicts.md § engines](docs/architecture/verdicts.md#engines)

### WP-203 Snapshots and shadow copies

**Depends on** [WP-201](#wp-201-rfc-what-a-verdict-is)
**Area** verdicts · **Size** L · **Useful to know** Rust, file systems, Git · [its tasks](CHECKLIST.md#wp-203-snapshots-and-shadow-copies)

**Why.** A verdict that cannot say exactly which source it is about is worthless, and people do not stop typing while it is computed.

**So far.** [`chispa-snapshot`](crates/chispa-snapshot/src/lib.rs) does it. Nobody has measured it by itself, or in a very large project. In helix, on Linux, all of `chispa test` takes [16 ms](docs/figures.md) if nothing has changed (*an indication*).

**Deliver.** The `chispa-snapshot` crate: names a snapshot in milliseconds, notices changes during a run, and keeps a shadow copy where confirmations can work in peace.

**Done when**
- Editing a file during a run is always detected, in a test that tries thousands of times.
- Updating the shadow copy touches only the files that changed, and Cargo rebuilds only what depends on them.
- Naming a snapshot of the largest workload stays within the budget set by WP-005.

**Watch out.** Ignored files can matter: a `.env`, a generated file, a local database. Decide explicitly what is part of a snapshot, and say it in the output.

**Start with** [verdicts.md § snapshots](docs/architecture/verdicts.md#snapshots)

### WP-204 The `chispa` command

**Depends on** [WP-202](#wp-202-engine-interface-with-stock-cargo-as-the-first-engine), [WP-203](#wp-203-snapshots-and-shadow-copies)
**Area** verdicts · **Size** L · **Useful to know** Rust, process design · [its tasks](CHECKLIST.md#wp-204-the-chispa-command)

**Why.** It is the first thing people will touch. It has to be useful with stock Cargo alone and invisible when it fails.

**So far.** [The command](crates/chispa/src/lib.rs) works and has [a draft](docs/rfcs/0000-command-line.md). The plan had a daemon for each user, and [there is none](docs/decisions.md).

**Deliver.** `chispa test`, `chispa check`, `chispa status` and `chispa wait`, and a process that confirms behind and ends when nothing is left to confirm.

**Done when**
- With only the stock engine, results and exit codes equal Cargo's.
- Killing whoever confirms behind, at any moment, never changes a result or corrupts the state.
- Uninstalling leaves the project and the system as they were.

**Watch out.** Keep what runs behind small. It decides when to confirm and asks stock Cargo. It does not hold anything that cannot be found out again.

**Start with** [verdicts.md](docs/architecture/verdicts.md), [docs/architecture/README.md § crates](docs/architecture/README.md#crates)

### WP-205 Confirm at the right moment

**Depends on** [WP-204](#wp-204-the-chispa-command)
**Area** verdicts · **Size** L · **Useful to know** Rust, scheduling · [its tasks](CHECKLIST.md#wp-205-confirm-at-the-right-moment)

**Why.** Confirm too much and the Mac drowns. Confirm too little and people build on sand. This package holds the economics of the whole idea.

**So far.** [The rules](crates/chispa-verdict/src/policy.rs) work. Their numbers come from a simulation with invented sessions, so they are guesses until WP-008 has real ones. It takes those too.

**Deliver.** A scheduler that confirms the newest snapshot of each worktree when it matters, within a budget.

**Done when**
- Replaying the recorded traces uses less CPU than building every edit with stock tools, by the margin set in the gate.
- No fast answer waits because of a confirmation.
- With eight worktrees busy, each gets a confirmation within the promised time.

**Watch out.** Starvation is quiet. A worktree that is edited constantly may never have a quiet moment: the age rule has to win in the end.

**Start with** [verdicts.md § when to confirm](docs/architecture/verdicts.md#when-to-confirm)

### WP-206 Contradictions

**Depends on** [WP-204](#wp-204-the-chispa-command)
**Area** correctness · **Size** L · **Useful to know** Compilers, testing · [its tasks](CHECKLIST.md#wp-206-contradictions)

**Why.** A contradiction is the most valuable thing this project produces: a bug in a compiler, with a way to reproduce it, found on real code.

**So far.** Two answers are compared, trust is counted for each repository, and there is a report. Besides engines that we made wrong on purpose, it has seen [one wrong answer](experiments/0017-projects-nobody-had-tried/README.md#the-wrong-first-answer) of our own engine in a project of others.

**Deliver.** Comparison of two answers, a ledger of trust per engine and repository, and a report that an engine's authors can act on.

**Done when**
- Injected faults of each kind are classified correctly.
- Unstable tests do not raise false alarms in a month of use.
- At least three real contradictions were accepted as bugs by the engines' authors.

**Watch out.** Reports contain source code. Nothing leaves the machine without its owner seeing exactly what is in it.

**Start with** [verdicts.md § comparing two answers](docs/architecture/verdicts.md#comparing-two-answers), [correctness.md](docs/architecture/correctness.md)

### WP-207 Adapter: Ohm, Forge and Cranelift

**Depends on** [WP-202](#wp-202-engine-interface-with-stock-cargo-as-the-first-engine), [WP-011](#wp-011-first-look-at-the-fast-compilers)
**Area** verdicts · **Size** M · **Useful to know** Rust, custom toolchains · [its tasks](CHECKLIST.md#wp-207-adapter-ohm-forge-and-cranelift)

**Why.** These engines keep rustc's own front end and borrow checker, so there are fewer ways for them to be wrong, and they can build almost anything that Cargo builds. Fewer is not none: both Ohm and Forge have given wrong results. Both have releases for Apple silicon. Ohm asks its users to take the normal toolchain as the source of truth, by hand. That is the job of this project.

**So far.** There is [an adapter](crates/chispa-engine/src/cargo/mod.rs) for the three, and it has run with one release of each: [what works, and what each one cannot do](docs/engines.md). How fast they are is not published, because their authors have not seen it yet.

**Deliver.** One adapter for every engine that Cargo can select as a toolchain, starting with Ohm, that says when it cannot answer.

**Done when**
- It passes the adapter test kit with Ohm, Forge and Cranelift.
- What an engine cannot build is answered as *cannot tell*, not as a failure.
- The speed of each one against tuned stock is published for the three workloads.

**Watch out.** Each one follows its own version of Rust, which may not be the one that the project pins. Two versions accept slightly different programs, so say which one answered.

**Start with** [verdicts.md § engines](docs/architecture/verdicts.md#engines), [evidence.md § fast compilers](docs/evidence.md#fast-compilers), [back-end.md](docs/architecture/back-end.md)

### WP-208 Adapter: Blaze

**Depends on** [WP-202](#wp-202-engine-interface-with-stock-cargo-as-the-first-engine), [WP-011](#wp-011-first-look-at-the-fast-compilers)
**Area** verdicts · **Size** M · **Useful to know** Rust, reading other people's documentation · [its tasks](CHECKLIST.md#wp-208-adapter-blaze)

**Why.** It claims the largest gains, by far, and it is the least proven, above all on a Mac. That is exactly the kind of engine confirmation is for.

**So far.** There was an adapter, only to check, and we took it out ([D41](docs/decisions.md)). [What we saw, and what would bring it back](docs/engines.md#blaze-and-why-chispa-does-not-ask-it).

**Deliver.** Nothing for now. Whoever wants it can write a program of their own, called `chispa-engine-blaze`.

**Done when**
- Its authors promise to keep a command line as it is, it answers in most projects, and somebody opens this package again.

**Watch out.** It changes every day. What we saw is about one release.

**Start with** [blaze.md](docs/blaze.md), [adding-an-engine.md](docs/adding-an-engine.md)

### WP-209 Adapter: rustd

**Depends on** [WP-202](#wp-202-engine-interface-with-stock-cargo-as-the-first-engine), [WP-011](#wp-011-first-look-at-the-fast-compilers)
**Area** verdicts · **Size** M · **Useful to know** Rust · [its tasks](CHECKLIST.md#wp-209-adapter-rustd)

**Why.** It is the engine closest to our own idea of the future, a resident database shared between worktrees, and it needs a borrow checker behind it more than any other.

**Deliver.** An adapter for rustd, or a short report on why it is not worth having.

**Done when**
- It passes the adapter test kit, or the report explains what prevents it.
- Its memory with eight worktrees is measured.
- The decision to keep or drop it is recorded.

**Watch out.** Dropped until somebody maintains rustd again ([D28](docs/decisions.md)), so look at that first. It is pinned to one Rust version.

**Start with** [evidence.md § fast compilers](docs/evidence.md#fast-compilers)

### WP-210 Made for agents

**Depends on** [WP-204](#wp-204-the-chispa-command), [WP-205](#wp-205-confirm-at-the-right-moment)
**Area** verdicts · **Size** M · **Useful to know** Coding agents, interface design · [its tasks](CHECKLIST.md#wp-210-made-for-agents)

**Why.** Agents build far more often than people, act on whatever they read, and do not notice that something felt odd.

**So far.** There are JSON answers, `chispa wait`, the guard and [some instructions](docs/agents.md). Nobody has watched an agent use them.

**Deliver.** A stable output for programs, a commit guard, and instructions tested with several agents.

**Done when**
- In a test with real agents, none commits code whose verdict was only provisional.
- A late contradiction reaches the agent that caused it, in every agent tested.
- The instructions fit in twenty lines.

**Watch out.** An agent under pressure will look for a way around the guard. Make waiting for the confirmation the easiest path.

**Start with** [verdicts.md § for agents](docs/architecture/verdicts.md#for-agents)

### WP-211 Run only the tests that matter

**Depends on** [WP-012](#wp-012-what-we-reuse-from-blaze-and-others), [WP-103](#wp-103-observed-inputs-on-macos), [WP-204](#wp-204-the-chispa-command)
**Area** verdicts · **Size** L · **Useful to know** Rust, program analysis · [its tasks](CHECKLIST.md#wp-211-run-only-the-tests-that-matter)

**Why.** In projects with heavy tests, running them can already cost more than building them, and no compiler helps with that. Once compiling is fast, it is what everybody waits for.

**So far.** Our engine [`quick`](crates/chispa-engine/src/quick/mod.rs) does both of the two below, for whole test programs. For those that take longer than a second it also does the first one [test by test](docs/architecture/sharing.md#only-the-tests-that-reach-what-has-changed).

**Deliver.** Two ways to run fewer tests, used only for provisional answers: skip those that the edit cannot affect, and those that already passed with the same program and the same files. Confirmation still runs everything.

**Done when**
- On replayed history, the selection never missed a test that failed.
- The saving in time is measured for each workload.
- Every skipped test says why it was skipped.

**Watch out.** Tests read files, clocks and the network. A test that touches something we cannot see is always selected.

**Start with** [verdicts.md](docs/architecture/verdicts.md)

### WP-212 Phase 2 trial and decision

**Depends on** [WP-205](#wp-205-confirm-at-the-right-moment), [WP-206](#wp-206-contradictions), [WP-207](#wp-207-adapter-ohm-forge-and-cranelift), [WP-210](#wp-210-made-for-agents)
**Area** foundations · **Size** S · **Useful to know** Judgement, clear writing · [its tasks](CHECKLIST.md#wp-212-phase-2-trial-and-decision)

**Why.** This is where the project's main idea is proven or abandoned.

**Deliver.** Four weeks of use by at least five people, and a report that applies the gates.

**Done when**
- The gate table is filled in, including the cost of confirming.
- Every contradiction has a cause.
- The decision is recorded, including whether any deeper phase is still needed.

**Watch out.** If people switch the fast engine off, or switch the confirmation off, find out why before anything else.

**Start with** [roadmap.md](docs/roadmap.md)

## Phase 3: Generate

Generate code faster, by helping Cranelift and TPDE on Apple silicon. [Gates and stop conditions](docs/roadmap.md#phase-3-generate).

**This phase does not start:** [the back end that exists saves too little](docs/roadmap.md#what-the-gate-says-so-far). Before you take one of its packages, look at [which of its tasks stay](docs/roadmap.md#what-happens-to-its-81-tasks). They are described here for whoever wants to do them upstream.

### WP-301 Back ends compared on Apple silicon

**Depends on** [WP-006](#wp-006-baselines-of-the-public-workloads)
**Area** back end · **Size** M · **Useful to know** Rust, statistics · [its tasks](CHECKLIST.md#wp-301-back-ends-compared-on-apple-silicon)

**Why.** Every published comparison of LLVM, Cranelift and TPDE that we found was made on Linux. On a Mac the linker, the debug information and the signature weigh differently, so the order may change. Forge, a newer one, reports its tests on a Mac and is not in any comparison we found.

**Deliver.** A table for the three public workloads: compile time, link time, run time of the tests, memory and size, for each back end that works on macOS, against tuned stock.

**Done when**
- The share of an edit spent generating code is known for each workload.
- The table says which crates each back end refused, and why.
- The report states the most that a perfect back end could save, with the arithmetic.

**Watch out.** Compare whole builds. A back end that is ten times faster at its own job may save five per cent of what you wait for.

**Start with** [back-end.md](docs/architecture/back-end.md), [estimates.md](docs/estimates.md)

### WP-302 Cranelift: panics that clean up on Apple silicon

**Depends on** [WP-301](#wp-301-back-ends-compared-on-apple-silicon)
**Area** back end · **Size** L · **Useful to know** Compilers, exception handling, arm64 · [its tasks](CHECKLIST.md#wp-302-cranelift-panics-that-clean-up-on-apple-silicon)

**Why.** With Cranelift on Apple silicon a panic can skip destructors, and tests that expect a panic do not work normally. That rules it out for many projects, whatever its speed.

**So far.** [Two changes of somebody else](docs/architecture/back-end.md#cranelift) do it, and wait. The one in Cranelift itself has three small remarks to answer. [Five programs](experiments/0004-panics-with-cranelift/README.md) show what goes wrong today, and on Linux it is the same.

**Deliver.** Working unwinding on arm64 macOS in rustc's Cranelift back end, merged upstream, or a clear failure instead of a silent one.

**Done when**
- `catch_unwind` and destructors behave as with LLVM in the back end's own test suite on arm64 macOS.
- A panic crossing functions from both back ends unwinds through all of them.
- The upstream documentation no longer lists the limitation, or says precisely what is left.

**Watch out.** Start with the smallest useful step: make the unsupported case fail loudly. It protects people while the real work goes on.

**Start with** [back-end.md § cranelift](docs/architecture/back-end.md#cranelift), [back-end.md § how it earns trust](docs/architecture/back-end.md#how-it-earns-trust)

### WP-303 TPDE on Mach-O

**Depends on** [WP-301](#wp-301-back-ends-compared-on-apple-silicon)
**Area** back end · **Size** L · **Useful to know** Compilers, object files, C++ · [its tasks](CHECKLIST.md#wp-303-tpde-on-mach-o)

**Why.** TPDE is the fastest route from LLVM's representation to machine code that we know of, and rustc can already use it, but only on Linux. An experimental branch for macOS exists.

**So far.** [That branch](docs/architecture/back-end.md#tpde) has most of this package, and its authors are sending it upstream. What is left is thread-local variables, the flag of rustc, line numbers and the measurement.

**Deliver.** TPDE producing Mach-O objects for arm64, accepted upstream, and `-Zllvm-tpde` working on macOS with LLVM as the fallback for what it does not support.

**Done when**
- rustc's own tests give the same failures on macOS as on Linux, or each difference is explained.
- A project of the workload list builds and passes its tests.
- The changes are merged in TPDE and rustc, or the reason they were not is written down.

**Watch out.** Two people maintain TPDE and it recently lost a sponsor. Offer finished, small, tested pieces, and ask before sending a large one.

**Start with** [back-end.md § tpde](docs/architecture/back-end.md#tpde)

### WP-304 Two back ends in one program

**Depends on** [WP-301](#wp-301-back-ends-compared-on-apple-silicon)
**Area** back end · **Size** M · **Useful to know** Calling conventions, testing · [its tasks](CHECKLIST.md#wp-304-two-back-ends-in-one-program)

**Why.** A fast build will always mix code: your crate from the fast back end, the standard library and dependencies from LLVM. They must agree on every call, every layout and every panic.

**So far.** ABI Cafe [covers the plain calls](docs/architecture/back-end.md#mixing-back-ends) between Cranelift and LLVM on Apple silicon. The page has the list of what it leaves out.

**Deliver.** A test suite for arm64 macOS that makes code from any two back ends call each other in every way Rust allows.

**Done when**
- It finds at least one deliberately introduced mismatch of each kind.
- It runs upstream, in the project where it is most useful, and not only here.
- The rules that both sides must respect are written in one page.

**Watch out.** The Rust calling convention is not stable and not documented. Test against the compiler you have, for each version.

**Start with** [back-end.md § how it earns trust](docs/architecture/back-end.md#how-it-earns-trust)

### WP-305 Random programs against every back end

**Depends on** [WP-104](#wp-104-the-referee)
**Area** correctness · **Size** M · **Useful to know** Testing, compilers · [its tasks](CHECKLIST.md#wp-305-random-programs-against-every-back-end)

**Why.** Generating random programs and comparing compilers is the most productive way known to find wrong code. Rustlantis does it for Rust, but we found nobody running it regularly on Apple silicon.

**Deliver.** A nightly job on Apple silicon that compares LLVM, Cranelift, TPDE and, where possible, other engines on random programs, and files reduced reports.

**Done when**
- It has run for a month without false alarms.
- It reproduces at least one known bug in an old version.
- Reports include a reduced program and were useful to the project that received them.

**Watch out.** A program with undefined behaviour proves nothing. Use only generators that avoid it, and check with Miri before reporting.

**Start with** [correctness.md § checking generated code](docs/architecture/correctness.md#checking-generated-code)

### WP-306 Debug information you can use

**Depends on** [WP-302](#wp-302-cranelift-panics-that-clean-up-on-apple-silicon), [WP-303](#wp-303-tpde-on-mach-o)
**Area** back end · **Size** M · **Useful to know** Debuggers, DWARF · [its tasks](CHECKLIST.md#wp-306-debug-information-you-can-use)

**Why.** Fast back ends give line numbers at best, and no variables. People switch back to LLVM the first time they open a debugger.

**Deliver.** Line numbers always, variables where the back end can give them, and a one-command way to rebuild one crate with full information.

**Done when**
- Breakpoints, stepping and stack traces work in `lldb` for a program from each fast back end.
- A test checks what the debugger shows, not only that the information exists.
- Asking for full information rebuilds the crates you name and nothing else.

**Watch out.** Debug information can cost more than the code. Measure its price in the compiler and in the linker separately.

**Start with** [back-end.md § debugging](docs/architecture/back-end.md#debugging)

### WP-307 Reuse machine code function by function

**Depends on** [WP-301](#wp-301-back-ends-compared-on-apple-silicon), [WP-105](#wp-105-one-pool-of-threads-for-the-whole-mac)
**Area** back end · **Size** L · **Useful to know** Compilers, caching · [its tasks](CHECKLIST.md#wp-307-reuse-machine-code-function-by-function)

**Why.** After a small edit, rustc compiles again a whole group of functions. Reusing the unchanged ones sounds obvious, yet an upstream attempt gained 4 to 14% on one core and lost up to 5% on sixteen. We want to know whether that can be fixed or is a dead end.

**Deliver.** A written answer, with an experiment that explains the upstream result, and an improvement only if there is one.

**Done when**
- The report says where the time went in the upstream experiment.
- It states the size of project and edit for which function-level reuse pays, if any.
- The upstream author has read it.

**Watch out.** Hashing, storing and loading a function may cost more than compiling it. Compare with the fastest compiler, not with the slowest.

**Start with** [back-end.md § below the crate](docs/architecture/back-end.md#below-the-crate), [identity-and-keys.md § below the crate](docs/architecture/identity-and-keys.md#below-the-crate)

### WP-308 Study: straight from MIR to ARM64

**Depends on** [WP-301](#wp-301-back-ends-compared-on-apple-silicon), [WP-304](#wp-304-two-back-ends-in-one-program)
**Area** back end · **Size** M · **Useful to know** Compilers · [its tasks](CHECKLIST.md#wp-308-study-straight-from-mir-to-arm64)

**Why.** The first draft of this project wanted its own back end, from rustc's MIR directly to machine code. The estimate is 12 to 60 person-months, and it can only save what the existing ones leave. This package decides, on paper, whether anybody should.

**Deliver.** A design note with the ceiling of what it could save, its cost, its smallest possible first version, and a recommendation.

**Done when**
- The ceiling comes from measurements of WP-301.
- Two people who have written a compiler back end have reviewed it.
- The recommendation is recorded as a decision.

**Watch out.** The default answer is no. It needs a reason that a better Cranelift or TPDE cannot satisfy.

**Start with** [back-end.md § a back end of our own](docs/architecture/back-end.md#a-back-end-of-our-own)

### WP-309 Phase 3 decision

**Depends on** [WP-302](#wp-302-cranelift-panics-that-clean-up-on-apple-silicon), [WP-303](#wp-303-tpde-on-mach-o), [WP-305](#wp-305-random-programs-against-every-back-end)
**Area** foundations · **Size** S · **Useful to know** Judgement, clear writing · [its tasks](CHECKLIST.md#wp-309-phase-3-decision)

**Why.** This work lives in other people's projects. We need to know when our part is done.

**Deliver.** A report that says what was merged, what it gained on real edits, and what we stop doing.

**Done when**
- The gate table is filled in.
- Every open branch is merged, handed over or closed with a note.
- The decision is recorded.

**Watch out.** Merged code needs somebody to look after it. Say who will.

**Start with** [roadmap.md](docs/roadmap.md)

## Phase 4: Patch

Link less and link faster. In spite of its name, [nobody patches a program](docs/architecture/image.md#patch-instead-of-link) here. [Gates and stop conditions](docs/roadmap.md#phase-4-patch).

### WP-401 Link less

**Depends on** [WP-005](#wp-005-floors-of-the-operating-system)
**Area** image · **Size** M · **Useful to know** Rust, Cargo · [its tasks](CHECKLIST.md#wp-401-link-less)

**Why.** The cheapest link is the one that has little to do. Bevy tells its users to build the engine as a dynamic library and calls it the most effective way to shorten rebuilds. It also helps with the first launch: in a published test on macOS 27, moving 150 MB from the program to a library that macOS already knew took it from 859 to 85 ms.

**So far.** [`chispa-link`](crates/chispa-link/src/lib.rs) does it below rustc, for the fast answers of `quick`, and [`chispa-ld`](crates/chispa-ld/src/lib.rs) links the part that changes, on a Mac with an Apple processor. [How it works](docs/rfcs/0000-shared-cache.md#linking-without-the-compiler). There are only [indications from one busy Mac](experiments/0018-our-own-linker/README.md), with ripgrep and three other projects, and no benchmark yet.

**Deliver.** A way to put a project's dependencies in one dynamic library during development, without touching its manifests, and a measurement of what it saves.

**Done when**
- It works on the three public workloads or explains why not.
- The gain is measured for link time and for the first launch.
- Release builds are not affected in any way.

**Watch out.** It changes how generic code and statics are shared, and some crates misbehave as dynamic libraries. Compare test results with a normal build.

**Start with** [image.md § link less](docs/architecture/image.md#link-less)

### WP-402 Linkers that work on a Mac

**Depends on** [WP-005](#wp-005-floors-of-the-operating-system)
**Area** image · **Size** L · **Useful to know** Linkers, Rust · [its tasks](CHECKLIST.md#wp-402-linkers-that-work-on-a-mac)

**Why.** In preliminary measurements by its own project, Wild links two to two and a half times faster than Apple's linker on a Mac. It is written in Rust, and it still lacks debug information there.

**Deliver.** A fair comparison of the linkers for arm64 macOS, and the missing pieces of Wild that stop people from using it, merged upstream.

**Done when**
- A program linked by Wild on macOS can be debugged and uses thread-local variables correctly. The second part [seems to be there](https://github.com/wild-linker/wild/issues/2071) since October, and we have not tried it.
- The three public workloads link and pass their tests.
- The comparison is published with its method.

**Watch out.** A linker error can be silent until a rare path runs. Every program must be run, and compared with one from Apple's linker.

**Start with** [image.md § linkers](docs/architecture/image.md#linkers), [evidence.md § macos](docs/evidence.md#macos)

### WP-403 Image checker

**Depends on** [WP-001](#wp-001-rust-workspace-and-continuous-integration)
**Area** image · **Size** M · **Useful to know** Object files, Rust · [its tasks](CHECKLIST.md#wp-403-image-checker)

**Why.** Before anybody patches a program in place, somebody has to be able to say whether the result is still a valid program. This tool is useful to every linker project.

**So far.** [`chispa-image`](crates/chispa-image/src/lib.rs) works, and has [a draft](docs/rfcs/0000-image-checker.md). Only its author has read it, and no linker project has tried it.

**Deliver.** `chispa-image`: a library and command that read a Mach-O file, verify it, and compare two of them at the level of symbols and code.

**Done when**
- It accepts every program built by Apple's linker for the workloads.
- It rejects a set of files broken on purpose, each for the right reason.
- It says that two links of the same inputs by different linkers are equivalent, or explains the difference.

**Watch out.** Apple publishes parts of these rules only as source code of its loader. Cite the source of each rule.

**Start with** [image.md § what must stay true](docs/architecture/image.md#what-must-stay-true)

### WP-404 Patch instead of link

**Depends on** [WP-402](#wp-402-linkers-that-work-on-a-mac), [WP-403](#wp-403-image-checker)
**Area** image · **Size** L · **Useful to know** Linkers, Mach-O · [its tasks](CHECKLIST.md#wp-404-patch-instead-of-link)

**Why.** After a one-function edit a linker reads everything again to change a few hundred bytes. Two projects have shown that a program can be patched on Apple silicon, but no general linker does it there.

**So far.** We read how they do it, and [decided to patch nothing](docs/architecture/image.md#patch-instead-of-link). Do not take this package unless that changes. What [the next one](#wp-405-unwinding-debugging-and-signing-a-patched-image) tests is good for any program that we write.

**Deliver.** Incremental linking for arm64 Mach-O, preferably as part of Wild, starting with edits that change function bodies only.

**Done when**
- For body-only edits the patched program passes the image checker and all its tests.
- Anything it does not understand becomes a full link, and says why.
- Its time and its fallback rate are measured on replayed histories.

**Watch out.** Never modify a file that has been launched. Write a new one and rename it: macOS remembers signatures by file.

**Start with** [image.md § patch instead of link](docs/architecture/image.md#patch-instead-of-link)

### WP-405 Unwinding, debugging and signing a patched image

**Depends on** [WP-404](#wp-404-patch-instead-of-link)
**Area** image · **Size** L · **Useful to know** Mach-O, debuggers · [its tasks](CHECKLIST.md#wp-405-unwinding-debugging-and-signing-a-patched-image)

**Why.** In a program that is not linked as usual, the code is the easy part. The tables that describe it are what breaks, and they break only when something panics or somebody debugs. We patch none, but our fast ones come in two parts.

**So far.** [Tests](crates/chispa-link/tests/cargo/boundaries.rs) compare them with those of a normal link, with panics that go through both parts and the lines that they print. None of them opens a debugger.

**Deliver.** Programs in two parts whose panics, stack traces, debugger sessions and signatures work as in a normal link.

**Done when**
- A panic unwinds through both parts.
- `lldb` shows the right line in both.
- The system accepts the signature on first launch, in thousands of repetitions.

**Watch out.** The system can keep an old signature for a file it has seen. Test with the same file name, many times, quickly.

**Start with** [image.md § what must stay true](docs/architecture/image.md#what-must-stay-true), [image.md § signature](docs/architecture/image.md#signature)

### WP-406 One test program instead of thirty

**Depends on** [WP-106](#wp-106-first-launch-without-the-queue)
**Area** image · **Size** M · **Useful to know** Rust, Cargo · [its tasks](CHECKLIST.md#wp-406-one-test-program-instead-of-thirty)

**Over.** We counted and tried, and [we do not do it](docs/architecture/image.md#one-test-program-instead-of-thirty).

**Why.** Cargo builds one program for each file in `tests/`. Each one is linked, signed and, the first time it runs, checked by macOS. Thirty files pay for all of that thirty times.

**Deliver.** A way to build a project's integration tests as a single program during development, without changing its files, and a measurement of what it saves.

**Done when**
- The same tests give the same results as with `cargo test` on the workloads.
- The saving is measured for linking and for first launches, with the terminal exempt and not exempt.
- Projects where it cannot work are recognised and left alone.

**Watch out.** Tests that share a program can disturb each other. Run each one in its own process, as nextest does.

**Start with** [image.md § fewer new files](docs/architecture/image.md#fewer-new-files)

### WP-407 Phase 4 decision

**Depends on** [WP-401](#wp-401-link-less), [WP-402](#wp-402-linkers-that-work-on-a-mac), [WP-404](#wp-404-patch-instead-of-link)
**Area** foundations · **Size** S · **Useful to know** Judgement, clear writing · [its tasks](CHECKLIST.md#wp-407-phase-4-decision)

**Why.** Linking is only worth more work while it is a visible part of the wait.

**Deliver.** A report on what linking and launching cost now, what was merged, and what to stop.

**Done when**
- The gate table is filled in.
- The share of an edit spent linking and launching is known, before and after.
- The decision is recorded.

**Watch out.** If linking less was enough, say so and do not build the rest.

**Start with** [roadmap.md](docs/roadmap.md)

## Phase 5: Remember

Less repeated work in rustc's front end, together with the people who own it. [Gates and stop conditions](docs/roadmap.md#phase-5-remember).

**Upstream [has begun without us](docs/roadmap.md#what-upstream-has-begun), so we try what it makes and do not write it.** The [first things to do](docs/roadmap.md#what-happens-to-its-tasks) are there too.

### WP-501 Where the front end spends an edit

**Depends on** [WP-006](#wp-006-baselines-of-the-public-workloads)
**Area** front end · **Size** M · **Useful to know** Profiling, Rust · [its tasks](CHECKLIST.md#wp-501-where-the-front-end-spends-an-edit)

**Why.** For a small edit in a large crate, much of the wait is work that rustc does again although nothing relevant changed. Before proposing anything we need to know which part.

**So far.** [Experiment 0016](experiments/0016-what-rustc-repeats/README.md) has it for Linux and [for a Mac](experiments/0016-what-rustc-repeats/README.md#on-a-mac). Nobody of the compiler team has read it.

**Deliver.** A profile of `check` after each kind of edit on the three workloads, split into work that was needed and work that was repeated.

**Done when**
- Each workload has a table with the time of each stage and the share that was redundant.
- It says how much would be saved by a process that is already warm, by finer dependencies and by caching macros, separately.
- Somebody from the compiler team has checked the interpretation.

**Watch out.** rustc's own profiler counts processor time over several threads. Do not confuse it with waiting time.

**Start with** [front-end.md](docs/architecture/front-end.md), [benchmark-protocol.md](docs/benchmark-protocol.md)

### WP-502 Help finish “relink, don't rebuild”

**Depends on** [WP-009](#wp-009-upstream-map)
**Area** front end · **Size** M · **Useful to know** Rust compiler, patience · [its tasks](CHECKLIST.md#wp-502-help-finish-relink-dont-rebuild)

**Why.** Today, changing the inside of a function rebuilds every crate that depends on yours. Upstream has a draft that avoids it. [Its reviewer has read all of it](docs/architecture/front-end.md#stop-changes-at-the-crates-edge), and it goes in by parts, but its author still looks for money. Ohm, a fork, already does it, and says that one of its cases went from 4.93 to 2.16 seconds. It may be the best return on effort in this whole plan.

**So far.** For provisional answers, Chispa [reads the source](docs/rfcs/0000-shared-cache.md#what-an-edit-does-not-change-for-others) to guess what rustc could say for sure. That is a stopgap, and it should go when this is done.

**Deliver.** Whatever moves it forward: measurements, tests, review, funding, or parts of the implementation, agreed with its authors.

**Done when**
- Its authors say that our help was useful.
- There is a public measurement of its gain on the three workloads.
- It is usable on nightly, or the reason it is not is written down.

**Watch out.** It is their project. Ask what they need, and do that.

**Start with** [front-end.md § stop changes at the crates edge](docs/architecture/front-end.md#stop-changes-at-the-crates-edge), [evidence.md § rust and cargo](docs/evidence.md#rust-and-cargo)

### WP-503 A compiler that is already warm

**Depends on** [WP-501](#wp-501-where-the-front-end-spends-an-edit)
**Area** front end · **Size** L · **Useful to know** Rust compiler internals · [its tasks](CHECKLIST.md#wp-503-a-compiler-that-is-already-warm)

**Why.** Each rustc starts from nothing: it loads libraries, reads metadata and builds tables that the previous one has just thrown away. A proposal for a compiler daemon was opened upstream in December 2026.

**So far.** From the code we know [what must not survive](docs/architecture/rustc-state.md#for-the-whole-process) from one compile to the next, and that a rustc [cannot be copied safely](docs/architecture/rustc-state.md#can-a-process-be-copied) on macOS. One that is started before saves [4 to 5 ms for each compile on Linux, and 20 to 23 on a Mac](experiments/0008-a-compiler-that-waits/README.md#what-we-conclude). We write no daemon: [an experiment upstream](docs/architecture/front-end.md#load-and-save-less) saves the same with files, which all the worktrees can use.

**Deliver.** A measurement of what a warm process can save at each step of the ladder, and of what that experiment saves, on the same edits.

**Done when**
- The saving of a pre-started process and of preloaded metadata is measured, separately.
- The experiment upstream has gone through our edits and our referee, and its author knows what came out.
- The conclusion was discussed in the upstream proposal.

**Watch out.** Memory. A warm compiler per worktree may be faster for one person and impossible for eight agents.

**Start with** [front-end.md § the ladder](docs/architecture/front-end.md#the-ladder)

### WP-504 Remember what macros produced

**Depends on** [WP-103](#wp-103-observed-inputs-on-macos), [WP-501](#wp-501-where-the-front-end-spends-an-edit)
**Area** front end · **Size** L · **Useful to know** Rust macros, caching · [its tasks](CHECKLIST.md#wp-504-remember-what-macros-produced)

**Why.** Macros run again at every compile, even when neither they nor their input changed, because nobody can be sure of what they read. Our cache sees it, on Macs with Apple processors.

**So far.** [What a key needs](docs/architecture/front-end.md#what-a-key-needs) is written. We write no cache of expansions: a stock rustc has no place for one, and rustc has [an experimental one for derives](docs/architecture/front-end.md#macros), whose own documentation warns about stale results.

**Deliver.** The list of the macros that read something and do not say it, and a measurement of rustc's option, with its mistakes.

**Done when**
- The list has every macro of the workloads, with what each one reads.
- rustc's option is measured with edits in a crate that has many derives, and the referee has looked for wrong results.
- Upstream has both.

**Watch out.** What a macro remembers between two calls cannot be seen from outside. A macro that is not on the list is not proven to be pure.

**Start with** [front-end.md § macros](docs/architecture/front-end.md#macros), [untrusted-code.md § macros](docs/architecture/untrusted-code.md#macros)

### WP-505 What keeps rustc from staying alive

**Depends on** [WP-501](#wp-501-where-the-front-end-spends-an-edit)
**Area** front end · **Size** M · **Useful to know** Rust compiler internals, reading · [its tasks](CHECKLIST.md#wp-505-what-keeps-rustc-from-staying-alive)

**Why.** A compiler that keeps its state between edits is the long-term answer, and it cannot be bolted on from outside. An inventory of the obstacles would help everybody who wants to try, including the compiler team.

**So far.** [The map is written](docs/architecture/rustc-state.md), from the code, with the first three changes. Nobody of the compiler team has read it.

**Deliver.** A map of the state inside a rustc session: who owns it, how long it lives, and what would have to change to keep it.

**Done when**
- Every global table and arena has an owner, a lifetime and a verdict: keep, rebuild or split.
- It has been reviewed by the compiler team and lives where they want it.
- It names the first three changes worth making, however small.

**Watch out.** Do not propose a rewrite. Several of these changes are useful by themselves, and those are the ones that get merged.

**Start with** [rustc-state.md](docs/architecture/rustc-state.md)

### WP-506 One brain for the editor and the build

**Depends on** [WP-501](#wp-501-where-the-front-end-spends-an-edit)
**Area** front end · **Size** M · **Useful to know** rust-analyzer, Rust · [its tasks](CHECKLIST.md#wp-506-one-brain-for-the-editor-and-the-build)

**Why.** On a developer's machine, rust-analyzer and rustc understand the same code twice, each with its own memory. With several worktrees it happens several times.

**So far.** [The study](docs/architecture/front-end.md#one-brain) is written, and [experiment 0006](experiments/0006-rust-analyzer-in-each-worktree/README.md) has the figures of Linux. The improvement is missing.

**Deliver.** A study of what they could share today, measured, with one small improvement delivered upstream.

**Done when**
- The duplicated work and memory are measured with one, four and eight worktrees.
- The study says which sharing is possible without merging the two projects.
- One improvement is merged.

**Watch out.** The two teams have been bringing their code closer for years. Read their plans before proposing yours.

**Start with** [front-end.md § one brain](docs/architecture/front-end.md#one-brain)

### WP-507 Phase 5 decision

**Depends on** [WP-501](#wp-501-where-the-front-end-spends-an-edit), [WP-502](#wp-502-help-finish-relink-dont-rebuild), [WP-503](#wp-503-a-compiler-that-is-already-warm)
**Area** foundations · **Size** S · **Useful to know** Judgement, clear writing · [its tasks](CHECKLIST.md#wp-507-phase-5-decision)

**Why.** Front-end work has no natural end. This package gives it one.

**Deliver.** A report on what was gained upstream, and a decision about how to continue.

**Done when**
- The gate table is filled in.
- Every contribution has an owner who will look after it.
- The decision is recorded.

**Watch out.** If fast engines are trusted by then, the front end of rustc matters less for the first answer and only for the confirmation.

**Start with** [roadmap.md](docs/roadmap.md)

## Phase 6: Research

The rest of the chip. Nothing waits for this. [Gates and stop conditions](docs/roadmap.md#phase-6-research).

### WP-601 When does an accelerator pay?

**Depends on** [WP-005](#wp-005-floors-of-the-operating-system)
**Area** hardware · **Size** S · **Useful to know** Metal, measurement · [its tasks](CHECKLIST.md#wp-601-when-does-an-accelerator-pay)

**Why.** People keep asking whether the GPU or the Neural Engine could compile Rust. A page with a formula and measured values answers it once, for everybody.

**This package is over, and the answer is no.** [Why nothing more has to be measured](docs/roadmap.md#phase-6-research).

**Deliver.** The offload rule of the architecture page, filled in with values measured on a Mac, and a table with the verdict for each stage of a build.

**Done when**
- Round trip, cold start and throughput are measured for the GPU.
- Each stage of a build has a verdict with its arithmetic.
- Somebody can put their own numbers in and get an answer.

**Watch out.** A GPU that has been idle is slow to wake up. Measure it cold, since builds are short.

**Start with** [accelerators.md](docs/architecture/accelerators.md)

### WP-602 Flat data and vector instructions

**Depends on** [WP-501](#wp-501-where-the-front-end-spends-an-edit), [WP-601](#wp-601-when-does-an-accelerator-pay)
**Area** hardware · **Size** M · **Useful to know** Low-level Rust, arm64 · [its tasks](CHECKLIST.md#wp-602-flat-data-and-vector-instructions)

**Why.** In the research we found, reorganising data into flat arrays gained more than moving it to the GPU. The processor's own vector instructions have no round trip and no cold start.

**It is over, and nothing was worth it.** In [the profile on Linux](experiments/0016-what-rustc-repeats/#what-reads-or-hashes-many-bytes), no part that reads or hashes many bytes without vector instructions takes 1% of an edit.

**Deliver.** A measurement of what vector instructions gain in the parts of a build that read or hash many bytes, and contributions where the gain is real.

**Done when**
- Each candidate has its share of a real build next to its speed-up.
- Nothing is proposed whose total effect is below 1% of an edit.
- At least one improvement is merged upstream, or the report says that none was worth it.

**Watch out.** Reading and expanding source is a small part of most compiles. Making it free changes little.

**Start with** [accelerators.md § what is worth doing](docs/architecture/accelerators.md#what-is-worth-doing)

### WP-603 Predict what a compile will need

**Depends on** [WP-102](#wp-102-benchmark-with-several-agents-at-once), [WP-105](#wp-105-one-pool-of-threads-for-the-whole-mac)
**Area** hardware · **Size** M · **Useful to know** Statistics, scheduling · [its tasks](CHECKLIST.md#wp-603-predict-what-a-compile-will-need)

**Why.** A scheduler that knows how much memory and time a job will take can fill the machine without choking it. Existing caches remember the last peak of each crate. Can a small model on the processor do better?

**This package is over: what the last ones took is enough.** [The figures](docs/architecture/sharing.md#threads).

**Deliver.** A comparison of simple predictors on recorded builds, and the best one in our permits and offered to the other caches.

**Done when**
- The error of each predictor is known, especially when it is too low.
- A simulation shows the effect on total time and on memory pressure.
- If the simplest rule wins, the report says so.

**Watch out.** A prediction that is too low is much worse than one that is too high. Measure the tail and not the average.

**Start with** [sharing.md](docs/architecture/sharing.md), [accelerators.md § what is worth doing](docs/architecture/accelerators.md#what-is-worth-doing)

## Always on

Work that never belongs to one phase.

### WP-901 Threat model and security tests

**Depends on** nothing
**Area** security · **Size** M · **Useful to know** Security review, macOS sandboxing · [its tasks](CHECKLIST.md#wp-901-threat-model-and-security-tests)

**Why.** A shared cache hands compiled code from one worktree to another, and Chispa runs the tests of branches that nobody has read yet. A mistake here turns one bad dependency into everybody's problem.

**So far.** The threat model says which of [its rules](docs/architecture/untrusted-code.md#rules) are not kept yet. [Damaged files](crates/chispa-vandal/src/lib.rs), edited verdicts and [links that lead somewhere else](docs/architecture/untrusted-code.md#links-and-odd-names-in-a-worktree) have their tests, and so has a worktree [under review](docs/architecture/untrusted-code.md#worktrees-under-review), also for what it can still do.

**Deliver.** A threat model that is kept up to date, and a test for every promise it makes.

**Done when**
- Each promise in the threat model has an automated test that fails if the promise breaks.
- Somebody who did not write the code has tried to break it, and their notes are published.
- Changing a trust boundary without an RFC fails review by rule.

**Watch out.** Do not promise protection from code that already runs as the same user. Say exactly what is contained and what is not.

**Start with** [untrusted-code.md](docs/architecture/untrusted-code.md), [SECURITY.md](SECURITY.md)

### WP-902 Compatibility and upstream drift

**Depends on** [WP-101](#wp-101-a-shared-cache)
**Area** correctness · **Size** M · **Useful to know** Rust releases, automation · [its tasks](CHECKLIST.md#wp-902-compatibility-and-upstream-drift)

**Why.** Rust ships every six weeks, nightly changes every day and the fast engines change several times a day. Anything that sits between them breaks quietly.

**So far.** There is [a table](docs/supported.md) of what works with which Rust, and [a page](docs/new-rust.md) on what to do with a new one. [A workflow](.github/workflows/weekly.yml) is there to try the newest ones every week, on Linux. For a new Xcode or macOS there is nothing.

**Deliver.** A published table of what works with what, updated by automation.

**Done when**
- Every supported combination is tested weekly without a person starting it.
- A break in nightly is an issue within a day.
- Unsupported combinations fall back to plain Cargo and say so.

**Watch out.** An unknown compiler version is not an error: bypass it. Guessing that a new version behaves like the old one is.

**Start with** [roadmap.md](docs/roadmap.md)

### WP-903 Continuous tracking of speed and correctness

**Depends on** [WP-003](#wp-003-benchmark-harness)
**Area** benchmarks · **Size** M · **Useful to know** CI, statistics · [its tasks](CHECKLIST.md#wp-903-continuous-tracking-of-speed-and-correctness)

**Why.** Gains disappear one small regression at a time, and nobody notices without a line on a chart.

**So far.** Every change [is counted](docs/benchmark-protocol.md#counting-instead-of-timing). [What runs every night](docs/benchmark-protocol.md#every-night), with its alarm, has been tried by hand, and the workflow has not run yet. There is no machine for it, and no dashboard.

**Deliver.** A dashboard fed by a dedicated machine, and an alarm that people trust.

**Done when**
- Every merge to `main` gets a point on the chart within a day.
- A real 5% regression raises an alarm, and noise does not, in a month of history.
- Any wrong result blocks a release automatically.

**Watch out.** Shared cloud runners are too noisy for timings. Use them for correctness and [for what can be counted](docs/benchmark-protocol.md#counting-instead-of-timing), and a quiet dedicated Mac for speed.

**Start with** [benchmark-protocol.md](docs/benchmark-protocol.md)

### WP-904 Community and onboarding

**Depends on** nothing
**Area** documentation · **Size** M · **Useful to know** Writing, patience, triage · [its tasks](CHECKLIST.md#wp-904-community-and-onboarding)

**Why.** A project that only its author understands cannot be delegated. This package keeps the door open.

**Deliver.** A path from first visit to first merged change that works without private help.

**Done when**
- Three people who had never seen the project merged a change using only what is written.
- Every open issue has an area, a size and a next step.
- Questions get a first answer from somebody within a week.

**Watch out.** Measure where people get stuck, not how many stars there are.

**Start with** [CONTRIBUTING.md](CONTRIBUTING.md), [DELEGATION.md](DELEGATION.md)

### WP-905 Releases and versions

**Depends on** [WP-204](#wp-204-the-chispa-command)
**Area** foundations · **Size** S · **Useful to know** Release engineering · [its tasks](CHECKLIST.md#wp-905-releases-and-versions)

**Why.** People will put this between their editor and their compiler. They need to know what they are installing and how to leave.

**So far.** [The steps](docs/releasing.md), their scripts and [what a version promises](docs/versions.md) are there. Nothing has been released, and [some of it nobody has tried](docs/releasing.md#what-nobody-has-tried), such as signing with a real certificate.

**Deliver.** A repeatable release that anybody with the permission can cut, and anybody can verify.

**Done when**
- A release is one command plus an approval.
- The binaries are signed, notarised and have published hashes.
- Upgrading and downgrading keep or discard old verdicts correctly.

**Watch out.** The messages, the stored verdicts and the cache have versions of their own. An old program must leave alone what a newer one has written.

**Start with** [verdicts.md](docs/architecture/verdicts.md), [GOVERNANCE.md](GOVERNANCE.md)

### WP-906 Evidence upkeep

**Depends on** [WP-009](#wp-009-upstream-map)
**Area** documentation · **Size** S · **Useful to know** Careful reading · [its tasks](CHECKLIST.md#wp-906-evidence-upkeep)

**Why.** The plan rests on estimates and on other people's numbers. Both go stale, and a stale number quoted with confidence is worse than none.

**Deliver.** A record of every figure in the repository: its label, its source, its date and what replaced it.

**Done when**
- No figure appears without a label.
- Each measured value that replaces an estimate says how far off the estimate was.
- Broken source links are found automatically.

**Watch out.** Correct the record in public. Do not delete an estimate that turned out wrong; mark it and say what we learned.

**Start with** [evidence.md](docs/evidence.md), [estimates.md](docs/estimates.md)
