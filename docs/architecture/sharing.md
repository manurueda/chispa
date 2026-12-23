# Sharing work between worktrees

The first draft of this project planned to begin by writing a *coordinator*: a local daemon that shares compiled artifacts between worktrees, compiles each thing only once, and starts jobs only when memory allows. When we checked what already existed, we found that open source tools do this today, on macOS.

So Chispa will not write one. This page says what we need from that layer, what the existing tools cover, and the gaps we want to fill for all of them.

## What sharing fixes, and what it does not

| Situation | Does sharing help? |
|---|---|
| A new worktree, with nothing built | **Yes, a lot.** Dependencies are the same in all of them. |
| The first edit in that new worktree | **Not by itself, and it can be worse.** [See below](#the-first-edit-in-a-new-worktree). |
| Several agents building the same dependency at once | **Yes.** It is compiled once. |
| Switching to another branch and back | **Yes.** The old results are still there. |
| The crate you are editing right now | **No.** Your version exists nowhere else yet. |
| Linking the program, and launching it | **Hardly.** Every edit makes a new program. |

This is why sharing comes first and why it is not enough. It removes the repeated work *between* worktrees. The wait after each edit is a different problem, and it belongs to the [front end](front-end.md), the [back end](back-end.md) and the [image](image.md).

## What we need from this layer

Status for kache 2.5.1, the closest match we found, read in its documentation and code on 23 December 2026. **We have not run it.** WP-101 turns each row into a test.

| | Requirement | kache 2.5.1 |
|---|---|---|
| R1 | The same source in two worktrees shares its results | Yes |
| R2 | A compile that several clients want at once runs once | Yes, except compiles that keep incremental state |
| R3 | A job starts only when its memory fits | Partly: measured peaks per crate, plus macOS's own pressure level. But once you have edited a crate, the compiles that follow [take no permit](https://github.com/kunobi-ninja/kache/blob/v2.5.1/docs/how-it-works/limits.mdx). [Fixed on 21 December](https://github.com/kunobi-ninja/kache/pull/2318), not released yet. |
| R4 | Compiler *threads* are limited across all clients | Not found |
| R5 | Keys include everything the compile really read | Partly: what rustc and Cargo report |
| R6 | If the cache fails, the build still works | Yes. It also runs without a permit once its waiting allowance, 30 minutes, is spent |
| R7 | A damaged artifact is detected before it is used | To check |
| R8 | Disk use has a limit | To check |
| R9 | A worktree under review cannot feed the others | To check |
| R10 | The build somebody is waiting for goes first | Yes, for foreground over background |
| R11 | Diagnostics are replayed exactly | Yes, by its documentation |
| R12 | It can be removed without a trace | To check |
| R13 | The first edit in a new worktree costs no more than in an old one | It tries: with Rust 1.98 or later it [starts from the state of another worktree](https://github.com/kunobi-ninja/kache/blob/v2.5.1/docs/getting-started/mutation-testing.mdx#incremental-seeds-between-worktrees). The gain, to check |

[mbx](https://github.com/jdx/mr-boxington) is a second serious option without a daemon. [sccache](https://github.com/mozilla/sccache) is the oldest and best known, but it does not merge compiles in flight and, by default, does not cache anything that links. Cargo itself [is designing](https://github.com/rust-lang/cargo/issues/5931) a cache for the whole user account and recently gained [shared storage for identical files](https://github.com/rust-lang/cargo/pull/17512) on nightly. If Cargo ships its own, that will be the right answer for most people.

Others appeared between August and December 2026. All are young and we have run none of them:

| Tool | What it adds | What to know |
|---|---|---|
| [Corgi](https://github.com/zed-industries/corgi), from Zed | Compiles in a [sandbox that refuses what was not declared](https://github.com/zed-industries/corgi/blob/main/src/sandbox/macos.rs), also on a Mac. Does not repeat tests that passed. Can [share the processor](https://github.com/zed-industries/corgi/blob/main/src/build/capacity.rs) among its own processes. | Replaces Cargo for building. Early, by its own account. |
| [Mitts](https://github.com/alex09x/mitts) | Runs the whole build itself, with one limit of threads for all its processes. In its author's test on a Mac, 12 worktrees of 100 projects took 13 minutes instead of 76. | Replaces Cargo for building. One person, 0.6. It says itself who should not use it yet. |
| [trucker](https://github.com/alfredjeanlab/trucker), [crateshare](https://github.com/sunflowerfa/crateshare) | Carry the incremental state to a new worktree | A few weeks old. Rust 1.100 or later. |
| [Ohm](https://github.com/astral-experiments/ohm) | Copies the state of a build into a new worktree | It is [a fast engine](verdicts.md#engines) too |

One independent report gives an idea of the size of the gain: on an M2 Pro, each extra worktree went from [99 s and 8.2 GB to 14 s and 2.0 GB](https://docspring.com/blog/posts/rust-git-worktrees-kache/). That is one project and one person.

## The first edit in a new worktree

An agent opens a worktree and changes a line. That is how its work starts, and a shared cache can make it slower. The crates it restores come without the state that rustc uses to compile only what changed, so the crate you edit starts from nothing.

The author of trucker [compared it](https://github.com/alfredjeanlab/trucker#trucker-vs-alternatives) on Linux. Against plain Cargo, the first edit took between 1.15 and 5.14 times as long with kache 2.2.0, and between 1.20 and 3.22 with mbx. The second edit was about the same with all of them. It is a competitor's test, and kache has changed since: it now starts from the state of another worktree. [WP-102](../../DELEGATION.md#wp-102-benchmark-with-several-agents-at-once) measures this case apart.

## How it fits together

```mermaid
flowchart TB
  subgraph clients["Worktrees"]
    A["Agent A<br/>cargo"]
    B["Agent B<br/>cargo"]
    C["You<br/>cargo"]
  end
  subgraph existing["Existing cache, adopted"]
    W["Wrapper around rustc"]
    F["One flight per key"]
    M["Memory permits"]
    S[("Shared store")]
  end
  subgraph ours["Gaps we fill"]
    T["One thread pool<br/>WP-105"]
    O["Observed inputs<br/>WP-103"]
    H["Referee<br/>WP-104"]
  end
  A & B & C --> W --> F --> M --> R["rustc"]
  R --> S
  S --> W
  T -.-> R
  O -.-> F
  H -.-> S
```

## Sharing a target directory is not the way

It is tempting to point every worktree at one target directory, or to copy a warm one. Both have failed in ways that are worse than being slow:

- **One directory for all.** Cargo's file names do not depend on where the worktree is, so two worktrees overwrite each other's files. `cargo run` in one [can run the other's code](https://github.com/rust-lang/cargo/issues/17312). The Cargo team does not endorse this setup.
- **Copying a warm directory.** With fresh timestamps, your own crates rebuild anyway. With the old ones, everything looks up to date and the program can contain [the other worktree's path](../../experiments/0001-worktree-artifacts/README.md#cloning-a-warm-target-directory-into-the-new-worktree).

Each worktree keeps its own target directory. What they share is a store of finished, immutable results.

## Files on disk

APFS can clone a file: both copies share their blocks until one is written. It is the right way to hand out stored artifacts.

- Clone **files, one by one**. The system's own manual says that cloning directories this way is *strongly discouraged*.
- **Never hard links.** A tool that writes in place would change the stored original, and with it every other worktree.
- A clone only works inside one volume. On another one, copy.
- Publish with a new file and a rename, which leaves either the old version or the new one, never half. That survives a crash of our process. Surviving a power cut needs a full flush, which is slow and, for a cache, not worth it: a damaged entry is detected and rebuilt.

## Threads

Memory is limited by the cache. Threads are not, in kache or in mbx, as far as we can tell. Corgi and Mitts do limit them, each among its own processes only.

Each Cargo creates its own pool of tokens, one per core. A rustc needs a token for every extra thread. Eight Cargos on a 16-core Mac hand out 128 tokens, and the parallel front end, now [on by default in nightly](https://blog.rust-lang.org/2026/11/16/enabling-parallel-frontend-on-nightly/), knows how to use them. The published result of an upstream experiment shows the shape of the risk: caching Cranelift's output in a daemon was 4 to 14% faster on one core and [up to 5% *slower* on sixteen](https://github.com/rust-lang/goals/issues/639#issuecomment-6270355648).

Cargo joins a pool it inherits from its parent process, so a shared one is possible. The hard part is what happens when a build is killed: the tokens it held never come back, and after a few of those everybody is stuck. Our plan for WP-105:

1. Each client gets its own channel to the pool, so when it dies we know exactly which tokens to write off.
2. Every client can always run one job. Nobody starves.
3. A client that a person is waiting for is served first.
4. It ships inside an existing tool if its maintainers want it. A second daemon is the last resort.

A limit also has to cover what Cargo does not start: test programs, simulators, other languages. One team whose limit covered only some of its programs [put it this way](https://github.com/memrynote/memry/issues/7769): "A limit that only the compliant lanes obey makes them wait for the others." `mbx reserve` [lets any command take a share](https://mr-boxington.jdx.dev/scheduling) of the same cores and memory. And a limit is not a wall: if mbx cannot reach its pool, it [compiles anyway](https://github.com/jdx/mr-boxington/blob/v2.5.1/crates/mbx/src/scheduler.rs).

## What we contribute

| Gap | Why it matters | Package |
|---|---|---|
| Nobody has measured several agents on one Mac, with memory *and* wrong results | People choose tools by their README | WP-102 |
| On macOS, of the caches that keep Cargo, none knows what a compile really reads. Corgi, which replaces it, refuses what was not declared. | It is how caches go stale | WP-103 |
| Every cache we studied has [given a stale result](../evidence.md#shared-build-caches) at least once | They share the same blind spots and need the same referee | WP-104 |
| Threads multiply with each client | More agents, slower builds | WP-105 |
| The first launch of each new test program may queue behind a scanner | Invisible, and nobody looks for it | WP-106 |

## What would make us write our own

Any of these, demonstrated and not assumed:

- the existing tools stop being maintained, or change to a licence we cannot use;
- their maintainers do not want the gaps filled, and the gaps turn out to matter;
- a [persistent front end](front-end.md) needs units smaller than a rustc invocation, which none of them was designed for. Even then the store would hold different things and could live next to theirs.
