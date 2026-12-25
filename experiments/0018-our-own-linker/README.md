# 0018: What does a linker of our own save on a Mac, and does it write the same programs?

**Label:** [indications](../../CONTRIBUTING.md#rules-for-claims-and-numbers), every time on this page. They were taken on 24 and 25 December 2026 on a Mac with an M3 Max and macOS 27.0, with stock Rust 1.100.1 and Apple's linker `ld-27037.1`. Somebody was working on that Mac: its load average was between 25 and 44. Our work had the lowest priority and 4 threads. So they say how far apart two linkers are, and not what you will wait. What is counted and compared, not timed, does not depend on that.

## Why it matters

**The decision:** whether [`chispa-ld`](../../crates/chispa-ld/src/lib.rs) links the part of a program that changes, for [the fast answers of `quick`](../../docs/architecture/image.md#link-less), or Apple's linker goes on doing it.

**What would change our mind:** one program that does something else than the one that Apple's linker makes of the same files. No saving is worth that.

## Method

A script did it all in a copy of this repository and in a new directory, with nothing of whoever uses the Mac. It ran five times, not always with all its parts, and between rounds we mended what the last one had found.

| Part | What it did | Rounds with figures here |
|---|---|---|
| `times` | Linked each program of a project 10 times (3 in tokio), in a process that was already running, and gave the middle round. Then it started 40 copies of three small programs, each one new for macOS | 2 and 3 |
| `edits` | Made 8 edits inside a function of a library, with each linker in turn. After each one `quick` built the tests | 2 |
| `again` | Linked and started two programs in turn under one name, one process for each link | 4 |
| `projects` | Linked every program with both linkers from the same files, compared them with [`chispa-image`](../../docs/rfcs/0000-image-checker.md), and ran the tests of the project with each | 4, and tokio's tests in 3 |
| `tools`, `look` | Asked Apple's own tools about the programs | 1 to 4 |
| `tests` | Ran the tests of `chispa-ld` and `chispa-link` | 5 |

The projects are ripgrep at `496a9db8`, bat at `61398f03`, tokio at `1aa0232a`, and one made for this: five small crates and 40 test programs.

**It cannot be run again.** The scripts measured with a patch and a feature for the tree as it was just before our linker was turned on. They fit no later one, so they are not here.

The raw figures are in [`results`](results/): [`times.txt`](results/times.txt), [`edits.jsonl`](results/edits.jsonl) and [`programs.txt`](results/programs.txt).

## Result

### One link, without its process

In milliseconds for each program, *processor / wait*. The programs have 0.17 MB on average in the made project, 1.48 in ripgrep and 2.34 in tokio.

| Project | Programs | Round | Ours | Ours, nothing in common | Apple's | Ours, three at once | Apple's, three at once |
|---|---:|---:|---:|---:|---:|---:|---:|
| Made | 45 | 2 | 2.3 / 2.3 | 4.3 / 4.3 | 90.6 / 29.3 | 2.8 / 1.0 | 84.3 / 12.1 |
| | | 3 | 3.1 / 3.1 | 5.6 / 5.6 | 84.5 / 40.2 | 3.7 / 1.3 | 80.4 / 15.0 |
| ripgrep | 19 | 2 | 13.9 / 13.9 | 19.5 / 19.5 | 220.8 / 48.9 | 17.4 / 7.1 | 203.0 / 22.7 |
| | | 3 | 21.0 / 23.5 | 27.0 / 29.5 | 139.3 / 87.6 | 25.6 / 11.5 | 144.1 / 30.7 |
| tokio | 151 | 2 | 13.9 / 14.1 | 29.7 / 30.0 | 173.4 / 73.1 | 14.8 / 5.0 | 163.3 / 22.3 |
| | | 3 | 17.8 / 18.8 | 39.2 / 41.6 | 171.9 / 56.9 | 18.1 / 6.3 | 161.5 / 24.7 |

*Nothing in common* means that each link reads the libraries again. Otherwise the links of one process read them once, as in `quick`.

Ours waits 3 to 13 times less and uses 7 to 40 times less processor. Three at once, the wait is 2.7 to 12 times shorter. The same linker differs by up to 1.8 times between the two rounds, so do not read more into it than that.

### One link, with its process

11.6 ms, and 25.8 ms to start what it wrote: the middle of 1,171 times, with one small program. We did not take the same for Apple's linker.

### After an edit

Seconds, for `quick` to build the tests after an edit inside a function. *Processor* and *wait* are of the whole command, which also starts the test programs. The middle of 8, and from the least to the most:

| Project | Linked after each edit | Linker | Processor | Until everything is built | Wait |
|---|---:|---|---:|---:|---:|
| Made | 44 | Apple's | 4.42 (4.32 to 4.64) | 0.64 (0.60 to 0.65) | 1.28 (1.18 to 1.31) |
| | | Ours | 0.93 (0.89 to 1.01) | 0.23 (0.22 to 0.24) | 1.02 (0.99 to 1.10) |
| ripgrep | 8 | Apple's | 2.64 (2.60 to 3.08) | 0.48 (0.46 to 0.52) | 0.66 (0.62 to 0.73) |
| | | Ours | 1.58 (1.36 to 1.71) | 0.42 (0.40 to 0.46) | 0.59 (0.56 to 0.80) |

With 44 programs above the edit, the build takes a third of the time. With 8 it saves some 0.07 s, and in the wait the two overlap: there most of it is compiling. The processor time goes down in both.

### Size, and the first launch

One small program with debug information, the middle of 40:

| Program | Size | First launch | The next one |
|---|---:|---:|---:|
| In one piece | 537,136 bytes | 145.2 ms | 4.0 ms |
| In two parts, by Apple's linker | 97,024 bytes | 142.9 ms | 4.7 ms |
| In two parts, by ours | 95,440 bytes | 142.5 ms | 4.8 ms |

Whoever links it, macOS takes as long to check it. For a program this small, being in two parts does not make the first launch shorter either.

### Are they the same programs?

| Project | Compared | Equivalent | Not in two parts, so not compared |
|---|---:|---:|---:|
| Made | 45 | 45 | 3 |
| ripgrep | 19 | 19 | 17 |
| bat | 23 | 22 | 36 |
| tokio | 151 | 151 | 55 |

- **The other one of bat** was a mistake of the checker: it took the zeros between two tables for part of the first one. That is mended, with a test. We have not compared that program again on a Mac.
- **The tests say the same** with both linkers in the made project, ripgrep and bat, and in tokio in round 3. In round 4 a test of tokio, `fifo_multiple_writes`, did not end with *Apple's* linker and was stopped after ten minutes, so there is nothing to compare there. With ours all of them passed.
- **One name, many programs:** 1,171 links in a row, and a launch after each one. The right program started every time.
- **What macOS says:** `codesign` and `dyld_info` accept what ours writes. `lldb` finds the same lines, and `dsymutil` says the same as of a program in one piece.
- **In round 5,** with our linker turned on, the 58 tests of `chispa-ld` passed, the 44 of `chispa-link` that build whole projects, and the one that starts a thousand programs. Of the 118 small ones of `chispa-link` one failed, with ours turned off too: nobody was told why the system could not be asked. That was mended after the round, and we have not run it on a Mac since.
- **On Linux,** where nothing of this can be started, we linked the same files with LLVM's linker too, on 25 December 2026. In two parts, none of 190 programs was different (ripgrep with debug information and without, regex and tokio), but the checker could not compare everything in them. In one piece, 10 of regex and 4 of ripgrep were equivalent, and in the other 13 of ripgrep it could not say where one piece of data ends. The scripts for this are not here.

No round found a program of ours that did something wrong. What they did find is links that ours left to Apple's without need, and mistakes in the scripts and in the checker.

## What we conclude

Our linker does [the one case that it knows](../../docs/architecture/image.md#link-less) for much less processor, and that counts most when several agents build at once. It is on for `quick`, on Macs with an Apple processor. How long somebody waits after an edit changes a lot if many programs are above it, and little if there are few.

## What this does not show

- **A time that you can expect.** One Mac, busy, and no [benchmark protocol](../../docs/benchmark-protocol.md).
- **The programs that were not cut in two.** In those only the standard library never changes, or rustc asks for a list of exported names, as for procedural macros. Apple's linker makes them as always.
- **The first link of each shared part.** Apple's linker does it, and ours learns from what it wrote what the system has. These times do not count it.
- **Pointers into the shared part, by the checker alone.** It says *not checked* for them when it looks at one program. The comparison of two does look at them.
- **What nobody has looked at:**
  - a debugger that starts a program, or stops in one. `lldb` only read the files, because developer mode was off;
  - crash reports, `sample` and Instruments;
  - a program on a Mac that brings its own C++ `operator new`. Ours refuses those names, and only tests on Linux have seen it;
  - another version of macOS, of Rust or of Apple's linker, and another Mac.
