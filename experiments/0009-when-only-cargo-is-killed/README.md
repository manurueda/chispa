# 0009: If somebody kills only Cargo, does its rustc write over the next build?

**Label:** measured, on 24 December 2026, on Linux with Rust 1.100.1. It looks at what happens and not at times, so a busy machine matters less.

## Why it matters

A tool with a time limit often kills Cargo and nothing that Cargo has started. If the compiler goes on, it can write the library of an older source over what the next build has just made. Cargo does not notice, and the tests run with the wrong one.

## Method

[`run.py`](run.py) builds a program that says 3. Then it changes a crate so that it would say 42, with a macro that waits, and kills only Cargo while rustc is in that macro. It puts the old source back, builds, lets the first rustc go on, and builds once more. Five times for each program in front of rustc. The machine was one of GitHub, and this is [the run](https://github.com/manurueda/chispa/actions/runs/51637085017).

## Result

| In front of rustc | Was the first compiler still there? | What it wrote | The program says |
|---|---|---|---:|
| Nothing | Yes | Nothing | 3 |
| A script that starts it and waits | Yes | Nothing | 3 |
| cargo-llvm-cov 0.9.4 | Yes | Nothing | 3 |
| Chispa | No | Nothing | 3 |
| The script, and Chispa after it | No | Nothing | 3 |
| cargo-llvm-cov, and Chispa after it | Yes | Nothing | 3 |
| The script, and Chispa **before the mend** | Yes | The library and its metadata | **42** |
| cargo-llvm-cov, and Chispa before the mend | Yes | Nothing | 3 |

All five were the same in every row.

## What we conclude

- Stock Rust does no harm here. So this wrong result was ours, and only behind a program that starts us and waits.
- We look for a Cargo above that program now. A [test](../../crates/chispa-cache/tests/cargo/trouble.rs) does the same as the script.
- With cargo-llvm-cov it did not happen. It gives your crates an option that we do not know, so we leave them alone.
- We think that a stock rustc ends because nobody reads what it says any more, while we went on reading. We have not looked at how it ended.

## What it does not show

- What happens on a Mac, or if Cargo is killed later, when rustc is already writing.
- What happens with two programs between Cargo and us. We do not notice there.
- That such a library got into the cache for other worktrees. In a test that tried, it did not.

## Run it

```console
rustup component add llvm-tools
cargo build --release --locked -p chispa-cache
python3 experiments/0009-when-only-cargo-is-killed/run.py target/release/chispa-rustc
```

For the rows before the mend, give it a second program, built without that change.
