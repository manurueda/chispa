# Sharing work between worktrees

The first draft of this project planned to begin by writing a *coordinator*: something that shares compiled artifacts between worktrees, compiles each thing only once, and starts jobs only when memory allows. When we checked what already existed, we found that open source tools do this today, on macOS, and decided not to write one ([D3](../decisions.md)).

On 23 December 2026 that changed ([D21](../decisions.md)). Chispa has its own shared cache now, the crate `chispa-cache`, built on what those tools had shown to be possible. This page says what we need from this layer, what the others cover, what ours covers today, and where it can still be wrong. [The others against the same list](other-caches.md) has a page of its own. **Nobody has measured ours against them yet.**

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

The column of kache is for its version 2.6.0, the closest match we found, read in its documentation and code on 24 December 2026. **We have not run it.** Where each verdict comes from, and those of seven other tools, are [on their own page](other-caches.md). The column of ours says what its code and its tests do on 24 December 2026.

| | Requirement | kache 2.6.0 | Ours, today |
|---|---|---|---|
| R1 | The same source in two worktrees shares its results | Yes | **Yes,** with [Rust 1.78 or later](#with-older-versions-of-rust). Programs and tests only the first time in each worktree. [What is not shared](#what-ours-does-not-share) |
| R2 | A compile that several clients want at once runs once | Yes, except compiles that keep incremental state | **Yes,** those too. Whoever is in more of a hurry than the one who is compiling does not wait, and nobody waits for more than two minutes. |
| R3 | A job starts only when its memory fits | Yes: measured peaks for each kind of work, plus macOS's own pressure level | **Yes, for compilers:** what the same work took the last time, plus macOS's pressure level. What does not fit goes ahead after a minute at most, if its build is doing nothing else. |
| R4 | Compiler *threads* are limited across all clients | No. Each compiler has the pool of its own Cargo. Tests can take turns with the compilers. | **Partly.** Compilers share the cores. Test programs, documentation tests and other tools are not counted. [See below](#threads). |
| R5 | Keys include everything the compile really read | Partly: what rustc, Cargo and the package's build script report | **Partly.** What rustc and Cargo report, the places where a module could have been, and what macros look at, but that only on Macs with Apple processors. Elsewhere, a crate that can use a macro is only shared if Cargo downloaded it and it has no build script. |
| R6 | If the cache fails, the build still works | Nearly. If its daemon dies at the wrong moment, that compile fails. | **Yes.** Without a store or without permits, the compiler runs as if we were not there. |
| R7 | A damaged artifact is detected before it is used | Not by default | **Yes.** Every file is checked before it is used, and a damaged one is thrown away and compiled again. |
| R8 | Disk use has a limit | Yes: 5% of the disk, 100 GB at most | **Yes.** 30 GB unless you say otherwise, and less when the disk is almost full. On a Mac that is without what some worktree has too, because it takes no room of its own. What worktrees under review have apart is in it. The shadow copies and what `quick` builds are not, and [have a limit too](../rfcs/0000-command-line.md#how-much-room-it-takes). |
| R9 | A worktree under review cannot feed the others | Only by hand, with a variable | **Yes, once somebody says so** with `chispa review`. It takes what the others have, and leaves nothing there. Code that goes looking for their store still finds it: [it is not a wall](untrusted-code.md#worktrees-under-review). |
| R10 | The build somebody is waiting for goes first | Yes, for foreground over background | **Yes,** with four degrees of hurry |
| R11 | Diagnostics are replayed exactly | Yes, by its documentation | **Yes.** If they were drawn for a terminal of another width, it compiles again. |
| R12 | It can be removed without a trace | By hand. Nothing undoes `kache init`. | **Yes.** [What is where](README.md#where-things-live). |
| R13 | The first edit in a new worktree costs no more than in an old one | It tries: with Rust 1.98 or later it [starts from the state of another worktree](https://github.com/kunobi-ninja/kache/blob/3674ebcf2e62a638c198842ba2cc38015c7c38de/docs/getting-started/mutation-testing.mdx?plain=1#L45). Nobody has measured the gain, as far as we know. | **Mostly.** For crates that take half a second or more, if somebody has compiled them before. On Linux, programs cost more before Rust 1.102. What is above the edit costs the same in both. [See below](#the-first-edit-in-a-new-worktree). |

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
- **With plain Cargo**, set `RUSTC_WRAPPER=chispa`. It is also for [your editor and the other tools](../supported.md#tools-that-call-cargo) that call Cargo.
- **Without it:** `CHISPA_CACHE=off`. To empty it, `chispa cache clear`. Neither of them takes away what it has already put in a target directory. `cargo clean` does. To see what it was good for, `chispa cache`. On Linux that does not count the build scripts, which run in every worktree, so with much C it [says far too much](../../experiments/0019-shared-work/README.md#what-the-journal-does-not-say). It takes up to 30 GB, or what `CHISPA_CACHE_LIMIT=10GB` says.

The part that moves a finished program to another directory is [adapted from mbx](../../crates/chispa-cache/src/mach/README.md), under its licence. The rest is ours, and so are its mistakes. Many of its tests repeat mistakes that other caches found first and [described in public](../evidence.md#shared-build-caches).

### What ours does not share

- **With a Rust newer than [the last one that we know](../supported.md#versions-of-rust),** anything, until somebody has looked at [our lists](#where-it-could-still-be-wrong) for it. Compilers still take turns. `chispa doctor` says so.
- **With a compiler that has something in front of it,** anything, such as with the script that nixpkgs puts there. Through rustup and [the scripts of Homebrew](../rfcs/0000-shared-cache.md#which-compiler-it-is) we can see. `chispa doctor` says this too, after the first build.
- What fails, and what changes while it is compiled.
- What it does not understand: an option of rustc that is not in its lists, a source that comes from standard input. Cargo adds such an option if a profile has [`trim-paths`](https://doc.rust-lang.org/cargo/reference/profiles.html#trim-paths), which is off unless somebody asks for it.
- A program, a test or a library for other languages (`staticlib`, `cdylib`) after an edit. They are large, and nobody else wants them.
- A crate that has its own directory inside, except with the worktree where it was compiled. That can be the folder of its build script, if it keeps `env!("OUT_DIR")`. A cache can give rustc a copy of that folder, in a place that is the same for all, as [mbx](https://github.com/jdx/mr-boxington/blob/ba500a23d7d816249c26d455647bab9ccf342315/crates/mbx/src/out_dir.rs) does. We do not: such a program shows a path of the cache, and what it opens there is gone when somebody empties the cache.
- With `--target`, a crate of yours that uses macros, between a worktree that builds in its own folder and one that builds somewhere else.
- A package that is not in the folder of its workspace, or whose source is not, and nothing that uses it, except with whoever has it in the same place. If `server/` is a workspace of its own and uses `../shared`, each worktree compiles both. Stock Cargo gives rustc the whole path of those sources, so a panic there names the worktree, and nobody sees another path because of us. A workspace in a folder above both shares them like the rest.
- What is compiled on top of libraries that were in the target directory before the cache came. Cargo uses them as they are, with the whole path of the worktree inside. After one `cargo clean` it is shared.
- A crate that has the assembler read a file. rustc does not say which. With `lto`, neither is a program that uses such a crate, because the assembler only reads the file when it makes the program.
- What a macro makes after it runs a program, changes a file, uses the network, asks for the time or about the machine, reads all the variables, or calls the kernel or a function that we do not know.
- What rustdoc compiles to test the documentation. For fast answers, [what those tests said](#results-of-tests) is.
- Where macros cannot be watched, which is everywhere but on Macs with Apple processors: what Clippy says, and any crate that can use a macro. Only a package that Cargo downloaded is shared all the same, if it has no build script. To one that has, Cargo says where it builds, and from there a macro gets to your worktree.
- What Clippy says, if it had to ask Cargo about the packages.
- What any other program than Clippy makes in the place of rustc, such as the `dx` of Dioxus. [What each tool does](../supported.md#tools-that-call-cargo).
- On Linux: programs, macros, build scripts and crates that make a `cdylib`, unless they are linked for the machine itself by [the GCC of the distribution](../rfcs/0000-shared-cache.md#who-gets-what). With Clang, `mold`, `wild` or `ccache` in its place they are compiled in every worktree.
- What the build script of one of your crates *does*. Cargo runs it in every worktree.
- What the build script of a downloaded package does, if [we cannot follow it](#what-build-scripts-do). On Linux and on Macs with an Intel processor, that is all of them.

### What build scripts do

Cargo runs the build script of every package in every worktree, and the C code that some of them compile takes longer than anything in Rust. So our cache leaves a very small program in the place of the script of a downloaded package. It leaves the files and says the words that the script did somewhere else, or runs it if nobody has. If Chispa is gone, it only runs the script.

A library inside the script writes down what it looks at, and where it writes. The programs that it starts are the difficult part, because those of macOS let nobody in. We **answer for** a few of them, which means that we go by what they are told and not by what they do:

| Program | How we know what it looked at |
|---|---|
| Apple's `cc`, `ar` and `xcrun` | Each word has to be in our lists. The compiler writes down the headers that it reads. The names in all the folders where it looks count, and so do the variables, except those that only tell one terminal from another and those that [nobody there could ask for](#variables-of-a-project). |
| `rustc` | By its words, if it does not link. If the script gets [rustup in its place](../rfcs/0000-shared-cache.md#which-compiler-it-is), as with Homebrew, we do not answer for it. |
| `git` | Only where there is no repository, because there it just says so |
| `pkg-config` | It lets our library in |

If a script starts anything else, such as `make` or `cmake`, it runs in every worktree. So does one that writes outside of its directory, uses the network, asks for the time, may call the kernel by itself or a function that we do not know, or leaves the path of its directory in a file. `chispa cache` says which it was. One that looks for a file [near the worktree](../rfcs/0000-shared-cache.md#one-name-in-every-worktree) is shared only between worktrees that are in the same folder. Nothing that a script starts asks us for [a turn](#threads). `make` takes its threads from the Cargo that runs the script, and what comes from a download is there for the next worktree.

That last one would be more common than it is. For the debugger, a C compiler writes down where each header is, and some headers are made by a build script, or copied by it, as in `libgit2-sys`, `libssh2-sys` and `curl-sys`. So when a script has Apple's compiler make an object, the cache adds an option (`-fdebug-prefix-map`), and the debugger hears `./build/…` in place of `/home/me/project/target/debug/build/…`. The code is the same. But a debugger that wants to show one of those headers has to be told where they are, also in the worktree that compiled it. If the path of the target directory has a space or an equals sign, that option cannot be added, and those scripts run in every worktree. So do those of C code that says where it is when it runs (`__FILE__`), if that is in such a header.

#### Variables of a project

The crate `cc` copies all the variables and gives them to Apple's compiler, and nobody says which ones that one reads. So any that we do not know counts. But a project can have one with another value in each worktree, such as `MYAPP_WORKTREE=one`, and then all the C code would be compiled in each of them.

Whoever asks for a variable has to have its name. So the cache looks for the beginning of the name, up to the first `_`, in the script and in the tools that it starts (`clang`, `ar`, `ranlib`, `libtool` and what they bring with them). If it is nowhere, that variable does not count. It also looks for it in the instructions, because a compiler can put a short text there. In the script it does not matter whether the letters are small. These always count, because looking says nothing about them:

- Those of the system, whose libraries are in no file of their own: what has small letters, such as `MallocNanoZone`, the language, the time zone, `HOME`, and the [families that we know](../../crates/chispa-cache/src/script/unasked.rs) from Apple's public sources.
- Those with a beginning of three letters or fewer.
- Those that begin with a word of the package or of the target, because scripts make names out of them.
- All of them, if we do not find the tools, or if the script loads a library that is not of the system.

Each version of the tools is read once for each new name. How long that takes on a Mac has not been measured yet.

If the profile of `cargo build --release` has `strip = true`, every script that starts a program runs in every worktree: Rust takes away the names of its functions, and without them we cannot tell which one looks at the variables.

### With older versions of Rust

On a Mac with an Apple processor they share nearly as much as the newest one, from 1.78 on. Each version also lacks what the later ones lack:

| Rust | What is missing |
|---|---|
| 1.94 or later | Nothing |
| 1.91 to 1.93 | In an error about another crate of the workspace, such as `function defined here`, the lines of that crate and the right column. rustc says where they are, but it does not look for them [behind the dot](../rfcs/0000-shared-cache.md#one-name-in-every-worktree) that we have it write. |
| 1.88 to 1.90 | [`quick`](../rfcs/0000-shared-cache.md#linking-without-the-compiler) compiles the programs too. rustc does not tell the linker which SDK to use. |
| 1.81 to 1.87 | [The first edit in a new worktree](#the-first-edit-in-a-new-worktree) also starts from nothing. rustc writes the name of its options in another way. |
| 1.78 to 1.80 | The build scripts of downloaded packages that copy files, or that compile C with the crate `cc`, run in every worktree too. What they need for that they look for by its name, and we do not see what happens then. |
| Before 1.78 | Everything. The compiler runs as if we were not there. |

Since 1.100 Cargo [gives each library a directory of its own](https://doc.rust-lang.org/cargo/CHANGELOG.html). Before, those of a profile are together, also the ones that nobody uses any more. So we watch which of them the compiler opens, and whoever has the same ones gets the program. On other machines we cannot watch, and with Cargo older than 1.100 nobody else gets what is linked there, or a crate that could use any macro of the profile and is yours or has a build script.

Before 1.78 a macro has the directory of its source inside. In another worktree it would be another macro, with everything above it.

### Where it could still be wrong

A review that only wanted wrong results [found ten ways to get them](../rfcs/0000-shared-cache.md#evidence) on 24 December 2026. They are fixed, and it would be odd if they were all. These are the ones that matter most, of [all those that we know](../rfcs/0000-shared-cache.md#where-a-wrong-result-could-still-come-from):

- **It believes its lists:** which options of rustc are harmless, which variables rustc reads and what Clippy looks at. They were written by hand, and compared with the sources of [four versions of Rust](../supported.md#versions-of-rust). With a newer one it shares nothing, and nothing tells us when one in between needs more.
- **It believes what it knows of Apple's tools,** when a build script starts them. If a word means something else to `cc` than what our lists say, or if it reads a file and does not say so, nobody notices. The same goes for a variable [whose name we did not find](#variables-of-a-project), if one of them makes that name in a way that we do not know.
- **It believes that build scripts of downloaded packages do not know your folders.** If one takes the name of the worktree from its own path, and looks for something outside that is called like it, another worktree gets what the first one found.
- **It believes that the name of a worktree only leads to places outside.** We see it if a macro or a test looks for `<name>.txt` next to the worktree. We do not if it looks for `config/<name>.toml` inside, leaves that name in what it makes, takes only a part of it, or makes a number out of the path. Then the others get the same. The main worktree is usually called like one of its crates, so if every such name counted, little would be shared.
- **It believes macros** that go by chance or by the date of a file, or that call the kernel with code that they make while they run. We know the dates that `rust-embed` writes into a program, and they count: for a release, each worktree compiles the crate that has the files, and what is above it. `include_dir` writes them too with its feature `metadata`, and those do not count. And on other machines than a Mac with an Apple processor, those in what Cargo downloads, unless the package has a build script.
- **A mistake of rustc's incremental compilation** stays in one target directory today. With the cache, others get it too, and it takes two steps to remove it: delete [the directory with the compiled results and the copies](README.md#where-things-live), and then `cargo clean` in each worktree.
- **The confirmation uses the same cache as the fast answer.** A wrong result in it would be confirmed. What can notice it is the check of [one in a hundred](correctness.md#shadow-checks), the [referee](correctness.md#edit-fuzzing), and a build without the cache: `cargo clean`, and then `CHISPA_CACHE=off cargo test`.

## The other tools

**[All of them against our list](other-caches.md)**, with the line of code or documentation for each verdict, who is behind each one, and what would make us drop ours.

[mbx](https://github.com/jdx/mr-boxington) is a serious option without a daemon, like ours. [sccache](https://github.com/mozilla/sccache) is the oldest and best known, but it does not merge compiles in flight and, by default, does not cache anything that links. Cargo itself [is designing](https://github.com/rust-lang/cargo/issues/5931) a cache for the whole user account and recently gained [shared storage for identical files](https://github.com/rust-lang/cargo/pull/17512) on nightly. If Cargo ships its own, that will be the right answer for most people.

Others appeared between August and December 2026. All are young, and of these we have only run Ohm, as [an engine](../engines.md#ohm):

| Tool | What it adds | What to know |
|---|---|---|
| [Corgi](https://github.com/zed-industries/corgi), from Zed | Compiles in a [sandbox that refuses what was not declared](https://github.com/zed-industries/corgi/blob/e3d89fb53eac2dd2f68748b4966f1d66ecf3a612/src/sandbox/macos.rs), also on a Mac. Does not repeat tests that passed. Can [share the processor](https://github.com/zed-industries/corgi/blob/e3d89fb53eac2dd2f68748b4966f1d66ecf3a612/src/build/capacity.rs) among its own processes. | Replaces Cargo for building. Early, by its own account. |
| [Mitts](https://github.com/alex09x/mitts) | Runs the whole build itself, with one limit of threads for all its processes. In its author's test on a Mac, 12 worktrees of 100 projects took 13 minutes instead of 76 (*claimed*). That was version 0.3.17, which shared your own crates too. Since 0.5.8 it does [only if asked](https://github.com/alex09x/mitts/blob/7f7103ddadf24c7934cc200e84a8b49e868a9f50/README.md?plain=1#L427-L431). | Replaces Cargo for building. One person, 0.6. It says itself who should not use it yet. |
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

- After a compile that takes half a second of processor or more, or a tenth if it only checks, a process that nobody waits for keeps the state in the store, at most once an hour for each crate.
- Whoever compiles that crate for the first time in another worktree starts from there. To rustc the rest is an edit like any other.
- If rustc crashes with it, the state is forgotten and the crate is compiled again from nothing. Cargo notices nothing.
- For a fast answer, the crates above the edit [are not compiled either](identity-and-keys.md#stopping-early), if they see the same as before. Everybody sees the same metadata of a crate that shows the same, so theirs are in the store although nobody has built anything here yet.
- On a Mac, the programs above are linked [without rustc](image.md#link-less), from the object files that it wrote in another worktree. What is left is to compile the crate that was edited, and to link.
- It does not matter where the target directory is, nor what it is called. For rustc every object depends on that, though on a Mac none says anything of it, so in a directory with another name it would make all of them again. What it remembers is a number that comes out of the names. We [make the same number](../../crates/chispa-cache/src/filenames.rs) and write the one of here.
- It needs Rust 1.88 or later. It rests on what the sources have done since then, and it has to be [looked at again](../new-rust.md) for each new version. With another name for the target directory, it needs 1.93.

**Indications, not benchmarks.** In ripgrep on Linux with 4 processors, the first edit in a new worktree [took 26.1 s with Cargo, 12.0 with our cache and 10.7 with `chispa test`](../../experiments/0013-several-agents/README.md#the-first-edit-in-a-new-worktree), dependencies and all. The second took 7.5, 7.5 and 4.1 s. If the agent builds before it edits, that first edit [is slower with our cache](../../experiments/0013-several-agents/README.md#what-we-conclude) than with Cargo up to Rust 1.101: 11.7 s against 8.1, with two agents at once. With the beta of 1.102 it was [8.5 against 8.2](../../experiments/0013-several-agents/README.md#the-first-edit-after-a-build-with-two-versions-of-rust), because rustc no longer makes all the objects of a program again. One try with this repository on a very busy Mac, for an edit inside a function in a worktree that had never compiled it: rustc needed 1.1 s of processor time instead of 5.0 s, and the answer to `chispa test` came after 7.2 s instead of 13.6 s. We kept no raw data, and tried no other cache. In [another project](../../README.md#what-works-today-before-and-after) the first edit still cost more processor time than with Cargo alone: 100 s against 84. In hexyl and ripgrep, on a Mac that was less busy, [the answer came sooner](../../experiments/0022-the-first-launch/README.md#after-an-edit) than with Cargo: 0.94 s instead of 1.16, and 6.2 instead of 6.9. With `chispa test` it was 1.05 and 2.4 s.

## Results of tests

After an edit most test programs are what they were, because the linker leaves out what they do not use. And what one agent has just tested, the next one tests again in its own worktree. A program that passed would pass again if it is the same one, starts in the same way and finds everything that it looks at as it was.

So `quick`, [our own engine](verdicts.md#engines), watches each test program while it runs. [`chispa-witness`](../../crates/chispa-witness/src/lib.rs) puts a small library into it, and into the programs that it starts, which writes down the files, folders, links and variables that they ask for. If it passes, what it said is kept under a name made from all that, in which nothing says which worktree it was. The next time, here or in another worktree, `quick` looks for that name before it runs anything.

- **A program counts by what runs of it.** The tables for debuggers, the signature and the identifier that the linker makes new each time do not. The directory of the worktree is left blank.
- **A file counts by what is in it and by who can use it.** If the program only asks about it, its size takes the place of what is in it. How old it is never counts, because in the next worktree that is always different.
- **Documentation tests too.** rustdoc compiles them again each time, and that takes longer than to run them, also when [they are compiled together](../rfcs/0000-engine-interface.md#how-quick-tests-the-documentation). If a crate has none, only what the others show to it counts. Of its own sources, the code and the examples count, and where they are. So nobody asks rustdoc again after an edit inside a function of another crate, or in a comment or a unit test of its own.
- **What we cannot see is not kept.** That is a program that calls the kernel by itself, as those written in Go do, or uses the network, or starts one that macOS lets nobody look into, as all those of the system are. [The crate](../../crates/chispa-witness/library/lib.rs) has the list. Only for [a few of the system](../../crates/chispa-cache/src/closed.rs), such as `cat`, do we go by their words, which say all that they read.
- **What failed is not kept,** and neither is what left a file behind outside its temporary directory, or took one away. In the next worktree nobody would have done that.
- **It says whether a test that began too early still counts.** An integration test can run any program of the workspace, and so can a unit test inside of a program. Most start as soon as those of their own package are built. If somebody saw all that it looked at the last time, it goes on while the others are built. In the end it counts if it passed and all that is still as it was. If not, it runs again. One that nobody could follow would run again for each program that comes later, so it waits for the last one, as far as we know from the build before. Nobody looks at the unit tests of a library: if one of them finds a program by itself and runs it while that is being built, it runs the one from before the edit, and only stock Rust sees it.
- **A confirmation never uses it.** Stock Rust runs all the tests. If one of them fails there and we had remembered that it passes, the answer was wrong and [is corrected like any other](verdicts.md#rules). For 30 days `quick` runs every program in that repository that has a test with that name.

What it does not see is what is only true for a moment: a test that passes by chance, or that goes by the hour, by the date in another time zone than yours, by how busy the machine is or by how old a file is. To run everything again, `chispa test --again`. `chispa cache` says how many programs did not have to run.

**Corgi does it in another way.** We read its code on 24 December 2026, and did not run it. It remembers each test program that passed, and knows it again by [what went into it](https://github.com/zed-industries/corgi/blob/e3d89fb53eac2dd2f68748b4966f1d66ecf3a612/src/build.rs#L1784), before it is built: its sources, its dependencies, the files that somebody declared for that package, and the other programs that it uses. So it does not even have to link a test that it is not going to run. But then a comment is a change too, and a file that a test reads while it runs counts only if somebody declared it. We found nothing that [watches the test or confines it](https://github.com/zed-industries/corgi/blob/e3d89fb53eac2dd2f68748b4966f1d66ecf3a612/src/test_runner.rs#L111). With [a filter or an argument](https://github.com/zed-industries/corgi/blob/e3d89fb53eac2dd2f68748b4966f1d66ecf3a612/src/build.rs#L545) it runs everything. For us the file that nobody declared would be a wrong *passed*, so we stay with watching.

Ours works on Macs with Apple processors. Elsewhere, and for a program that we cannot watch, `quick` only knows what it ran itself in the same worktree, and what changed since: the programs of the package, its files, those that are in no package, and what their links lead to. If a test runs a program of another package, or reads a file of one, or one in `node_modules`, in a folder with `CACHEDIR.TAG`, in another worktree of the repository inside of this one or outside of the worktree, `quick` does not see that somebody has edited it. Stock Rust does, because it runs all the tests.

### Only the tests that reach what has changed

After an edit in a function its test program is another one, and all its tests would run, although most of them never get to that function. What a test can get to is written in the files that the program is linked from. There each function and each piece of data is apart, with a list of all that it names. [`chispa-reach`](../../crates/chispa-reach/src/lib.rs) goes from each test along those lists, down to the standard library, and makes a name out of the content of all that it finds. A function behind a pointer or a `dyn` is named where the pointer is made, so it finds too much and never too little. `quick` keeps the names that have passed. After an edit it only runs the tests that have another one, and says how many did not run.

[Blaze has a rule like this](../blaze.md#what-we-can-reuse). For it to be right, this has to hold:

- **What all the tests go through is in the name of each one:** `main`, the harness, what runs before `main` and the allocator.
- **Tests that could leave something for each other run together or not at all.** They all run in one process. What one of them leaves there for another is in a `static` that both reach, or the system keeps it, and then both call the system. So the tests that reach the same data that can change are one group, and so are those that use files or other programs. What belongs to a thread joins nobody, because the harness gives each test a new one.
- **If one can change what a panic does or how much memory there is, or read the arguments of the program, all of them run together.**
- **What the program looked at outside is as it was,** by the rules above. We only see that for all the tests of a process at once. So if one of them reads a file that has changed, all of them run.
- **What fails is not believed** until all the tests have run as Cargo runs them. So this can hide a failure until stock Rust confirms, and it cannot invent one.

It needs to know what a program looks at outside, so for now it is only on Macs with an Apple processor. A program that looks at its own file does not get this either: it could see what has changed there. A test does that if it panics while `RUST_BACKTRACE` is set.

It can be wrong about a test that goes by the address of a function, by whether two constants are in the same place, or by how some data is aligned. That a `static` has lost its `align(64)` only shows if nothing else in the same section of that file wants as much, and less than 16 bytes never does. Also about one that asks in another way than `std::env::args` how the program was started, because we start it with the names of the tests that have to run. And about one that needs what a library in C does before `main`: an edit can take away the last name for which the linker brought that part of the library.

To read what the tests reach takes a while: 0.3 s for one of the programs of ripgrep, and 3.7 s and 0.9 GB of memory for `ide`, of rust-analyzer (24 December 2026, on a Linux machine of GitHub, *indications*, measured once). What is there for debuggers is not read. With it, `ide` needed 1.2 GB. So that it does not cost more than it can save, `quick` only reads it if:

- the whole program takes longer than a second, and three times as long as it took to read the last one with its name. Before the first time we go by the size of the files;
- the tests of the last one were not all together, because then there is nothing to leave out;
- no other program of more than 50 MB is being read in the same command. If one is, it waits for its turn.

If it did not pay, we look again after a day.

[A replay](../../experiments/0020-tests-left-out/) runs all the tests at each step and counts those that this would have left out although they fail. **It has found none**, in 77 commits and with 256 mutants of public projects, 133 of which made some test fail (24 December 2026, on Linux machines of GitHub, *an indication*). `quick` itself did not take part, and on a Mac nobody has done it yet.

[A test](../../crates/chispa-reach/tests/rustc/chance.rs) changes a small program where nobody has thought of it, and each night somewhere else. As long as a group has the same name, its tests have to say the same. They did after 1,743 edits, most of them with the files for a Mac (25 December 2026, on a Linux machine of GitHub, *an indication*).

How much it leaves out goes by the project. In those commits it was from 49 to 76% of the tests of ripgrep, tokio and helix-core, and 1% of those of bat.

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
- **The compiler gets clones too.** After an edit rustc gives a second name to each object that is as it was, out of the folder where it remembers them, and another one back. APFS takes [twice as long](../../experiments/0026-copies-instead-of-names/#result) for a hard link as for a clone. [Our library](front-end.md#macros) is inside rustc already, to see what macros do, so there it gives a clone wherever rustc asks for a hard link. What is in the files is the same, and so is their date.
- Publish with a new file and a rename, which leaves either the old version or the new one, never half. That survives a crash of our process. Surviving a power cut needs a full flush, which is slow and, for a cache, not worth it: a damaged entry is detected and rebuilt.
- To make room, what was used longest ago goes first, and nothing that somebody has used in the last two minutes. What some worktree has a clone of stays too: the disk would get nothing back. It does not count for the limit until they delete theirs, and macOS says for each file whether that is so.

## Threads

Each Cargo creates its own pool of tokens, one per core. A rustc needs a token for every extra thread. Eight Cargos on a 16-core Mac hand out 128 tokens, and the parallel front end, now [on by default in nightly](https://blog.rust-lang.org/2026/11/16/enabling-parallel-frontend-on-nightly/), knows how to use them. When the cores are busy with other crates [it gains much less](front-end.md#more-threads), and we have found nobody else who measured it with several builds at once. With 4 agents on 4 processors it [gained nothing](../../experiments/0013-several-agents/README.md#each-compiler-with-several-threads-of-its-own), with Cargo or with us (*an indication*).

[None of the existing pools](#why-one-pool-for-all-does-not-exist) covers all the compilers of a Mac.

Cargo joins a pool that it inherits from its parent process, so one pool for all looks possible. **We tried it, and it is not safe.** Tokens are bytes in a pipe. Whoever is killed does not put theirs back: out of three, killing one Cargo 1.100 left none. And the `make` that comes with macOS stops with an error when it is given a pipe with a name.

So ours, `chispa-permits`, does it from outside:

1. Before a compiler starts, it asks for a permit: one core, and the memory that the same work took the last time. To check a crate, to compile it, to link its tests and to run Clippy on it are different work, and so is each profile. What nobody has done yet counts for 2.5 GB, or for its core's share of the memory if that is less. For a program that can be far too little, so while the first worktree links one that nobody knows, the others that want to link the same one wait, for two minutes at most. Two packages can have programs with the same name, and those are different work too. Permits are lines of a file, each locked by its owner. The system takes a lock away from whoever dies, so none can be lost.
2. While several builds run, each compiler gets a pipe of its own, with its build's share of the cores. What is lost in it is lost with that compiler.
3. A build that somebody is waiting for can always run one job. Nobody starves. It does not wait for the cores of what runs behind either, because the system gives it those first. The memory of what is behind does count.
4. What is less urgent counts as if it had come later: 5 seconds for a confirmation that somebody waits for, 30 for one that nobody does, 120 for the rest.
5. When macOS says that memory is short, the builds that somebody waits for share half of the machine, and the others run one job each. Afterwards they get one more quarter of it for every ten seconds without a shortage. If they all came back at once, there would be another one.

**What it gives has only been seen on Linux, and it is little.** With up to eight agents in ripgrep on 4 processors [no wait was shorter](../../experiments/0013-several-agents/README.md#what-we-conclude) with our turns than without them, only fewer threads wanted to run at once. What they do is keep memory free. When two agents started [a link of 6 GB each](../../experiments/0013-several-agents/README.md#somebody-starts-a-huge-link) on a machine with 16, plain Cargo left 1.9 GB, and with our turns the second one waited and 8.1 were left. For that its answer came 15 s later (*indications*). Whether it helps on a Mac, nobody has measured.

**What is missing.** A limit also has to cover what Cargo does not start: simulators, other languages, what build scripts run. One team whose limit covered only some of its programs [put it this way](https://github.com/memrynote/memry/issues/7769): "A limit that only the compliant lanes obey makes them wait for the others." Ours covers compilers, and [engines of others](../rfcs/0000-engine-interface.md#what-it-is-asked) as a whole. `chispa reserve -- COMMAND` takes a permit for any other command, an idea of [mbx](https://mr-boxington.jdx.dev/scheduling). Two of those run at once, each one with half of the cores, and the next one waits. No compiler waits behind it. Test programs do not ask for a permit, [on purpose](#why-tests-do-not-ask). And a limit is not a wall: if nobody can tell whose turn it is, the compiler runs, as [in mbx](https://github.com/jdx/mr-boxington/blob/v2.5.1/crates/mbx/src/scheduler.rs).

**Not everything goes by the half that it gets.** We tried `chispa reserve` on Linux around what people run next to builds. `make`, Cargo and Rust's test programs keep to it. `node --test`, `pytest -n auto`, `go build` and what a container runs count the cores by themselves and take them all, so somebody [has to tell them](../several-agents.md#5-whose-turn-it-is). Node and Python also close the pipe that we pass on: a `make` that they start runs one job at a time, and a Cargo takes the whole machine, unless its compilers go through our cache and ask by themselves. Nobody has tried a simulator.

**A better prediction of the memory is not worth its code** ([WP-603](../../DELEGATION.md#wp-603-predict-what-a-compile-will-need)). rustc's benchmarks [publish what 21 real crates take](https://perf.rust-lang.org/compare.html?start=3e298fb584504446fb68c1a92369b39ae1013aae&end=7e1da703d5746375a7ec01669c778dc0e2246c35&stat=max-rss) on Linux when somebody checks, compiles, optimizes or documents them, and this is arithmetic with those 84 kinds of work (**modelled**). What the same one took the last time is enough: with two versions of rustc two days apart it takes the same within 4%, while the same crate takes up to six times as much in another kind of work. An edit takes less than the whole crate, so after many of them we ask for too little when a new worktree compiles all of it: 73% of what it takes at worst, and never more than 0.5 GB too little. For what nobody has done yet, a better guess would start nothing earlier, because ours keeps no core waiting. On a Mac with 16 GB and ten cores it is 1.2 GB, and only 2 of the 84 take more. What it takes to link a large program is not in those figures. That can be far more, and so the first one goes alone.

### Why one pool for all does not exist

Others have tried. Read on 24 December 2026 (*code*, except where it says something else), not run:

| Who | What it does | Where it ends |
|---|---|---|
| **GNU make, Cargo** | One pipe with a token per core, for one build and what it starts | Whoever is killed keeps the tokens. Cargo also [holds on to them](https://github.com/rust-lang/cargo/issues/17391) while it has work, so another build in the same pool may wait for minutes (*published*, open). |
| **[steve](https://codeberg.org/gentoo/steve/src/commit/b4459231c5bd66a3edfcf760bf0ae22b4fb84119/src/steve.cxx#L570), guildmaster** | One pool for the whole machine. A server hands out the tokens, and takes back those of a process [that ends or closes the file](https://blogs.gentoo.org/mgorny/2025/11/30/one-jobserver-to-rule-them-all/). | Linux. The server is a device made with FUSE, and macOS has none of its own. |
| **sccache** | [A pool](https://github.com/mozilla/sccache/blob/d574a6d7df2c4a7949cb55b9ea401a195e89725b/src/jobserver.rs#L85) for all that its server compiles. If a compiler is killed, [it throws that pool away](https://github.com/mozilla/sccache/blob/d574a6d7df2c4a7949cb55b9ea401a195e89725b/src/jobserver.rs#L230-L240) and makes another. | [What it does not cache](https://github.com/mozilla/sccache/blob/d574a6d7df2c4a7949cb55b9ea401a195e89725b/src/commands.rs#L753-L758) is outside, such as programs and tests |
| **kache** | Passes on [the pool of each Cargo](https://github.com/kunobi-ninja/kache/blob/3674ebcf2e62a638c198842ba2cc38015c7c38de/crates/kache-ipc/src/jobserver.rs#L1) | Limits memory and how many compilers run, not their threads |
| **mbx** | [Counts the cores](https://github.com/jdx/mr-boxington/blob/ba500a23d7d816249c26d455647bab9ccf342315/docs/scheduling.md?plain=1#L60-L70) that a compiler was seen to use | Does not limit them. One that it has not measured counts as one core. |
| **Mitts** | [One pipe for all its processes](https://github.com/alex09x/mitts/blob/7f7103ddadf24c7934cc200e84a8b49e868a9f50/src/core/jobserver/unit_share.rs#L11-L24). A note next to each lock says who has a token, and whoever takes the place of a dead one puts it back. | Only Mitts. We found nothing that gives back what a killed *rustc* had taken. |
| **Corgi** | With `CORGI_SHARED_JOBS=1`, [a server for all its processes](https://github.com/zed-industries/corgi/blob/e3d89fb53eac2dd2f68748b4966f1d66ecf3a612/src/build/capacity.rs#L3-L15) and a pipe for each compiler. What nobody uses goes to whoever is still compiling. | Only Corgi, only if asked, and it does not look at memory |
| **loadmaster** | A queue for whole commands, by weights that somebody writes | [Measures nothing](https://github.com/ktanaka101/loadmaster/blob/4626cfecc4865411e04ca697e63018df2114a636/README.md?plain=1#L1337-L1346), and inside a `cargo build` it limits nothing |

So there are two ways to survive a killed compiler: a server that knows who has each token, or a pipe for each one. For programs that speak make's protocol, the first needs a device that macOS does not offer without installing something in the system, and [we do not do that](README.md#principles). Ours is the second, and so is Corgi's.

**What Corgi's does and ours does not:** when others finish, a compiler that is already running gets their cores. Ours keeps the share with which it started. That matters most for the last large crate of a build, and nobody has measured how much.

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
| Whoever starts a new program on a Mac waits while macOS looks through it | Invisible, and nobody looks for it. [We have macOS look before](image.md#macos-can-look-before), and Cargo could do that too. | WP-106 |

## What would make us stop

Any of these, demonstrated and not assumed:

- Cargo ships a cache for the whole user account that does the same. Then ours should disappear;
- WP-102 shows that another tool is faster and at least as careful;
- the referee finds wrong results faster than we can explain them;
- nobody has the time to look at its lists again for each new version of Rust.
