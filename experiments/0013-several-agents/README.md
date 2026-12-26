# 0013: What happens when several agents edit and test at once?

**Label:** an [indication](../../CONTRIBUTING.md#rules-for-claims-and-numbers), on 24 and 25 December 2026, with one to six blocks and not ten. Rust 1.100.1 on Linux, on machines of GitHub with 4 processors and 16 GB.

## Why it matters

Chispa is for people who have several coding agents at work on one machine. What one of them gains is worth nothing if the others wait for longer, or if one gets the answer of another.

## Method

[`measure.py`](measure.py) takes ripgrep and puts one commit on top, always the same one. It gives four crates a number, and tests that compare what was built with the source, also through the program `rg`. So a library or a program that comes from another worktree makes a test fail. A test also fails if a number is a multiple of five, and then the right answer is that it fails. Plain Cargo has to agree with that.

Each agent has a worktree of its own. There are three questions:

- **`edits`**: everything is built. Each agent changes a number, asks, waits for some seconds, and changes another one. The waits are **made up**: 2 to 10 seconds, less than one sees, so that they are in each other's way more often than in real life.
- **`start`**: nothing is built and nothing is known, and all of them ask within two seconds.
- **`first`**: one of them has built everything. Another one opens a worktree and makes its first edit there, and then its second.

And up to five ways of asking: `cargo test`, the same with our cache, `chispa test`, and the last two without our turns. To take the turns away there is a file where their directory would be.

[`chispa-bench`](../../crates/chispa-bench/) runs them. The memory is that of all that a build starts, also behind, and the threads that want to run are counted in the same looks. The processor is that of the whole machine: 1 to 6% of it is of the harness itself.

[`trouble.py`](trouble.py) is for what the harness does not do: agents that do different things at the same time. It looks ten times a second at what each of them has running, and at who waits for a lock.

[`together.py`](together.py) only builds, and looks at each compile: it has four new worktrees start at the same moment, and reads what our cache and Cargo write down of each crate.

```sh
python3 experiments/0013-several-agents/measure.py edits
python3 experiments/0013-several-agents/measure.py start --counts 1,4,8
python3 experiments/0013-several-agents/measure.py start --counts 1,4 --threads 4
python3 experiments/0013-several-agents/measure.py first --blocks 3
python3 experiments/0013-several-agents/trouble.py waits
python3 experiments/0013-several-agents/trouble.py link --setups cargo,cache,cache-no-turns
python3 experiments/0013-several-agents/trouble.py kill
cargo build --release -p chispa
python3 experiments/0013-several-agents/together.py --chispa target/release/chispa --work ~/together --out out
```

## Result

No answer was wrong: 56 with `edits`, 108 with `start`, 63 with `first` and 30 with more threads. Twelve of the first two had a test that fails, as it should. What `trouble.py` started all ended well, except what it killed.

The machines of GitHub are not all as fast, so figures can be compared inside a table and not between two.

### Everything is built, and each one makes an edit

Seconds until the answer. Two blocks, all in [one run](https://github.com/manurueda/chispa/actions/runs/51646598322) on one machine.

| | 1 agent, median | 2 agents, median | 4 agents, median | 4 agents, the longest | Processor for each of the four |
|---|---:|---:|---:|---:|---:|
| `cargo test` | 3.2 | 7.1 | 8.4 | 9.4 | 10.3 |
| The same with our cache | 3.3 | 7.5 | 9.1 | 9.8 | 10.8 |
| `chispa test` | 2.1 | 5.6 | 5.5 | 6.9 | 18.7 |
| `chispa test` without our turns | 2.1 | 5.3 | 5.9 | 6.9 | 15.5 |

### Nothing is built

The longest that one of them waited for its answer, in seconds, and in brackets the processor time of all of them together. [The first run](https://github.com/manurueda/chispa/actions/runs/51644573490) had one block. [The second](https://github.com/manurueda/chispa/actions/runs/51649671787) was on a slower machine, and our time limit stopped it before the end: with 4 agents it has two blocks of some rows and one of `cargo test` and `chispa test`. Where there are two, this is the longest.

| | 1 agent, first run | 4 agents, first run | 4 agents, second run | 8 agents, second run |
|---|---:|---:|---:|---:|
| `cargo test` | 17.7 (60) | 74.6 (299) | 97.8 (391) | 200.5 (803) |
| The same with our cache | 19.1 (65) | 29.2 (115) | 42.5 (163) | 66.2 (253) |
| `chispa test` | 19.4 (79) | 30.5 (131) | 43.2 (187) | 68.7 (281) |
| `chispa test` without our turns | 17.9 (79) | 31.7 (139) | 44.2 (192) | 67.3 (285) |

Threads that wanted to run at the same time, on average, and the most memory of all of them together, in the second run:

| | 4 agents | 8 agents |
|---|---:|---:|
| `cargo test` | 15.2, 2.0 GB | 30.3, 3.5 GB |
| The same with our cache | 6.9, 0.6 GB | 8.8, 0.7 GB |
| `chispa test` | 7.8, 0.6 GB | 9.6, 0.8 GB |
| `chispa test` without our turns | 9.4, 0.6 GB | 11.6, 0.7 GB |

### Four worktrees that begin at the same moment

Nothing is built and our cache is empty. Seconds until the last one has built everything, median of three rounds, and in brackets the processor time of all of them ([run](https://github.com/manurueda/chispa/actions/runs/51733769757), [data](results/together.jsonl)). The last column is a fifth worktree, when the other four have ended.

| | `cargo`, 1 worktree | `cargo`, 4 | Our cache, 1 | Our cache, 4 | Our cache, one more |
|---|---:|---:|---:|---:|---:|
| hexyl, `check --all-targets` | 4.6 (17) | 19.7 (78) | 4.9 (18) | 6.1 (23) | 0.4 (1) |
| hexyl, `test --no-run` | 7.7 (29) | 34.5 (138) | 8.3 (31) | 11.7 (44) | 1.2 (4) |
| ripgrep, `check --all-targets` | 5.4 (20) | 23.1 (92) | 5.8 (21) | 6.7 (24) | 1.5 (3) |
| ripgrep, `test --no-run` | 16.6 (63) | 73.7 (294) | 17.8 (67) | 23.7 (87) | 1.9 (5) |
| wasm-tools, `test --no-run`, one round | | | 107 (417) | 258 (892) | 52.2 (140) |

`check --all-targets` ends with an error in ripgrep, always the same one: its benchmarks want a nightly Rust.

- **Nothing that can be shared is compiled twice.** Four worktrees compile as many crates for the store as one alone, and the other three get them from there. Only in the `check` of ripgrep it is up to three more, because the error stops each build at another moment.
- **To wait for each other costs nearly nothing here.** We thought that it might: whoever waits looks again every 200 ms, all that waited copy their files one after the other, and a compile that waits keeps one of the jobs of its Cargo. But until the last one ends, the four processors are at work 87 to 96% of the time.
- **What is left is what we do not share on Linux,** where we cannot see what the macros of a crate do. In each worktree of wasm-tools that is 67 compiles and 120 to 205 s of processor, and in ripgrep 4 compiles and 4 to 7 s. On a Mac with an Apple processor we can.

### The first edit in a new worktree

Seconds until the answer, median of three blocks, and in brackets the processor time, also behind ([run](https://github.com/manurueda/chispa/actions/runs/51697261011)). "Below" is an edit in a crate that many others use, "above" in one that only the program uses.

| | `cargo test` | The same with our cache | `chispa test` |
|---|---:|---:|---:|
| An edit below, where everything is built | 7.5 (20) | 7.5 (19) | 4.1 (45) |
| **The first one in a new worktree, below** | **26.1** (90) | **12.0** (36) | **10.7** (71) |
| The second one there | 7.5 (19) | 7.5 (19) | 4.1 (37) |
| **The first one in a new worktree, above** | **25.9** (90) | **9.6** (27) | **8.7** (58) |
| The second one there | 6.6 (16) | 6.7 (17) | 3.2 (28) |

### The first edit after a build, with two versions of Rust

Four agents build from nothing, and when nothing runs any more, two or four of them edit `globset` at once. Seconds until the answer, median, with two rounds ([run](https://github.com/manurueda/chispa/actions/runs/51709484815), [data](results/versions.jsonl)). We share nothing with 1.102 yet, so for this somebody told our cache that it knows that version.

| | 2 agents, 1.100.1 | 2 agents, 1.102.0-beta.2 | 4 agents, 1.100.1 | 4 agents, 1.102.0-beta.2 |
|---|---:|---:|---:|---:|
| `cargo test` | 8.1 | 8.2 | 16.4 | 16.2 |
| The same with our cache | **11.7** | **8.5** | **23.7** | **16.1** |
| Our cache, and what rustc remembers is kept of every crate | 11.4 | 8.5 | 22.1 | 16.3 |

- With 1.100.1 rustc makes all the objects of a program again if what it remembers comes from another place. [1.102 no longer does](https://github.com/rust-lang/rust/pull/166074). With two agents, the programs that began from such a memory took 29.0 s of processor in all with 1.100.1, and 9.0 with the beta.
- We only keep what rustc remembers of a compile that took half a second of processor. (A [check](../0006-rust-analyzer-in-each-worktree/README.md) has a lower limit since then.) To keep it of all of them gains little or nothing here.
- Whoever keeps it had always ended before the edit, so nobody asked too early.

### What each one waits for

Four agents that begin two seconds after each other, and then make three edits each ([run](https://github.com/manurueda/chispa/actions/runs/51691306470), one block). Seconds, from the least to the most. "Only waits" is when nothing of that agent is working.

| | `cargo test` | The same with our cache | `chispa test` |
|---|---:|---:|---:|
| From nothing | 100 to 102 | 40 to 44 | 38 to 45 |
| of which it only waits for somebody who is doing the same | 0 | 0.2 to 12.3 | 3.2 to 13.3 |
| of which it only waits for its turn | 0 | 0 to 0.7 | 0 to 3.5 |
| The first edit after that | 23.5 to 23.7 | 25.5 to 38.2 | 20.4 to 28.6 |
| The second | 22.2 to 22.3 | 20.1 to 24.1 | 16.1 to 19.9 |
| The third | 20.4 to 20.7 | 13.5 to 15.6 | 8.4 to 11.7 |

In no edit did anybody only wait for more than 1.3 s in all.

### Somebody starts a huge link

One or two agents link a program with a linker of ours that takes 6 GB for 15 seconds, **made up**. Two others go on with their edits. Seconds, in the same run as the first edits and with one block. With 9 GB for each, GitHub's machine stopped at the two links of plain Cargo, so nobody saw what the others do then.

| | `cargo` | With our cache | With our cache and without our turns |
|---|---:|---:|---:|
| Edits of the others, with no link, median | 11.0 | 13.0 | 12.1 |
| with one link | 11.3 | 11.5 | 12.0 |
| with two links | 12.5 | 14.3 | 11.1 |
| The two links | 22.9 and 23.9 | 18.7 and **38.7** | 21.9 and 25.9 |
| **Least memory free meanwhile** | **1.9 GB** | **8.1 GB** | **2.9 GB**, and 0.6 GB of swap |

### Somebody is killed

Four agents start from nothing and one of the Cargos, or `chispa`, is killed after 8 seconds, one try each (same run as the waits). The other three ended well.

| | `cargo test` | The same with our cache | `chispa test` |
|---|---:|---:|---:|
| Until what it had started is gone | 9.9 s | 0.1 s | 0.0 s |
| The same agent asks again | 92.4 s | 39.6 s | 35.2 s |

If somebody kills all that confirms behind after an edit, `chispa wait` starts it again: it ended well after 7.7 s, and after 12.3 s when nobody was killed. The next edit had its answer after 3.1 s.

### Each compiler with several threads of its own

Nightly does this, and here it is stable Rust with `-Zthreads=4`. Everything from nothing, the longest that one of them waited in seconds, one block ([run](https://github.com/manurueda/chispa/actions/runs/51687701517)). In brackets, the threads that wanted to run at once on average.

| | 1 agent, one thread | 1 agent, 4 threads | 4 agents, one thread | 4 agents, 4 threads |
|---|---:|---:|---:|---:|
| `cargo test` | 23.8 | 25.8 | 91.6 (15.2) | 102.2 (15.1) |
| The same with our cache | 26.0 | 27.5 | 39.6 (6.6) | 41.3 (6.8) |
| The same without our turns | 25.8 | 27.2 | 39.4 (7.4) | 43.3 (6.3) |

What our cache shares between worktrees rests on the metadata of a crate being the same each time. With 4 threads the nine crates of ripgrep that we compared had the same in two builds, and so did all that they use in three.

### Why one agent alone waits longer with us

From nothing, median of six, each way of asking in turn on one machine ([run](https://github.com/manurueda/chispa/actions/runs/51702265627), [data](results/alone.jsonl)). With four agents, seconds until the last answer.

| | 1 agent | Its processor | 4 agents |
|---|---:|---:|---:|
| `cargo test` | 21.9 | 74.5 | |
| The same with our cache | 23.2 | 79.0 | 35.7 |
| Our cache, and nobody keeps what rustc remembers (`CHISPA_SESSION_COST=99999999`) | 22.7 | 76.8 | 36.9 |

- **What rustc remembers is kept by processes behind, and that is 0.5 s of the 1.3.** The rest is in the way of each compile: reading, hashing and copying files, and looking at the tools. No part of it stands out.
- **Tried, not kept:** a process behind that waits until some core is free. With it one agent waits 23.2 s and four 36.0, so it gains nothing.
- Before, a program could wait for one of another package that had the same name. In an earlier run that was 1.0 s for one agent. It is mended, but here the wait was no shorter for it: 22.9 s without the mend.

## What we conclude

- **From nothing, eight agents wait a third as long with us.** That comes from compiling once what all of them need.
- **Four worktrees that begin at once are close to what 4 processors can do.** To be faster there, less has to be compiled: what waits is already compiled by somebody else.
- **One agent alone gains nothing when nothing is built,** and waits a little longer: 1.3 s of 22 in the measurement with six rounds, and 1.4 and 1.7 s in one with a single block.
- **After an edit, `chispa test` answers sooner and takes nearly twice the processor.** Stock Rust confirms behind, and that is in the figure. Our cache under Cargo gains nothing there.
- **The first edit in a new worktree is where our cache gives most to one agent:** 12.0 s instead of 26.1. It still takes 4.5 s more than the second one, and the second is as with Cargo.
- **But whoever builds first and edits later pays there.** With four agents that first edit took 25.5 to 38.2 s with our cache and at most 23.7 with Cargo, and with two (the edits with no link) 18.0 and 18.2 s against 11.7 and 12.0. Build and edit together are still shorter with us. That is Rust 1.100, and [with 1.102 it is gone](#the-first-edit-after-a-build-with-two-versions-of-rust).
- **Our turns shorten no wait here.** With them fewer threads want to run at once. What they do is keep memory free: two huge links at once left 1.9 GB of 16 with Cargo, and with our turns one waited for the other and 8.1 GB were left. That costs the second link 15 s, and the edits of the others 2 to 3 s.
- **When nothing of an agent works, it is mostly because another one is compiling the same.** That happens from nothing, and hardly after an edit.
- **Whoever is killed leaves nothing in the way of the others.**
- **More threads in each compiler gain nothing on 4 processors,** neither with Cargo nor with us, and break nothing that we saw.
- **Plain Cargo does have the problem that they are for:** with eight agents, 30 threads for 4 processors.

## What it does not say

- It is one project, with edits inside a function. An edit that changes what other crates see compiles more.
- Nothing about a Mac, which has another scheduler, more processors and other limits of memory. To measure it there somebody has to give up the machine for half an hour. With 16 processors, waiting for each other may weigh what it does not weigh here: `together.py` runs there too.
- With one or two blocks, a difference of some seconds may be chance. What was killed was killed once, and at one moment. The [protocol](../../docs/benchmark-protocol.md) asks for ten.
- Tests of ripgrep use the same names in the temporary directory in every worktree, so two at once fail with plain Cargo too. Here each agent has a temporary directory of its own. Whoever has not would see tests fail that are right.
