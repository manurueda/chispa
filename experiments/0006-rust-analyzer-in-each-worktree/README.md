# 0006: What does rust-analyzer cost in each worktree, and what does our cache take away?

**Label:** measured on 24 and 25 December 2026, on machines of GitHub with Linux (x86-64, 4 cores) and Rust 1.100.1. Such machines are shared, and they were not idle when each round began, so these are [indications](../../CONTRIBUTING.md#rules-for-claims-and-numbers). Nothing here comes from a Mac.

## Why it matters

Whoever has several agents at work opens several worktrees, and in each one the editor starts a rust-analyzer. Each has Cargo check everything, and none knows what the others have found out.

## Method

[`run.py`](run.py) opens 1, 4 or 8 new worktrees of ripgrep at the same time, each one with its own rust-analyzer (2026-12-21) and a file open. When all is quiet, it adds a private function to one crate and saves, another one in each worktree, and since the 25th it does so twice. One worktree more has been checked in a terminal before, and that is what the cache has. Three rounds, with the order by chance. Two benchmarks of ripgrep need a nightly Rust, so they were taken out. The run [of the 24th](https://github.com/manurueda/chispa/actions/runs/51637085017) and [of the 25th](https://github.com/manurueda/chispa/actions/runs/51723399456), and all that they wrote, [then](results.json) and [now](results-2.json). They were two machines, so each figure of ours can only be compared with the one without us of the same day.

## Result

The median of the three rounds, and in brackets the lowest and the highest. Each figure is the mean of the worktrees of a round.

### On 25 December

**From the start until everything is checked, and after somebody saves,** in s:

| Worktrees | | Everything is checked | The first time that somebody saves | The second time | Processor of Cargo and rustc for each, the first time |
|---:|---|---:|---:|---:|---:|
| 1 | Without us | 10.1 (10.1 to 10.3) | 0.55 (0.54 to 0.60) | 0.52 (0.51 to 0.54) | 1.1 |
| 1 | With our cache | 3.1 (3.0 to 3.1) | 0.58 (0.56 to 0.63) | 0.53 (0.53 to 0.56) | 1.2 |
| 4 | Without us | 33.0 (32.4 to 33.2) | 1.76 (1.74 to 1.78) | 1.62 (1.58 to 1.63) | 1.4 |
| 4 | With our cache | 7.2 (7.2 to 7.3) | 1.70 (1.66 to 1.79) | 1.52 (1.52 to 1.60) | 1.4 |
| 8 | Without us | 68.2 (67.8 to 68.8) | 3.64 (3.53 to 3.69) | 3.47 (3.36 to 3.48) | 1.5 |
| 8 | With our cache | 14.4 (14.3 to 14.6) | 3.59 (3.41 to 3.61) | 3.16 (3.09 to 3.17) | 1.5 |

**Where the rest of the loss was.** [Before the last change](https://github.com/manurueda/chispa/actions/runs/51714697044) the first save with eight worktrees took 4.4 s with us and 4.0 without, and the second was no slower with us. What comes out of the store has nothing with it of what rustc remembers, and we only kept that of compiles of half a second or more. A check of `grep_printer` can take less, so each new worktree began it from nothing. Now a check is worth it from a tenth of a second on.

**What that costs.** Whoever checks everything first, in a terminal, waits 6.9 s instead of 6.7, and the store has 198 MB instead of 161 (median of six, [run](https://github.com/manurueda/chispa/actions/runs/51722157991)). For builds the limit is still half a second: with a tenth the first one took 18.7 s instead of 17.9, and [the edits after it gained little or nothing](../0013-several-agents/README.md#the-first-edit-after-a-build-with-two-versions-of-rust).

### On 24 December

**From the start until everything is checked:**

| Worktrees | | Wait, in s | Processor of Cargo and rustc, in s for each | Processor of rust-analyzer, in s for each | Memory, in MB for each |
|---:|---|---:|---:|---:|---:|
| 1 | Without us | 11.8 (11.8 to 13.0) | 27.9 | 5.1 | 824 (820 to 882) |
| 1 | With our cache | 5.2 (5.1 to 5.2) | 5.5 | 4.9 | 1007 (980 to 1016) |
| 4 | Without us | 38.6 (38.0 to 38.9) | 31.8 | 6.5 | 662 (638 to 671) |
| 4 | With our cache | 12.6 (12.6 to 12.7) | 6.1 | 6.3 | 882 (879 to 887) |
| 8 | Without us | 79.6 (77.8 to 79.7) | 33.1 | 6.8 | 644 (611 to 652) |
| 8 | With our cache | 25.6 (24.9 to 25.7) | 6.4 | 6.5 | 811 (809 to 820) |

**After somebody saves:**

| Worktrees | | Wait, in s | Processor of Cargo and rustc, in s for each |
|---:|---|---:|---:|
| 1 | Without us | 0.7 (0.6 to 0.7) | 1.4 |
| 1 | With our cache | 1.0 (0.9 to 1.0) | 2.1 |
| 4 | Without us | 2.0 (1.9 to 2.2) | 1.6 |
| 4 | With our cache | 3.1 (2.8 to 3.1) | 2.4 |
| 8 | Without us | 4.1 (4.1 to 4.1) | 1.7 |
| 8 | With our cache | 5.8 (5.6 to 5.8) | 2.5 |

**How often it checks:** once when it starts, and once for each time that somebody saves. For both together, the journal of the cache has 101 entries for each worktree: 65 were in the cache, 6 were new and kept, 28 were left alone, and 2 failed. We have not looked at which 2.

## What we conclude

- Without a shared cache, each worktree more repeats the whole check. With it, Cargo and rustc need less than a tenth of the processor, and the wait is a fifth to a third.
- **After an edit it takes as long as without us.** Nobody else has that version, so there is little to win. On the 24th we made it slower, by 0.3 s with one worktree and by 1.7 s with eight.
- What rust-analyzer does by itself costs the same with us. With eight worktrees that is 5 to 6.5 GB of memory, and no cache of compiled crates changes it.

## What it does not show

- **Why there is more memory with us,** 160 to 220 MB for each. We measured it when all was quiet, and that comes much sooner with us, so it may be something that rust-analyzer gives back later. We have not looked.
- Anything about a Mac, where more can be shared, or about a project with many macros of its own.
- An editor asks for much more than this client does, so the memory is the least that one takes.

## Run it

`run.py` says how at its top.
