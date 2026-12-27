# 0016: How much of what rustc does after an edit has it done before?

**Label:** measured on 24 and 25 December 2026, on machines of GitHub with Linux (x86-64, 4 cores) and stock Rust 1.100.1. Such a machine is shared, and each part ran on another one, so the times are [indications](../../CONTRIBUTING.md#rules-for-claims-and-numbers). It is about how the time of one program divides, and compares no two setups. [What a Mac says](#on-a-mac) is from the 26th, while others were working on it.

## Why it matters

**The decisions:** whether [Phase 5](../../docs/roadmap.md#phase-5-remember) has something to win, and which of [its five ideas](../../docs/architecture/front-end.md#the-ladder) has the most. And whether [vector instructions](../../DELEGATION.md#wp-602-flat-data-and-vector-instructions) would do anything for a build.

**What would change our mind:** an idea that could not save 5% of an edit in any project is not worth trying. For vector instructions the limit is 1%, and it was written before.

## Method

[`repeats.py`](repeats.py) makes the edits E1 to E9 of the three [pinned workloads](../../workloads/README.md), always in a project where everything is built, and always with another number in it.

- **`check`** is `cargo check --tests` with the profile of rustc (`-Zself-profile`), one job and one thread. First it *touches* the files that the edit changes, without changing them. All that rustc does then it had done before. Then it makes the edit. It goes round all the edits: 16 or 17 times in hexyl, 13 or 14 in ripgrep and 3 or 4 in wasm-tools, after one build that warms up.
- **`same`** also compares what rustc remembers of each crate before and after. That file has every question that rustc answered (a *query*) with a hash of its answer, and [`graph.py`](graph.py) reads it.
- **`test`** is `cargo test --no-run` after each edit of wasm-tools, once. [0003](../0003-rustc-after-an-edit/) has the other two.
- **`threads`** builds without a profile, with `-Zthreads=1`, `2` and `8`. Cargo has 4 jobs, as many as cores, because rustc only starts a thread when a job is free.
- **`bytes`** asks 1,999 times in a second in which function each processor is (`perf`), with nothing of ours in the place of rustc.

rustc says how long each thing took without the others that it asked for. [`results.py`](results.py) puts them in stages, and the list is there. *Start and end* is what the process lives outside of its own profile, writing the profile included.

## Result

### Where the time of `check` goes

All the rustc of one edit together, in the middle one of the builds:

| Project | Edit | rustc ran | All, ms | Start and end | Dependencies | Source | Macros | Load | Checks | Metadata | Save | **Repeated** |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| hexyl | E1 | 2 | 142 | 12% | 8% | 12% | 1% | 3% | 59% | 0% | 4% | **39%** |
| hexyl | E2 | 2 | 129 | 13% | 8% | 13% | 1% | 3% | 57% | 0% | 5% | **43%** |
| hexyl | E3 | 4 | 227 | 14% | 9% | 15% | 0% | 4% | 52% | 0% | 5% | **47%** |
| hexyl | E4 | 4 | 267 | 12% | 8% | 12% | 0% | 3% | 58% | 0% | 4% | **40%** |
| hexyl | E5 | 4 | 212 | 15% | 9% | 15% | 0% | 4% | 49% | 0% | 5% | **50%** |
| hexyl | E6 | 4 | 170 | 18% | 10% | 19% | 0% | 5% | 39% | 1% | 6% | **63%** |
| hexyl | E7 | 4 | 232 | 14% | 9% | 14% | 0% | 4% | 53% | 0% | 5% | **46%** |
| hexyl | E8 | 1 | 56 | 15% | 8% | 22% | 1% | 6% | 40% | 0% | 7% | **65%** |
| hexyl | E9 | 4 | 228 | 14% | 9% | 14% | 0% | 4% | 52% | 0% | 5% | **46%** |
| ripgrep | E1 | 2 | 436 | 6% | 2% | 47% | 2% | 10% | 22% | 0% | 9% | **89%** |
| ripgrep | E2 | 2 | 431 | 6% | 2% | 48% | 2% | 10% | 21% | 0% | 9% | **90%** |
| ripgrep | E3 | 6 | 823 | 8% | 3% | 35% | 1% | 8% | 35% | 1% | 8% | **72%** |
| ripgrep | E4 | 6 | 832 | 8% | 4% | 28% | 1% | 7% | 46% | 0% | 6% | **59%** |
| ripgrep | E5 | 2 | 606 | 5% | 2% | 34% | 1% | 7% | 43% | 0% | 7% | **64%** |
| ripgrep | E6 | 8 | 1104 | 8% | 3% | 32% | 1% | 8% | 40% | 1% | 7% | **66%** |
| ripgrep | E7 | 6 | 918 | 8% | 4% | 32% | 1% | 8% | 39% | 1% | 7% | **65%** |
| ripgrep | E8 | 2 | 497 | 6% | 3% | 41% | 2% | 10% | 30% | 0% | 8% | **78%** |
| ripgrep | E9 | 2 | 731 | 4% | 2% | 28% | 1% | 6% | 52% | 0% | 6% | **53%** |
| wasm-tools | E1 | 4 | 677 | 11% | 9% | 25% | 13% | 7% | 26% | 0% | 8% | **78%** |
| wasm-tools | E2 | 1 | 395 | 7% | 5% | 33% | 18% | 8% | 21% | 0% | 8% | **86%** |
| wasm-tools | E3 | 32 | 6012 | 9% | 5% | 39% | 4% | 9% | 22% | 1% | 10% | **86%** |
| wasm-tools | E4 | 17 | 2236 | 13% | 10% | 26% | 5% | 7% | 29% | 2% | 8% | **75%** |
| wasm-tools | E5 | 15 | 2055 | 13% | 7% | 34% | 4% | 8% | 23% | 1% | 9% | **85%** |
| wasm-tools | E6 | 44 | 10964 | 7% | 5% | 37% | 3% | 10% | 25% | 4% | 9% | **81%** |
| wasm-tools | E7 | 17 | 3056 | 10% | 8% | 19% | 4% | 5% | 46% | 1% | 6% | **55%** |
| wasm-tools | E8 | 44 | 14461 | 6% | 4% | 28% | 2% | 8% | 42% | 3% | 7% | **61%** |
| wasm-tools | E9 | 44 | 12221 | 7% | 4% | 34% | 3% | 9% | 31% | 3% | 8% | **73%** |

*Source* is reading, expanding, resolving names and lowering the syntax. *Dependencies* is asking other crates about theirs. *Load* and *save* are what rustc remembers of this one. **Repeated** is how long the same compiles take if the files are only touched, against this.

With nothing to do, Cargo takes 29 ms in hexyl, 30 in ripgrep and 171 in wasm-tools, and starts no rustc.

### The most that each idea could save

Each one alone, as a share of the time of rustc in `check`. They overlap, so they do not add up.

| Project | Edit | Crates above | Macros | Load and save | A warm process | Queries that ran | Same answer |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| hexyl | E1 | 0% | 1% | 7% | 23% | 34,245 | 90% to 94% |
| hexyl | E2 | 0% | 1% | 8% | 24% | 29,736 | 88% to 94% |
| hexyl | E3 | 0% | 0% | 9% | 27% | 46,397 | 89% to 96% |
| hexyl | E4 | 0% | 0% | 7% | 24% | 57,372 | 89% to 94% |
| hexyl | E5 | 0% | 0% | 9% | 28% | 46,005 | 88% to 94% |
| hexyl | E6 | 0% | 0% | 12% | 33% | 35,429 | 88% to 98% |
| hexyl | E7 | 0% | 0% | 9% | 26% | 48,350 | 89% to 96% |
| hexyl | E8 | 0% | 1% | 13% | 29% | 7,485 | 79% to 98% |
| hexyl | E9 | 0% | 0% | 9% | 27% | 47,147 | 89% to 96% |
| ripgrep | E1 | 0% | 2% | 20% | 19% | 45,946 | 62% to 99% |
| ripgrep | E2 | 0% | 2% | 20% | 19% | 44,124 | 61% to 99% |
| ripgrep | E3 | 54% | 1% | 16% | 20% | 99,581 | 74% to 97% |
| ripgrep | E4 | 3% | 1% | 13% | 18% | 101,379 | 75% to 94% |
| ripgrep | E5 | 0% | 1% | 14% | 14% | 68,792 | 69% to 94% |
| ripgrep | E6 | 23% | 1% | 15% | 19% | 141,348 | 77% to 96% |
| ripgrep | E7 | 3% | 1% | 15% | 20% | 129,509 | 78% to 96% |
| ripgrep | E8 | 0% | 2% | 18% | 18% | 56,855 | 66% to 98% |
| ripgrep | E9 | 0% | 1% | 12% | 12% | 79,850 | 69% to 92% |
| wasm-tools | E1 | 0% | 13% | 15% | 27% | 95,882 | 84% to 97% |
| wasm-tools | E2 | 0% | 18% | 16% | 20% | 31,404 | 77% to 99% |
| wasm-tools | E3 | 98% | 4% | 19% | 24% | 670,364 | 81% to 99% |
| wasm-tools | E4 | 5% | 5% | 15% | 30% | 329,457 | 86% to 98% |
| wasm-tools | E5 | 43% | 4% | 17% | 28% | 236,727 | 83% to 99% |
| wasm-tools | E6 | 73% | 3% | 19% | 22% | 1,461,449 | 86% to 99% |
| wasm-tools | E7 | 57% | 4% | 11% | 24% | 429,011 | 88% to 97% |
| wasm-tools | E8 | 65% | 2% | 15% | 18% | 1,758,908 | 87% to 98% |
| wasm-tools | E9 | 67% | 3% | 18% | 20% | 1,541,954 | 85% to 98% |

- **Crates above** is all that is compiled above the crates that were edited. To skip it would only be right if the edit changes nothing that they see. E4 and E7 change what others see.
- **Macros** is all the time inside procedural macros.
- **A warm process** has already started, read what it needs of other crates, and loaded what it remembers.
- **Same answer** is the share of the queries that ran whose answer was the one of the last time. Some answers have no hash, so nobody can compare them: the first figure counts all of those as others, and the second one as the same.

### One, two and eight threads

| | Wait with 2 threads | With 8 | Processor time with 2 | With 8 |
|---|---:|---:|---:|---:|
| hexyl | −4% to +8% | −2% to +9% | +18% to +41% | +36% to +59% |
| ripgrep | −12% to +9% | −19% to +8% | +12% to +25% | +21% to +42% |
| wasm-tools (E1, E4, E9) | +0% to +5% | +3% to +8% | +5% to +16% | +15% to +36% |

Against one thread, from the best edit to the worst. There were 6 or 7 builds of each in hexyl, 3 or 4 in ripgrep and 4 in wasm-tools. The two best are E9 and E5 of ripgrep, where one large crate is checked nearly alone.

### Choosing which functions to generate, and naming them

`check` generates nothing, so this is of `cargo test --no-run`:

| Project | Choosing | Without counting the linker |
|---|---:|---:|
| hexyl (from 0003) | 2 to 4% | 4 to 10% |
| ripgrep (from 0003) | 4 to 7% | 7 to 16% |
| wasm-tools | 4 to 7% | 4 to 13% |

Working out the names is under 0.5% of it in wasm-tools. Checking that no two are the same counts as choosing.

### What reads or hashes many bytes

The share of all the processor time of a build: Cargo, rustc, LLVM and the linker. For wasm-tools only after E1, E4 and E9.

| What | `test`, hexyl | `test`, ripgrep | `test`, wasm-tools | `check`, hexyl | `check`, ripgrep | `check`, wasm-tools |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Hashing answers (SipHash 128) | 0.6% | 0.5% | 0.5% | 0.7% | 0.8% | 0.8% |
| Hashing files (BLAKE3, SHA, MD5) | 0.0% | 0.1% | 0.1% | 0.0% | 0.2% | 0.1% |
| Hashing for the linker (xxHash) | 0.6% | 0.5% | 0.9% | 0.0% | 0.0% | 0.0% |
| Tables in memory (FxHash and the like) | 0.8% | 0.7% | 0.8% | 1.8% | 1.2% | 1.5% |
| Splitting source into words | 0.1% | 0.4% | 0.2% | 0.4% | 0.8% | 0.8% |
| Finding the lines of a source | 0.0% | 0.0% | 0.0% | 0.0% | 0.0% | 0.0% |
| Is it UTF-8? | 0.0% | 0.0% | 0.0% | 0.0% | 0.0% | 0.0% |
| Looking for a byte or a text | 1.6% | 1.1% | 2.3% | 0.1% | 0.1% | 0.1% |
| Comparing bytes | 1.0% | 1.0% | 2.1% | 0.5% | 0.4% | 0.5% |
| Copying bytes | 2.4% | 2.1% | 3.1% | 1.0% | 1.3% | 1.4% |
| Filling with one byte | 0.5% | 0.4% | 0.4% | 0.3% | 0.2% | 0.2% |
| Numbers of variable length | 0.0% | 0.0% | 0.0% | 0.0% | 0.0% | 0.0% |
| Compressing | 0.0% | 0.0% | 0.0% | 0.1% | 0.0% | 0.0% |
| Copying to and from files (system) | 0.1% | 0.1% | 0.1% | 0.2% | 0.1% | 0.1% |
| Emptying pages (system) | 2.6% | 2.1% | 2.4% | 0.2% | 0.2% | 0.4% |

A function that the compiler has put inside of another one counts as that other one. By the clock of rustc's own profile, hashing answers is 1 to 3.3% of `check` and 0.4 to 2.1% of `cargo test --no-run`. That includes walking through each answer to find what to hash. If we count every function with that in its name, it is some 5% of `check`, and mixing the bytes is the 0.7 to 0.8% of the table.

Which ones use vector instructions already:

| What | Now |
|---|---|
| Copying, comparing, filling, and looking for a byte | Yes. The processor was in the versions for AVX-512 of the C library (`__memmove_avx512_unaligned_erms`, `__memcmp_evex_movbe`, `__strlen_evex`). Most of it is the linker, `rust-lld`. |
| Hashing for the linker | Here not. The copy of XXH3 in LLVM [has them only for Arm](https://github.com/rust-lang/llvm-project/blob/rustc/23.1-2026-07-22/llvm/lib/Support/xxhash.cpp). |
| Tables in memory | [To search](https://github.com/rust-lang/hashbrown/blob/v0.17.1/src/control/group/mod.rs), yes. Nearly all this time goes to making a table larger, which hashes each key again. |
| Finding the lines of a source | [Yes](https://github.com/rust-lang/rust/blob/1.100.1/compiler/rustc_span/src/analyze_source_file.rs), with SSE2 |
| Hashing files | BLAKE3 does. What rustc uses by default here is MD5, which cannot: each step needs the one before. |
| Splitting source into words | Only to [look for the end](https://github.com/rust-lang/rust/blob/1.100.1/compiler/rustc_lexer/src/lib.rs) of some comments and texts |
| Hashing answers | No. They are many small pieces, one after another in the same hash. |
| Emptying pages | It is the system that does it, for memory that somebody asks for |

### On a Mac

An M3 Max with 16 processors and macOS 27.0, on 26 December 2026, with the lowest priority. Others were at work: the load average was between 23 and 61. Each edit 2 to 5 times in `check`, and once or twice in `test`. We did not ask for answers or bytes there. The threads are from the 27th, with a load average between 11 and 16 when each project began.

What each stage takes of the time of rustc, from the edit where it is least to the one where it is most:

| `check` | hexyl, Linux | hexyl, Mac | ripgrep, Linux | ripgrep, Mac | wasm-tools, Linux | wasm-tools, Mac |
|---|---:|---:|---:|---:|---:|---:|
| **Start and end** | 12 to 18% | **40 to 75%** | 4 to 8% | **16 to 40%** | 6 to 13% | **16 to 48%** |
| Dependencies | 8 to 10% | 4 to 8% | 2 to 4% | 2 to 4% | 4 to 10% | 5 to 13% |
| Source | 12 to 22% | 7 to 11% | 28 to 48% | 24 to 37% | 19 to 39% | 14 to 32% |
| Macros | 0 to 1% | 0 to 1% | 1 to 2% | 1% | 2 to 18% | 2 to 14% |
| Load | 3 to 6% | 1 to 3% | 6 to 10% | 4 to 5% | 5 to 10% | 3 to 9% |
| Checks | 39 to 59% | 10 to 33% | 21 to 52% | 10 to 43% | 21 to 46% | 15 to 33% |
| Save | 4 to 7% | 2 to 4% | 6 to 9% | 4 to 7% | 6 to 10% | 4 to 8% |

| `cargo test --no-run` | hexyl, Mac | ripgrep, Mac | wasm-tools, Linux | wasm-tools, Mac |
|---|---:|---:|---:|---:|
| Linking | 25 to 51% | 16 to 33% | 14 to 50% | 17 to 36% |
| **Save** | **15 to 40%** | **16 to 40%** | 5 to 13% | **16 to 37%** |
| Code | 5 to 12% | 5 to 25% | 1 to 39% | 1 to 34% |
| Choosing | 1 to 2% | 3 to 5% | 4 to 7% | 3 to 5% |

- **To start rustc is the first cost of a small check there.** It takes 33 to 112 ms each time, and 8 to 26 on these machines with Linux. With less going on [it was some 32](../0008-a-compiler-that-waits/#on-a-mac), which is still much more.
- **What has not changed takes a quarter of rustc's time when it builds the tests:** 27% of all of it in hexyl, and 28 in the other two. For each object that is as it was, rustc makes a hard link out of the folder where it remembers them, and another one back. That is some 200 objects in hexyl and up to 5,200 in wasm-tools, and to bring each one took a millisecond. rustc's authors [have known since 2019](https://github.com/rust-lang/rust/issues/64291) that those links are slow on a Mac.
- **More threads help in a few edits.** Against one thread, from the best edit to the worst, with 5 builds of each in hexyl, 4 or 5 in ripgrep and 2 or 3 in wasm-tools. Cargo has 16 jobs there:

  | | Wait with 2 threads | With 4 | With 8 | Processor time with 2 | With 4 | With 8 |
  |---|---:|---:|---:|---:|---:|---:|
  | hexyl | −5% to −1% | −7% to +1% | −7% to 0% | +6% to +12% | +9% to +20% | +18% to +46% |
  | ripgrep | −13% to 0% | −23% to 0% | −26% to 0% | +1% to +12% | +4% to +17% | +10% to +38% |
  | wasm-tools | −8% to +2% | −11% to 0% | −15% to 0% | +3% to +9% | +6% to +19% | +8% to +32% |

- **The rest divides as on Linux.** Reading the source again is the largest part of what is left. If the files are only touched, the same compiles take 47 to 111% of the time in hexyl, 53 to 94 in ripgrep and 67 to 99 in wasm-tools. More than 100 only says how much the others disturbed.

## What we conclude

- **Between 39 and 90% of what rustc does in `check` after these edits it had done already.** In hexyl, the smallest one, it is 39 to 65%, in ripgrep 53 to 90 and in wasm-tools 55 to 86.
- **The largest part of that is reading the source again.** Reading, macros, names and lowering are 13 to 23% in hexyl, 29 to 50 in ripgrep and 23 to 50 in wasm-tools. None of the first four ideas takes that away, except for the macros.
- **Nearly all that runs again gives the same answer.** At most 8% of the queries that ran gave another one that we can see. If we count all that have no hash as others, it is between 10 and 39%. That is a count, and not a time.
- **Not compiling the crates above is worth the most, and only in some edits.** In E3, a private function more, it could be 54% in ripgrep and 98 in wasm-tools. In a project of one crate, and for an edit at the top, it is nothing.
- **To load and save less could give up to 7 to 20%, and a warm process up to 12 to 33%.** Both have the loading in them. These are ceilings: nobody makes any of it free.
- **To remember macros is worth it where there are many:** 13 and 18% in two edits of wasm-tools that only touch the program, 5% or less in the rest, and 2% or less in the other projects.
- **On a Mac there are two more things to win:** starting rustc, in `check`, and the hard links, when there is code.
- **More threads do not help much after an edit.** Eight make it from 19% shorter to 9% longer, and take 15 to 59% more processor time. With several agents that time is somebody else's. On a Mac with 16 processors hardly anything gets slower, and most edits win little: with four threads the wait is from 23% shorter to 1% longer, for 4 to 20% more processor time.
- **Vector instructions have little to win here, and nothing above 1%.** Copying, comparing and looking for bytes use them already, and emptying pages is the system. Tables in memory are 1.2 to 1.8% of `check`, but that is the sum of 47 to 200 tables that grow, none above 0.3%, and what would help there is to know their size before. What is left without vector instructions, hashing answers, splitting source and hashing for the linker, is under 1% each, also if it cost nothing. So [WP-602](../../DELEGATION.md#wp-602-flat-data-and-vector-instructions) ends here.

## What it does not show

- **What a Mac does that has nothing else to do.** Starting a process and making a link wait for the system, and it had much to do for others. So those two shares are probably too large.
- **What somebody waits for.** With one job, the times of all the rustc add up. With several, some run at the same time. Our wrapper is a script in Python that starts with each compile, so we give no waits for `check`.
- **How much time the queries with the same answer take.** We counted them. *Repeated* is the time, and it is the least: what an edit makes run again in vain counts there as needed.
- **The time without a profile.** [In 0003](../0003-rustc-after-an-edit/#what-it-does-not-show) the profile costs 4 to 13% more processor time.
- **More than 4 cores on Linux.** Eight threads had to share four.
- **A clean line between stages.** What checking asks other crates counts as *dependencies*, and an old answer that somebody reads counts as *load*.
- **Large differences only.** Builds of the same edit differ by up to 13% in hexyl, 9 in ripgrep and 5 in wasm-tools, from the fastest to the slowest.
- **Another version of rustc.** `graph.py` reads a format that changes, and stops if the file does not end where it should.

## Run it

On a machine with Linux, `rustup` and `sudo` for `perf`. It installs `perf` and the names of the C library. These are the five jobs that we ran, none longer than 14 minutes, from the top of the repository:

```console
experiments/0016-what-rustc-repeats/job.sh 'check hexyl 2.5' 'check ripgrep 5' 'threads hexyl 1.5'
experiments/0016-what-rustc-repeats/job.sh 'check wasm-tools 11'
experiments/0016-what-rustc-repeats/job.sh 'same hexyl 0.4' 'same ripgrep 0.8' 'threads ripgrep 1.8' 'bytes hexyl 0.7' 'bytes ripgrep 1.5' 'test wasm-tools 4'
experiments/0016-what-rustc-repeats/job.sh 'same wasm-tools 3.5' 'threads wasm-tools 3 E1 E4 E9' 'bytes wasm-tools 3 E1 E4 E9'
experiments/0016-what-rustc-repeats/job.sh 'bytes-check hexyl 0.6' 'bytes-check ripgrep 1.2' 'bytes-check wasm-tools 3 E1 E4 E9'
```

`python3 results.py out/*.jsonl.gz` makes [`results.json`](results.json) from what they leave, and prints all the tables. Without files it prints them from there. [`queries.txt`](queries.txt) has the names of the queries of Rust 1.100.1.

On a Mac there is nothing to install but `summarize` of [measureme](https://github.com/rust-lang/measureme), so there it is `repeats.py` by itself, with `check`, `test` and `threads` for each project. `python3 results.py mac.json` prints the tables of [`mac.json`](mac.json).
