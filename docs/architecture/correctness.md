# Correctness

A fast build that is occasionally wrong is worse than a slow one, because people stop trusting every result. This page defines what "right" means, which promises the system makes, and how it checks itself.

## What "right" means

The **oracle** is a clean build of the same snapshot with stock rustc, in the version your project pins. It is right by definition, including when rustc has a bug. A result of ours is right when it is equivalent to the oracle's at the strictest level that applies:

| Level | Compares | Applies to |
|---|---|---|
| **L1 Same bytes** | Hash of each output | Results that are reproducible: path-neutral and not incremental |
| **L2 Same code** | Per symbol: section contents, relocations and unwind entries, ignoring order and object names | Incremental outputs, programs linked in another way |
| **L3 Same behaviour** | Exit status, test verdicts, diagnostics, exported symbols | Output of a different back end or optimisation tier |

L1 cannot be demanded everywhere. In [experiment 0001](../../experiments/0001-worktree-artifacts/README.md), two incremental builds of the same tree gave object files with the same contents and different names. Nothing applies L2 by itself yet: [`chispa-image`](image.md) can compare two files function by function, if somebody asks it to.

rustc does have bugs. From 1.94 to 1.96.0 it [compiled some safe code wrongly](https://github.com/rust-lang/rust/issues/158206) when optimising, and since 1.99 [it does again](https://github.com/rust-lang/rust/issues/165528) unless it is told to leave out one step of LLVM. Our confirmation would have said that all was well. So `chispa doctor` warns when your version is one of those, and says [what to do](../supported.md#versions-of-rust). It knows no others yet.

Two more traps when comparing. An engine that follows another version of Rust may disagree without anybody being wrong, and more so from 1.102, which [changes the trait solver](https://github.com/rust-lang/rust/pull/164209). And rustc's parallel front end [may give the same errors in another order](https://blog.rust-lang.org/2026/11/16/enabling-parallel-frontend-on-nightly/), so diagnostics are compared as a set.

L3 compares only programs whose behaviour is defined. If a program has undefined behaviour, two correct compilers may disagree and neither is wrong.

## Promises

Numbered so that code, tests and reviews can refer to them. A change that weakens one needs an RFC. They are what the system must do. Two are only kept in part. P9 needs that somebody says [which worktree is under review](untrusted-code.md#worktrees-under-review), and does not stop code that goes looking for the others. And P2, where our cache [cannot watch macros](../rfcs/0000-shared-cache.md#who-gets-what): there it trusts those in a downloaded package, unless it has a build script. P10 is for later. Nothing optimises behind yet, and a verdict does not say which files it came from.

| | Promise |
|---|---|
| **P1** | A stored result is reused only if every recorded input matches. |
| **P2** | If we cannot tell what a task read, its result is not shared. |
| **P3** | Nothing is visible to others until it is complete. |
| **P4** | Every result says which snapshot it answers, and is never delivered for another. |
| **P5** | Cancelled or crashed work publishes nothing. |
| **P6** | If our own machinery fails, plain rustc runs instead. Our failure is never the user's build failure. |
| **P7** | If data fails an integrity check, it is discarded and recomputed. It is never "probably fine". |
| **P8** | The same key always leads to equivalent results. Two that are not equivalent are an incident, not a statistic. |
| **P9** | An untrusted worktree never publishes into a trusted one. |
| **P10** | A verdict records the exact artifact and tier it came from. Optimising in the background never swaps the program under a running test. |

P4 has a limit. After each run Chispa looks at every file again, and starts over if one is not as it was. A file that was not there before, that an engine reads, and that is gone again at the end leaves nothing to look at. A provisional answer can be about such a file. Stock confirms it in a copy that does not change, and there the file never was. Where stock Rust answers in the project itself nobody confirms it later, so there Chispa also looks at whether something came or went in a folder, and if so it starts over, once. If the same folders move in both runs, the answer is accepted, because most often that is a test that makes a file and removes it. So a file that comes and goes in both runs can still be missed.

P6 and P7 pull in opposite directions on purpose. When we are *unavailable*, step aside. When we are *unsure*, do the work again.

## How the system checks itself

### Shadow checks

A confirmation uses [the same cache](sharing.md#where-it-could-still-be-wrong) as the fast answer, so by itself it says nothing about the cache. That is why, when nobody waits for it, one in a hundred of the results that it takes is compiled again first, as if there were no cache, and compared. `CHISPA_CHECKS` says how many of each hundred. As many confirmations [begin from an empty target directory](verdicts.md#a-clean-build-is-the-judge), because Cargo can take something old for new, and then it asks no cache.

What is compared is the code, what the crate shows to others, what the compiler said and what it read. If something is not the same, it is compiled once more. A crate that comes out different every time says nothing about the cache. One that comes out the same twice, and not as it was in the cache, does: something counts for it that we do not see. Then:

- **That package is not shared any more,** in any worktree, until somebody says otherwise. Both results stay, with a report that says which inputs were recorded.
- **No answer from before counts,** not even those that stock Rust gave, because it had used the same cache. Whoever had one hears of it with their next command.
- **Cargo builds the package again,** and what uses it, wherever Chispa asks the next question.

Three things are not checked. What the build scripts of downloaded packages did, because they would have to run again. What a crate of the workspace shows to others, if rustc made it from what it remembered, because then it writes the same in another order. And any target directory that somebody chose for a plain `cargo build`: there, `cargo clean -p NAME` takes away what is wrong.

How many checks are enough? If *n* independent checks find no mismatch, the 95% upper bound on the true mismatch rate is about 3/*n*. So 300 clean checks only show that fewer than 1 in 100 is wrong; showing fewer than 1 in 10,000 takes 30,000. That is why shadow checks go on for as long as somebody uses Chispa, and are not a test before a release.

They are real work, and are counted as such: `chispa cache` says how many there have been. They are part of a confirmation, so on a busy machine they wait like the rest of it.

### Edit fuzzing

Most cache bugs need a *sequence*: edit, build, undo, build, switch branch, build. The referee ([WP-104](../../DELEGATION.md#wp-104-the-referee)) generates sequences from a small project of its own, with one thing to change for each kind of mistake. It builds after every step and compares with the oracle. When something differs, it shrinks the sequence to the shortest one that still fails. [It exists](../../crates/chispa-referee/README.md), as a program that anybody can point at any cache or engine.

Edits that deserve extra weight, because caches tend to get them wrong:

- adding a file that *shadows* one the compiler used before (`foo.rs` next to `foo/mod.rs`), which no list of files read would mention;
- changing a file that only a build script or a macro reads;
- changing an environment variable that nothing declared;
- moving or renaming the worktree;
- editing a file *while* it is being compiled;
- going back to an earlier state, so that an old result becomes right again.

Edits are not enough. On 24 December 2026 a reviewer found ten wrong results in our cache by hand, and the referee had found none of them. It only knew `cargo build` and `cargo test`, in two copies of a workspace next to each other. What was wrong needed something else, so now it also varies:

- **the command**: checks, Clippy, documentation, other profiles, targets and flags, one package, and two commands at once;
- **the place**: a workspace that is a folder of a repository, a worktree inside another or deeper than it, spaces in the path, a link, a target directory somewhere else, and a disk that only writes whole seconds;
- **the contents**: a package outside the workspace and another one that Cargo downloaded, with a build script, a library in C, a file that only the assembler reads, and macros that look above their package or read a whole folder;
- **the order**: back to what there was before anybody built the edit, other work in each worktree at the same time, and a worktree that is removed and made again in the same place;
- **the compiler**: another toolchain, also one that says the same version;
- **the accident**: a build ends with Ctrl-C, Cargo dies and its compilers do not, a part of the target directory is gone, the store is emptied in the middle of a build, and the target directory goes away right after one;
- **what it looks at**: whether the same command once more has nothing to do and says the same, whether the list of what each thing was made from names this worktree, and whether a file that a warning names is there.

**What the command answers** is another matter, because the referee only asks Cargo. There [`hunt_answers.py`](../../scripts/hunt_answers.py) plays somebody who works in two worktrees: they edit, stash, go to other commits, work without some of the packages, as with `git sparse-checkout`, and change what Git ignores, what only a macro reads or what a link finds in the repository of somebody else. They ask `chispa test`, `chispa status`, `chispa wait` and the guard, and sometimes they edit and ask again before the tests have ended. In some of its projects a test needs another one of its program, and what runs at the same time disturbs it. Each test looks at one thing, so what is right can be read from the disk, and nobody has to wait for a clean build after each step. It began with [an answer that was repeated when it was not true any more](verdicts.md#snapshots), also as confirmed, which a reviewer had found by hand. It only looks at whether everything passes, and not at which test fails or what is printed. For that [`compare_answers.py`](../../scripts/compare_answers.py) gives the same words to `chispa test` and to `cargo test`, and compares how they end, which tests fail and how many ran.

To know that this is enough we put the old mistakes back, one at a time, and [measured how long it takes to find each one](../../crates/chispa-referee/README.md#what-it-finds-and-how-fast). A hunt that finds nothing does not say whether it could have found anything. So first each mistake gets the steps that should show it, written by hand. That is how we saw that the referee could not see five of them, or hardly, however long it hunted. For one, the edits that arrive during a build had never tested our cache on a Mac. A review by somebody who wants to break it goes on being necessary: it says what the referee does not know that it does not know.

**One answer is still not explained.** On 25 December 2026 a first answer said that a test failed, and it passed: its program had a constant from before the last edit of the package below. Asked again, it failed again. In the copy where stock Rust confirms, it passed, so whoever waited heard that the two did not agree. Since then the hunts have compared more than 500,000 answers on Linux and 6,535 on a Mac (measured), many of them after the same edits, and it has not come back. If it does, the hunt keeps the whole folder of that project, and there we can see who left the old program.

### Fault injection

| Fault | Expected |
|---|---|
| Kill any of our processes at any moment | The build finishes; the store is still readable; nothing partial is visible |
| Kill Cargo and nothing else | Whatever it had started ends, and never writes over the next build. Whoever started Cargo goes on. There is one exception: what has gone to a session of its own and has no parent any more goes on too, as with stock Cargo. That is a server, such as the one of sccache. The first build that needs it starts it, and by then those of other worktrees use it |
| Empty the store in the middle of a build | The build finishes; what is missing is compiled again |
| Disk full in the middle of a publication | The task succeeds; its result is not stored |
| One flipped bit in a stored blob | Detected before use, discarded, recomputed |
| Any other file that we read is damaged, or what another program says | As if it were not there |
| Two clients publish the same key at once | One wins, both are right |
| A source file changes during its compilation | The result is not published |
| The machine sleeps and wakes | Locks stay with whoever is alive; no lost permits |
| An older version finds a newer store | It refuses, and works without it |

There are tests for every row except the one about sleep, in [the store](../../crates/chispa-store/tests), [the cache](../../crates/chispa-cache/tests/cargo), [the permits](../../crates/chispa-permits/tests) and [the command](../../crates/chispa/tests/damaged.rs). Each crate damages what its own readers get, with [`chispa-vandal`](../../crates/chispa-vandal/src/lib.rs).

### Checking generated code

A new back end has to pass rustc's own suites before anybody uses it by default, then ABI tests against code built by LLVM, then random programs compiled by both and compared at L3. Details in [the back end](back-end.md#how-it-earns-trust).

### Checking images

We [patch no programs](image.md#patch-instead-of-link). For those that we link in two parts, [tests](../../crates/chispa-link/tests/cargo/boundaries.rs) compare each one with what a normal link makes of the same inputs: what it prints, how it ends, and what a panic that goes through both parts does and says. Nothing compares their code yet, as L2 asks. [What else is missing](image.md#how-it-earns-trust).

## When something is wrong

1. **Contain.** The Mac that finds it does so at once and by itself. That package is [not shared there any more](../rfcs/0000-command-line.md#if-the-cache-was-wrong), or that engine is [not used in that repository](../rfcs/0000-what-a-verdict-is.md#trust). No other Mac hears of it, so for everybody else it ends with [a release](../releasing.md#if-a-release-turns-out-to-be-wrong). If the mend takes days, one that does not reuse that package comes first.
2. **Keep the evidence.** Both results, both input lists, the versions.
3. **Tell people.** A public issue the same day, saying who may be affected and what to delete.
4. **Reduce** it to the shortest sequence that fails, and make that a permanent test.
5. **Explain** in writing which promise broke and why the checks had not caught it.
6. Only then fix it.

## What we cannot prove

No amount of testing shows that an incremental system never makes a mistake. What we can offer is a measured upper bound that keeps falling, a cheap way to compare with the oracle at any time, and plain `cargo`, which goes on working as before.
