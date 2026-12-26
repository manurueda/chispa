# A build that takes too long

How to find out what a slow build is doing, with what Cargo and Chispa know already, and how to send it to us without sending your project. It takes ten minutes, and there is nothing to install. What begins with `cargo` works without Chispa too.

What we want most is **a build that is slower with Chispa than without it**, and any figure that contradicts [our estimates](estimates.md). We know that [the first edit in a new worktree](architecture/sharing.md#the-first-edit-in-a-new-worktree) is slower: it takes 1.2 to 2.4 times as long [in three projects on Linux](figures.md). On a Mac it was slower in [one project](../README.md#what-works-today-before-and-after) and faster in [two others](../experiments/0022-the-first-launch/README.md#after-an-edit).

Nothing here sends anything by itself. We have followed this page from start to end only on Linux and with three tiny crates, so if a step does not work for you, [tell us](https://github.com/manurueda/chispa/issues/new?template=problem.yml) that too.

## 1. Which build is it?

Look at one kind at a time. What makes one slow may have nothing to do with the others.

| Before it | What Cargo compiles | What `chispa test` compiles |
|---|---|---|
| Nothing has changed | Nothing | Nothing |
| You edited one file | Its crate, and all that depend on it | Its crate, and of those that depend on it the ones that can see the change. The confirmation does the rest, behind. |
| You only wrote a comment in a crate of macros | Its crate, and all that depend on it | Its own unit tests, and [nothing above](architecture/identity-and-keys.md#stopping-early). The confirmation does the rest, behind. |
| It is a new worktree | Everything | Little of what another worktree has compiled already |
| It is the first build of all | Everything | Everything |

If yours compiles more than this, step 4 says what and why.

## 2. How long, and how much work?

Make a small edit, like the ones that you make all day. Then:

```sh
time cargo test
time chispa test
time chispa wait
```

- The last one is what stock Rust takes to confirm it, now and not behind. The first time in a worktree it builds everything in a copy of its own.
- A confirmation behind takes much longer now and then. One in a hundred [begins from nothing](architecture/verdicts.md#a-clean-build-is-the-judge), to be sure of what was there. `chispa wait` never does that for this reason.
- Do it three times, each time with a new edit, and write all of them down. Change the order of the first two now and then.
- Leave out the first `chispa test` of a project. It builds everything in a directory of its own.
- If `chispa doctor` says that the shared cache is on for every Cargo, type `CHISPA_CACHE=off cargo test`.

`time` says how long you waited (`total`, or `real`) and how much work it was for the processor (`user` and `system`, together):

| The work is | It can be | Go to |
|---|---|---|
| Much more than the wait | Several cores that compile or run tests | Step 4 |
| About the same | One thing at a time: a crate that all the others wait for, or a linker | Step 5 |
| Less than the wait | Something that waits: for other builds, for the disk, for macOS, which looks at new programs, or tests that sleep | Steps 3 and 6 |

## 3. Is it the Mac?

```sh
chispa doctor
uptime
sysctl -n hw.ncpu
sysctl vm.swapusage
```

The first of the "load averages" of `uptime` is how many wanted a core in the last minute, and `hw.ncpu` is how many there are. If "used" grows during a build, there is not enough memory.

`chispa doctor` changes nothing. It says, among other things, whether macOS scans each new program, whether the disk is almost full, and whether your Rust is one that we do not know. With one that we do not know, [every worktree compiles everything](supported.md#versions-of-rust).

## 4. What was compiled, and why?

**With Cargo.** Make an edit, and type this in the place of the slow command:

```sh
cargo test --no-run -v 2>&1 | grep Dirty
```

There is a line for each crate that has to be compiled again, with the reason. The first ones matter, such as ``the file `src/lib.rs` has changed``. Most of the others only say that a dependency was rebuilt.

Then type it once more, without an edit. There should be no lines. If there are, something is compiled every time, for example because a build script asks Cargo to look at a file that does not exist.

**With Chispa.** `chispa cache` adds up why crates were compiled, why some results are not for everybody, and why some tests run every time. What took the most processor time goes first. It says since when. Its first line names a directory. A file there, `journal`, has a line for each compile. These are the longest of the last five minutes:

```sh
jq -r 'select(.at > now - 300) | [.took, .cost, .outcome, .what, .why // .unshared] | @tsv' \
  ~/Library/Caches/chispa/journal | sort -rn | head -20
```

The two numbers are the wait and the work, in milliseconds. If the wait is much longer, that compile was waiting for others. `waited` in the same line says how long it was for its turn (`for_a_turn`), and how long for somebody who was compiling the same (`for_the_same`). Then comes what happened:

- `Reused`: it was there already. `Linked`: it was only linked, without the compiler.
- `Kept`, `Tied` and `Alone`: it was compiled. Only what was `Kept` is good for all your worktrees.

For test programs there is a file like this one, `tests`. macOS has had `jq` since version 15.

## 5. Which crate?

After an edit, or in a new worktree:

```sh
cargo test --no-run --timings
open target/cargo-timings/cargo-timing.html
```

Look for a long bar with nothing beside it: more cores do not help there. The part in lavender is generating code. The rest is reading it, expanding macros and checking types. [Cargo's documentation](https://doc.rust-lang.org/cargo/reference/timings.html) explains the rest of the page.

What the compiler does inside of one crate, only a nightly one can say, with [`-Zself-profile`](https://rustc-dev-guide.rust-lang.org/profiling.html). We do not need it to begin with.

## 6. And after compiling?

**The first launch.** `cargo test --no-run` says where each test program is. Do that after an edit, and start one of them twice, with the path that Cargo says:

```sh
time path/that/Cargo/says --list
```

If only the first time is slow, that is [macOS looking at it](architecture/image.md#the-first-launch). Behind `chispa test`, or with `RUSTC_WRAPPER=chispa`, macOS [has looked before](architecture/image.md#macos-can-look-before), and both are fast.

**Many files in `tests/`.** Each one is a program, which has to be linked and started. If a package has ten or more, you can put them in one: move them to `tests/all/`, with a `main.rs` that has a `mod` for each. Less is linked after an edit in your library, and more is compiled after one in a test. The names of the tests change, and they share a process. uv did it, and [went back to 12 programs](https://github.com/astral-sh/uv/pull/19770), because with one an edit in a test took three times longer (*published*). [Why Chispa does not do it for you](architecture/image.md#one-test-program-instead-of-thirty).

**The tests.** After those of each program, `cargo test` says how long they took: `finished in 3.21s`. No compiler makes that shorter. On a Mac with an Apple processor, `chispa test` leaves out [the tests that cannot reach your edit](architecture/sharing.md#only-the-tests-that-reach-what-has-changed), in programs that take longer than a second. If tests of yours panic on purpose, `RUST_BACKTRACE` in your shell prevents that.

**And `chispa explain`** says who answered, how much work it was, which tests did not have to run, and what stock Rust is doing behind. If you only edited a source and it says that Cargo had to build, it also says why. That is worth sending.

## What you can change

Two lines in `Cargo.toml` make an edit cheaper with stock Rust on Linux, and the first build everywhere, and you lose little: [Stock Rust, with better settings](tuned-stock.md). Try them before you send us anything, and say in your report if you have them.

## What to send

Use [the form for measurements](https://github.com/manurueda/chispa/issues/new?template=measurement.yml). What you write there is public. Something like this is enough. These figures are invented:

```text
Build:     an edit inside a function of a library that 12 of our crates use
Project:   40 crates of our own, about 90,000 lines, 350 dependencies
Mac:       M3 Pro, 12 cores, 36 GB, macOS 27.2, plugged in, nothing else running
Versions:  Rust 1.100.1, Chispa at commit 1234567, debug = "line-tables-only"

               wait (s)            user + system (s)
cargo test     13.1  12.8  13.0    84  84  83
chispa test    15.0  14.7  14.9    76  75  76
chispa wait    21.5  21.1  21.9    97  96  98

Compiled:      13 crates of ours. The longest: 9.1, 6.3 and 2.2 s
chispa doctor: one warning, about the first launch
What we think: …
```

Below that, copy what this command prints. It has figures, versions, and why things were compiled again. Of those reasons only our own words come out, with `…` in the place of what things are called:

```sh
chispa cache --no-names
```

With `--json` too, it has all the reasons, and not only those that took the most.

## What not to send

Nothing else on this page hides anything. `chispa explain` and `doctor`, the journal, Cargo with `-v` and its page of timings have paths with your user name, and the names of your crates and files. Some of them have more: the commands that you typed, whole command lines of the compiler, and with `-vv` the values of variables. What your tests print is in `confirmation.log`, where Chispa keeps its answers.

So do not attach any of that. Copy the lines that matter, and in each one:

- Write `crate A` and `src/a.rs` in the place of your names. The names of public crates help us, if it does not matter to you who knows that you use them.
- Take out paths, and the names of machines, branches and customers.
- Never send the value of a variable. If a reason names one, say what it is for: *a variable with the date of the build*.

Read it once more before you send it. If the code belongs to somebody else, ask them first.

## To be more exact

Three times on a Mac that is doing other things are [an indication](../CONTRIBUTING.md#rules-for-claims-and-numbers), and that is enough to begin with. [The protocol](benchmark-protocol.md) says how to do better. [`chispa-bench`](../crates/chispa-bench/src/lib.rs) follows it by itself. It keeps your user name, the name of your Mac and your home directory out of its results, but not the names of your crates. The files that a scenario tells it to `keep` are copied as they are, with your paths.
