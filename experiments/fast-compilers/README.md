# What the fast compilers of others do, next to stock Rust

This is [WP-011](../../DELEGATION.md#wp-011-first-look-at-the-fast-compilers) as one script, so that anybody can ask the same again when one of them has a new version. They change every day, and what we say about one is only about the release that we had.

**There are no results here.** They say what the programs of others get wrong and how long they take, and [their authors see that first](../../CONTRIBUTING.md#when-you-write-to-another-project). Which ones can be used today, and for what, is in [The compilers of others](../../docs/engines.md).

## Run it

On a machine with Linux that you can throw away, because these compilers install themselves in your home:

```sh
sh scripts/engine.sh ohm newest
python3 experiments/fast-compilers/look.py crates
```

The first line also takes `cranelift` and `forge`, and `known` for the release that we have looked at. The second one asks every engine that it finds, and each part can run alone:

| Part | What it does |
|---|---|
| `crates` | Asks each engine about [twenty popular crates](crates.json), each at one commit |
| `edits` | Makes the edits E1 to E9 of [our workloads](../../workloads/README.md) and measures the time until there is an answer and until stock Rust confirms it, with [`chispa-bench`](../../crates/chispa-bench/src/scenario.rs) |
| `room` | Builds from nothing and after an edit, in one worktree and in four at once, and notes the memory and the disk |
| `words` | Asks for `check`, `build` and `test` in a small project, right and wrong, and notes how each engine ends and what it prints |
| `refused` | Gives each engine the programs that [the tests of rustc itself](https://github.com/rust-lang/rust/tree/main/tests/ui) expect to be refused, some thousands, and notes which ones it accepts |

It prints only what it is doing. What differs is in `found.txt`, and the times and everything that the engines said are in the files next to it.

## How it compares

- **Stock Rust is the reference, and it runs twice.** A test that changes between the two says nothing about an engine, so it is not compared.
- **Each engine works in a copy of its own**, in a directory with the same name and with the same `Cargo.lock`.
- **If a test goes another way, the engine is asked again.** Then it is asked without what it adds, where that can be: Ohm with `-Zohm-defaults=no`, and Cranelift as the same nightly with LLVM and a process for each test. If the test still fails, the code of Cranelift is not the reason.
- **Three programs that are wrong** come after that: a type, a value that is given away twice, and a number that does not fit. An engine that accepts one is too permissive.
- **Then `chispa` asks with that engine**, about the crate as it is and with the wrong type, and stock Rust confirms.

Each difference is one of the four kinds of WP-011: too permissive, too strict, other behaviour, or not supported. The script decides by simple rules, such as whether an error has a number. Somebody has to read each one before it is a finding.

## The twenty crates

We chose them by hand on 25 December 2026: many people use them, their tests run without the network, and there are small and large ones, with and without `unsafe` code, assembly, macros and threads. Each is the newest release of that day. Those that have no `Cargo.lock` get one when the script runs, which is the same for all the engines of that run and may be another one tomorrow.

## What it does not say

- Whether each answer after an edit is right, except where `chispa` asks, because there stock Rust confirms it. Many of the edits come with a test that fails if the program is an old one.
- Nothing about a Mac. There the code, the linker and the panics are others.
- `refused` leaves out the programs that need a nightly, a second file or words for rustc. It only asks whether each one is refused, and not whether that is for the same reason.
- The memory is that of the whole machine, 50 times a second. If something else runs there, it counts too.
- On a machine that others share, the times are an indication. The [protocol](../../docs/benchmark-protocol.md) says what a claim would need.
