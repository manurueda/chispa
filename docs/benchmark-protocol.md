# Benchmark protocol

How Chispa measures, so that two people on two machines can disagree about a conclusion but not about what was done. [`chispa-bench`](../crates/chispa-bench/src/lib.rs) applies all of it, so that nobody has to remember it.

**[Our first figures](figures.md) were made this way,** in two projects and on Linux. None from a Mac was. [Experiment 0003](../experiments/0003-rustc-after-an-edit/README.md) measures where the time of stock Rust goes, and says which parts of this page it does not follow. Most other timings of ours in these documents are [indications](../CONTRIBUTING.md#rules-for-claims-and-numbers), from machines of GitHub with Linux or from a busy Mac, and support no claim.

## Start with the decision

A benchmark exists to settle a decision. Before running anything, write down:

1. the question, in one sentence;
2. the decision that depends on it;
3. the result that would change our mind.

If no result would change anything, do not run it.

## What counts as the baseline

| Name | Setup | Used for |
|---|---|---|
| **S0** | Stock Cargo and rustc, default `dev` profile | Describing where people start |
| **S1** | Stock tools, tuned as well as we know how | **The one to beat** |
| **Sx** | S1 with exactly one change | Attributing an effect to a cause |

[The S1 recipe](tuned-stock.md) is a deliverable of its own (WP-004), because it is useful to anybody even if Chispa never ships. A win over S0 that disappears against S1 is not a win.

## Metrics

| Metric | Starts | Stops | Why |
|---|---|---|---|
| **Edit-to-verdict latency** | The edited file is closed or renamed into place | The requested test process exits with a verdict valid for that exact source | The thing a developer or an agent waits for |
| **Build latency** | The build command starts | It exits | Comparable with other people's numbers |
| **CPU seconds per successful build** | User plus system time of every process the build caused, including what goes on behind when it has ended | | What limits several agents at once |
| **Successful builds per minute** | Over a fixed window, at 1, 2, 4 and 8 clients | | Throughput |
| **Peak footprint** | Highest sum of physical footprint over the build's process tree and whatever works for it behind | | What decides how many jobs fit |
| **Bytes kept per snapshot** | Growth of store plus target directories per additional worktree | | What fills the disk |
| **Wrong results** | Any artifact or verdict that differs from a clean build | | Must be zero. One is a stop-the-line event |

Work done in the background counts. A result that is fast because something else was slow later is reported with both numbers.

## Workloads

**Public.** [`workloads/`](../workloads/README.md) has the list: each project at one commit, how to fetch it with all that it depends on, and every edit below as a patch. There are `hexyl` (small), `ripgrep` (medium) and `wasm-tools` (large).

**Private.** Anybody can run the protocol on their own code, [with the same tools and without saying its name](../workloads/README.md#add-one-of-your-own-without-saying-its-name). Publish ratios and distributions, never project names, paths or source.

**Edits.** Every incremental scenario applies a named edit, stored as a patch:

| Code | Edit | What it stresses |
|---|---|---|
| E1 | Change a literal in a private function body | The best case |
| E2 | Add a statement that calls an existing function | Type checking one body |
| E3 | Add a private function and use it | New item, same interface |
| E4 | Change a public function's signature and its callers | Propagation between crates |
| E5 | Add a method to a trait implementation | Trait selection |
| E6 | Change the body of a widely used generic | Monomorphised copies |
| E7 | Change a struct's fields | Layout |
| E8 | Edit a macro used across the crate | Expansion |
| E9 | Insert a comment at the top of a large file | Line numbers only |
| E10 | Switch a feature flag | Configuration |
| E11 | Switch to another branch and back | Reuse of old results |
| E12 | Bump a dependency | Most of the graph |

**Modes.** *Cold* (empty target directory and store), *fresh worktree* (empty target directory, warm store), *no-op*, *incremental* (E1 to E12), *concurrent* (several clients), *release*, and [*life*](#a-life), which goes through several of them. "Cold" says nothing about the operating system's file cache; say whether that was cold too.

## Procedure

1. **Check that the machine is quiet.** Plugged in, low power mode off, lid open, no other builds. The harness does nothing for five seconds and looks at how many processors are at work. If it is more than 2 of 16, it waits some minutes and then refuses to start. The load average does not decide: it remembers what has ended, and on a Mac it counts everybody who wakes up at the same moment. With `--noisy` it runs anyway and stamps every sample as noisy, and noisy samples never support a claim.
2. **Record the environment** (below), automatically. If a field cannot be read, it says so.
3. **Verify correctness first.** Build once with the setup under test and once clean with stock rustc, and compare. A fast wrong answer is discarded as a benchmark and filed as a bug.
4. **Warm up,** and throw the warm-up samples away. Keep them in the raw file, marked. Between two edits the harness takes the first one back and builds without measuring it. Whoever answers from memory, as `chispa test` does, builds nothing then, and would pay for both edits with the next one. So such a setup says with `build` what builds in any case.
5. **Randomise in blocks.** One block runs every setup once, in random order. Repeat blocks. This spreads slow drifts, such as heat, over all setups.
6. **Repeat enough.** At least 10 blocks to compare medians. A 95th percentile needs at least 100 samples per setup, so it comes from [several clients](#several-clients-at-once) with several edits, not from repeating one edit.
7. **Keep failures.** A build that failed, timed out or was killed is a row in the results.
8. **Stop at the planned number of blocks.** Not when the result looks good.

### Several clients at once

A loop that starts the next build only when the previous one ends hides queueing: while the system is stuck, it is not being asked for anything. So concurrent scenarios run in two ways and report both:

- **closed loop with think time:** each client builds, waits a random interval taken from [a recorded session](recording.md), and builds again, as an agent does;
- **open loop:** builds arrive on a fixed schedule whether or not earlier ones finished, and latency counts from the scheduled time.

Each client has a temporary directory of its own (`TMPDIR`), with every setup. Many tests use a file with a fixed name there, so in two worktrees at once they can fail, also with plain Cargo. People who work like that meet those failures, and here they would only hide what we measure.

### A life

What a build takes depends on what came before it: what the first one stored, what the last edit left, who still works behind. So in the mode `life` each setup goes through all the steps of a project, one after the other and in the same order for all: the first build, a second worktree, some edits, several worktrees at once.

- It starts with an empty store and without a worktree, and a block has a whole life of each setup.
- The next step starts when nothing works behind any more. Whoever asks again sooner than that finds the machine busier than these figures say.
- The edits are commits of the project, or parts of them, on top of each other. Some leave a test failing, because whoever writes the test first waits for that answer too.
- Every setup has to give the answer of the baseline in every step. If one does not, the run ends there and leaves everything as it is.

## Reading the numbers

- Report the median and the interquartile range, and plot every sample.
- Compare setups with the ratio of medians and a 95% bootstrap confidence interval, resampling whole blocks.
- Call it a difference only if the interval excludes 1.0 **and** the effect is at least 5%. Smaller effects need more blocks and a reason to care.
- Summarise across workloads with the geometric mean of ratios, always next to the per-workload table. Never average seconds from different projects.
- Say which edits got slower. There is nearly always one.

## What we take from the benchmarks of others

Two projects publish how they measure, with their scripts: [Ohm](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/BENCHMARKS.md), a fast Rust that measures itself, and [Vango](https://github.com/kixel-ai/rust2/blob/29e8af7f3a5f4b5bdbacf97ba17e25eead9285d0/bench/build/README.md?plain=1#L1), which compares Blaze, rustd and several settings of Rust. Read on 24 December 2026 (*code*), and [`chispa-bench`](../crates/chispa-bench/src/lib.rs) does not do these yet unless it says so.

| What | From | Why |
|---|---|---|
| **A setup against itself.** One of the setups in each block is a copy of the baseline. | [Vango](https://github.com/kixel-ai/rust2/blob/29e8af7f3a5f4b5bdbacf97ba17e25eead9285d0/bench/build/README.md?plain=1#L60) | What it seems to change is the noise of that run. A smaller effect is none. |
| **Edits that show.** The edited function prints a new number, and the clock stops when the running program prints it. An old number is a wrong result, and none in 30 seconds is one that never came. | [Vango](https://github.com/kixel-ai/rust2/blob/29e8af7f3a5f4b5bdbacf97ba17e25eead9285d0/bench/build/README.md?plain=1#L43-L46) | A tool that splices functions into a program can say that it has finished, and the program still does the old thing |
| **An edit of what really runs** | [Vango](https://github.com/kixel-ai/rust2/blob/29e8af7f3a5f4b5bdbacf97ba17e25eead9285d0/bench/build/README.md?plain=1#L197) | An edit of a function that nobody calls is nothing to do for a tool that only compiles what runs |
| **Work left behind belongs to who left it.** Wait until the daemon is quiet before and after, and add its processor time and its memory. | [Vango](https://github.com/kixel-ai/rust2/blob/29e8af7f3a5f4b5bdbacf97ba17e25eead9285d0/bench/build/README.md?plain=1#L195-L196) | The next sample must not pay for it. Ours [does this already](../crates/chispa-bench/src/daemon.rs). |
| **`sync` before each sample** | [Vango](https://github.com/kixel-ai/rust2/blob/29e8af7f3a5f4b5bdbacf97ba17e25eead9285d0/bench/build/README.md?plain=1#L52) | Files that the last build has not finished writing made its edits about 10% slower, on machines with 16 GB |
| **How many tests failed,** next to the time | [Vango](https://github.com/kixel-ai/rust2/blob/29e8af7f3a5f4b5bdbacf97ba17e25eead9285d0/bench/build/README.md?plain=1#L127) | A test that fails can end sooner |
| **Instructions,** next to the time | [Vango](https://github.com/kixel-ai/rust2/blob/29e8af7f3a5f4b5bdbacf97ba17e25eead9285d0/bench/build/README.md?plain=1#L86-L89) | On a busy machine the time moves and they hardly do: 0.1% at most in one of its runs. On a Mac, `proc_pid_rusage` has them. They do not say how long anybody waits. |
| **Sequences,** such as an edit, a check, a test and another check | [Ohm](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/BENCHMARKS.md?plain=1#L23-L27) | One edit repeated never shows what is lost when `check` follows `test` |
| **A new worktree counts from its creation** to its first answer | [Ohm](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/scripts/benchmark_results/ty-worktree.md?plain=1#L35) | A tool may do its work while it makes the worktree |
| **Proof that the new worktree uses its own files:** change its test data only, and its test has to fail | [Ohm](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/scripts/benchmark_results/ty-worktree.md?plain=1#L55) | It finds a program that still reads those of the other one |
| **How many times the compiler started** | [Ohm](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/scripts/benchmark_results/ty-worktree.md?plain=1#L17-L29) | It says why something was faster, and does not change with the load |
| **The machine is watched during the sample,** not only before. If somebody else's compiler starts, the sample is made again, and the rejected one stays in the file. | [Ohm](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/BENCHMARKS.md?plain=1#L72-L80) | We only look at what others use before we start |

What we leave there:

- **Their figures as an answer to our question.** Both compare on Linux with 32 processors and one build at a time, and have only a few figures from Macs. Neither says what happens with several agents on one Mac.
- **An average without the fastest and the slowest,** of three to five runs. We keep the median of ten blocks or more, and every sample.
- **Rust as it comes as the only baseline,** as Ohm does. Ours is [S1](#what-counts-as-the-baseline).
- **Edits that move no line.** All of Vango's edits [change no other line](https://github.com/kixel-ai/rust2/blob/29e8af7f3a5f4b5bdbacf97ba17e25eead9285d0/bench/build/README.md?plain=1#L44), and that is the easiest kind: when lines move, so do the places that the compiler has written down for whatever comes after. E2, E3 and E9 move them, and a comparison needs at least one of those.

## Traps on macOS

| Trap | Effect | What to do |
|---|---|---|
| The first launch of a new executable can be scanned | Adds time to every test run after a link | Measure the first and second launch separately; record whether the terminal is exempt under *Developer Tools* |
| Work lands on efficiency cores | Bimodal samples | Record the quality-of-service class; do not run the harness from a background job |
| Heat | Later samples are slower | Blocks, plus a thermal-state column |
| Spotlight indexes the target directory | Background CPU and disk | Exclude it, and record that you did |
| Memory pressure | Compression and swap, very noisy | Record compressor and swap before and after; discard blocks where swap grew |
| A leftover incremental directory | "Cold" is not cold | The harness owns its target directories and deletes them itself |
| Copy-on-write copies | The first write after a clone is slower | Count it inside the measured region |

## A trap on the machines of GitHub

Since 1.99, Cargo compiles nothing incrementally if the variable `CI` is set, [even if it is empty](https://github.com/rust-lang/cargo/pull/17220), and GitHub sets it. Then every edit takes longer than on anybody's own machine, with the stock tools and with ours. So the first thing to do there is `unset CI`, and the text says that it was done.

Do not set `CARGO_INCREMENTAL=1` instead. That turns it on for every profile, also for `release`, and nobody has that either. The harness never lets what it measures hear `CI`, but a script that builds something by itself has to take it away.

## Counting instead of timing

A shared machine is too noisy to notice that something takes a twentieth longer. How many programs start, how many files are opened and how many bytes are read hardly depends on the machine. So every change is counted and not timed: [a test](../crates/chispa/tests/costs.rs) makes up a project with ten crates, and asks what people ask all the time. Nothing has changed, a body in a crate that nobody uses, a body in the crate that all use, and a body in a new worktree. `strace` writes down what happens, and [a table](../crates/chispa/tests/costs.md) says how much of it there may be.

On a quiet machine of GitHub, 14 runs of the same program differed in less than one part in 200 (*an indication*, 24 December 2026). In 3 runs with twice as many busy processes as processors, some numbers were larger, and one of them by more than half. So the test only fails if the numbers are others three times.

Counting has limits. It does not see time spent on computing, waiting or locks, and it was not compared with any clock. Of the files, only what our own program does counts, and not what Cargo and rustc do. Only the answer counts, not the confirmation behind. And it runs on Linux: a Mac makes other calls. The libraries of the system are looked at too, so the test only compares on the machines of GitHub.

## Every night

[A workflow](../.github/workflows/night.yml) starts `chispa-bench night` every night, on a machine of GitHub. It asks the same questions in a project with 10 crates and in one with 60, and looks at the most memory that one of our processes has for each. In the small one it also takes the time, next to stock Cargo with our Rust and with others. On 24 December 2026 a whole one took 311 s there, without the build (*an indication*). The workflow itself has not run yet.

It begins when [the hunts for wrong results](../crates/chispa-referee/README.md) of that night have ended, and measures the commit that they hunted in. For each hunt there is one line more: how many answers it compared, and how many were wrong. The first number depends on the machine, so `news` only looks at the second one. A hunt that says nothing has no line, and that is not the same as nothing wrong.

What it writes is a line of JSON for each question and each one who answers: [`history.rs`](../crates/chispa-bench/src/history.rs) has the fields. The workflow keeps them in the branch `nights`, because the artifacts of GitHub last 90 days at most and a branch comes with `git clone`. Seconds of two nights are never compared, because the machine can be another one. What is compared is each time divided by that of stock Cargo with our Rust in the same hour.

`chispa-bench news` reads those lines, and the workflow fails the night in which something worse becomes certain, and only that one. Nobody compares with yesterday, because the difference is nearly always chance. [`changes.rs`](../crates/chispa-bench/src/changes.rs) looks for the night since which a series is at another level, and says between which two commits that happened. One night is enough for a count, and a time needs several. How it does with noise is only tried on series that we make up.

## What gets recorded

One file per run, committed next to the experiment that uses it. Its first line is a header, and then there is one JSON object per sample. [`results.rs`](../crates/chispa-bench/src/results.rs) has all the fields. These are the main ones:

```json
{
  "run": "0007", "block": 3, "setup": "S1", "workload": "ripgrep@<commit>", "edit": "E1", "mode": "incremental",
  "wall_s": 0.0, "user_s": 0.0, "system_s": 0.0, "peak_footprint_bytes": 0, "threads": 0.0,
  "exit": 0, "correct": true, "warmup": false, "noisy": false,
  "load_before": 0.0, "swap_delta_bytes": 0, "thermal_state": "nominal"
}
```

The header has the question, the setups and the environment: chip, core counts, memory, macOS and Xcode versions, linker version, `rustc -vV`, `cargo -V`, flags and profile, linker and debug-info settings, power source, free disk, and the harness commit. Serial numbers, user names, host names and home paths are never recorded.

**What measuring costs** is there too, because each run measures it, and the report says it. In our fourteen runs of 24 and 25 December 2026, a command took 0.02 to 0.08 ms longer because somebody measured it, and the shortest of them took 5 ms. While it ran, the harness was at work for up to 9% of one core (the median of each run), whatever the setup. Ten of the runs were on GitHub's Linux, and four on a busy Mac.

## Publishing a result

Every experiment is a folder in [`experiments/`](../experiments/) with the question, the method, the script, the raw data, the conclusion and its limits. Before opening the pull request, check that:

- [ ] somebody else can run it with one command;
- [ ] the raw samples are there, not only the summary;
- [ ] the baseline is S1, or the text says why not;
- [ ] the text says what the result does *not* show;
- [ ] figures quoted elsewhere in the repository link here and carry the label **measured**.
