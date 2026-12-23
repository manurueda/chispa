# The back end

The back end turns checked Rust into machine code. rustc normally uses LLVM, which is built to produce excellent programs and takes its time. During development we want an acceptable program soon.

Faster back ends exist. This page explains why swapping them gains less than people expect, what each one lacks on a Mac, and what we intend to contribute. The work is Phase 3, and it happens in other people's projects.

## Why a faster back end saves so little

The best public comparison we have compiles one crate with everything else equal:

| Back end | Processor time, one job | Waiting time, 16 jobs | Speed of the program |
|---|---|---|---|
| LLVM | 13.30 s | 2.38 s | 1.00 |
| TPDE | 12.02 s (−9.6%) | 2.33 s | 1.16 times slower |
| Cranelift | 12.79 s (−3.8%) | 2.41 s | 1.30 times slower |

**Published** by [MaskRay, December 2026](https://lobste.rs/c/vwujqy), without saying which crate or machine. No debug information, aborting panics.

TPDE by itself is [8 to 24 times faster](https://arxiv.org/abs/2505.22610) than LLVM without optimisations. Yet the whole build gains a tenth, because code generation was only part of it. If a stage takes a share *s* of the wait, making it free gives at most 1 / (1 − *s*). With *s* = 0.2 that is 1.25 times faster, and no back end can do better.

So the first task, [WP-301](../../DELEGATION.md#wp-301-back-ends-compared-on-apple-silicon), measures *s* on a Mac for real edits. Everything else on this page depends on that number.

## The candidates

| | LLVM | Cranelift | Forge | TPDE | Our own |
|---|---|---|---|---|---|
| Works with rustc on arm64 macOS | Yes | Nightly | Yes, with [known wrong code](#forge) | No, Linux only | |
| Panics that clean up | Yes | [Not on macOS](https://github.com/rust-lang/rustc_codegen_cranelift#not-yet-supported), with [a fix open](https://github.com/rust-lang/rustc_codegen_cranelift/pull/1716) | To check | On Linux | |
| Line numbers | Yes | Yes | To check | No | |
| Variables in the debugger | Yes | No | To check | No | |
| Vector instructions, inline assembly | Yes | Partly | [Mostly, by its own tests](https://github.com/0xtlt/forge/blob/main/docs/rustc-tests.md) | Falls back to LLVM | |
| People behind it | Many | [One main author](https://github.com/rust-lang/rustc_codegen_cranelift/graphs/contributors) | [One main author](https://github.com/0xtlt/forge/graphs/contributors) | [Two](https://github.com/tpde2/tpde/graphs/contributors) | None |

### Cranelift

The most mature option: it ships with nightly Rust for Apple silicon. Upstream measured a real incremental build of a large project [5% faster without debug information and 12% faster with line tables](https://goals.rust-lang.org/2026/improve-cg_clif-performance.html), on a 16-core machine.

What stops people on a Mac is panics. The documentation lists unwinding on macOS as unsupported, and an open issue says that [panics can skip destructors](https://github.com/rust-lang/rustc_codegen_cranelift/issues/1721). Tests that expect a panic need a process each. [A fix](https://github.com/rust-lang/rustc_codegen_cranelift/pull/1716) has been waiting for review since October. [brrrlift](https://github.com/tinkworks/brrrlift) already hands out Cranelift with panics working on Apple silicon, for stable Rust 1.99.1 and 1.100.1, under a licence that is not open source. So [WP-302](../../DELEGATION.md#wp-302-cranelift-panics-that-clean-up-on-apple-silicon) starts by testing that fix and helping it in.

### TPDE

A new design that generates code in very few passes, reading LLVM's representation directly. rustc gained [an option to use it](https://github.com/rust-lang/rust/pull/164108) in November 2026. It writes only the object format of Linux, though its authors' group keeps [an experimental branch for macOS](https://github.com/lingo-db/tpde/tree/macos-upstream-ready). [WP-303](../../DELEGATION.md#wp-303-tpde-on-mach-o) helps to finish it.

### Forge

A [new back end for rustc](https://github.com/0xtlt/forge), written for speed, that comes with a shared cache. On an M4 Pro it [passes 99.53% of the rustc tests that LLVM passes](https://github.com/0xtlt/forge/blob/main/docs/rustc-tests.md), by its own report. It is new and we have not run it.

Two warnings. Version 0.2.3 can generate [wrong code on Apple silicon](https://github.com/0xtlt/forge/pull/1746), also from [safe Rust in a debug build](https://github.com/0xtlt/forge/pull/1687); both are fixed and not released. And it [does not speed up a debug edit](https://github.com/0xtlt/forge/blob/main/docs/benchmarks.md): 0.423 and 0.420 seconds in ripgrep. The gain is in builds from nothing and with `--release`, where the same edit goes from 3.021 to 0.809.

If that improves, it covers on a Mac what we wanted from TPDE, so [WP-301](../../DELEGATION.md#wp-301-back-ends-compared-on-apple-silicon) compares it with the others before anybody starts a port.

### A back end of our own

The first draft of this project proposed one, from rustc's MIR straight to ARM64. By analogy with similar projects we estimate **12 to 60 person-months**. It would save only what is left after the two above, and somebody would have to maintain it for years.

The answer for now is no. [WP-308](../../DELEGATION.md#wp-308-study-straight-from-mir-to-arm64) writes down what evidence would change it.

## Slower programs are fine, up to a point

Code from a fast back end runs slower. That matters only if the tests run long enough. The fast back end wins while

> ρ < 1 + (*T*<sub>LLVM</sub> − *T*<sub>fast</sub>) / *R*

where ρ is how many times slower the program runs and *R* is how long the tests take with LLVM. If the fast back end saves 1 second and the tests take 2, the program may be up to 1.5 times slower. If the tests take 60, it may be only 1.7% slower. So the choice belongs to each test suite, and it can be made automatically from the previous run.

## Mixing back ends

A fast build mixes code: your crate from the fast back end, the standard library and most dependencies from LLVM. Both sides must agree on:

- how arguments and results are passed, [with Apple's own rules](https://developer.apple.com/documentation/xcode/writing-arm64-code-for-apple-platforms): the caller extends small integers, arguments on the stack are packed, variadic ones take 8 bytes each;
- registers: `x18` belongs to the system, and `x29` always points to a valid frame;
- the layout of every type, which must come from rustc and never be computed again;
- names of symbols;
- how a panic crosses from one side to the other;
- thread-local variables.

Rust's own calling convention is not stable, so these rules are checked for every compiler version, by tests ([WP-304](../../DELEGATION.md#wp-304-two-back-ends-in-one-program)).

## Below the crate

After a small edit, rustc compiles again the whole *group* of functions that contains the change. Keeping the machine code of each function separately sounds like an obvious gain. An upstream experiment with a resident process [gained 4 to 14% on one core and lost up to 5% on sixteen](https://github.com/rust-lang/goals/issues/639#issuecomment-6270355648).

A plausible reason is that a fast compiler is hard to beat with a cache: hashing, finding, loading and placing a function also takes time, and it is harder to do in parallel. [WP-307](../../DELEGATION.md#wp-307-reuse-machine-code-function-by-function) is there to understand that result, and "it cannot be fixed" is an acceptable conclusion.

## Debugging

| Level | You get | When |
|---|---|---|
| Lines | Stack traces, breakpoints, stepping | Always |
| Full | Variables and types too | For the crates you name, with one command |

The nightly toolchain [already moved towards this](https://github.com/rust-lang/cargo/issues/17788) in November 2026 by producing only line tables by default. On macOS the program does not contain its debug information but points to the object files that hold it, with their path and modification time. A cache that changes either one breaks the debugger silently.

## How it earns trust

A back end that generates wrong code once in a million functions is worse than a slow one. In this order:

1. **Refuse visibly.** Anything unsupported is an error with a name, or goes to LLVM. Never a guess.
2. **rustc's own tests.** Thousands of small programs. For Cranelift, upstream runs them [on Linux only](https://github.com/rust-lang/rustc_codegen_cranelift/blob/main/.github/workflows/rustc.yml); we run them on Apple silicon.
3. **Calling tests,** with code from both back ends calling each other.
4. **Random programs** compiled by every back end and compared. [Rustlantis](https://www.ralfj.de/blog/2024/11/25/rustlantis.html) found 22 bugs this way, 12 of them in LLVM. Nobody is above this test.
5. **Panics everywhere:** programs that panic at each step, to check that everything is cleaned up.
6. **Real projects,** with their own test suites.
7. **Daily use as a provisional engine,** with [rustc confirming behind](verdicts.md). It is the only one of the seven that runs on the code you care about.

## Open questions

- What share of a real edit is code generation on an M-series chip? Everybody quotes Linux.
- Is debug information more expensive than code?
- Would better groups of functions gain more than any cache? A first hint says that it may: placing part of the `async` code better took one edit of a real project [from 7.2 to 5.1 seconds](https://github.com/rust-lang/rust/pull/167776#issuecomment-7992975305), without full debug information.
