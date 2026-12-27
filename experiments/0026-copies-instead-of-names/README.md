# 0026: What does it save on a Mac if rustc gets a clone where it asks for a hard link?

**Label:** [indications](../../CONTRIBUTING.md#rules-for-claims-and-numbers), every time on this page. They were taken on 27 December 2026 between 2:04 and 2:53, on one Mac: an M3 Max with 16 processors and macOS 27.0 (26A428), with the lowest priority. Others were at work, and with our own builds the load average was between 2.8 and 17.2. One of the 324 builds is not in [the data](results.json): in the middle of it we stopped all of this for half an hour.

## Why it matters

After an edit rustc generates code again only for what has changed. Each other piece of the crate is an object file in the folder where rustc remembers things. rustc gives it [one more name](https://github.com/rust-lang/rust/blob/33686a574337fa6c456e59b2b2acad2fc35d68c5/compiler/rustc_fs_util/src/lib.rs) where Cargo wants the output, and then another one in the folder for the next time. It only copies a file if that cannot be done.

On a Mac [that was 27 and 28% of rustc's time](../0016-what-rustc-repeats/#on-a-mac) when it built the tests of three projects after an edit. Rust [has known since 2019](https://github.com/rust-lang/rust/issues/64291) that those links are slow there. APFS has something else for this: a clone, which is another file with the same blocks.

## Method

[`copies.py`](copies.py) does two things:

- **One file.** 1,000 files of 16 KB get a hard link each, then a clone, then a copy. Five times.
- **An edit.** It makes E1 to E9 of each [pinned workload](../../workloads/README.md), and runs `cargo test --no-run` after each one. It does that four times with another number in the edit, and the first one does not count. Each way to build has a target directory of its own, and they take turns:
  - Stock Cargo, which gets **hard links**.
  - The same with [`clone.c`](clone.c) in it, some ten lines that turn each `linkat` into a clone. Nothing else of ours.
  - Cargo with our cache, **before** and **now**. Our library was in rustc already, [to see what macros do](../../docs/architecture/front-end.md#macros), and now it gives clones too.

## Result

### One file

Microseconds for each of 1,000 files of 16 KB, the middle of five turns. All of it is work of the processor:

| A hard link | A clone | A copy |
|---:|---:|---:|
| **205** | **96** | 127 |

To delete any of the three takes 37 or 38.

### An edit

The middle of the nine edits. In brackets, from the edit where it helps most to the one where it helps least, with hard links as 1:

| | Hard links, wait | Clones, wait | Hard links, processor | Clones, processor |
|---|---:|---:|---:|---:|
| hexyl, stock Cargo | 0.38 s | 0.33 s, 0.89 (0.86 to 0.99) | 1.88 s | 1.40 s, **0.77** (0.73 to 0.95) |
| hexyl, with our cache | 0.42 s | 0.35 s, 0.86 (0.83 to 0.96) | 1.92 s | 1.44 s, **0.76** (0.74 to 0.88) |
| ripgrep, stock Cargo | 0.64 s | 0.56 s, 0.83 (0.79 to 0.92) | 2.71 s | 1.94 s, **0.73** (0.70 to 0.78) |
| ripgrep, with our cache | 0.66 s | 0.57 s, 0.86 (0.83 to 0.96) | 2.73 s | 1.98 s, **0.72** (0.71 to 0.75) |
| wasm-tools, stock Cargo | 3.57 s | 2.54 s, 0.95 (0.67 to 1.27) | 15.6 s | 12.1 s, **0.87** (0.77 to 0.90) |
| wasm-tools, with our cache | 3.51 s | 2.68 s, 0.93 (0.76 to 1.12) | 15.4 s | 12.3 s, **0.87** (0.80 to 0.89) |

- **In each of the 27 edits the processor has less to do.** In the middle of them 23% less with stock Cargo, and 24% with our cache.
- **The wait is 13% shorter in the middle of them.** Two edits of wasm-tools were slower with stock Cargo, and two with our cache, one of them only by a hair. There the same edit also differs most from one build to the next.
- **`du` says two to three times as much:** 11.7 GiB and not 4.1 in wasm-tools with stock Cargo. It counts each clone whole, though all of them share their blocks.

## What we conclude

- **It is worth it, so Chispa does it** ([D43](../../docs/decisions.md)). Whoever has it in front of rustc on a Mac gets clones, and there is nothing to turn on.
- **rustc could do it, and then everybody would have it.** The first rows of each project say what stock Cargo would win. That is why it is one of the things that [we can offer](../../docs/roadmap.md#what-we-can-offer-now).
- **It does not depend on our cache.** Without it the clones save as much.

## What it does not show

- **A Mac that does nothing else.** The shares are from builds that took turns, so the others disturbed all of them.
- **Other file systems.** Where the disk makes no clones, rustc gets its hard links as before.
- **What is in the way when two programs change the same file.** Nobody writes in these objects after rustc has made them. With a hard link a change would be in both places, and with a clone it is only in one.

## Run it

```sh
python3 scripts/workloads.py fetch WORK
python3 experiments/0026-copies-instead-of-names/copies.py WORK
```

It needs a Mac, Rust 1.100.1 and some 20 GB of disk, which it gives back. `NAME=PROGRAM` behind WORK also measures Cargo with a program that takes the place of rustc. We gave it two versions of `chispa`, one from before this and one with it.

`python3 experiments/0026-copies-instead-of-names/copies.py experiments/0026-copies-instead-of-names/results.json` prints the tables again.
