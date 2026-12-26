# 0019: How much compile work do worktrees share?

**Label:** the shares are measured. The times are [indications](../../CONTRIBUTING.md#rules-for-claims-and-numbers), nearly all from one build each. It is from 25 December 2026, with stock Rust 1.100.1 on Linux (x86-64), on machines of GitHub with 4 cores. Only [one part](#on-a-mac) comes from a Mac, on the 26th.

## Why it matters

A cache that several worktrees share is only worth it if they compile the same things. Our plan assumed that 50% or 80% of the work is the same, and nobody had looked.

## Method

[`census.py`](census.py) takes the three [workloads](../../workloads/README.md) and compares pairs of commits, each in a worktree of its own:

- **the same commit** twice;
- **a pull request**: the commit before it and the one after it. Among those of the last year that change Rust, sorted by lines, it takes the ones at 10, 30, 50, 70, 90 and 100% of the way. hexyl only had six, and that gives four;
- **a week**: three pairs that are seven days apart, spread over the year.

It builds what the tests need, with `cargo test --no-run` from nothing. The weight of everything is the processor time that it took, and never the number of crates. A *unit* is one run of rustc, or of a build script.

**Three keys.** [`record.py`](record.py) takes the place of rustc and of each build script. It writes down what each unit was told, what it read, by what rustc itself says, what it cost and what came out. Then we ask how much of the second build somebody who had the first one would not have to do:

| Key | Two units are the same if |
|---|---|
| **As it comes** | the command, the directory, the variables and all inputs are the same, with their paths |
| **Without paths** | they are the same once the worktree is taken out of them. If its path is still in what comes out, it counts. |
| **Ideal** | that, or the bytes that come out are the same |

This is without incremental compilation, because with it the same crate has other names inside each time.

**What our cache really does** is apart: the same pairs with `RUSTC_WRAPPER=chispa` and an empty store, as people have it, with incremental compilation. There we take the processor time of the whole machine, and [the journal](../../crates/chispa-cache/src/journal.rs) for the reasons.

**`native`** is a small project [in this directory](native/) for the crates that experiment 0001 did not have: twelve of others that compile C, C++ or assembly, with `cc`, `cmake`, `make` and Perl, and two of ours that do odd things on purpose.

## Result

### How much is the same

In % of the processor time of the second build. Where there are several pairs, the lowest and the highest. The last column is how much less the second build took than the first one, both with our cache.

| | Pairs | As it comes | Without paths | Ideal | With our cache |
|---|---:|---:|---:|---:|---:|
| hexyl, the same commit | 1 | 92 | 100 | 100 | 88 |
| hexyl, a pull request | 4 | 53 to 91 | 54 to 97 | 54 to 97 | 57 to 87 |
| hexyl, a week | 3 | 9 to 91 | 9 to 100 | 9 to 100 | -6 to 87 |
| ripgrep, the same commit | 1 | 45 | 100 | 100 | 92 |
| ripgrep, a pull request | 6 | 45 | 64 to 88 | 70 to 93 | 67 to 85 |
| ripgrep, a week | 3 | 5 to 45 | 10 to 82 | 10 to 87 | 7 to 84 |
| wasm-tools, the same commit | 1 | 26 | 100 | 100 | 68 |
| wasm-tools, a pull request | 6 | 26 to 45 | 63 to 88 | 63 to 92 | 57 to 68 |
| wasm-tools, a week | 3 | 20 to 47 | 26 to 63 | 26 to 63 | 17 to 48 |
| `native`, the same commit | 1 | 6 | 100 | 100 | 7 |

After a pull request, the middle one of the 16 pairs shares 76% without paths, and with our cache on Linux it takes 68% less. After a week, of nine pairs, it is 63 and 48%.

The size of the pull request says little. One line in `ignore`, of ripgrep, breaks more than 587 lines of a benchmark.

### What breaks the rest

Without paths, in % of the whole build:

| Reason | After a pull request | After a week |
|---|---|---|
| The source of the unit itself | 0 to 19 | 0 to 27 |
| Only something below it | 0 to 28 | 0 to 45 |
| Another version of a package, and in hexyl once a new one | 0 to 35 | 0 to 87 |
| The commit is in the program: `RIPGREP_BUILD_GIT_HASH`, `CARGO_VERSION_INFO` | 12 in four of the six of ripgrep, 3 in wasm-tools | up to 12 and 3 |

- **Paths** are the largest reason of all. Without taking them out, nothing of the project itself is shared. Nor is what lies above a crate of others that includes a file from its own `OUT_DIR`, as serde_core does: in wasm-tools that is 63% of the work of others.
- **Two of the three projects write the commit into their program.** So the program and its tests can be compiled again only because there is a new commit. Between worktrees of one commit it does no harm.
- **One macro spoils a large crate.** `wasmtime-internal-component-macro` of wasmtime 36.0.7, 48.0.1, 49.0.1 and 50.0.0 keeps the path of its `OUT_DIR`, in `DEBUG_OUTPUT_DIR`. So neither it nor wasmtime itself can go to another worktree, and that is some 5% of the build. With 51.0.0 it no longer does.
- **The ideal key adds little:** 0 to 13 points, and less than 1 in most pairs. Most of that is a library that comes out the same although something below it has changed.

What our cache leaves out on Linux, by its journal of the first build of wasm-tools: 169 s of crates of the project, whose macros we cannot see there, and 84 s of downloaded ones with macros and a build script. In ripgrep it is 7 s, and in hexyl 3.

### What it costs, and when it stops paying

The same commit, the middle of three builds each, on one machine for each project:

| | hexyl | ripgrep | wasm-tools |
|---|---:|---:|---:|
| Processor time without our cache | 28.9 s | 60.9 s | 520.5 s |
| … with it, and nothing there | 30.1 s | 65.9 s | 537.7 s |
| … with it, and all there | 3.6 s | 5.5 s | 169.9 s |
| Waiting, without it, with nothing there, with all there | 7.6, 8.2, 1.2 s | 16.3, 17.7, 1.7 s | 132.7, 136.5, 52.0 s |
| Units | 82 | 84 | 351 |
| What a unit costs without it, on average | 353 ms | 725 ms | 1483 ms |
| What we add to each unit when nothing is there | 15 ms | 59 ms | 49 ms |

- **One worktree alone pays 3 to 8% more processor time** for its first build and gets nothing back from it.
- **The second one pays that back if it saves more than those 3 to 8%.** After all 16 pull requests it did, and after seven of the nine weeks. In one of ripgrep it was about even. In one of hexyl 43 of 58 packages had changed, and it took 6% more than the first.
- **How slow could we be?** *Modelled*: if each unit of both builds costs `o` more, and the second one shares `s` of the work, sharing pays while `o` is less than `s` times the average unit, divided by two. With the smallest share after a pull request, that is 95 ms for each unit in hexyl, 230 in ripgrep and 470 in wasm-tools. We are at 15 to 59 ms. Projects of small crates are the ones that notice.

### What the journal does not say

**On Linux, `chispa cache` can say that nearly everything was shared when hardly anything was.** Of `native` it says 97%, and the second build took 7% less than the first. There we leave every build script alone, and what is left alone is not in the journal. Those scripts are 92% of the work, more than half of it OpenSSL. In the three workloads they are 1 to 2%.

### How large the store gets

A real week, the one with the most commits that change code. Each commit is built in a new worktree:

| | Commits | Store after the first | Store after the last | All the target directories |
|---|---:|---:|---:|---:|
| hexyl | 12, in 3 days | 0.2 GB | 0.4 GB | 3.3 GB |
| ripgrep | 26 | 1.0 GB | 6.8 GB | 23.8 GB |
| wasm-tools | 39 | 2.7 GB | 8.7 GB | 223 GB |

The first nine [edits](../../workloads/README.md#the-edits), each made and undone in one worktree, add 1, 15 and 245 MB to it. The limit of the store is 30 GB, so one project fits in it, and several like the last two may not.

### Experiment 0001 again, with C and assembly

Of `native`, how many units gave the same bytes in two worktrees:

| | Compiles | Build scripts |
|---|---:|---:|
| As they come | 71 of 85 | 21 or 22 of 25 |
| With the worktree taken out of rustc's paths | 78 of 85 | 21 or 22 of 25 |

- **rustc's part is as in 0001.** The option for paths mends blake3, bindgen, libsqlite3-sys, onig_sys, cpufeatures and rustversion.
- **What is left comes from C.** The scripts of openssl-sys, tikv-jemalloc-sys and libz-ng-sys leave other bytes in each worktree, and so do most of the libraries that have such objects inside. One of ours did it in one run and not in another. We only looked at which files differ, and not at why. We did not build one tree twice, so some of them may differ there too.
- These are 77% of the work of the project, and [our cache shares none of it on Linux](../../docs/architecture/sharing.md#what-build-scripts-do).

### How often what others wrote changes

For [linking it only once](../../docs/architecture/image.md#link-less). By history alone: each commit of about a year on the main branch that touches a `Cargo.toml` or the `Cargo.lock`, and what `cargo tree` says then about the packages that the tests need, with their features.

| | From, to | Commits | Times that something changed | Packages that changed each time |
|---|---|---:|---:|---|
| hexyl | December 2022, December 2023 | 38 | 4 | 6 to 43 of some 55 |
| ripgrep | November 2025, November 2026 | 104 | 4 | 2 to 28 of some 41 |
| wasm-tools | December 2025, December 2026 | 369 | 19, on 18 days | 1 to 133 of some 235 |

It was never only a feature. The shared part would also be made again with each new Rust, and there is a stable one every six weeks. For the first two that is more often than their dependencies change.

### On a Mac

The same pairs, one build each, on an M3 Max with macOS 27.0. Others were at work there, and Cargo only started two compilers at the same time, so the seconds say little. What counts is how much less processor time the second build took than the first one, both with our cache:

| | Pairs | On a Mac | The middle one | On Linux | The middle one |
|---|---:|---:|---:|---:|---:|
| The same commit | 3 | 96 to 98% | **98%** | 68 to 92% | 88% |
| A pull request | 16 | 52 to 94% | **84%** | 57 to 87% | 68% |
| A week | 9 | 6 to 92% | **55%** | -6 to 87% | 48% |

- **It saves more than on Linux** because there it sees [what macros and build scripts look at](../../docs/architecture/sharing.md#what-build-scripts-do). In wasm-tools, the largest one, that is 98% instead of 68 for the same commit, and 69 to 88 instead of 57 to 68 after a pull request.
- **What it did not share,** by its own journal: what had changed, or was above something that had changed, is nearly all. The rest is crates with the path of their worktree inside, at most 14 s of 217 in wasm-tools. In the same commit nothing else was left.
- **What our cache does once a build is over** is not in these figures. macOS only counts for us what we have waited for.

**C is another matter.** In `native`, the second worktree got 18% of the work, and took 15% less. A script that starts a program of the system that we cannot follow runs in every worktree. Here is what that cost, of 218 s:

| Why | Seconds | Whose |
|---|---:|---|
| It runs `perl` | 135 | openssl-sys |
| It runs `sh` | 48 | tikv-jemalloc-sys |
| It links something with `cc` | 23 | aws-lc-sys 0.32. The script of 0.48 does not, and [is shared](../0023-what-macros-read/README.md#what-our-cache-does-with-it). |
| It runs `cmake` | 8 | libz-ng-sys |

**[Experiment 0001](../0001-worktree-artifacts/README.md) again, on its own kind of machine.** Units of `native` with the same bytes in two worktrees:

| | Compiles | Build scripts |
|---|---:|---:|
| As they come | 57 of 83 | 19 of 24 |
| With the three options of 0001 | 77 of 83 | 19 of 24 |

Its options are enough for all that rustc and Apple's linker write. What is left is a crate of ours that keeps its directory on purpose, and four that have objects of C inside: libgit2-sys, libz-ng-sys, openssl-sys and tikv-jemalloc-sys, whose scripts leave other bytes in each worktree. Of aws-lc-sys only a small program that it tries and throws away was another.

## What we conclude

- **Worktrees do repeat each other's work.** After a pull request, each of the 16 pairs shares more than half, without paths. The [gate of Phase 0](../../docs/roadmap.md#phase-0-measure) asks for that of a new worktree, and these three projects pass it on Linux. On a Mac we have not counted what is the same, but our cache alone saved more than half in all of them.
- **What to assume instead of 50 or 80%:** three quarters after a pull request, and with our cache two thirds on Linux and more than four fifths on a Mac. After a week it can be anything from nothing to all.
- **A key with paths is not enough** for large projects. It gets a quarter to a half of the two larger ones.
- **A better key is hardly worth looking for.** To see what macros and build scripts do on Linux would save more.
- **What others wrote can be linked once.** It changes every three weeks in the project that changes most, and every three months in the other two.

## What it does not say

- How much is the same without paths on a Mac, except in `native`. Our cache cannot save more than that.
- Nothing about how agents work. These are commits that somebody merged, not what is in a worktree between them.
- The two first keys believe what rustc says that it has read. What a macro or a script reads without saying so is not in them, so they can say *the same* where it is not safe.
- hexyl's last year is 2023: the workload is that old.
- The *ideal* key was first only *the same bytes*. In `native` that came out below the key without paths, because some scripts never give the same twice, so we changed it after seeing that. It moves no other figure of the first table.
- The store of a real week would be larger. We built it one commit after another, 41 minutes for the largest, and what rustc remembers is kept [at most once an hour](../../docs/architecture/sharing.md#the-first-edit-in-a-new-worktree) for each crate.
- The machines were not all the same, so seconds are only comparable inside one column of the table of costs, or inside one pair.

## Run it

With Linux or a Mac, Git, Python 3, rustup, a C compiler, cmake, make and Perl:

```sh
cargo build --release -p chispa
export CHISPA=$PWD/target/release/chispa CENSUS_OUT=/tmp/results
python3 experiments/0019-shared-work/census.py history /tmp/census ripgrep
python3 experiments/0019-shared-work/census.py keys /tmp/census ripgrep
python3 experiments/0019-shared-work/census.py cache /tmp/census ripgrep
python3 experiments/0019-shared-work/census.py short ripgrep
python3 experiments/0019-shared-work/census.py tables
```

`cost` and `week` are the other two. Everything takes half an hour for ripgrep and three hours for wasm-tools. `census.py tables` without `CENSUS_OUT` prints what is in [`results`](results/), with each pair and each reason. Those files are sums: the list of every compile was 8 MB for wasm-tools alone.

The runs: [the histories and hexyl](https://github.com/manurueda/chispa/actions/runs/51688000597), [the cache, its costs and the weeks](https://github.com/manurueda/chispa/actions/runs/51691356137), [the three keys](https://github.com/manurueda/chispa/actions/runs/51713410376). In the second one the keys of wasm-tools failed because of a mistake of ours, and the third one repeats all of them. [A fourth one](https://github.com/manurueda/chispa/actions/runs/51723381650) did hexyl and `native` again, on another machine. No share of the three keys was more than one point away.
