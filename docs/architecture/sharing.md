# Sharing work between worktrees

The first draft of this project planned to begin by writing a *coordinator*: something that shares compiled artifacts between worktrees, compiles each thing only once, and starts jobs only when memory allows. When we checked what already existed, we found that open source tools do this today, on macOS, and decided not to write one ([D3](../decisions.md)).

On 23 December 2026 that changed ([D21](../decisions.md)). Chispa has its own shared cache now, the crate `chispa-cache`, built on what those tools had shown to be possible. This page says what we need from this layer, what the others cover, what ours covers today, and where it can still be wrong. **Nobody has measured it against the others yet.**

## What sharing fixes, and what it does not

| Situation | Does sharing help? |
|---|---|
| A new worktree, with nothing built | **Yes, a lot.** Dependencies are the same in all of them. |
| The first edit in that new worktree | **Only if what rustc remembers travels too.** Without that it can be worse than not sharing. [See below](#the-first-edit-in-a-new-worktree). |
| Several agents building the same dependency at once | **Yes.** It is compiled once. |
| Switching to another branch and back | **Yes.** The old results are still there. |
| The crate you are editing right now | **No.** Your version exists nowhere else yet. |
| Linking the program, and launching it | **For fast answers, yes.** What nobody edits [is linked once](image.md#link-less) for all the programs. For the rest hardly, because every edit makes a new program. |
| Running tests that somebody has already run | **For fast answers, yes.** [See below](#results-of-tests). |

This is why sharing comes first and why it is not enough. It removes the repeated work *between* worktrees. The wait after each edit is a different problem, and it belongs to the [front end](front-end.md), the [back end](back-end.md) and the [image](image.md).

## What we need from this layer

The column of kache is for its version 2.5.1, the closest match we found, read in its documentation and code on 23 December 2026. **We have not run it.** The column of ours says what its code and its tests do on 24 December 2026.

| | Requirement | kache 2.5.1 | Ours, today |
|---|---|---|---|
| R1 | The same source in two worktrees shares its results | Yes | **Yes,** with [Rust 1.78 or later](#with-older-versions-of-rust). Programs and tests only the first time in each worktree. [What is not shared](#what-ours-does-not-share) |
| R2 | A compile that several clients want at once runs once | Yes, except compiles that keep incremental state | **Yes,** those too. Whoever is in more of a hurry than the one who is compiling does not wait, and nobody waits for more than two minutes. |
| R3 | A job starts only when its memory fits | Partly: measured peaks per crate, plus macOS's own pressure level. But once you have edited a crate, the compiles that follow [take no permit](https://github.com/kunobi-ninja/kache/blob/v2.5.1/docs/how-it-works/limits.mdx). [Fixed on 21 December](https://github.com/kunobi-ninja/kache/pull/2318), not released yet. | **Yes, for compilers:** what each crate took the last time, plus macOS's pressure level. What does not fit goes ahead after a minute at most, if its build is doing nothing else. |
| R4 | Compiler *threads* are limited across all clients | Not found | **Partly.** Compilers share the cores. Test programs, documentation tests and other tools are not counted. [See below](#threads). |
| R5 | Keys include everything the compile really read | Partly: what rustc and Cargo report | **Partly.** What rustc and Cargo report, the places where a module could have been, and what macros look at, but that only on Macs with Apple processors. Elsewhere, crates that use macros are not shared unless Cargo downloaded them. |
| R6 | If the cache fails, the build still works | Yes. It also runs without a permit once its waiting allowance, 30 minutes, is spent | **Yes.** Without a store or without permits, the compiler runs as if we were not there. |
| R7 | A damaged artifact is detected before it is used | To check | **Yes.** Every file is checked before it is used, and a damaged one is thrown away and compiled again. |
| R8 | Disk use has a limit | To check | **Yes.** 30 GB unless you say otherwise, and less when the disk is almost full. On a Mac that is without what some worktree has too, because it takes no room of its own. What worktrees under review have apart is in it. The shadow copies and what `quick` builds are not, and [have a limit too](../rfcs/0000-command-line.md#how-much-room-it-takes). |
| R9 | A worktree under review cannot feed the others | To check | **Yes, once somebody says so** with `chispa review`. It takes what the others have, and leaves nothing there. Code that goes looking for their store still finds it: [it is not a wall](untrusted-code.md#worktrees-under-review). |
| R10 | The build somebody is waiting for goes first | Yes, for foreground over background | **Yes,** with four degrees of hurry |
| R11 | Diagnostics are replayed exactly | Yes, by its documentation | **Yes.** If they were drawn for a terminal of another width, it compiles again. |
| R12 | It can be removed without a trace | To check | **Yes.** [What is where](README.md#where-things-live). |
| R13 | The first edit in a new worktree costs no more than in an old one | It tries: with Rust 1.98 or later it [starts from the state of another worktree](https://github.com/kunobi-ninja/kache/blob/v2.5.1/docs/getting-started/mutation-testing.mdx#incremental-seeds-between-worktrees). The gain, to check | **Mostly.** For crates that take half a second or more, if somebody has compiled them before. What is above the edit costs the same in both. [See below](#the-first-edit-in-a-new-worktree). |

WP-101 turns each row into a test. Ours has one or more for every row where the answer is yes, [here](../../crates/chispa-cache/tests/cargo) and, for R12, [with the command](../../crates/chispa/tests/leaving.rs). The [referee](correctness.md#edit-fuzzing) looks for what they forget.

## How ours works

Cargo can run a program of your choice in the place of rustc. That program is `chispa` itself. It looks for what somebody has already compiled, puts a copy where Cargo wants it, and only runs the compiler if there is nothing to copy. There is no daemon: each compile is a process, and they meet in files with locks.

```mermaid
flowchart TB
  subgraph clients["Worktrees"]
    A["Agent A<br/>chispa test"]
    B["Agent B<br/>chispa build"]
    C["You<br/>cargo, with RUSTC_WRAPPER=chispa"]
  end
  A & B & C --> L{"Has somebody<br/>compiled this?"}
  L -- yes --> G["A copy of the files,<br/>which takes no room"]
  L -- no --> F["One compiles it,<br/>the others wait"]
  F --> P["Its turn:<br/>cores and memory"]
  P --> R["rustc, watching<br/>what its macros do"]
  R --> S[("Store")]
  S -.-> L
  S -.-> G
  H["Referee: compares<br/>with a clean build"] -.-> S
```

What makes a compile *the same* as another one is the subject of [identity and keys](identity-and-keys.md). The proposal with all the details, what we considered instead and the open questions is a [draft RFC](../rfcs/0000-shared-cache.md).

- **With `chispa`** it is there from the start. Whoever has another wrapper already, such as sccache, keeps it.
- **With plain Cargo**, set `RUSTC_WRAPPER=chispa`.
- **Without it:** `CHISPA_CACHE=off`. To empty it, `chispa cache clear`. To see what it was good for, `chispa cache`. It takes up to 30 GB, or what `CHISPA_CACHE_LIMIT=10GB` says.

The part that moves a finished program to another directory is [adapted from mbx](../../crates/chispa-cache/src/mach/README.md), under its licence. The rest is ours, and so are its mistakes. Many of its tests repeat mistakes that other caches found first and [described in public](../evidence.md#shared-build-caches).

### What ours does not share

- **With a Rust newer than [the last one that we know](../supported.md#versions-of-rust),** anything, until somebody has looked at [our lists](#where-it-could-still-be-wrong) for it. Compilers still take turns. `chispa doctor` says so.
- What fails, and what changes while it is compiled.
- What it does not understand: an option of rustc that is not in its lists, a source that comes from standard input.
- A program or a test after an edit. They are large, and nobody else wants them.
- A crate that has its own directory inside, except with the worktree where it was compiled.
- A crate that has the assembler read a file. rustc does not say which.
- What a macro makes after it runs a program, changes a file, uses the network, asks for the time or about the machine, reads all the variables, or calls the kernel or a function that we do not know.
- What rustdoc compiles to test the documentation. For fast answers, [what those tests said](#results-of-tests) is.
- What Clippy says, if it had to ask Cargo about the packages, or where macros cannot be watched.
- On Linux: programs, macros and build scripts, because it cannot describe a linker that is not Apple's.
- What the build script of one of your crates *does*. Cargo runs it in every worktree.
- What the build script of a downloaded package does, if [we cannot follow it](#what-build-scripts-do). On Linux and on Macs with an Intel processor, that is all of them.

### What build scripts do

Cargo runs the build script of every package in every worktree, and the C code that some of them compile takes longer than anything in Rust. So our cache leaves a very small program in the place of the script of a downloaded package. It leaves the files and says the words that the script did somewhere else, or runs it if nobody has. If Chispa is gone, it only runs the script.

A library inside the script writes down what it looks at, and where it writes. The programs that it starts are the difficult part, because those of macOS let nobody in. We **answer for** a few of them, which means that we go by what they are told and not by what they do:

| Program | How we know what it looked at |
|---|---|
| Apple's `cc`, `ar` and `xcrun` | Each word has to be in our lists. The compiler writes down the headers that it reads. The names in all the folders where it looks count, and so do the variables, except those that only tell one terminal from another. |
| `rustc` | By its words, if it does not link |
| `git` | Only where there is no repository, because there it just says so |
| `pkg-config` | It lets our library in |

If a script starts anything else, such as `make` or `cmake`, it runs in every worktree. So does one that writes outside of its directory, uses the network, asks for the time, may call the kernel by itself or a function that we do not know, or leaves the path of its directory in a file. `chispa cache` says which it was. One that looks for a file [near the worktree](../rfcs/0000-shared-cache.md#one-name-in-every-worktree) is shared only between worktrees that are in the same folder.

That last one is more common than it seems. For the debugger, a C compiler writes down where each header is, and some headers are made by a build script, or copied by it. So with debug information, as in `cargo build`, the scripts of `libgit2-sys`, `libssh2-sys` and `curl-sys` run in every worktree. With `cargo build --release` they do not. But if that profile has `strip = true`, every script that starts a program runs in every worktree: Rust takes away the names of its functions, and without them we cannot tell which one looks at the variables.

### With older versions of Rust

On a Mac with an Apple processor they share nearly as much as the newest one, from 1.78 on. Each version also lacks what the later ones lack:

| Rust | What is missing |
|---|---|
| 1.91 or later | Nothing |
| 1.88 to 1.90 | [`quick`](../rfcs/0000-shared-cache.md#linking-without-the-compiler) compiles the programs too. rustc does not tell the linker which SDK to use. |
| 1.81 to 1.87 | [The first edit in a new worktree](#the-first-edit-in-a-new-worktree) also starts from nothing. rustc writes the name of its options in another way. |
| 1.78 to 1.80 | The build scripts of downloaded packages that copy files, or that compile C with the crate `cc`, run in every worktree too. What they need for that they look for by its name, and we do not see what happens then. |
| Before 1.78 | Everything. The compiler runs as if we were not there. |

Since 1.100 Cargo [gives each library a directory of its own](https://doc.rust-lang.org/cargo/CHANGELOG.html). Before, those of a profile are together, also the ones that nobody uses any more. So we watch which of them the compiler opens, and whoever has the same ones gets the program. On other machines we cannot watch, and with Cargo older than 1.100 nobody else gets what is linked there, or a crate of yours that could use a macro.

Before 1.78 a macro has the directory of its source inside. In another worktree it would be another macro, with everything above it.

### Where it could still be wrong

A review that only wanted wrong results [found ten ways to get them](../rfcs/0000-shared-cache.md#evidence) on 24 December 2026. They are fixed, and it would be odd if they were all. These we know:

- **It believes its lists:** which options of rustc are harmless, which variables rustc reads and what Clippy looks at. They were written by hand, and compared with the sources of [three versions of Rust](../supported.md#versions-of-rust). With a newer one it shares nothing, and nothing tells us when one in between needs more.
- **It believes what it knows of Apple's tools,** when a build script starts them. If a word means something else to `cc` than what our lists say, or if it reads a file and does not say so, nobody notices.
- **It believes that build scripts of downloaded packages do not know your folders.** If one takes the name of the worktree from its own path, and looks for something outside that is called like it, another worktree gets what the first one found.
- **It believes that the name of a worktree only leads to places outside.** We see it if a macro or a test looks for `<name>.txt` next to the worktree. We do not if it looks for `config/<name>.toml` inside, leaves that name in what it makes, takes only a part of it, or makes a number out of the path. Then the others get the same. The main worktree is usually called like one of its crates, so if every such name counted, little would be shared.
- **It believes macros** that go by chance or by the date of a file, or that call the kernel with code that they make while they run. And on other machines than a Mac with an Apple processor, all that Cargo downloads.
- **A mistake of rustc's incremental compilation** stays in one target directory today. With the cache, others get it too, and `cargo clean` does not remove it. `chispa cache clear` does.
- **The confirmation uses the same cache as the fast answer.** A wrong result in it would be confirmed. What can notice it is the check of [one in a hundred](correctness.md#shadow-checks), the [referee](correctness.md#edit-fuzzing), and a build without the cache: `CHISPA_CACHE=off chispa test --engine stock --again`.

## The other tools

[mbx](https://github.com/jdx/mr-boxington) is a serious option without a daemon, like ours. [sccache](https://github.com/mozilla/sccache) is the oldest and best known, but it does not merge compiles in flight and, by default, does not cache anything that links. Cargo itself [is designing](https://github.com/rust-lang/cargo/issues/5931) a cache for the whole user account and recently gained [shared storage for identical files](https://github.com/rust-lang/cargo/pull/17512) on nightly. If Cargo ships its own, that will be the right answer for most people.

Others appeared between August and December 2026. All are young and we have run none of them:

| Tool | What it adds | What to know |
|---|---|---|
| [Corgi](https://github.com/zed-industries/corgi), from Zed | Compiles in a [sandbox that refuses what was not declared](https://github.com/zed-industries/corgi/blob/main/src/sandbox/macos.rs), also on a Mac. Does not repeat tests that passed. Can [share the processor](https://github.com/zed-industries/corgi/blob/main/src/build/capacity.rs) among its own processes. | Replaces Cargo for building. Early, by its own account. |
| [Mitts](https://github.com/alex09x/mitts) | Runs the whole build itself, with one limit of threads for all its processes. In its author's test on a Mac, 12 worktrees of 100 projects took 13 minutes instead of 76. | Replaces Cargo for building. One person, 0.6. It says itself who should not use it yet. |
| [trucker](https://github.com/alfredjeanlab/trucker), [crateshare](https://github.com/sunflowerfa/crateshare) | Carry the incremental state to a new worktree | A few weeks old. Rust 1.100 or later. |
| [Ohm](https://github.com/astral-experiments/ohm) | Copies the state of a build into a new worktree | It is [a fast engine](verdicts.md#engines) too |

One independent report gives an idea of the size of the gain: on an M2 Pro, each extra worktree went from [99 s and 8.2 GB to 14 s and 2.0 GB](https://docspring.com/blog/posts/rust-git-worktrees-kache/) with kache. That is one project and one person.

## The first edit in a new worktree

An agent opens a worktree and changes a line. That is how its work starts, and a shared cache can make it slower. The crates it restores come without the state that rustc uses to compile only what changed, so the crate you edit starts from nothing.

The author of trucker [compared it](https://github.com/alfredjeanlab/trucker#trucker-vs-alternatives) on Linux. Against plain Cargo, the first edit took between 1.15 and 5.14 times as long with kache 2.2.0, between 1.20 and 3.22 with mbx, and between 0.96 and 1.18 with trucker. The second edit was about the same with all of them. It is a competitor's test, and kache has changed since.

So the state has to travel too. The difficulty is that rustc throws it away unless the options and the working directory are the same as before, and in another worktree they are not. We know three ways around that. The first two are the work of others, and we have read them but not run them:

| Who | How |
|---|---|
| **trucker** | Compiles in a *slot*: a directory of its own that looks like the worktree and takes its place in every path. For rustc it is always the same place, so it goes on from the state that the slot has. If rustc crashes with that state, it is deleted and the crate is compiled again without it. |
| **kache** | Asks rustc for paths that do not depend on the worktree, with [`-Zremap-cwd-prefix`](https://doc.rust-lang.org/nightly/unstable-book/compiler-flags/remap-cwd-prefix.html), which is not stable. It copies the state from another target directory that is still there, or from the last one it kept. |
| **Ours** | rustc keeps the state under a name made from its options. One of ours names the worktree, and it is one that leaves nothing else in the state. So we ask rustc itself for the name that those options have here, and write it in the copy. |

What ours does today:

- After a compile that takes half a second of processor or more, a process that nobody waits for keeps the state in the store, at most once an hour for each crate.
- Whoever compiles that crate for the first time in another worktree starts from there. To rustc the rest is an edit like any other.
- If rustc crashes with it, the state is forgotten and the crate is compiled again from nothing. Cargo notices nothing.
- For a fast answer, the crates above the edit [are not compiled either](identity-and-keys.md#stopping-early), if they see the same as before. Everybody sees the same metadata of a crate that shows the same, so theirs are in the store although nobody has built anything here yet.
- On a Mac, the programs above are linked [without rustc](image.md#link-less), from the object files that it wrote in another worktree. What is left is to compile the crate that was edited, and to link.
- It does not matter where the target directory is, nor what it is called. For rustc every object depends on that, though on a Mac none says anything of it, so in a directory with another name it would make all of them again. What it remembers is a number that comes out of the names. We [make the same number](../../crates/chispa-cache/src/filenames.rs) and write the one of here.
- It needs Rust 1.88 or later. It rests on what the sources do from there to 1.100, and it has to be looked at again for each new version. With another name for the target directory, it needs 1.93.

**An indication, not a benchmark.** One try with this repository on a very busy Mac, for an edit inside a function in a worktree that had never compiled it: rustc needed 1.1 s of processor time instead of 5.0 s, and the answer to `chispa test` came after 7.2 s instead of 13.6 s. We kept no raw data, and tried no other cache. In [another project](../../README.md#what-works-today-before-and-after) the first edit still cost more than with Cargo alone: 100 s against 84. [WP-102](../../DELEGATION.md#wp-102-benchmark-with-several-agents-at-once) measures this case apart.

## Results of tests

After an edit most test programs are what they were, because the linker leaves out what they do not use. And what one agent has just tested, the next one tests again in its own worktree. A program that passed would pass again if it is the same one, starts in the same way and finds everything that it looks at as it was.

So `quick`, [our own engine](verdicts.md#engines), watches each test program while it runs. [`chispa-witness`](../../crates/chispa-witness/src/lib.rs) puts a small library into it, and into the programs that it starts, which writes down the files, folders, links and variables that they ask for. If it passes, what it said is kept under a name made from all that, in which nothing says which worktree it was. The next time, here or in another worktree, `quick` looks for that name before it runs anything.

- **A program counts by what runs of it.** The tables for debuggers, the signature and the identifier that the linker makes new each time do not. The directory of the worktree is left blank.
- **Documentation tests too.** rustdoc compiles them again each time, and that takes longer than to run them, also when [they are compiled together](../rfcs/0000-engine-interface.md#how-quick-tests-the-documentation). If a crate has none, only what the others show to it counts. Of its own sources, the code and the examples count, and where they are. So nobody asks rustdoc again after an edit inside a function of another crate, or in a comment or a unit test of its own.
- **What we cannot see is not kept.** That is a program that calls the kernel by itself, as those written in Go do, or uses the network, or starts one that macOS lets nobody look into, as all those of the system are. [The crate](../../crates/chispa-witness/library/lib.rs) has the list. Only for [a few of the system](../../crates/chispa-cache/src/closed.rs), such as `cat`, do we go by their words, which say all that they read.
- **What failed is not kept,** and neither is what left a file behind outside its temporary directory, or took one away. In the next worktree nobody would have done that.
- **It says whether a test that began too early still counts.** An integration test can run any program of the workspace, and starts as soon as those of its own package are built. If somebody saw all that it looked at the last time, it goes on while the others are built. In the end it counts if it passed and all that is still as it was. If not, it runs again.
- **A confirmation never uses it.** Stock Rust runs all the tests. If one of them fails there and we had remembered that it passes, the answer was wrong and [is corrected like any other](verdicts.md#rules). For 30 days `quick` runs every program in that repository that has a test with that name.

What it does not see is what is only true for a moment: a test that passes by chance, or that goes by the hour, by how busy the machine is or by how old a file is. To run everything again, `chispa test --again`. `chispa cache` says how many programs did not have to run.

It works on Macs with Apple processors. Elsewhere `quick` only knows what it ran itself in the same worktree, and which files changed since.

## Sharing a target directory is not the way

It is tempting to point every worktree at one target directory, or to copy a warm one. Both have failed in ways that are worse than being slow:

- **One directory for all.** Cargo's file names do not depend on where the worktree is, so two worktrees overwrite each other's files. `cargo run` in one [can run the other's code](https://github.com/rust-lang/cargo/issues/17312). The Cargo team does not endorse this setup.
- **Copying a warm directory.** With fresh timestamps, your own crates rebuild anyway. With the old ones, everything looks up to date and the program can contain [the other worktree's path](../../experiments/0001-worktree-artifacts/README.md#cloning-a-warm-target-directory-into-the-new-worktree).

Each worktree keeps its own target directory. What they share is a store of finished, immutable results.

## Files on disk

APFS can clone a file: both copies share their blocks until one is written. It is the right way to hand out stored artifacts. Our store, `chispa-store`, follows these rules:

- Clone **files, one by one**. The system's own manual says that cloning directories this way is *strongly discouraged*.
- **Never hard links.** A tool that writes in place would change the stored original, and with it every other worktree.
- A clone only works inside one volume. On another one, copy.
- Publish with a new file and a rename, which leaves either the old version or the new one, never half. That survives a crash of our process. Surviving a power cut needs a full flush, which is slow and, for a cache, not worth it: a damaged entry is detected and rebuilt.
- To make room, what was used longest ago goes first, and nothing that somebody has used in the last two minutes. What some worktree has a clone of stays too: the disk would get nothing back. It does not count for the limit until they delete theirs, and macOS says for each file whether that is so.

## Threads

Each Cargo creates its own pool of tokens, one per core. A rustc needs a token for every extra thread. Eight Cargos on a 16-core Mac hand out 128 tokens, and the parallel front end, now [on by default in nightly](https://blog.rust-lang.org/2026/11/16/enabling-parallel-frontend-on-nightly/), knows how to use them. The published result of an upstream experiment shows the shape of the risk: caching Cranelift's output in a daemon was 4 to 14% faster on one core and [up to 5% *slower* on sixteen](https://github.com/rust-lang/goals/issues/639#issuecomment-6270355648).

kache and mbx limit memory and not threads, as far as we can tell. Corgi and Mitts limit threads, each among its own processes only.

Cargo joins a pool that it inherits from its parent process, so one pool for all looks possible. **We tried it, and it is not safe.** Tokens are bytes in a pipe. Whoever is killed does not put theirs back: out of three, killing one Cargo 1.100 left none. And the `make` that comes with macOS stops with an error when it is given a pipe with a name.

So ours, `chispa-permits`, does it from outside:

1. Before a compiler starts, it asks for a permit: one core, and the memory that its crate took the last time. A crate that nobody has compiled yet counts for 2.5 GB, or for its core's share of the memory if that is less. Permits are lines of a file, each locked by its owner. The system takes a lock away from whoever dies, so none can be lost.
2. While several builds run, each compiler gets a pipe of its own, with its build's share of the cores. What is lost in it is lost with that compiler.
3. A build that somebody is waiting for can always run one job. Nobody starves.
4. What is less urgent counts as if it had come later: 5 seconds for a confirmation that somebody waits for, 30 for one that nobody does, 120 for the rest.
5. When macOS says that memory is short, the builds that somebody waits for share half of the machine, and the others run one job each.

**What is missing.** A limit also has to cover what Cargo does not start: simulators, other languages, what build scripts run. One team whose limit covered only some of its programs [put it this way](https://github.com/memrynote/memry/issues/7769): "A limit that only the compliant lanes obey makes them wait for the others." Ours covers compilers, and [engines of others](../rfcs/0000-engine-interface.md#what-it-is-asked) as a whole. `chispa reserve -- COMMAND` takes a permit for any other command, an idea of [mbx](https://mr-boxington.jdx.dev/scheduling). Test programs do not ask for one, [on purpose](#why-tests-do-not-ask). And a limit is not a wall: if nobody can tell whose turn it is, the compiler runs, as [in mbx](https://github.com/jdx/mr-boxington/blob/v2.5.1/crates/mbx/src/scheduler.rs).

### Why tests do not ask

[`quick`](verdicts.md#engines) runs several test programs at once, half as many as there are cores, and each one has as many threads as cores. It does not look at what other worktrees are doing. That looks like the problem of the compilers again, so we tried the same answer, and left it.

These are **indications**, not a benchmark. Real processes that compute or sleep for a known time asked for real permits, on a Mac with 16 cores that was very busy with other work, with a load average between 200 and 430. Each way took turns with having none, for two to ten rounds. The table has the median of the seconds until the answer, without a turn and with it. In bold, what stands out from the spread.

| | A core for each program, among the compilers | A core for each program, in a table only for tests | Half of the cores, only for programs that compute a lot |
|---|---|---|---|
| One agent alone | 1.2 → 1.2 | 0.8 → 0.8 | 1.2 → 1.1 |
| Eight at the same moment | 3.7 → 3.6 | 3.7 → **3.3** | 3.7 → 4.4 |
| Eight at the same moment, with tests that sleep | 0.8 → **1.5** | 0.9 → **1.6** | 0.8 → 0.9 |
| Small things to compile and test, next to four agents whose tests sleep | 0.7 → **6.4** | 0.9 → **2.7** | not tried |
| Small things to compile and test, seven agents next to a long suite that computes | 5.4 → 5.6 | 5.6 → 5.7 | 5.4 → 4.7 |
| That long suite | 6.9 → 7.6 | 7.3 → 9.5 | 6.9 → **20.1** |

- **A program is not a core.** It can be sixteen threads, or one that sleeps. The one that sleeps keeps its turn, and somebody else waits for a core that nobody uses.
- **Fewer threads are worse.** A test program cannot have more once it has started, and what it leaves goes to whoever does not ask. With the threads that a compiler would get, eight at the same moment waited 14.7 s instead of 3.7. It is the same with the examples in the documentation, when rustdoc compiles each one apart: those of eight libraries took 7.2 s with four threads each, and 6.0 with sixteen.
- **What a turn does save.** With eight at the same moment, 126 of the 128 programs whose tests have a time limit failed: half a second for what takes 70 ms on a quiet Mac. With a turn among the compilers it was 8 of 64, and in a table for tests none of 64. `quick` runs those again alone, and all of them passed then. So no answer was wrong, and the table has the time of the second try. It does not have what comes later: such a program runs after the others the next 20 times.
- **On a quiet Mac the last column may be a good bargain.** By arithmetic with the real rules, the long suite would take 5% longer there and the small ones a third less (**modelled**). [WP-102](../../DELEGATION.md#wp-102-benchmark-with-several-agents-at-once) has to measure it before anybody builds it.

## What we contribute

Writing our own does not change that the others have the same problems, and [improvements to them are made there](../decisions.md).

| Gap | Why it matters | Package |
|---|---|---|
| Nobody has measured several agents on one Mac, with memory *and* wrong results | People choose tools by their README | WP-102 |
| On macOS, of the caches that keep Cargo, none knew what a compile really reads. Corgi, which replaces it, refuses what was not declared. Ours sees what macros do, on Apple processors. | It is how caches go stale | WP-103 |
| Every cache we studied has [given a stale result](../evidence.md#shared-build-caches) at least once | They share the same blind spots and need the same referee. It exists, and accepts any cache. | WP-104 |
| Threads multiply with each client | More agents, slower builds | WP-105 |
| The first launch of each new test program may queue behind a scanner | Invisible, and nobody looks for it | WP-106 |

## What would make us stop

Any of these, demonstrated and not assumed:

- Cargo ships a cache for the whole user account that does the same. Then ours should disappear;
- WP-102 shows that another tool is faster and at least as careful;
- the referee finds wrong results faster than we can explain them;
- nobody has the time to look at its lists again for each new version of Rust.
