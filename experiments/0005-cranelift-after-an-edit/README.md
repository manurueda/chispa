# 0005: How much sooner is an edit ready with Cranelift?

**Label:** measured on 24 December 2026, on a machine of GitHub with Linux (arm64, 4 cores). Such a machine is shared and there are five rounds, so the times are [indications](../../CONTRIBUTING.md#rules-for-claims-and-numbers). [The changes of people](#after-the-changes-of-people) are from two days later, on such a machine and on a Mac that was busy with the work of others.

## Why it matters

[Experiment 0003](../0003-rustc-after-an-edit/README.md) says how much a faster code generator could save at most. Cranelift is one that exists. How much of that does it save? Whether [Phase 3](../../docs/roadmap.md#what-the-gate-says-so-far) starts depends on both figures.

## Method

[`run.py`](run.py) takes the four libraries of experiment 0003 and its edit with one more line: another number inside a function, and a line above it, so that everything below moves. Each round makes a new edit, and builds the tests of the package twice with `cargo test --no-run`: with LLVM and with Cranelift. Each time another one goes first.

- **The same Rust for both:** nightly of 23 December 2026 (rustc 1.103.0), with one thread for the front end, as in stable Rust.
- **The rest is the same too.** Dependencies, build scripts and macros come from LLVM in both, and are compiled once.
- **No debug information,** incremental, and as many jobs as Cargo wants. The linker is GNU `ld`.
- The first build with each one, and the first edit, only warm up.

## Result

The middle one of five edits. In brackets, the lowest and the highest of the five rounds.

| Library | Wait, LLVM | Wait, Cranelift | | Processor, LLVM | Processor, Cranelift | |
|---|---:|---:|---:|---:|---:|---:|
| `grep-cli` | 0.44 s | 0.43 s | +2% (-5 to +5) | 0.57 s | 0.56 s | +1% (-5 to +3) |
| `globset` | 1.30 s | 1.16 s | **-12%** (-15 to -11) | 1.62 s | 1.41 s | -13% (-15 to -12) |
| `helix-core` | 1.80 s | 1.76 s | -2% (-6 to +1) | 4.15 s | 4.00 s | -4% (-5 to +1) |
| `helix-term` | 8.59 s | 8.01 s | **-6%** (-8 to -3) | 17.17 s | 15.44 s | -10% (-12 to -6) |

The percentages are the middle one of what each round says, so they are not always those of the two times next to them.

### After the changes of people

[`people.py`](people.py) takes the 20 commits of [experiment 0003](../0003-rustc-after-an-edit/README.md#after-the-changes-of-people-in-a-large-crate), small ones that repair something in `helix-term`. What was there before each one is built with both back ends, each one in a directory of its own. Then the commit comes and both build it, each time another one first. All of it is done with no debug information, with only the lines, and with all of it. These are the middle one of the 20, and in brackets the lowest and the highest.

| Linux, 4 cores | Wait, LLVM | Wait, Cranelift | | Processor, LLVM | Processor, Cranelift | |
|---|---:|---:|---:|---:|---:|---:|
| No debug information | 11.7 s | 11.0 s | **-5%** (-11 to +1) | 22.6 s | 20.6 s | -7% (-20 to -2) |
| Only the lines | 12.7 s | 11.4 s | **-10%** (-21 to -5) | 24.9 s | 21.6 s | -12% (-32 to -6) |
| All of it | 20.6 s | 12.9 s | **-37%** (-56 to -18) | 44.9 s | 24.6 s | -44% (-67 to -19) |

| Mac, M3 Max, four jobs | Wait, LLVM | Wait, Cranelift | | Processor, LLVM | Processor, Cranelift | |
|---|---:|---:|---:|---:|---:|---:|
| No debug information | 6.1 s | 6.3 s | -3% (-39 to +80) | 13.1 s | 12.7 s | **-3%** (-14 to +6) |
| The same, once more | 9.8 s | 8.0 s | -11% (-62 to +12) | 14.4 s | 13.8 s | **-4%** (-24 to +2) |
| Only the lines | 5.5 s | 5.8 s | -4% (-45 to +30) | 13.7 s | 12.6 s | **-7%** (-31 to +7) |
| All of it | 6.8 s | 4.4 s | -36% (-62 to +23) | 20.1 s | 11.7 s | **-42%** (-65 to +3) |

On the Mac the waits say more about who else was at work than about the compiler, with load averages of 15 to 57, and the processor time says more. The rows cannot be put next to each other for the same reason.

On the Mac the edit of the first table gives the same picture. In `helix-term` Cranelift took 4% less processor time, and in the other three libraries 1 to 4% more.

## What we conclude

- **It helps where LLVM had much to do.** Those are the two libraries where experiment 0003 saw LLVM at work for 12 and 15% of the wait. In the other two, with 5 and 1%, there is no difference that we can tell from chance.
- **In seconds it is little:** 0.14 of 1.30 in `globset`, and 0.58 of 8.59 in `helix-term`.
- **It is less for changes of people than what Phase 3 asks for,** which is 10% less waiting in one public project. Without debug information it is 5% on Linux, in the crate where there is most to win.
- **With all the debug information it is far more, and a setting gives the same.** Cranelift [describes no variables](../../docs/architecture/back-end.md#the-candidates) to a debugger. On Linux it needs 12.9 seconds with all of it, and LLVM 12.7 with only the lines, which leaves out the variables too.
- **Both together** give 10% on Linux, with only the lines. That is for whoever has a crate as large as this one, and [can do without](../../docs/engines.md#rustc-with-cranelift) what Cranelift lacks.

## What it does not show

- **What happens on a Mac that does nothing else.**
- **How long the tests take afterwards.** They were built and not run. Code from Cranelift can be slower, and [it cleans up after no panic](../0004-panics-with-cranelift/README.md) as rustup gives it.
- **That it saves all that it could.** The figures of experiment 0003 are of another Rust, and with one job at a time. So the two can be put next to each other, but not divided.
- **An exact figure for `helix-term`.** In each round whoever goes first compiles one thing more, probably the build script. Cranelift was first in three of the five, so it may save a bit more than this says: 7% in the rounds where LLVM was first, and 5% in the others.

## Run it

```console
rustup toolchain install nightly-2026-12-23 --profile minimal -c rustc-codegen-cranelift-preview
python3 run.py /path/to/an/empty/folder
```

It needs the network for two small clones and what they depend on, and took less than 5 minutes. It prints the table. [`results.json`](results.json) has a line for each build, the ones that warm up included.

After the changes of people, without debug information, it is ten minutes more. Each other level that you name takes about as long:

```console
python3 people.py /path/to/another/empty/folder
python3 people.py /path/to/another/empty/folder 0 line-tables-only 2
```

Those results are in [`people.json`](people.json), and what both said on the Mac is in [`mac`](mac/).
