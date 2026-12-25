# 0004: What does a panic do in code from Cranelift?

**Label:** measured, on 24 December 2026, on Linux. It looks at what happens and not at times, so a busy machine does not affect it. It has not run on a Mac yet.

## Why it matters

Cranelift is the fastest way to generate code that comes with rustup. But a test that fails panics, and then it has to give back its locks and delete its files, or the tests after it wait or see what it left. If a panic does not clean up, that back end is not for running tests as people do.

## Method

[`panics.rs`](panics.rs) has five cases, the smallest that we could write. Each one runs in a process of its own, because a case that goes wrong ends it or waits for ever. The same file was compiled twice, without options, and with:

- stock Rust 1.100.1;
- rustc of `nightly-2026-12-23` with `-Zcodegen-backend=cranelift`, and the component `rustc-codegen-cranelift-preview` as rustup gives it.

The machine was GitHub's, with Ubuntu 26.04 on x86-64. [The run](https://github.com/manurueda/chispa/actions/runs/51610886322).

## Result

| Case | Stock Rust | Cranelift |
|---|---|---|
| A destructor runs | Right | The program ends with code 101, and the destructor has not run |
| A panic is caught | Right | The program ends with code 101 |
| A lock is given back | Right | The program ends with code 101 |
| The panic goes through the standard library, which LLVM has compiled, and back | Right | The program ends with code 101 |
| A panic in another thread | Right | The system ends the program (`SIGABRT`) |

## What we conclude

- As rustup gives it, Cranelift cleans up after no panic. The documentation lists this for macOS and Windows, and it is the same on Linux.
- Whoever runs tests with it needs `panic = "abort"` and a process for each test. Code that has to catch a panic does not work even then.

## What it does not show

- What happens on a Mac. [A report](https://github.com/rust-lang/rustc_codegen_cranelift/issues/1721) says that there, too, no destructor runs and nothing is caught.
- What it does if somebody builds that back end with `--panic-unwind-support`, or with [the change that waits](https://github.com/rust-lang/rustc_codegen_cranelift/pull/1716) for Apple processors.
- Panics inside of destructors, and those that go through functions of C.

## Run it

```console
rustc panics.rs && ./panics
rustup toolchain install nightly --profile minimal -c rustc-codegen-cranelift-preview
rustc +nightly -Zcodegen-backend=cranelift panics.rs && ./panics
```

It ends with the number of cases that went wrong.
