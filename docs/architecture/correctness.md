# Correctness

A fast build that is occasionally wrong is worse than a slow one, because people stop trusting every result. This page defines what "right" means, which promises the system makes, and how it checks itself.

## What "right" means

The **oracle** is a clean build of the same snapshot with stock rustc, in the version your project pins. It is right by definition, including when rustc has a bug. A result of ours is right when it is equivalent to the oracle's at the strictest level that applies:

| Level | Compares | Applies to |
|---|---|---|
| **L1 Same bytes** | Hash of each output | Results that are reproducible: path-neutral and not incremental |
| **L2 Same code** | Per symbol: section contents, relocations and unwind entries, ignoring order and object names | Incremental outputs, patched images |
| **L3 Same behaviour** | Exit status, test verdicts, diagnostics, exported symbols | Output of a different back end or optimisation tier |

L1 cannot be demanded everywhere. In [experiment 0001](../../experiments/0001-worktree-artifacts/README.md), two incremental builds of the same tree gave object files with the same contents and different names.

rustc does have bugs. From 1.94 to 1.96.0 it [compiled some safe code wrongly](https://github.com/rust-lang/rust/issues/158206) when optimising, and our confirmation would have said that all was well. So `chispa doctor` warns when your version has a known one.

Two more traps when comparing. An engine that follows another version of Rust may disagree without anybody being wrong, and more so from 1.102, which [changes the trait solver](https://github.com/rust-lang/rust/pull/164209). And rustc's parallel front end [may give the same errors in another order](https://blog.rust-lang.org/2026/11/16/enabling-parallel-frontend-on-nightly/), so diagnostics are compared as a set.

L3 compares only programs whose behaviour is defined. If a program has undefined behaviour, two correct compilers may disagree and neither is wrong.

## Promises

Numbered so that code, tests and reviews can refer to them. A change that weakens one needs an RFC.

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

P6 and P7 pull in opposite directions on purpose. When we are *unavailable*, step aside. When we are *unsure*, do the work again.

## How the system checks itself

### Shadow checks

A small share of reused results is recomputed from scratch at low priority and compared. A mismatch stops reuse for that crate at once, keeps both results, and writes a report that explains which inputs were recorded.

How many checks are enough? If *n* independent checks find no mismatch, the 95% upper bound on the true mismatch rate is about 3/*n*. So 300 clean checks only show that fewer than 1 in 100 is wrong; showing fewer than 1 in 10,000 takes 30,000. That is why shadow checks run continuously, on many machines, and are never a one-off test before a release.

On a machine that is already busy, shadow checks wait for idle time or run in CI. They are real work and are counted as such.

### Edit fuzzing

Most cache bugs need a *sequence*: edit, build, undo, build, switch branch, build. The referee ([WP-104](../../DELEGATION.md#wp-104-the-referee)) generates sequences from the [edit catalogue](../benchmark-protocol.md#workloads) and from real Git history, builds after every step, and compares with the oracle every few steps. When something differs, it shrinks the sequence to the shortest one that still fails.

Edits that deserve extra weight, because caches tend to get them wrong:

- adding a file that *shadows* one the compiler used before (`foo.rs` next to `foo/mod.rs`), which no list of files read would mention;
- changing a file that only a build script or a macro reads;
- changing an environment variable that nothing declared;
- moving or renaming the worktree;
- editing a file *while* it is being compiled;
- going back to an earlier state, so that an old result becomes right again.

### Fault injection

| Fault | Expected |
|---|---|
| Kill any of our processes at any moment | The build finishes; the store is still readable; nothing partial is visible |
| Disk full in the middle of a publication | The task succeeds; its result is not stored |
| One flipped bit in a stored blob | Detected before use, discarded, recomputed |
| Two clients publish the same key at once | One wins, both are right |
| A source file changes during its compilation | The result is not published |
| The machine sleeps and wakes | Leases expire correctly; no lost tokens |
| An older version finds a newer store | It refuses, and works without it |

### Checking generated code

A new back end has to pass rustc's own suites before anybody uses it by default, then ABI tests against code built by LLVM, then random programs compiled by both and compared at L3. Details in [the back end](back-end.md#how-it-earns-trust).

### Checking images

A patched image is compared with a full link of the same inputs: same symbols, same code per symbol, every relocation pointing at the same target, valid signature, valid unwind information. Then it is run, with a panic that has to unwind through patched functions. Details in [the image](image.md#how-it-earns-trust).

## When something is wrong

1. **Contain.** Reuse stops for the affected crate, for everybody who has the same version, without waiting for a release.
2. **Keep the evidence.** Both results, both input lists, the versions.
3. **Tell people.** A public issue the same day, saying who may be affected and what to delete.
4. **Reduce** it to the shortest sequence that fails, and make that a permanent test.
5. **Explain** in writing which promise broke and why the checks had not caught it.
6. Only then fix it.

## What we cannot prove

No amount of testing shows that an incremental system never makes a mistake. What we can offer is a measured upper bound that keeps falling, a cheap way to compare with the oracle at any time, and a switch that turns everything off.
