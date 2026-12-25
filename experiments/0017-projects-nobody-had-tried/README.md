# 0017: Are we right in large projects that nobody of us had tried?

**Label:** measured on 25 December 2026, on machines of GitHub with Linux (x86-64, 4 cores) and stock Rust 1.100.1. What it says about results was compared file by file. The times are [indications](../../CONTRIBUTING.md#rules-for-claims-and-numbers): such a machine is shared, and each figure is from one run. Nothing here comes from a Mac.

[How much of an edit is running the tests](tests.md) is the other half of this experiment.

## Why it matters

**The decisions:** whether what we say about being right holds outside of the projects that we know, and which of our reasons for not sharing a compile is worth a mend.

**What would change our mind:** one wrong result of the cache is enough to stop everything else.

## Method

[`try_project.py`](try_project.py) takes a project and four versions of it: a commit, the one before, that one with a new function in a crate that many others use, and with another number in that function. One worktree fills the cache. A second one goes through the versions with our cache, with plain Cargo, and with our cache when there is nothing in it, always in the same path. A third one asks `chispa test`.

- **Messages of the compiler and tests** have to be those of plain Cargo.
- **Files** have to be those of the empty cache, because we ask rustc to leave out where a worktree is, and so ours are never those of plain Cargo. If one differs, everybody builds again. It does not count if a second build with an empty cache does not repeat it, or if plain Cargo makes another one after an edit than from nothing.
- **`chispa test`** has to say the same as `cargo test`, at once and when it has confirmed it.

In a library we compare what is inside, because after a session rustc puts a random word in the name of each object.

## Result

**The cache gave no wrong result in the eight large projects. `chispa test` gave one wrong first answer, in nushell, and the confirmation contradicted it.**

| Project | Tests | Compiles | Reused in the second worktree | Processor time that they stand for | Second worktree, processor time against plain Cargo |
|---|---:|---:|---:|---:|---:|
| bevy, 5 packages | 2,250 | 166 | 141 | 33% | 77 s, 171 |
| cargo, 4 packages, some tests | 217 | 378 | 340 | 61% | 379 s, 590 |
| diesel, with SQLite | 801 | 99 | 87 | 61% | 30 s, 88 |
| jj | 3,675 | 589 | 521 | 86% | 132 s, 942 |
| nushell, without its plugins | 16,151 | 859 | 715 | 53% | 514 s, 1,260 |
| ruff, 5 packages | 3,135 | 423 | 359 | 61% | 281 s, 831 |
| rust-analyzer | 8,392 | 393 | 296 | 43% | 238 s, 666 |
| wasmtime, 3 packages | 664 | 265 | 228 | 73% | 74 s, 279 |

The last column is lower than the one before says, because what is not reused starts from what rustc remembers of the first worktree. After an edit both need the same. The first worktree needs what plain Cargo needs, up to 14% more in wasmtime.

In cargo 51 tests fail in one version and 2 in the others. The same ones fail without us.

### The wrong first answer

A test program of nushell asks where the target directory is, hears `target`, and refuses a `nu` that is in `target/chispa`. So `chispa test` said that it fails, and 40 minutes later that stock Rust contradicts it. For the next edits stock Rust answered in front, and it was right. It is [a limit that we keep](../../docs/rfcs/0000-command-line.md#what-is-wrong-today). None of the other seven does this.

### Why the others are not reused

Part of the processor time of all compiles, in the second worktree with the same commit:

| Reason | bevy | cargo | diesel | jj | nushell | ruff | rust-analyzer | wasmtime |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| We cannot see what its macros do here | 66% | 32% | 39% | 14% | 40% | 39% | 54% | 27% |
| Its macros know where Cargo builds | 1% | 1% | 0% | 1% | 7% | 0% | 3% | 0% |
| It had only been compiled from other files or libraries | 0% | 6% | 0% | 0% | 0% | 0% | 0% | 0% |

All the rest together is less than 1%: sources from standard input, the option `-o`, and what does not say what it writes.

**Only the first one is worth a mend,** and it is nearly all of it. It falls on the crates of the project itself, and [watching macros on Linux](../../docs/rfcs/0000-shared-cache.md#watching-macros-on-linux) is what is missing.

After an edit, 45 to 89% of the processor time goes to programs, which we only keep the first time. That is on purpose: they are large and change with every edit.

### What looked wrong and was not ours

- **rust-analyzer:** its tests install the sources of the standard library with rustup. What is compiled after that has other paths in it. Our cache noticed. Now the script installs them first.
- **rust-analyzer and cargo:** the metadata of ten crates have two entries in another order, or the hash of a crate that has, if rustc starts from a session. In rust-analyzer plain Cargo makes the same eight crates different too, after an edit and back. In cargo it is two crates. The control clears one of them. The other, `cargo-util-terminal`, counts as different in the second run. In the first one a build without us did not repeat it either. Our cache had given nothing for it, and all its object files are the same.
- **ruff and cargo:** several processes of `make` write at once what comes out of a build script. Now we only compare the lines that Cargo reads.
- **nushell and jj:** what the tests write cuts lines of the harness in two, or puts something in front. So the script also reads the totals.

## What it does not show

- **A Mac,** where our cache shares macros and build scripts and has other ways to be wrong.
- **What people do in weeks.** These are four versions in a row, not [random edits](../../crates/chispa-referee/README.md).
- **The libraries of the projects' own crates in jj and nushell.** Their `.rlib` did not count there, because the script did not look inside yet. Their metadata, programs and tests did.
- **A test in place of another one, if lines are cut.** In nushell the script would not see that. It would see one that fails, and one that is missing.
- **swc and polars.** We expected them to need the nightly version and did not try.

## Every week

[A workflow](../../.github/workflows/weekly.yml) tries another project each Monday, as it is that day. We have proven it with rust-analyzer, where it passes, and with a mistake on purpose, a wrapper that gives back the library of the version before. There it fails for that library and nothing else. nushell and jj are not in the list, because they take longer than 75 minutes, nor is ruff, which came close to that once, and cargo is not, because of that order in its metadata. The same could make it fail for another project one day: then a `.rmeta` differs, its objects do not, and the tests pass.

## Run it

It needs Linux or macOS, some 80 GB for the largest and an hour or two:

```console
cargo build --release --locked -p chispa
python3 experiments/0017-projects-nobody-had-tried/try_project.py ruff
python3 experiments/0017-projects-nobody-had-tried/sum_up.py out
```

For another project, give it `--url`, `--commit`, `--library` and the arguments of `cargo test` after `--`. [`projects.json`](projects.json) has the commits of these.
