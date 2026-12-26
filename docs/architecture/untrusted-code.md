# Untrusted code

Building a Rust project runs other people's programs on your machine: build scripts, and procedural macros inside the compiler itself. They run as you and can read what you can read. That is true with or without Chispa. This page says what sharing results adds to that risk, what we do about it, and what we do not promise.

## Who could do what

| | Who | What they want | What stops them today |
|---|---|---|---|
| A | A malicious dependency | Your files, your tokens, a foothold | Nothing technical. You chose to depend on it. |
| B | A branch you are only reviewing, perhaps opened by an agent | To get its code into *your* builds | With separate target directories: isolation. With a shared store: a cache apart, if you say that [you are reviewing it](#worktrees-under-review). **It is not a wall.** |
| C | Another user of the same Mac | Your source, or control of your builds | File permissions |
| D | Somebody who can write to a shared remote cache | Everybody who reads from it | [Not always enough](https://nvd.nist.gov/vuln/detail/CVE-2025-36852) |

Row B is the one that sharing makes new. Before, a hostile branch could only damage its own worktree, if it did not go looking for others. With a store, a wrong entry is *delivered* to the rest.

## Rules

They are the goal. Those that the code does not keep yet say so.

1. **Same user, never more.** Nothing we ship runs as root, asks for a password or installs a system extension.
2. **Private.** Everything that we keep is in [two directories](README.md#where-things-live), and only you can open what is in them, whatever your `umask` is and whoever made them. If other users can write in one of them, we use nothing that is there, and say so. The same goes for the place where tests write for a moment. There are no sockets. [What this does not cover](#other-users-of-the-same-mac).
3. **Under review, apart.** A worktree with the code of somebody else takes what the others have compiled and gives them nothing. It is only so once you run [`chispa review`](#worktrees-under-review) there.
4. **What cannot be observed is not shared.** If we do not know what a task read, its result stays in its own worktree. With one exception: where our cache cannot watch macros, it believes that those in a downloaded package do not look at your worktree. If the package has a build script, Cargo tells them where that is, so then it is not shared either.
5. **Contents are verified on use.** A blob whose hash does not match is thrown away, whatever the record says. The check finds accidents. It does not stop somebody who can write in the store. Whatever else we read, if we cannot understand it, it counts as if it were not there. [Every reader gets damaged files in its tests](../../crates/chispa-vandal/src/lib.rs), and none of them may crash, wait forever, or take a lot of memory only because a number in the file says so.
6. **Secrets stay out.** We record the names of variables, and a keyed hash of their values. Reports for the authors of an engine have the names in place of the values. `quick` has to start rustc and each test program with the variables that Cargo gives them. It gets them through a pipe, and leaves in `target/chispa` only the values that are not yours: those that Cargo and its configuration set. rustup puts its programs in front of your `PATH`, and of that one only what is in front is there.
7. **Remote caches are out of scope.** Sharing between machines multiplies the consequences of every mistake on this page. It needs its own design, and nobody here is working on one. On the machines of GitHub [it would not help either](../../experiments/0011-caches-on-github/).

## Other users of the same Mac

We go by the permissions of files, as the system does. So these are not covered:

- **What is in the target directory** has the permissions of what Cargo leaves next to it, which are usually those of your source. Our files there have names, paths and hashes, and not [the values of your variables](#rules).
- **A disk where macOS ignores who owns a file.** It does that with most external ones, unless you tell it otherwise in the Finder. There everybody is the owner. Think of that before you put `CHISPA_HOME` or `CHISPA_CACHE_DIR` on one.
- **Access lists.** If a directory has one that new files inherit, what we make in it inherits it too. Those of your home do not give anything to anybody.
- **Command lines.** Every user can see those of all the others. In ours there is what you typed, paths, and the variables that start with `DYLD_`.

## Worktrees under review

```sh
git worktree add ../theirs their-branch
cd ../theirs
chispa review
chispa test
```

`chispa review` comes before anything is compiled there. After that everything is as always.

**What it prevents.** To build that branch, Cargo runs its macros and build scripts. They run next to our notes and next to the libraries that have just been compiled, and they can change all of that. Then what comes out is not what its name says, and a store would deliver it to every other worktree. From now on it stays in a cache that only this worktree has. The same goes for what is found out there: what the test programs said, verdicts, which engine was wrong, and which tests change their mind.

**What it does not prevent.** Their code runs as you. If it goes looking for the store of the others, it finds it and can write in it. [We have a test that does it](../../crates/chispa-cache/tests/cargo/review.rs), so that nobody forgets. It can also change what Cargo has downloaded, edit your other worktrees or take the mark away. For that there is only a real barrier: the sandbox [below](#watching-what-a-compile-reads), another user account, or another machine. The sandbox does not exist yet, so the advice for code that may be hostile stays the same: **build it in a virtual machine.**

It does not know about these either:

| What | What to do |
|---|---|
| What was compiled there before you said it, or is being confirmed at that moment. The others have it. | `chispa cache clear` in one of the others, before they build. If they have built since then, delete [the directory with the compiled results and the copies](README.md#where-things-live), and type `cargo clean` in each of them. |
| A target directory that several worktrees use. There they write in each other's files, with or without us. | [Do not share one](sharing.md#sharing-a-target-directory-is-not-the-way) |
| A target directory made of hard links to that of another worktree (`cp -l`). Each has the files of the other one, so what runs in one can change what the other has compiled, with or without us. We write there too, but only what Cargo does: that a build script has to run again. | Make a real copy, on a Mac with `cp -cR`, or start with an empty one |
| What Cargo downloads, if the target directory is outside of the worktree and whoever starts Cargo does not say in `PWD` where they are. A shell says it. That code is compiled in a directory of Cargo, and nothing else says for whom. | Leave the target directory where Cargo puts it |
| What is still in the target directory when it is over. The others get what is made from it. | `cargo clean` before `chispa review end` |

The [RFC of the cache](../rfcs/0000-shared-cache.md#worktrees-under-review) says how it works, and that of [the command line](../rfcs/0000-command-line.md#code-that-is-not-yours) what you see.

## Links and odd names in a worktree

A branch can have a link where a file should be, or a pipe that never ends. Nobody has to be hostile for that: a target directory that somebody copied is enough. The rule is always the same: **the answer is right, or plain Cargo gives it.** We do not wait forever, and we do not write where a link leads.

| What | What happens |
|---|---|
| A link in the worktree | What it leads to counts too, also for the tests that `quick` does not repeat. If that is outside of the worktree, stock Rust could not confirm it in its copy, so plain Cargo runs. |
| `target` is a link | It has two paths, and we know both. If two worktrees end up in the same one, we have [no answer for that](sharing.md#sharing-a-target-directory-is-not-the-way). |
| A target directory copied from another worktree | What we wrote in it is about other files, so we do not go by it, and we touch nothing in the worktree that it came from. |
| A link with the name of one of our files, next to those of Cargo | It goes away, and we write a new file. What it led to stays as it was. |
| A pipe or a device where a file should be | We do not open it, and say that it is not a file. Cargo may wait for it forever, with or without us. |
| A stored file that says that it belongs outside of the target directory | It is not used. |
| A commit of a submodule with `..` in the path of a file, which Git would never write on disk | There is no copy of it, because the file would end up outside of the copy. |
| A name with quotes, line breaks, or other capital letters than usual | It is a name like any other. One that is not text is not shared. |
| Two worktrees with the same files on the disk (hard links), as some tools make them to save space | What the compiler and we write is always a new file, so it is only in one of them. Whoever edits a source in place edits it for both, and both see it. But Cargo and the build scripts write in the files that are there. With plain Cargo, what one of them builds looks built in the other one too, and so do the edits that it had made before. So a target directory gets [copies of those files](../../crates/chispa-cache/src/apart.rs) before its crates are compiled, and the other one builds what it has to. That needs the shared cache in both. It does not help with what `cargo doc` makes, nor if a build ends between a build script that runs without being compiled and the crate that comes after it. If somebody there builds now with the shared cache and now without it, a build can stop with `E0463` or `E0460`: Cargo makes a library again and not the one that uses it, and what we compile does not have the same hash as without us. The next build makes both. |

Each of them has a test: [for the cache](../../crates/chispa-cache/tests/cargo/tricks.rs), [for the command](../../crates/chispa/tests/tricks.rs), [for `quick`](../../crates/chispa/tests/again.rs) and [for the name of the source](../../crates/chispa-snapshot/src/tests/tricks.rs).

## Watching what a compile reads

To know whether a result can be shared, we want to know which files and variables were read, including those read by macros, which rustc does not report. On Linux this is a solved problem. On macOS, each mechanism has a catch:

| Mechanism | What it gives | The catch |
|---|---|---|
| Dep-info from rustc | Source files, and variables read with `env!` | Nothing about what macros read on their own |
| Tracing system calls (`ptrace`) | Nothing useful | macOS [cannot stop at system calls](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/sys/ptrace.h) |
| Inserting a library (`DYLD_INSERT_LIBRARIES`) | Reads, failed lookups and variables of rustc and its macros | [Ignored by protected system programs](https://github.com/apple-oss-distributions/dyld/blob/main/doc/man/man1/dyld.1), and blind to code that skips the system library |
| Sandbox profiles (`sandbox-exec`) | A way to *forbid*, not to watch | Officially deprecated, yet still what [Bazel](https://bazel.build/docs/sandboxing) and [Swift's package manager](https://github.com/swiftlang/swift-package-manager/blob/main/Sources/Basics/Sandbox.swift) use |
| Endpoint Security | Everything | Needs [a permission granted by Apple](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.endpoint-security.client), root and the user's approval |

There is a second way to know what a program reads: **refuse everything that was not granted.** What it was granted is then an upper limit of what it read. Blaze [does this today](https://github.com/indexable-inc/blaze/blob/main/compiler/src/rust/host/README.md) for scripts, macros and tests on macOS, with sandbox profiles and a small inserted library that answers harmless questions. Both are open source, and we intend to [reuse them](../blaze.md#what-we-can-reuse).

The realistic combination has three parts, and two of them exist:

- **Insert a library** into stock rustc to record what its macros touch, since macros run inside it and cannot be refused things separately. rustc comes from rustup without the protections that would block this. Our [shared cache](sharing.md) does it on Macs with Apple processors: files read, folders listed, files that were not there, links and variables. [Tried on 47 popular macros and 41 build scripts](../../experiments/0023-what-macros-read/README.md), it saw all of them.
- **Write down the blind spots,** and refuse to share when a task falls into one. The cache does not share what a macro makes after it runs a program, changes a file, uses the network, asks for the time or about the machine, reads all the variables, or calls a function that we do not know. It looks for calls to the kernel in the code of the macro too, and does not notice them in code that a macro makes while it runs. For build scripts it goes further, and does not share what one does if its program *could* call a function that we do not know, or the kernel without any.
- **Run build scripts in a sandbox** that forbids what they did not declare, starting in a mode that only reports. Blaze's profile is the starting point. There is only [a prototype](../../experiments/0025-scripts-in-a-sandbox/README.md), with a small one of ours. It has to refuse the services of macOS too: with only files and network refused, a script [writes an app and macOS opens it](../../experiments/0025-scripts-in-a-sandbox/README.md#can-a-script-get-out) outside of the sandbox.

### What refusing costs, in Corgi

[Corgi](https://github.com/zed-industries/corgi) does with stock rustc what Blaze does: on a Mac, each compile and each build script runs under a sandbox profile that denies by default. Zed is built with it, so it shows what that asks of a large project. Read on 24 December 2026 (*code*), not run.

| | What it grants |
|---|---|
| **Read** | The toolchain, [Cargo's home and rustup's](https://github.com/zed-industries/corgi/blob/e3d89fb53eac2dd2f68748b4966f1d66ecf3a612/src/sandbox/macos.rs#L161-L167), its own store, and [what the package has](https://github.com/zed-industries/corgi/blob/e3d89fb53eac2dd2f68748b4966f1d66ecf3a612/src/build.rs#L1193-L1230): the whole directory if it was downloaded. Of a package of yours, a compile gets the `.rs` files, `Cargo.toml` and what somebody declared. A build script only gets the last two. |
| **Run** | [The toolchain, four shells and the tools that somebody declared](https://github.com/zed-industries/corgi/blob/e3d89fb53eac2dd2f68748b4966f1d66ecf3a612/src/sandbox/macos.rs#L121-L152) |
| **Never** | [`.git`, `target` and `Cargo.lock`](https://github.com/zed-industries/corgi/blob/e3d89fb53eac2dd2f68748b4966f1d66ecf3a612/src/sandbox/macos.rs#L209-L224), because they are not in the key |
| **Left open** | [Whether a file exists](https://github.com/zed-industries/corgi/blob/e3d89fb53eac2dd2f68748b4966f1d66ecf3a612/src/sandbox/macos.rs#L111), how large it is and its date, for any file. [All of Cargo's home](https://github.com/zed-industries/corgi/blob/e3d89fb53eac2dd2f68748b4966f1d66ecf3a612/src/sandbox/macos.rs#L162). Neither is in a key. |

**What Zed had to declare:** [350 lines](https://github.com/zed-industries/zed/blob/51241d4560e98778bbf56a645655652b45993e96/corgi.toml). Seven tools, 19 libraries for Linux, twelve variables, and files for [29 packages](https://github.com/zed-industries/zed/blob/51241d4560e98778bbf56a645655652b45993e96/corgi.toml#L309-L350). It also [changed its code](https://github.com/zed-industries/zed/pull/63396), so that nothing kept the path of its directory. The next day [three more reads](https://github.com/zed-industries/zed/pull/63558) turned out to have been refused all along.

**What it breaks** (*published*): the `configure` script of jemalloc, [which starts about forty tools](https://github.com/ConradIrwin/corgi/issues/28), and [toolchains from Nix](https://github.com/ConradIrwin/corgi/issues/22). Those who reported it wanted to build projects of their own.

**A refusal can be a wrong result too.** A macro of Zed took all the files of a folder and of those inside. What was declared, `*`, meant only the folder. The macro got no error: it "silently saw only the top-level files", and [two editors built for one nightly](https://github.com/zed-industries/zed/pull/68522) lacked 13 files. The one for Windows crashed when it started (*published*, fixed on 24 December 2026).

What follows for us:

- **Watching first is right.** The list that Zed wrote by hand is what our library writes down by itself. Forbidding comes after that, with that list.
- **A refusal has to end the build.** Whoever is refused may go on as if there were nothing. So a sandbox of ours must notice each refusal, and not leave it to the macro to complain. For the scripts that start tools that [is too much](../../experiments/0025-scripts-in-a-sandbox/README.md#result): cmake, `configure` and `dsymutil` ask for things that they do not need.
- **Whether a file exists is an input.** We count it for macros. A profile that lets everybody ask has to count it too.

Declared inputs would be better than watching. Rust has had an unstable interface for macros to declare what they read [for years](https://github.com/rust-lang/rust/issues/99515). A list of popular crates that read things silently is a good argument for finishing it, and [we have one](../../experiments/0023-what-macros-read/README.md#result): 20 of 47 macros do.

## Build scripts

| Level | What a build script may do | Status |
|---|---|---|
| Off | Anything, as today | Cargo's behaviour, and the only one that exists |
| Report | Anything, and we list what it did not declare | First step |
| Restrict | Write only in its output directory, no network, read only its package, the toolchain and declared paths | Opt-in |

What a build script *does* is shared only if it came with a downloaded package, only on Macs with Apple processors, and only if we can follow all of it. [What we answer for](sharing.md#what-build-scripts-do) has the list. For Apple's compiler that is an exception to rule 4: we go by what the script tells it and by the headers that it writes down, because nobody can look inside.

Restricting by default would break real packages that look for system libraries or download binaries. [Tried on a Mac](../../experiments/0025-scripts-in-a-sandbox/README.md), the scripts of 45 popular packages did the same, and of 22 with C one broke: `openssl-sys` (*measured*). None of those looks for a library that somebody has installed, or is of a project of somebody. The report level tells us about them before anybody proposes a default. Cargo's nightly `host.runner` setting is the natural place to plug this in.

## Macros

Procedural macros are libraries loaded *into* the compiler. That has two consequences:

- They cannot be restricted separately. Whatever rustc may do, they may do.
- They share its memory. In a compiler that lives for one crate, a macro that corrupts memory or leaks breaks one build. In a [compiler that stays alive](front-end.md), it would break all the following ones.

So for the persistent compiler, moving macros to another process is a requirement and not an improvement. There are two candidates: a helper process that can be thrown away, as rust-analyzer does, or WebAssembly, for which rustc has a [nightly option](https://doc.rust-lang.org/nightly/unstable-book/compiler-flags/wasm-proc-macros.html). Its authors aim at reliable caching, not at security, and we should not claim more than they do.

## What we do not promise

- Protection from code that already runs as you.
- That a sandbox based on a deprecated system tool will keep working in the next macOS.
- That watching finds every hidden input. It finds many, and it knows some of its blind spots.

Found a hole? See [SECURITY.md](../../SECURITY.md).
