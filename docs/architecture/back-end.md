# The back end

The back end turns checked Rust into machine code. rustc normally uses LLVM, which is built to produce excellent programs and takes its time. During development we want an acceptable program soon.

Faster back ends exist. This page explains why swapping them gains less than people expect, what each one lacks on a Mac, and what somebody could contribute. That would be Phase 3, which [does not start before its gate is decided](../roadmap.md#what-the-gate-says-so-far), and it would happen in other people's projects. What this page says of them was read on 24 December 2026.

## Why a faster back end saves so little

The best public comparison we have compiles one crate with everything else equal:

| Back end | Processor time, one job | Waiting time, 16 jobs | Speed of the program |
|---|---|---|---|
| LLVM | 13.30 s | 2.38 s | 1.00 |
| TPDE | 12.02 s (−9.6%) | 2.33 s | 1.16 times slower |
| Cranelift | 12.79 s (−3.8%) | 2.41 s | 1.30 times slower |

**Published** by [MaskRay, December 2026](https://lobste.rs/c/vwujqy), without saying which crate or machine. No debug information, aborting panics.

TPDE by itself is [8 to 24 times faster](https://arxiv.org/abs/2505.22610) than LLVM without optimisations. Yet the whole build gains a tenth, because code generation was only part of it. If a stage takes a share *s* of the wait, making it free gives at most 1 / (1 − *s*). With *s* = 0.2 that is 1.25 times faster, and no back end can do better.

So the first task, [WP-301](../../DELEGATION.md#wp-301-back-ends-compared-on-apple-silicon), measures *s* on a Mac for real edits. Everything else on this page depends on that number. [Our first indications](../roadmap.md#what-the-gate-says-so-far), from Linux: after an edit that adds a line, LLVM is at work during 1 to 15% of the wait without debug information, and up to 29% with all of it.

## The candidates

| | LLVM | Cranelift | Forge | TPDE | Our own |
|---|---|---|---|---|---|
| Works with rustc on arm64 macOS | Yes | Nightly | Yes, with [known wrong code](#forge) | No. [A branch of it](#tpde) can write files for macOS. | |
| Panics that clean up | Yes | [Not as rustup gives it](#cranelift), on any system | [Yes](https://github.com/0xtlt/forge/blob/f5d90ad3ef52f108c407f0822528f3aba1004685/docs/engineering-notes.md?plain=1#L2821) (*claimed*) | On Linux, and in that branch | |
| Line numbers | Yes | Yes | [Yes](https://github.com/0xtlt/forge/blob/f5d90ad3ef52f108c407f0822528f3aba1004685/docs/engineering-notes.md?plain=1#L2933) (*claimed*) | [A change waits](https://github.com/tpde2/tpde/pull/41) | |
| Variables in the debugger | Yes | [Only statics](https://github.com/rust-lang/rustc_codegen_cranelift/blob/c9046282d12adf36e04cd9f820eafe9582185fca/src/debuginfo/mod.rs#L299) | [No](https://github.com/0xtlt/forge/blob/f5d90ad3ef52f108c407f0822528f3aba1004685/docs/engineering-notes.md?plain=1#L3116) | No | |
| Vector instructions, inline assembly | Yes | Partly | [Mostly, by its own tests](https://github.com/0xtlt/forge/blob/f5d90ad3ef52f108c407f0822528f3aba1004685/docs/rustc-tests.md?plain=1#L99) | Falls back to LLVM | |
| People behind it | Many | [One main author](https://github.com/rust-lang/rustc_codegen_cranelift/graphs/contributors) | [One main author](https://github.com/0xtlt/forge/graphs/contributors) | [Two](https://github.com/tpde2/tpde/graphs/contributors) | None |

### Cranelift

The most mature option: it ships with nightly Rust for Apple silicon. Upstream measured a real incremental build of a large project [5% faster without debug information and 12% faster with line tables](https://goals.rust-lang.org/2026/improve-cg_clif-performance.html), on a 16-core machine.

What stops people is panics. rustup gives it [without the code that cleans up](https://github.com/rust-lang/rustc_codegen_cranelift/blob/c9046282d12adf36e04cd9f820eafe9582185fca/Cargo.toml#L52), on every system, because that code [makes compiling slower](https://github.com/rust-lang/rustc_codegen_cranelift/blob/c9046282d12adf36e04cd9f820eafe9582185fca/build_system/usage.txt#L34). A panic then goes [past every destructor](https://github.com/rust-lang/rustc_codegen_cranelift/blob/c9046282d12adf36e04cd9f820eafe9582185fca/src/abi/mod.rs#L860), and nothing can catch it. [A report from a Mac](https://github.com/rust-lang/rustc_codegen_cranelift/issues/1721) says what that means for tests: one of them panicked while it held a lock, and the next ones waited for it for 15 hours.

| How you use it today | What happens |
|---|---|
| As rustup gives it | No destructor runs, and nothing is caught. [Measured on Linux](../../experiments/0004-panics-with-cranelift/README.md), and [claimed for a Mac](https://github.com/rust-lang/rustc_codegen_cranelift/issues/1721). |
| With `panic = "abort"`, and a process for each test | Tests that expect a panic work. A program that has to catch one does not. |
| Built by yourself with [`--panic-unwind-support`](https://github.com/rust-lang/rustc_codegen_cranelift/blob/c9046282d12adf36e04cd9f820eafe9582185fca/build_system/usage.txt#L34) | It cleans up on Linux. On a Mac the linker [refuses the program](https://github.com/rust-lang/rustc_codegen_cranelift/pull/1716). *Claimed.* |

**It is nearly done.** [A change of 48 lines](https://github.com/rust-lang/rustc_codegen_cranelift/pull/1716) puts the table of destructors where macOS accepts it. Its author says that Cranelift's own tests pass with it on Apple silicon, and about 30,000 of a real project. It has had no answer since 25 October. It needs [another one in Cranelift itself](https://github.com/bytecodealliance/wasmtime/pull/14985), which has been reviewed: three small remarks of 25 November are open. After both, only [what it costs in time](https://github.com/rust-lang/rustc_codegen_cranelift/issues/1567#issuecomment-4459022981) keeps it from being on by default, says the maintainer. We found no figure of that cost.

[brrrlift](https://github.com/tinkworks/brrrlift) already hands out Cranelift with panics working on Apple silicon, for stable Rust 1.99.1 and 1.100.1, under a licence that is not open source.

So [WP-302](../../DELEGATION.md#wp-302-cranelift-panics-that-clean-up-on-apple-silicon) starts by helping these two changes in. What would protect people at once is smaller: a compiler that refuses, with a message, what it cannot clean up. The report proposes that too.

### TPDE

A new design that generates code in very few passes, reading LLVM's representation directly. rustc gained [an option to use it](https://github.com/rust-lang/rust/pull/164108) in November 2026, only for Linux, and [nightly does not have it yet](https://github.com/rust-lang/goals/issues/802#issuecomment-6966564285).

What it cannot do goes to LLVM, one whole group of functions at a time: 12 of 1,113 in ripgrep, and something in [419 of the 1,000 most downloaded crates](https://github.com/rust-lang/rust/pull/164108#issuecomment-6391444929), in October. *Claimed.*

For a Mac the people of LingoDB have [a branch](https://github.com/lingo-db/tpde/blob/5b0ee531e6c789fd7cfd9746f6ec0c54644a818d/docs/macos.md?plain=1) that writes Mach-O and cleans up after a panic, with [its tests on an Apple processor](https://github.com/lingo-db/tpde/blob/5b0ee531e6c789fd7cfd9746f6ec0c54644a818d/.github/workflows/ci.yml#L9). It [refuses thread-local variables](https://github.com/lingo-db/tpde/blob/5b0ee531e6c789fd7cfd9746f6ec0c54644a818d/docs/macos.md?plain=1#L6). They are sending it upstream [in parts](https://github.com/tpde2/tpde/pull/55). There is little left to write and much to review, so [most of WP-303 is dropped](../roadmap.md#what-happens-to-its-81-tasks). What is missing is time: [one of its two authors says so](https://github.com/tpde2/tpde/pull/41) of the line numbers, and the work inside of rustc [has lost its sponsor](https://github.com/rust-lang/goals/issues/802#issuecomment-6966564285).

### Forge

A [new back end for rustc](https://github.com/0xtlt/forge), written for speed, that comes with a shared cache. On an M4 Pro, [99.5% of rustc's own tests pass](https://github.com/0xtlt/forge/blob/f5d90ad3ef52f108c407f0822528f3aba1004685/docs/rustc-tests.md?plain=1#L99) with it, and 99.8% with LLVM, by its own report.

It is new. We have only [asked it to check](../engines.md#forge), which generates no code.

Two warnings. Version 0.2.3 can generate [wrong code on Apple silicon](https://github.com/0xtlt/forge/pull/1746), also from [safe Rust in a debug build](https://github.com/0xtlt/forge/pull/1687); both are fixed and not released. And it [does not speed up a debug edit](https://github.com/0xtlt/forge/blob/f5d90ad3ef52f108c407f0822528f3aba1004685/docs/benchmarks.md?plain=1#L181): 0.423 and 0.420 seconds in ripgrep. The gain is in builds from nothing and with `--release`, where the same edit goes from 3.021 to 0.809.

If that improves, it covers on a Mac what we wanted from TPDE, so [WP-301](../../DELEGATION.md#wp-301-back-ends-compared-on-apple-silicon) compares it with the others before anybody starts a port.

### A back end of our own

The first draft of this project proposed one, from rustc's MIR straight to ARM64. By analogy with similar projects we estimate **12 to 60 person-months**. It would save only what is left after the others, and somebody would have to maintain it for years.

**Somebody is trying half of it.** [RustcTpde](https://github.com/jonastahl/RustcTpde/tree/863bb9b72173c19b381cff675ee4b44e278dd860) gives rustc's own representation to TPDE, without LLVM in between. Its figures are for Linux on x86-64. *Claimed.*

| | LLVM | Cranelift | RustcTpde |
|---|---|---|---|
| Tests of rustc that pass, [of 21,619](https://github.com/jonastahl/RustcTpde/blob/863bb9b72173c19b381cff675ee4b44e278dd860/correctness_result.txt#L2) | 21,580 | | 21,089 |
| ripgrep: [waiting](https://github.com/jonastahl/RustcTpde/blob/863bb9b72173c19b381cff675ee4b44e278dd860/benchmark_result_5_backend_pool.txt#L18), and [processor](https://github.com/jonastahl/RustcTpde/blob/863bb9b72173c19b381cff675ee4b44e278dd860/benchmark_result_5_backend_pool.txt#L30) | 1.09 s, 2.01 s | 1.09 s, 1.75 s | 1.01 s, 1.14 s |
| Average of five builds: waiting, and processor | 3.72 s, 4.24 s | 3.73 s, 4.08 s | 3.69 s, 3.74 s |

So 12% less processor time, and 1% less waiting. It has no debug information, [inline assembly ends the program](https://github.com/jonastahl/RustcTpde/blob/863bb9b72173c19b381cff675ee4b44e278dd860/src/asm.rs#L34), and ARM64 is [switched off](https://github.com/jonastahl/RustcTpde/blob/863bb9b72173c19b381cff675ee4b44e278dd860/CMakeLists.txt#L12). It has no licence, so nobody can use its code yet.

**What rustc gives to whoever writes one,** through [its interface for back ends](https://github.com/rust-lang/rust/blob/20ddd01716a87c0fcf06ae4752d85a4abc15bcdf/compiler/rustc_codegen_ssa/src/traits/mod.rs#L1): the layout of each type, how each function gets its arguments, with Apple's rules, the names, which functions go in each group, what can stay from the last time, and linking.

**What is left to write:** the machine code, the intrinsics, statics and their addresses, thread-local variables, the tables for panics, line numbers, inline assembly, and the object file. In RustcTpde that is about 290 KB of Rust and 280 KB of C++, without TPDE itself, line numbers or assembly.

**What a first version needs** to run the tests of one real project:

- Panics that clean up. The test harness [catches those of each test](https://github.com/rust-lang/rust/blob/20ddd01716a87c0fcf06ae4752d85a4abc15bcdf/library/test/src/lib.rs#L724).
- Atomics, 128-bit integers and vector instructions. Those are in [the hash map of the standard library](https://github.com/rust-lang/hashbrown/blob/c62a63a61b7caf2de8f9ecb7b06a66b0ab6bdf3d/src/control/group/mod.rs#L26), and generic code is compiled in the crate that uses it.
- Thread-local variables, for each `thread_local!` of the project.
- Calls to C functions with a variable number of arguments, which Apple passes in its own way.
- An honest no for all the rest. rustc's option for TPDE shows how: LLVM does the whole group of functions.

**Who would maintain it?** Nobody has offered. RustcTpde needs [the nightly of one day](https://github.com/jonastahl/RustcTpde/blob/863bb9b72173c19b381cff675ee4b44e278dd860/rust-toolchain.toml), because that interface has no stable version. Cranelift and Forge have one main author each. How it would be tested is [below](#how-it-earns-trust), all of it.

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

Rust's own calling convention is not stable, so tests have to check these rules again with each version of the compiler ([WP-304](../../DELEGATION.md#wp-304-two-back-ends-in-one-program)).

**Some of those tests exist.** [ABI Cafe](https://github.com/Gankra/abi-cafe) writes small programs in which the code of two compilers calls each other. Cranelift's project [runs it on an Apple processor](https://github.com/rust-lang/rustc_codegen_cranelift/blob/c9046282d12adf36e04cd9f820eafe9582185fca/.github/workflows/abi-cafe.yml#L39), [in both directions](https://github.com/rust-lang/rustc_codegen_cranelift/blob/c9046282d12adf36e04cd9f820eafe9582185fca/build_system/abi_cafe.rs#L45) with LLVM, for the [conventions of C and of Rust](https://github.com/rust-lang/rustc_codegen_cranelift/blob/c9046282d12adf36e04cd9f820eafe9582185fca/build_system/abi_cafe.rs#L56). It takes any other back end for rustc [as an argument](https://github.com/rust-lang/rustc_codegen_cranelift/blob/c9046282d12adf36e04cd9f820eafe9582185fca/build_system/abi_cafe.rs#L62). *Code.*

| It covers | It does not |
|---|---|
| `bool`, integers from 8 to 128 bits, `f32`, `f64`, pointers, references | Vectors. `f16` and `f128` exist, and Cranelift's project [skips them](https://github.com/rust-lang/rustc_codegen_cranelift/blob/c9046282d12adf36e04cd9f820eafe9582185fca/scripts/abi-cafe-rules.toml#L8). |
| Arrays, structs, unions, enums with and without data | Functions with [a variable number of arguments](https://github.com/Gankra/abi-cafe/blob/94d38030419eb00a1ba80e5e2b4d763dcee58db4/docs/src/kdl-script/functions/signatures.md?plain=1#L24) |
| Each of them as argument and as result, by reference, up to 16 at once, and in structs of up to 16 fields [next to a byte and a float](https://github.com/Gankra/abi-cafe/blob/94d38030419eb00a1ba80e5e2b4d763dcee58db4/src/harness/read/procgen.rs#L133) | Closures, trait objects, `async`, generics |
| | A panic that crosses from one side to the other, thread-local variables, the size of the stack |

So whoever takes WP-304 begins with the right column. The left one uses always the same values, unless you ask for [random ones](https://github.com/Gankra/abi-cafe/blob/94d38030419eb00a1ba80e5e2b4d763dcee58db4/docs/src/harness/combos/values.md?plain=1#L8).

## Below the crate

After a small edit, rustc compiles again the whole *group* of functions that contains the change. Keeping the machine code of each function separately sounds like an obvious gain. An upstream experiment with a resident process [gained 4 to 14% on one core and lost up to 5% on sixteen](https://github.com/rust-lang/goals/issues/639#issuecomment-6270355648).

Its author thinks that to ask that process, find a function and unpack it is hardly faster than to compile it, and that what rustc keeps for each group is already good enough. We take that as the answer, so [most of WP-307 is dropped](../roadmap.md#what-happens-to-its-81-tasks). The next experiment there compiles each function when the program calls it for the first time, and has no figures yet.

What a crate with many groups costs is another question. rustc makes [up to 256 of them](https://github.com/rust-lang/rust/blob/20ddd01716a87c0fcf06ae4752d85a4abc15bcdf/compiler/rustc_session/src/session.rs#L1183) when it compiles incrementally, chooses again [from nothing after every edit](https://github.com/rust-lang/rust/blob/20ddd01716a87c0fcf06ae4752d85a4abc15bcdf/compiler/rustc_middle/src/queries.rs#L2479) what goes in each one, and copies the object files of all those that did not change. Fewer and larger ones [are no better](../../experiments/0012-groups-of-functions/README.md): on Linux an edit at the top of helix takes 37% longer with 64 of them, and 55% with 16 (*indications*). More and smaller ones [give nothing](../../experiments/0012-groups-of-functions/README.md#more-than-256-groups), with optimisations or without. One module never has more than two, so only a compiler can go further. Ohm does.

**So the answer for WP-307 is no,** for each function and for smaller groups. There is no size of project or of edit for which we have seen that either of them pays with stock Rust.

## Debugging

| Level | You get | When |
|---|---|---|
| Lines | Stack traces, breakpoints, stepping | Always |
| Full | Variables and types too | For the crates you name, with one command |

The nightly toolchain [already moved towards this](https://github.com/rust-lang/cargo/issues/17788) in November 2026 by producing only line tables by default. On macOS the program does not contain its debug information but points to the object files that hold it, with their path and modification time. A cache that changes either one breaks the debugger silently.

## How it earns trust

A back end that generates wrong code once in a million functions is worse than a slow one. In this order:

1. **Refuse visibly.** Anything unsupported is an error with a name, or goes to LLVM. Never a guess.
2. **rustc's own tests.** Thousands of small programs. For Cranelift, upstream runs them [on Linux only](https://github.com/rust-lang/rustc_codegen_cranelift/blob/c9046282d12adf36e04cd9f820eafe9582185fca/.github/workflows/rustc.yml#L10), so whoever wants it on a Mac has to run them there.
3. **Calling tests,** with code from both back ends calling each other.
4. **Random programs** compiled by every back end and compared. [Rustlantis](https://www.ralfj.de/blog/2024/11/25/rustlantis.html) found 22 bugs this way, 12 of them in LLVM. Nobody is above this test, and neither Cranelift's project nor Forge has it among its own.
5. **Panics everywhere:** programs that panic at each step, to check that everything is cleaned up.
6. **Real projects,** with their own test suites.
7. **Daily use as a provisional engine,** with [rustc confirming behind](verdicts.md). It is the only one of the seven that runs on the code you care about.

## Open questions

- What share of a real edit is code generation on an M-series chip? Everybody quotes Linux, and so do we: [from 1 to 44% of rustc's work](../../experiments/0003-rustc-after-an-edit/README.md#result) when the edit adds a line.
- Is debug information more expensive than code on a Mac? On Linux, when an edit adds a line to the largest of four libraries, code takes [nine times as long with it](../../experiments/0003-rustc-after-an-edit/README.md#result).
- Would better groups of functions gain more than any cache? A first hint says that it may: placing part of the `async` code better took one edit of a real project [from 7.2 to 5.1 seconds](https://github.com/rust-lang/rust/pull/167776#issuecomment-7992975305), without full debug information.
