# 0008: What would it save to have a rustc before one needs it?

**Label:** measured on 24 December 2026, on a machine of GitHub with Linux (x86_64, 4 cores) and rustc 1.100.1. Such a machine is shared, so the times are [indications](../../CONTRIBUTING.md#rules-for-claims-and-numbers). [What a Mac says](#on-a-mac) is from two days later, while others were working on it.

## Why it matters

After an edit, each rustc starts from nothing. A stock one can be started early: with `rustc … @/dev/fd/0` it loads its libraries and then waits until somebody writes the last argument ([how](../../docs/architecture/rustc-state.md#can-a-process-be-copied)). If that saved a good part of an edit, it would be worth having some that wait.

## Method

[`gate.rs`](gate.rs) writes down how Cargo starts each compiler of a project, and starts the same ones again. After an edit it does it in two ways, one after the other: *cold*, when the edit is there, and *loaded*, started before it and waiting. The library and its tests are compiled at the same time, as Cargo does. [`make.py`](make.py) makes up two workspaces, one of 3 packages and one of 60. The third is helix 25.07.1, a public editor, where the edit is in `helix-core`.

[`job.sh`](job.sh) does all of it from the top of the repository, and [`results.py`](results.py) makes [`results.json`](results.json) of what it writes.

## Result

Milliseconds until rustc has ended: the median, and in brackets the 10th and the 90th percentile.

| Edited crate | Cold | Loaded | Less | Runs |
|---|---:|---:|---:|---:|
| Library, 3 packages | 15.2 (13.7 to 23.3) | 10.9 (9.7 to 19.2) | 4.3 | 40 |
| Its tests | 47.2 (44.3 to 51.6) | 42.8 (40.7 to 46.6) | 4.4 | 40 |
| Library, 60 packages | 33.1 (31.8 to 34.3) | 28.1 (27.3 to 33.7) | 5.0 | 40 |
| Its tests | 64.0 (62.1 to 65.4) | 59.5 (57.7 to 62.5) | 4.5 | 40 |
| `helix-core` | 502 (494 to 513) | 500 (487 to 514) | 2 | 8 |
| Its tests | 733 (726 to 743) | 727 (714 to 736) | 5 | 8 |

**What a rustc costs that has nothing to do:**

| | ms |
|---|---:|
| From its start until it reads its arguments. This is what can be saved. | 3.85 (3.65 to 4.03) |
| From there to its first source | 1.06 (1.02 to 1.09) |
| From there to its end, with an empty library | 4.14 (4.02 to 4.24) |

**What one costs that waits:** 3.1 ms of processor, and 5.2 MB that are only its own. The first one brings 78 MB, most of which the others share.

**Whether the result is the same.** In 44 compiles (22 edits of a library and its tests) a loaded rustc said the same as a cold one and left the same files, except for two: the `.rlib`, and `query-cache.bin`, where rustc keeps what it remembers. Two cold ones differ in the same two.

**If nobody writes, or somebody stops it,** it ends and has changed no file.

### Where the time of one rustc goes

Milliseconds of a cold one after the same edits, by `-Ztime-passes`, compiled alone: medians of 20 runs, and of 6 for helix.

| | Library, 3 packages | Its tests | Library, 60 packages | Its tests | `helix-core` | Its tests |
|---|---:|---:|---:|---:|---:|---:|
| Its start and its end | 4.7 | 5.3 | 5.1 | 5.3 | 6 | 6 |
| Reading, macros and names | 1.5 | 2.6 | 6.1 | 7.4 | 117 | 154 |
| Types, borrows and other checks | 1.5 | 2.4 | 4.2 | 5.0 | 85 | 99 |
| Metadata and code | 1.8 | 6.1 | 6.0 | 5.5 | 174 | 113 |
| Saving what it remembers | 0.4 | 0.9 | 1.5 | 1.6 | 39 | 57 |
| The linker | 0 | 25.8 | 0 | 29.2 | 0 | 206 |
| The rest, which it does not tell apart | 3.9 | 5.9 | 10.1 | 11.7 | 114 | 125 |
| **Whole** | **13.7** | **48.9** | **33.1** | **65.9** | **536** | **760** |

### Going on before rustc has ended

rustc says when a file is linked, and then it still has things to do: 1 to 2 ms in the small crates and 8 to 10 in `helix-core`. After that comes whoever is in its place. So we had `quick` start a test, and whatever links a library, as soon as rustc says so. The verdict still waited for the end of rustc. This is a whole `chispa test` after an edit, with 50 of each version in turns:

| Edit | Waits for the end | Goes on | Less, pair by pair |
|---|---:|---:|---:|
| 3 packages | 62.6 (61.0 to 65.4) | 62.6 (61.3 to 67.4) | 0.1 (-2.4 to 3.4) |
| The same, with a test of 100 ms | 163.9 (162.3 to 165.8) | 162.3 (161.4 to 165.0) | 1.5 (-1.4 to 4.0) |
| 60 packages | 104.0 (101.3 to 106.9) | 103.1 (101.6 to 106.9) | 0.5 (-2.5 to 3.6) |
| The same, with a test of 100 ms | 200.3 (197.8 to 232.5) | 197.7 (194.7 to 237.0) | 2.7 (-1.5 to 9.0) |
| 60 packages, in one that others use | 687.6 (671.1 to 711.9) | 680.8 (669.0 to 715.9) | 5.2 (-14.6 to 23.9) |

It is 1% or so, and every range includes nothing at all. The change is not in the repository, so `job.sh` does not repeat this table.

### On a Mac

An M3 Max with macOS 27.0, on 26 December, with others at work (load average 18 to 27). The two workspaces that are made up, 25 runs of each:

| Edited crate | Cold | Loaded | Less |
|---|---:|---:|---:|
| Library, 3 packages | 44.4 (43.2 to 49.9) | 21.9 (20.6 to 24.3) | **22.5** |
| Its tests | 108 (105 to 115) | 87 (81 to 92) | **22** |
| Library, 60 packages | 93.6 (82.8 to 128) | 70.4 (59.8 to 86.0) | **23** |
| Its tests | 147 (127 to 273) | 127 (107 to 156) | **20** |

There it is five times as much. From its start until it reads its arguments a rustc takes 23.0 ms (22.5 to 23.7), nearly all of it processor time, and with an empty library it ends 9 ms later. That is macOS getting ready the library in which nearly all of the compiler is.

One that waits has cost 21.8 ms of processor, and it holds 8 MB that are only its own. With 2, 4 and 8 of them it is the same for each. What a loaded one leaves differs from what a cold one leaves, and two cold ones differ just as much: on a Mac the names of the object files have a part that is new each time.

Another thing came out: each time that rustc links, it spends 5 to 6 ms asking `xcrun` where the SDK is. If the variable `SDKROOT` says it, it does not ask.

**Is it 10% of what somebody waits,** which would change [our decision](../../docs/decisions.md)? *Modelled:* after an edit in hexyl two rustcs come one after the other, so it would be 45 of the 650 ms that [`chispa test` takes there](../0022-the-first-launch/README.md#after-an-edit), or 7%. In ripgrep five do, and it is 115 of 2,300, or 5%. In a project as small as our made-up ones it is more than 10.

**In `cargo check` it is more,** because there is no program to link and no test to run. The nine edits of [0016](../0016-what-rustc-repeats/#on-a-mac) start 1 to 44 rustcs. Without 21.5 ms of each one they would take 13 to 20% less in hexyl, 6 to 16 in ripgrep and 5 to 17 in wasm-tools: 17, 8 and 12% in the middle edit (*modelled*, with the time of rustc there and that of Cargo by itself, as if all of it came one after another).

## What we conclude

- On Linux it saves the 4 to 5 ms of the start and nothing else. That is a third of the smallest compile, less than a tenth of any test program, and nothing that one can notice in a large crate.
- Not waiting for its end gives even less, and then a test would run while our wrapper still stores its program.
- On a Mac it saves 20 to 23 ms for each compile. That can be seen in small crates. In the projects that we know it is less than a tenth of the wait for the tests, and about a tenth of a check.
- We build neither: [D34](../../docs/decisions.md).
- In a small crate the linker is half of what its tests take. In a large one it is a quarter, and what rustc does with the whole crate is most of the rest.
- One that has also read the metadata of the libraries could save 2 ms more at most (*modelled*, from the passes in `results.json`). A stock rustc has no place to wait there.

## What it does not show

- **What it gives in a real project on a Mac.** That is modelled, and helix was not measured there.
- `Cold` is a rustc started by a small program, without Cargo and without a cache in its place.
- The test that starts a real project early never got as far as that, because Cargo had to build there. That a library or a test does start sooner was only seen in tests with made-up compilers.
- The made-up workspaces have small crates, which is where the start counts most.
