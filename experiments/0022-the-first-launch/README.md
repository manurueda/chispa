# 0022: Can macOS look through a new program before somebody starts it?

**Label:** [indications](../../CONTRIBUTING.md#rules-for-claims-and-numbers), every time on this page. They were taken on 25 December 2026 between 7:30 and 9:00, on one Mac: an M3 Max with 16 cores and macOS 27.0 (26A428), plugged in, with the lid closed. Its terminal is not exempt. Nobody was working on it, but the system itself used a core or more, most of it Spotlight. For that and for the lid, the script marks every sample of an edit as noisy, and [the protocol](../../docs/benchmark-protocol.md) would accept none of them.

## Why it matters

The first time that a program starts on a Mac, [macOS looks through it](../../docs/architecture/image.md#the-first-launch), and whoever has started it waits. After an edit all the programs with tests above it are new, and `cargo test` starts one after another. So it waits for that as many times as there are programs, and none of it is compiling.

- **Question:** can somebody have macOS look before the program starts, and does the answer come sooner then?
- **What depends on it:** whether Chispa does that for everybody ([D42](../../docs/decisions.md)).
- **What would change our mind:** an edit that is not answered sooner, or macOS doing the same work twice.

## The idea

When a program loads a library, the first thing that Apple's loader does is to ask the system whether it may. It is one call with an open file, `F_CHECK_LV` of `sys/fcntl.h`. If the file is a program and not a library, the answer is no use. But macOS has looked through it, and it remembers that.

Nothing of the program runs, and nothing is left out. macOS does the looking, with its own rules, and only the moment is another one.

## Method

[`first_launch.py`](first_launch.py) takes a program of 1.7 MB that ends at once. For each launch it makes a copy that is signed with a name of its own, so macOS has never seen it.

Then [the script of experiment 0002](../0002-first-figures/README.md#what-happens-in-a-block) made its edits in hexyl and ripgrep, first with Chispa as it was and then with the programs asked about as soon as they are there. The debug information is what Cargo leaves in a `dev` build, and Rust is 1.100.1.

| | Before | After |
|---|---|---|
| hexyl | 6 blocks, from 8:00 to 8:11 | 4 blocks, from 8:28 to 8:35 |
| ripgrep | 2 blocks, from 8:11 to 8:26 | None, from 8:36 to 8:43 |

There is one block more in each, the first one, which only warms the machine up and does not count. In ripgrep there was time for nothing else afterwards, so its table compares those two.

[`macros.py`](macros.py) builds hexyl in clones of a worktree, which is how a cache brings things to a new one, and asks about the libraries of its two macros before every other build. We tried that last, so the two tables with edits are without it.

Everything is in [`results`](results/). `python3 before_and_after.py results/hexyl-before.jsonl results/hexyl-after.jsonl` makes the first table with edits, and the same with `ripgrep` and `--first` the other one.

## Result

### One program

In milliseconds, the middle of 5, and of 3 for the larger ones. *To ask* is until macOS has answered.

| | To ask | First launch |
|---|---:|---:|
| Nobody has asked | | 154 |
| Somebody asked and waited for the answer | 147 | 6.1 |
| Somebody asked, and their process was gone 1 ms later | | 16.9 |
| The launch comes right after the question | | 155 |
| 50 ms after it | | 101 |
| 100 ms after it | | 42 |
| It has started before | 0.0 | 4.4 |
| A clone of one that has started | 23 | 29 |
| A copy of one that has started | 21 | 26 |
| A second name of one that has started | 0.0 | 3.2 |
| 10 MB, and nobody has asked | 195 | 204 |
| 30 MB | 316 | 312 |
| 100 MB | 705 | 714 |

- **The question takes as long as the first launch, and then the launch is as fast as a second one.** With 100 MB too: 7.5 ms.
- **Nobody has to wait for the answer.** macOS goes on when whoever asked has ended.
- **It does not look twice.** Whoever starts the program in the meantime waits for what is left. The system's own programs worked for 47 ms for each launch, 47 for each question, and 51 for a question with a launch right behind it.
- **Whoever asks may be somebody who cannot load the program.** A release of Chispa will be signed with Apple's hardened runtime, which loads no library of others. In [`hardened.py`](hardened.py) somebody with that signature and somebody without it ask about a tiny program. macOS says no to both, and has looked all the same: its first launch takes 134 ms if nobody has asked, and 6 if either of them has.
- **What it takes grows with the size:** some 150 ms, and 5.6 for each MB. [The rule that Vango measured](../../docs/architecture/image.md#the-first-launch), on another Mac, is 80 and 5.

### Several programs at once

Milliseconds until the last one has ended:

| New programs | All at once | One after another |
|---:|---:|---:|
| 1 | 154 | |
| 2 | 153 | |
| 4 | 151 | |
| 8 | 189 | |
| 16 | 178 | 2,537 |

[A report of 2025](https://github.com/rust-lang/cargo/pull/15908) says that macOS looks at one program at a time. Here it looks at 16 in little more than it takes for one.

### After an edit

Seconds until whoever asked had their answer. In hexyl, the middle of the blocks:

| | Plain Cargo, before | After | Cargo with our cache, before | After | `chispa test`, before | After |
|---|---:|---:|---:|---:|---:|---:|
| The first build | 3.12 | 3.19 | 3.70 | 3.35 | 3.55 | 3.33 |
| Nothing has changed | 0.18 | 0.19 | 0.18 | 0.18 | 0.01 | 0.02 |
| A second worktree with the same source | 3.13 | 3.21 | 0.97 | 0.63 | 0.05 | 0.05 |
| The first edit there: inside a function of the library | 1.17 | 1.16 | 1.30 | 0.94 | 1.27 | 1.05 |
| An edit inside a table of the library | 1.15 | 1.16 | 1.17 | 0.80 | 0.81 | 0.63 |
| An edit inside a function of the library | 1.17 | 1.16 | 1.16 | 0.77 | 0.82 | 0.65 |
| An edit inside a function of the program | 0.71 | 0.70 | 0.73 | 0.66 | 0.43 | 0.42 |
| Others see it: a type that may get more cases | 1.17 | 1.17 | 1.19 | 0.78 | 0.71 | 0.56 |
| Others see it: a type with another name | 1.17 | 1.16 | 1.23 | 0.80 | 0.73 | 0.59 |
| Only a file of `tests/` | 0.50 | 0.51 | 0.52 | 0.45 | 0.32 | 0.32 |
| A test that fails: the library does not do what it asks yet | 0.57 | 0.56 | 0.59 | 0.44 | 0.31 | 0.30 |
| Another edit in the library, and it still fails | 0.59 | 0.59 | 0.60 | 0.45 | 0.40 | 0.40 |
| The mend in the library, and it passes again | 1.15 | 1.16 | 1.15 | 0.82 | 0.70 | 0.55 |
| Two more new worktrees at once, each with an edit | 4.11 | 4.11 | 1.64 | 1.25 | 1.65 | 1.51 |
| Four worktrees at once, each with another edit | 1.50 | 1.51 | 1.47 | 1.07 | 0.98 | 0.86 |

In ripgrep, the block that warms the machine up. Nobody had measured it before with only our cache:

|  | Plain Cargo, before | After | Cargo with our cache, after | `chispa test`, before | After |
|---|---:|---:|---:|---:|---:|
| The first build | 12.12 | 11.90 | 10.20 | 7.28 | 6.55 |
| Nothing has changed | 4.68 | 4.59 | 4.98 | 0.02 | 0.02 |
| A second worktree with the same source | 12.06 | 12.01 | 5.37 | 0.05 | 0.05 |
| The first edit there: inside a function of `ignore` | 6.67 | 6.88 | 6.23 | 2.64 | 2.37 |
| An edit inside a function of `grep-printer` | 6.21 | 6.14 | 5.54 | 2.55 | 2.31 |
| An edit inside a function of `grep-cli` | 6.17 | 6.05 | 5.50 | 1.53 | 1.43 |
| An edit inside some functions of `grep-searcher` | 6.72 | 6.54 | 5.73 | 2.31 | 2.16 |
| Others see it: another method in `grep-searcher` | 6.76 | 6.60 | 5.71 | 2.44 | 2.26 |
| Others see it: another kind of error in `globset` | 7.52 | 7.43 | 6.09 | 2.86 | 2.57 |
| Others see it: how something of `globset` is shown | 7.97 | 8.06 | 6.70 | 3.14 | 3.02 |
| Only the tests inside `grep-searcher` | 6.65 | 6.63 | 5.57 | 0.99 | 1.00 |
| Only the tests inside `grep-cli` | 6.22 | 6.20 | 5.52 | 0.41 | 0.41 |
| Only a file of `tests/` | 5.69 | 5.65 | 5.46 | 1.76 | 1.66 |
| A test that fails: `globset` does not do what it asks yet | 1.41 | 1.36 | 1.23 | 0.57 | 0.55 |
| Another edit in `globset`, and it still fails | 1.36 | 1.38 | 1.63 | 0.88 | 0.90 |
| The mend in `globset`, and it passes again | 7.99 | 7.59 | 6.22 | 1.67 | 1.58 |
| Two more new worktrees at once, each with an edit | 14.50 | 13.74 | 6.90 | 3.95 | 3.60 |
| Four worktrees at once, each with another edit | 8.60 | 8.55 | 8.14 | 4.94 | 5.43 |

- **With only our cache** an edit in the library of hexyl takes about a third less than before. Before, it took as long as with plain Cargo.
- **`chispa test`** already started the programs with tests while others were being built, and several at once. So it wins less: about a fifth in hexyl, and 4 to 10% in most edits of ripgrep. With four worktrees at once ripgrep took 5.43 s and not 4.94, and with one block nobody can say why.
- **Plain Cargo** does not change, as it should not, so the machine was much the same both times.
- **Until stock Rust had confirmed the answer** of `chispa test`, an edit took 1.2 to 1.8 times as long as with plain Cargo in hexyl, and 1.0 to 1.8 in ripgrep. With the confirmation the processor worked 1.5 to 2.1 times as long, and 0.8 to 1.4. That is the whole machine, with what the system did by itself.

### Macros

The compiler loads the library of each macro that a crate can use, and those come from the cache as clones. For macOS each one is new, although it knows what is in it.

| A build of hexyl in a new worktree after an edit, with two macros | Middle of 8 |
|---|---:|
| As it is | 616 ms |
| After asking about both | 514 ms |

It takes 51 ms to ask about both at once.

## What we conclude

- **Chispa asks for everybody, and nobody has to turn it on.** It does so for each program with tests when it is there, for the programs that those tests start, and for the libraries of macros. It does not for the other programs, which perhaps nobody starts.
- **On a Mac our cache now makes plain `cargo test` faster after nearly every edit,** and not only in a new worktree. In ripgrep it did not when nothing had changed, and when a test went on failing.
- **There is nothing to win where the program starts as soon as it is linked:** `cargo run`, build scripts and the examples in the documentation.
- **Cargo could do this for everybody.** That is [task 106.9](../../CHECKLIST.md#wp-106-first-launch-without-the-queue), and a person has to propose it.

## What this does not show

- **Another Mac, or another macOS.** We have found nothing from Apple that says that this question has a file looked through, nor how long the answer is remembered. If that changes, a first launch is what it was, and nothing else is worse.
- **A terminal that is exempt.** There is nothing to win there.
- **A program that macOS refuses.** We have not tried one.
- **What asking about macros saves in the end.** We have measured it with a script, and not with Chispa.
- **A time that you can expect.** There are few blocks, and the system was busy.
