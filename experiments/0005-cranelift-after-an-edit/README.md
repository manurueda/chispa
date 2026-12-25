# 0005: How much sooner is an edit ready with Cranelift?

**Label:** measured on 24 December 2026, on a machine of GitHub with Linux (arm64, 4 cores). Such a machine is shared and there are five rounds, so the times are [indications](../../CONTRIBUTING.md#rules-for-claims-and-numbers). Nothing here comes from a Mac.

## Why it matters

[Experiment 0003](../0003-rustc-after-an-edit/README.md) says how much a faster code generator could save at most. Cranelift is one that exists. How much of that does it save? Whether [Phase 3](../../docs/roadmap.md#what-the-gate-says-so-far) starts depends on the first figure, and what one can expect of it on the second.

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

## What we conclude

- **It helps where LLVM had much to do.** Those are the two libraries where experiment 0003 saw LLVM at work for 12 and 15% of the wait. In the other two, with 5 and 1%, there is no difference that we can tell from chance.
- **In seconds it is little:** 0.14 of 1.30 in `globset`, and 0.58 of 8.59 in `helix-term`.
- **One library of four gets 10% or more,** which is what Phase 3 asks of one public project before it is worth it.

## What it does not show

- **What happens on a Mac.** Nobody has measured this there.
- **How long the tests take afterwards.** They were built and not run. Code from Cranelift can be slower, and [it cleans up after no panic](../0004-panics-with-cranelift/README.md) as rustup gives it.
- **That it saves all that it could.** The figures of experiment 0003 are of another Rust, and with one job at a time. So the two can be put next to each other, but not divided.
- **What it does with debug information,** where LLVM has more to do.
- **An exact figure for `helix-term`.** In each round whoever goes first compiles one thing more, probably the build script. Cranelift was first in three of the five, so it may save a bit more than this says: 7% in the rounds where LLVM was first, and 5% in the others.

## Run it

```console
rustup toolchain install nightly-2026-12-23 --profile minimal -c rustc-codegen-cranelift-preview
python3 run.py /path/to/an/empty/folder
```

It needs the network for two small clones and what they depend on, and took less than 5 minutes. It prints the table. [`results.json`](results.json) has a line for each build, the ones that warm up included.
