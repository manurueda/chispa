# 0011: Does our cache help on the machines of GitHub?

**Label:** measured on 24 December 2026, on machines of GitHub with Linux (x86_64, 4 cores). Such a machine is shared, and each figure is the middle one of one to three builds, so the times are [indications](../../CONTRIBUTING.md#rules-for-claims-and-numbers). Nothing here comes from a Mac or from Windows.

## Why it matters

On a Mac, our cache spares a new worktree from compiling what another one has. A job on GitHub is like a new worktree on a new machine: it starts empty, compiles, and is thrown away. So it looks as if the same cache would help there, if GitHub kept it between the jobs.

## Method

The project is [Dardo](https://github.com/manurueda/dardo), which is public: 29 crates, and some 220 of others. [`bench.py`](bench.py) builds the tests of two groups of them, `brain` and `gate`, at version 0.4.76. It keeps the result in several ways, packed as [`actions/cache`](https://github.com/actions/cache) does it. Then it builds two later commits of the same day with each. Before every build there is a new checkout, nothing is there but what was kept, and the system has forgotten all files. What is compared ran on the same machine.

| What was kept | What it is |
|---|---|
| **The crates of others** | `target` without the project's own crates, and what Cargo has downloaded. It is what Dardo keeps, and [`Swatinem/rust-cache`](https://github.com/Swatinem/rust-cache) leaves the same to compile: we tried that too. |
| **Our store** | What `chispa` keeps when it is the `RUSTC_WRAPPER`, and what Cargo has downloaded |
| **All of `target`** | With our own crates. A checkout gives every file a new time, and Cargo goes by that, so [`times.py`](times.py) gives the files with the same content the time that they had. |
| **All, and what rustc remembers** | The same, built with `CARGO_INCREMENTAL=1` |

## Result

Seconds until the tests are built. *A little* is 38 minutes later, with a change in 2 crates that few others need. *A lot* is an hour later, with changes in 12. The two tables come from different machines, so they are not to be compared with each other.

**With Rust 1.96.0,** which is what Dardo uses:

| What was kept | `brain`, a little | `brain`, a lot | `gate`, a lot | Packed, MB |
|---|---:|---:|---:|---:|
| Nothing | | 77.9 | 55.2 | |
| The crates of others | 26.1 | 25.3 | 20.9 | 209 and 172 |
| Our store | 42.6 | 41.5 | 32.6 | 187 and 166 |
| The crates of others, and our store | | 25.4 | 21.6 | |
| All of `target` | 9.5 | 25.1 | 20.4 | 268 and 194 |
| All, and what rustc remembers | 4.1 | 13.6 | 7.3 | 462 and 303 |

**With Rust 1.101.0.** From 1.100 on, our cache shares programs, build scripts and macros on Linux too. Here it also kept what rustc remembers:

| What was kept | `brain`, a little | `brain`, a lot | `gate`, a lot | Packed, MB |
|---|---:|---:|---:|---:|
| The crates of others | 21.5 | 21.5 | 24.6 | 207 and 171 |
| Our store | 20.1 | 25.5 | 17.7 | 381 and 279 |
| All, and what rustc remembers | 4.9 | 12.5 | 6.4 | 451 and 294 |

To unpack it, add 2 to 3 s for the crates of others and for our store, and 2 to 6 for all of `target`.

**What our store did in the second table:** of 220 things of others that `brain` compiles, 206 came from it, in 4.2 s for all. Of 20 of Dardo's own, 19 were compiled every time. The reason was always the same: they can use a macro, and on Linux [we cannot see what macros read](../../docs/architecture/sharing.md#what-ours-does-not-share). They did start from what rustc remembered.

### How old it may be

The same later commit, after what an older version had left with what rustc remembers. In brackets, what it takes with the crates of others alone, on the same machine.

| Kept | `brain` | `gate` |
|---|---:|---:|
| 1 hour before, 55 files changed since | 13.6 s (25.3) | 7.3 s (20.9) |
| 3 hours, 97 files | 14.9 s (19.0) | 13.4 s (20.5) |
| 13 hours, 423 files | 19.4 s (19.0) | 19.0 s (20.5) |
| 24 hours, 530 files | 19.9 s (19.0) | 19.6 s (20.5) |

The tests of the last row were run too: the same 365 and 427 passed as without what rustc remembered, and none failed.

### One cache for every choice of crates

Somebody who mends something builds some crates and not all. With one cache that had everything, Cargo built 50 crates of others again for five of Dardo's, 36 for `gate` alone and 11 for two of its programs. Other crates turn on other features, so for Cargo they are something else. Then what rustc remembers of its own crates is of no use either: after *a lot*, those five took 39.1 s with it and 34.0 without it.

### What Cargo is preparing

Nightly Cargo can go by the content of files instead of their time, with `build.fingerprint = "content"`. We tried the one of Rust 1.103.0. In a new checkout where nothing had changed it still compiled 6 of Dardo's crates, in 13.1 s. One of them has a build script that says `rerun-if-changed`, which [still goes by the time](https://doc.rust-lang.org/nightly/cargo/reference/unstable.html), and the others need that one.

## What we conclude

- **Our cache is not worth it there.** With Rust 1.96 it took 11 to 17 s longer than the crates of others alone, and next to them it added nothing. With 1.101 it is level with them: 7 s less in one case, 1 less in another and 4 more in the third. Those 7 s come from what rustc remembers, and with that Cargo alone took 11 s less still.
- **It cannot do better than `target` itself.** On a Mac it finds in one folder what was compiled in another. On GitHub the folder is the same in every job, so Cargo can go on with all that was there, and starts nothing for what has not changed.
- **What rustc remembers is worth taking along while it is fresh.** After an hour it took 42 to 74% off the building, after three 22 and 35%, and after thirteen next to nothing. A project that changes as fast as this one would have to keep 300 to 460 MB again and again.
- **So the crates of others come first,** and every tool for GitHub keeps them. We build nothing for these machines: [D37](../../docs/decisions.md).

## What it does not show

- **Macs and Windows.** On a Mac with an Apple processor our store shares more than on Linux, because there we can [watch macros](../../docs/architecture/sharing.md#what-ours-does-not-share). That does not change the argument: Cargo can use all of `target` there too.
- **Another project.** 55 of Dardo's 1,093 files changed in that hour. In one that changes less, what is kept stays fresh for longer.
- **The time to bring it back over the network.** In our runs GitHub's logs say 85 to 185 MB each second, so 200 MB are 1 to 2 s and 460 are 2 to 5.
- **All that our store costs on a new machine.** It has to hash the compiler there. Here the machine was the same, and it knew that already.

## Run it

On a machine of GitHub with Linux, because it empties the memory of the system and deletes `~/.cargo/registry`:

```console
python3 bench.py all brain -p dardo-server -p dardo
python3 bench.py ages
python3 bench.py some
BENCH_RUST=1.101.0 python3 bench.py best brain small,large -p dardo-server -p dardo
```

The first and the last one are the two tables, and need our program in `~/bin/chispa`. rustup has to have Rust 1.96.0 and 1.101.0. Each one takes 5 to 15 minutes, and leaves `rows.json`, the times of each crate and what our cache said of it in the folder `out`. [`results.json`](results.json) has all the rows of ours.
