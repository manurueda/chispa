# 0010: What is the least that the system takes for each thing a build does?

**Label:** indications, taken on 24 December 2026 on two machines of GitHub with Linux (x86-64 and arm64, 4 processors each) and Rust 1.100.1. They are virtual, others use the same hardware, and the [protocol](../../docs/benchmark-protocol.md) wants a quiet one. **Nothing here comes from a Mac.**

## Why it matters

A target of 100 ms means nothing if starting a process, linking and launching a new program already take longer. What a floor rules out needs no more thought, and what it leaves is where the work is.

## Method

One program, [`floors`](src/main.rs), measures all of it. A block has every floor once, in random order from a written seed, and those that will be compared stay next to each other. The first 5 blocks are kept and do not count, and then there are 100. A failure is kept as a failure. It uses the plan, the statistics and the look at the machine of [`chispa-bench`](../../crates/chispa-bench/src/lib.rs).

What each one is, where the name does not say it:

| Floor | What is inside of the time |
|---|---|
| Starting a program | From asking the system for it until it has ended and we know. All that a program says goes to `/dev/null`. |
| The smallest program | `fn main() {}` and one number, another one in each block, so that nobody has seen the program before. rustc without options, started directly. |
| Linking without rustc | The command that rustc itself gives to the linker, with `cc` in front, run again on the same files. A shell and `env` start it, and they count. |
| rustc and Cargo, through rustup | The proxies in `PATH`, in a folder with our `rust-toolchain.toml`. Directly is the program inside of the toolchain. |
| Digests | From memory, and starting the threads counts. BLAKE3 with several threads uses its own tree in pieces of 1 MB. |
| Clones and copies | New files in a new folder, from files that are in memory. They get to the disk later. On Linux, on XFS in a file, because ext4 cannot clone. |
| Publishing | Write aside, flush, rename. The folder is not flushed. Before the clock starts, whatever waited for the disk has been written. |
| The socket | 64 bytes there and back, to another process. After a pause of 10 ms both sides are asleep. |
| Events | From the rename that puts the file in its place until the watcher has read of it: inotify on Linux, FSEvents without its own delay on a Mac |
| The library | One function in C. Load, call and let go, twice. |
| Cargo with nothing to do | Through rustup, as people type it. The workspace is Chispa itself: 18 packages. |

## Result

No sample failed in either run. Each table comes from `floors table`.

**x86-64**: Intel Xeon 6973P-C, Ubuntu 26.04

| Task | What | Samples | Least | A quarter below | **Middle** | Three quarters below | 95 of 100 below | Most |
|---|---|---|---|---|---|---|---|---|
| 005.1 | Start an empty program that has run before | 100 | 432 µs | 511 µs | **566 µs** | 627 µs | 720 µs | 843 µs |
| 005.2 | First launch of the program just linked | 100 | 499 µs | 524 µs | **536 µs** | 557 µs | 588 µs | 1.42 ms |
| 005.2 | Second launch of the same | 100 | 408 µs | 437 µs | **448 µs** | 465 µs | 486 µs | 624 µs |
| 005.3 | `rustc -vV`, directly | 100 | 3.86 ms | 4.41 ms | **4.71 ms** | 5.08 ms | 5.50 ms | 6.06 ms |
| 005.3 | `rustc -vV`, through rustup | 100 | 18.8 ms | 19.9 ms | **21.0 ms** | 22.3 ms | 24.0 ms | 26.8 ms |
| 005.3 | `cargo -V`, directly | 100 | 2.32 ms | 2.42 ms | **2.55 ms** | 2.76 ms | 2.99 ms | 3.23 ms |
| 005.3 | `cargo -V`, through rustup | 100 | 16.5 ms | 18.9 ms | **19.6 ms** | 20.5 ms | 21.7 ms | 23.2 ms |
| 005.4 | An empty library to metadata | 100 | 7.36 ms | 8.66 ms | **9.16 ms** | 9.72 ms | 10.5 ms | 11.1 ms |
| 005.4 | An empty library to object code | 100 | 8.93 ms | 9.85 ms | **10.3 ms** | 10.8 ms | 11.7 ms | 13.6 ms |
| 005.5 | Compile and link the smallest program | 100 | 30.7 ms | 33.1 ms | **33.9 ms** | 35.0 ms | 36.8 ms | 41.0 ms |
| 005.6 | Link the smallest program again, without rustc | 100 | 18.6 ms | 19.4 ms | **19.8 ms** | 20.6 ms | 21.8 ms | 22.0 ms |
| 005.7 | SHA-256 of 1,024 times 4 KB, one thread | 100 | 2.14 ms | 2.22 ms | **2.30 ms** | 2.51 ms | 2.74 ms | 2.94 ms |
| 005.7 | SHA-256 of 1,024 times 4 KB, all threads | 100 | 897 µs | 928 µs | **969 µs** | 1.01 ms | 1.14 ms | 1.90 ms |
| 005.7 | BLAKE3 of 1,024 times 4 KB, one thread | 100 | 912 µs | 1.12 ms | **1.24 ms** | 1.33 ms | 1.51 ms | 2.03 ms |
| 005.7 | BLAKE3 of 1,024 times 4 KB, all threads | 100 | 458 µs | 496 µs | **538 µs** | 573 µs | 657 µs | 2.48 ms |
| 005.7 | SHA-256 of 64 MB, which cannot be divided | 100 | 40.5 ms | 42.3 ms | **43.5 ms** | 45.0 ms | 47.2 ms | 50.6 ms |
| 005.7 | BLAKE3 of 64 MB, one thread | 100 | 9.92 ms | 10.5 ms | **10.7 ms** | 10.9 ms | 11.4 ms | 11.9 ms |
| 005.7 | BLAKE3 of 64 MB, all threads | 100 | 4.38 ms | 4.68 ms | **4.75 ms** | 4.85 ms | 5.55 ms | 8.29 ms |
| 005.8 | Clone one file of 16 MB | 100 | 53.6 µs | 73.1 µs | **93.6 µs** | 135 µs | 180 µs | 226 µs |
| 005.8 | Copy one file of 16 MB | 100 | 3.95 ms | 4.25 ms | **4.29 ms** | 4.36 ms | 4.63 ms | 5.31 ms |
| 005.8 | Clone 1,000 files of 16 KB, one by one | 100 | 18.4 ms | 19.9 ms | **20.5 ms** | 21.5 ms | 22.8 ms | 25.6 ms |
| 005.8 | Copy 1,000 files of 16 KB, one by one | 100 | 16.2 ms | 16.9 ms | **17.1 ms** | 17.3 ms | 18.8 ms | 21.4 ms |
| 005.9 | Publish 4 KB with no sync | 100 | 239 µs | 350 µs | **611 µs** | 705 µs | 829 µs | 1.18 ms |
| 005.9 | Publish 4 KB with `fdatasync` | 100 | 504 µs | 861 µs | **1.07 ms** | 1.23 ms | 1.71 ms | 3.15 ms |
| 005.9 | Publish 4 KB with `fsync`, the full flush here | 100 | 610 µs | 829 µs | **1.10 ms** | 1.22 ms | 1.58 ms | 3.84 ms |
| 005.10 | Ask over a socket after a pause | 100 | 28.5 µs | 43.7 µs | **52.1 µs** | 61.1 µs | 66.0 µs | 70.7 µs |
| 005.10 | Ask over a socket, each of 100 in a row | 100 | 11.4 µs | 29.2 µs | **33.7 µs** | 35.6 µs | 43.8 µs | 44.2 µs |
| 005.10 | Ask over a socket after a pause, all processors busy | 100 | 16.4 µs | 1.31 ms | **1.92 ms** | 2.32 ms | 2.91 ms | 3.13 ms |
| 005.10 | Ask over a socket, each of 100 in a row, all processors busy | 100 | 4.22 µs | 5.34 µs | **6.13 µs** | 147 µs | 1.12 ms | 1.83 ms |
| 005.11 | A saved file until its event | 100 | 15.0 µs | 23.3 µs | **30.5 µs** | 37.8 µs | 44.0 µs | 56.5 µs |
| 005.11 | A saved file until the last of 8 watchers has its event | 100 | 42.9 µs | 54.3 µs | **59.8 µs** | 67.3 µs | 82.8 µs | 2.13 ms |
| 005.12 | Load a library just linked, and call it | 100 | 46.7 µs | 50.6 µs | **54.6 µs** | 57.0 µs | 65.8 µs | 79.8 µs |
| 005.12 | Load the same library again, and call it | 100 | 24.3 µs | 25.5 µs | **26.3 µs** | 27.9 µs | 33.5 µs | 60.7 µs |
| 005.14 | `cargo build` with nothing to do, one empty package | 100 | 22.1 ms | 23.8 ms | **24.3 ms** | 25.2 ms | 27.7 ms | 32.4 ms |
| 005.14 | `cargo build` with nothing to do, a workspace | 100 | 58.2 ms | 62.8 ms | **64.4 ms** | 67.0 ms | 72.2 ms | 84.2 ms |

**arm64**: Neoverse-N2, Ubuntu 24.04

| Task | What | Samples | Least | A quarter below | **Middle** | Three quarters below | 95 of 100 below | Most |
|---|---|---|---|---|---|---|---|---|
| 005.1 | Start an empty program that has run before | 100 | 643 µs | 735 µs | **824 µs** | 891 µs | 1.00 ms | 4.87 ms |
| 005.2 | First launch of the program just linked | 100 | 801 µs | 840 µs | **856 µs** | 867 µs | 895 µs | 15.6 ms |
| 005.2 | Second launch of the same | 100 | 607 µs | 671 µs | **684 µs** | 699 µs | 729 µs | 6.93 ms |
| 005.3 | `rustc -vV`, directly | 100 | 5.61 ms | 6.18 ms | **6.37 ms** | 6.52 ms | 6.86 ms | 26.6 ms |
| 005.3 | `rustc -vV`, through rustup | 100 | 25.4 ms | 26.6 ms | **26.9 ms** | 27.2 ms | 27.6 ms | 90.2 ms |
| 005.3 | `cargo -V`, directly | 100 | 2.90 ms | 3.07 ms | **3.17 ms** | 3.25 ms | 3.41 ms | 15.5 ms |
| 005.3 | `cargo -V`, through rustup | 100 | 22.8 ms | 23.5 ms | **23.7 ms** | 24.0 ms | 24.5 ms | 57.9 ms |
| 005.4 | An empty library to metadata | 100 | 12.3 ms | 13.7 ms | **14.0 ms** | 14.4 ms | 15.2 ms | 40.4 ms |
| 005.4 | An empty library to object code | 100 | 14.0 ms | 15.2 ms | **15.7 ms** | 16.1 ms | 16.5 ms | 34.6 ms |
| 005.5 | Compile and link the smallest program | 100 | 107 ms | 112 ms | **113 ms** | 115 ms | 117 ms | 280 ms |
| 005.6 | Link the smallest program again, without rustc | 100 | 86.1 ms | 88.2 ms | **89.2 ms** | 90.7 ms | 92.9 ms | 122 ms |
| 005.7 | SHA-256 of 1,024 times 4 KB, one thread | 100 | 2.28 ms | 2.29 ms | **2.30 ms** | 2.32 ms | 2.40 ms | 2.48 ms |
| 005.7 | SHA-256 of 1,024 times 4 KB, all threads | 100 | 669 µs | 705 µs | **731 µs** | 758 µs | 1.29 ms | 1.40 ms |
| 005.7 | BLAKE3 of 1,024 times 4 KB, one thread | 100 | 2.99 ms | 3.02 ms | **3.07 ms** | 3.10 ms | 3.17 ms | 3.25 ms |
| 005.7 | BLAKE3 of 1,024 times 4 KB, all threads | 100 | 845 µs | 877 µs | **915 µs** | 953 µs | 1.71 ms | 4.91 ms |
| 005.7 | SHA-256 of 64 MB, which cannot be divided | 100 | 35.9 ms | 36.0 ms | **36.0 ms** | 36.1 ms | 36.1 ms | 37.5 ms |
| 005.7 | BLAKE3 of 64 MB, one thread | 100 | 47.1 ms | 47.6 ms | **47.7 ms** | 47.8 ms | 48.0 ms | 51.9 ms |
| 005.7 | BLAKE3 of 64 MB, all threads | 100 | 12.1 ms | 12.2 ms | **12.3 ms** | 12.4 ms | 13.5 ms | 20.1 ms |
| 005.8 | Clone one file of 16 MB | 100 | 99.0 µs | 136 µs | **151 µs** | 206 µs | 229 µs | 252 µs |
| 005.8 | Copy one file of 16 MB | 100 | 2.36 ms | 2.53 ms | **2.63 ms** | 2.69 ms | 2.81 ms | 2.99 ms |
| 005.8 | Clone 1,000 files of 16 KB, one by one | 100 | 21.5 ms | 22.1 ms | **22.4 ms** | 22.7 ms | 23.1 ms | 23.5 ms |
| 005.8 | Copy 1,000 files of 16 KB, one by one | 100 | 24.6 ms | 25.1 ms | **25.3 ms** | 25.5 ms | 25.9 ms | 26.2 ms |
| 005.9 | Publish 4 KB with no sync | 100 | 340 µs | 401 µs | **445 µs** | 482 µs | 1.21 ms | 3.96 ms |
| 005.9 | Publish 4 KB with `fdatasync` | 100 | 615 µs | 724 µs | **775 µs** | 854 µs | 3.36 ms | 5.62 ms |
| 005.9 | Publish 4 KB with `fsync`, the full flush here | 100 | 616 µs | 707 µs | **782 µs** | 851 µs | 1.05 ms | 3.50 ms |
| 005.10 | Ask over a socket after a pause | 100 | 32.9 µs | 43.9 µs | **49.1 µs** | 61.7 µs | 67.3 µs | 81.0 µs |
| 005.10 | Ask over a socket, each of 100 in a row | 100 | 11.9 µs | 12.5 µs | **12.7 µs** | 13.1 µs | 13.4 µs | 14.0 µs |
| 005.10 | Ask over a socket after a pause, all processors busy | 100 | 27.8 µs | 1.37 ms | **1.79 ms** | 2.46 ms | 3.03 ms | 4.00 ms |
| 005.10 | Ask over a socket, each of 100 in a row, all processors busy | 100 | 11.7 µs | 14.7 µs | **22.7 µs** | 74.6 µs | 1.83 ms | 1.96 ms |
| 005.11 | A saved file until its event | 100 | 18.9 µs | 21.6 µs | **34.7 µs** | 42.6 µs | 49.7 µs | 57.0 µs |
| 005.11 | A saved file until the last of 8 watchers has its event | 100 | 44.7 µs | 58.4 µs | **68.8 µs** | 77.2 µs | 155 µs | 1.20 ms |
| 005.12 | Load a library just linked, and call it | 100 | 87.8 µs | 101 µs | **108 µs** | 115 µs | 130 µs | 255 µs |
| 005.12 | Load the same library again, and call it | 100 | 30.1 µs | 34.8 µs | **36.8 µs** | 39.5 µs | 51.0 µs | 134 µs |
| 005.14 | `cargo build` with nothing to do, one empty package | 100 | 28.7 ms | 29.6 ms | **29.9 ms** | 30.2 ms | 30.6 ms | 95.7 ms |
| 005.14 | `cargo build` with nothing to do, a workspace | 100 | 71.2 ms | 72.9 ms | **73.5 ms** | 74.7 ms | 78.5 ms | 137 ms |

The first line of each file has the machine. `priority` says "low" there and is wrong: that field was read as on a Mac. The samples: [x86-64](results/linux-x86-64.jsonl), [arm64](results/linux-arm64.jsonl). [The run](https://github.com/manurueda/chispa/actions/runs/51643436375).

A first run some minutes earlier had the same program without the linker alone, and began while the machine still wrote what it had compiled. Its x86-64 machine had another processor (AMD EPYC 7763). There a program took 0.8 to 1 ms to start, rustc 6.5 ms and through rustup 33, and SHA-256 and BLAKE3 took 42 and 18 ms for 64 MB with one thread. So no figure here is that of "Linux": it is that of one machine.

**What Cargo does when there is nothing to do.** One look, with one run (*an indication*): `CARGO_LOG_PROFILE=true` on the AMD machine, for the same workspace and without rustup. Of 77 ms, 42 went to finding out what there is to build (it resolves the dependencies and reads their manifests), 21 to looking whether each part is up to date, 5 to reading the manifests of the workspace, and 5 to Git, which it prepares even if nothing uses it. Writing that down takes time too.

## What we conclude

Each pair of figures is x86-64 and arm64, the middle ones. What is added up is *modelled*: nobody has timed the sum.

| Floor | Fixed, or can it be avoided? | What it means for Chispa |
|---|---|---|
| Starting a process: 0.6 and 0.8 ms | Fixed, but one can start fewer | A command that starts ten of them pays 6 to 8 ms. Nothing here makes a daemon necessary ([D22](../../docs/decisions.md)): a question over a socket after a pause takes 0.05 ms, so it would save about one start for each command. |
| A socket when every processor is busy: 1.9 and 1.8 ms | Fixed by whoever shares out the processors | With several agents at work, asking a process that sleeps is no longer free. The most common answer comes a thousandth of a second or two later. |
| rustc: 4.7 and 6.4 ms to start, 10 and 16 for an empty library | Fixed while each crate has a rustc of its own | A chain of 10 empty crates is 100 to 160 ms, whatever they contain. That makes skipping the crates that an edit does not reach necessary, and rules out reaching 100 ms by making each compile shorter. The start itself is in [0008](../0008-a-compiler-that-waits/README.md). |
| rustup in front: 16 and 21 ms each time | **Can be avoided**: start the program of the toolchain | It costs three times what rustc's own start does. Cargo already avoids it for each crate, and `chispa-toolchain` where Cargo cannot. |
| Cargo with nothing to do: 64 and 74 ms, of which rustup is 17 and 21 | Avoided only by not starting it | With the smallest program behind it, that is 99 and 188 ms. So below 100 ms there is no room for Cargo: [doing without it after an edit](../../docs/rfcs/0000-engine-interface.md#when-quick-does-without-cargo) is necessary and not a detail. |
| Linking the smallest program: 20 and 89 ms | Fixed for one linker, and another linker is another floor | It is most of what the smallest program takes: 34 and 113 ms. On arm64 it alone rules out the target with the linker that comes by default. We think that the difference is that [rustc brings LLD for x86-64 only](https://blog.rust-lang.org/2025/09/01/rust-lld-on-1.90.0-stable/), and have not tried it. |
| First launch: 0.09 and 0.17 ms more than the second | Fixed | On Linux it is nothing. On a Mac this row is the one that matters, and it is empty. |
| Loading a library that has just been linked: 0.05 and 0.11 ms | Fixed | Ten and eight times less than launching a program, and both are small next to the link. Here there is nothing to win with changing a program that runs: what has to be small is what gets linked. |
| BLAKE3 of 1,024 files of 4 KB, in memory: 1.2 and 3.1 ms with one thread | Fixed | Looking at the whole source for each question is affordable. Several threads would save 1 to 2 ms. |
| Digests of 64 MB | Depends on the processor | With one thread BLAKE3 takes a quarter of the time of SHA-256 on x86-64, and a third more on arm64. It can be divided between threads, and SHA-256 cannot. So a large file is where BLAKE3 with threads pays, on both. |
| Cloning 16 MB: 0.09 and 0.15 ms, and copying them 4.3 and 2.6 | Clones avoid copying | What costs is each file, not its size: about 20 µs. 1,000 small files take as long cloned as copied. So clones are for the libraries and programs of the store, and a target directory with many small files is not free to clone. This is XFS, and APFS may be different. |
| Publishing 4 KB: 0.6 and 0.4 ms, and with a full flush 1.1 and 0.8 | Can be avoided for what can be made again | The store does without. What is flushed, such as the book of verdicts, pays about half a millisecond more each time here, and that is affordable. These disks are virtual, and nobody knows whether they flush anything. |
| A saved file until its event: 0.03 ms, and 0.06 and 0.07 with 8 watchers | Fixed | Listening is not what would take time. `chispa ahead` looks every 50 to 500 ms instead, while nobody waits. Events would only matter if somebody did. |

## What it does not show

- **Anything about a Mac.** Chispa is for Macs. There, a new program is looked at before its first launch, `fsync` means something else and starting a process costs more, so these figures do not replace any estimate for a Mac.
- How long it takes on a quiet machine: these are virtual, and others use the same hardware. The least and the first quarter tell more about a floor than the most.
- The linker with medium and large inputs. Here is only the smallest program.
- What starting a process or a program costs while every processor is busy. Only the socket was measured like that.
- The GPU, which only a Mac has in the form that would matter to us.
- `cargo build` with nothing to do on [the public workloads](../../DELEGATION.md#wp-002-workloads-and-edits-pinned).

## Run it

On Linux. It asks for `sudo`, to mount a small disk that can clone:

```sh
experiments/0010-floors/linux.sh out.jsonl
```

On a Mac, from a terminal, with nothing else running and plugged in. Once with the terminal on in *System Settings → Privacy & Security → Developer Tools*, and once with it off. Quit the terminal and open it again in between, and never put the two in one table. The other time, the file is `scanned.jsonl`:

```sh
cargo build --release -p floors
target/release/floors measure --out exempt.jsonl
```

`target/release/floors table FILE` makes the table. With `--threads N`, "all threads" in it means that many, and the first line of the file says how many.
