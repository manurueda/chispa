# Benchmark protocol

How Chispa measures, so that two people on two machines can disagree about a conclusion but not about what was done. [`chispa-bench`](../crates/chispa-bench/src/lib.rs) applies all of it, so that nobody has to remember it.

**Nothing in this project has been measured this way yet.** The few timings of ours in these documents were taken on a busy Mac. They are [indications](../CONTRIBUTING.md#rules-for-claims-and-numbers), and support no claim.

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

The S1 recipe is a deliverable of its own (WP-004), because it is useful to anybody even if Chispa never ships. A win over S0 that disappears against S1 is not a win.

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

**Public.** Pinned commit, committed lockfile, dependencies fetched beforehand: `ripgrep` (small), `hickory-dns` (medium), `zed` (large), and the primary benchmarks of `rustc-perf` for comparison with upstream. WP-002 pins them.

**Private.** Anybody can run the protocol on their own code. Publish ratios and distributions, never project names, paths or source.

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

**Modes.** *Cold* (empty target directory and store), *fresh worktree* (empty target directory, warm store), *no-op*, *incremental* (E1 to E12), *concurrent* (several clients), and *release*. "Cold" says nothing about the operating system's file cache; say whether that was cold too.

## Procedure

1. **Check that the machine is quiet.** Plugged in, low power mode off, lid open, no other builds. The harness reads the load average and refuses to start above 2.0 on a 16-core machine. With `--noisy` it runs anyway and stamps every sample as noisy, and noisy samples never support a claim.
2. **Record the environment** (below), automatically. If a field cannot be read, it says so.
3. **Verify correctness first.** Build once with the setup under test and once clean with stock rustc, and compare. A fast wrong answer is discarded as a benchmark and filed as a bug.
4. **Warm up,** and throw the warm-up samples away. Keep them in the raw file, marked.
5. **Randomise in blocks.** One block runs every setup once, in random order. Repeat blocks. This spreads slow drifts, such as heat, over all setups.
6. **Repeat enough.** At least 10 blocks to compare medians. A 95th percentile needs at least 100 samples per setup, so it comes from replaying an edit trace, not from repeating one edit.
7. **Keep failures.** A build that failed, timed out or was killed is a row in the results.
8. **Stop at the planned number of blocks.** Not when the result looks good.

### Several clients at once

A loop that starts the next build only when the previous one ends hides queueing: while the system is stuck, it is not being asked for anything. So concurrent scenarios run in two ways and report both:

- **closed loop with think time:** each client builds, waits a random interval taken from a recorded trace, and builds again, as an agent does;
- **open loop:** builds arrive on a fixed schedule whether or not earlier ones finished, and latency counts from the scheduled time.

## Reading the numbers

- Report the median and the interquartile range, and plot every sample.
- Compare setups with the ratio of medians and a 95% bootstrap confidence interval, resampling whole blocks.
- Call it a difference only if the interval excludes 1.0 **and** the effect is at least 5%. Smaller effects need more blocks and a reason to care.
- Summarise across workloads with the geometric mean of ratios, always next to the per-workload table. Never average seconds from different projects.
- Say which edits got slower. There is nearly always one.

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

## What gets recorded

One file per run, committed next to the experiment that uses it. Its first line is a header, and then there is one JSON object per sample. [`results.rs`](../crates/chispa-bench/src/results.rs) has all the fields. These are the main ones:

```json
{
  "run": "0007", "block": 3, "setup": "S1", "workload": "ripgrep@<commit>", "edit": "E1", "mode": "incremental",
  "wall_s": 0.0, "user_s": 0.0, "system_s": 0.0, "peak_footprint_bytes": 0,
  "exit": 0, "correct": true, "warmup": false, "noisy": false,
  "load_before": 0.0, "swap_delta_bytes": 0, "thermal_state": "nominal"
}
```

The header has the question, the setups and the environment: chip, core counts, memory, macOS and Xcode versions, linker version, `rustc -vV`, `cargo -V`, flags and profile, linker and debug-info settings, power source, free disk, and the harness commit. Serial numbers, user names, host names and home paths are never recorded.

## Publishing a result

Every experiment is a folder in [`experiments/`](../experiments/) with the question, the method, the script, the raw data, the conclusion and its limits. Before opening the pull request, check that:

- [ ] somebody else can run it with one command;
- [ ] the raw samples are there, not only the summary;
- [ ] the baseline is S1, or the text says why not;
- [ ] the text says what the result does *not* show;
- [ ] figures quoted elsewhere in the repository link here and carry the label **measured**.
