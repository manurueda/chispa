# Untrusted code

Building a Rust project runs other people's programs on your machine: build scripts, and procedural macros inside the compiler itself. They run as you and can read what you can read. That is true with or without Chispa. This page says what sharing results adds to that risk, what we do about it, and what we do not promise.

## Who could do what

| | Who | What they want | What stops them today |
|---|---|---|---|
| A | A malicious dependency | Your files, your tokens, a foothold | Nothing technical. You chose to depend on it. |
| B | A branch you are only reviewing, perhaps opened by an agent | To get its code into *your* builds | With separate target directories: isolation. With a shared store: **only the store's rules.** |
| C | Another user of the same Mac | Your source, or control of your builds | File permissions |
| D | Somebody who can write to a shared remote cache | Everybody who reads from it | [Not always enough](https://nvd.nist.gov/vuln/detail/CVE-2025-36852) |

Row B is the one that sharing makes new. Before, a hostile branch could only damage its own worktree, if it did not go looking for others. With a store, a wrong entry is *delivered* to the rest.

## Rules

1. **Same user, never more.** Nothing we ship runs as root, asks for a password or installs a system extension.
2. **Private by default.** Sockets and stores live in directories only their owner can open, and the daemon checks who is calling.
3. **Trust domains.** Every worktree belongs to one. Those in the *trusted* domain read and publish. A worktree marked *review* reads shared results of public dependencies and publishes only for itself.
4. **What cannot be observed is not shared.** If we do not know what a task read, its result stays in its own worktree.
5. **Contents are verified on use.** A blob whose hash does not match is thrown away, whatever the record says.
6. **Secrets stay out.** We record the names of variables, and a keyed hash of their values. Logs and bug reports go through the same filter.
7. **Remote caches are out of scope.** Sharing between machines multiplies the consequences of every mistake on this page. It needs its own design, and nobody here is working on one.

Rule 3 is weaker than it sounds: code from both domains runs as the same user, so a build script in a review worktree could write to the store directly instead of asking. A real barrier needs the sandbox below, or a separate user account. Until one of them is in place, the documentation has to say so plainly, and the advice for hostile code stays the same: build it in a virtual machine.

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

The realistic combination, to be proven by WP-103:

- **run build scripts in a sandbox** that forbids what they did not declare, starting in a mode that only reports. Blaze's profile is the starting point;
- **insert a library** into stock rustc to record what it and its macros touch, since macros run inside it and cannot be refused things separately. rustc comes from rustup without the protections that would block this;
- **write down the blind spots,** and refuse to share when a task falls into one: a child process that is a protected system program, or a macro that makes system calls by itself.

Declared inputs would be better than watching. Rust has had an unstable interface for macros to declare what they read [for years](https://github.com/rust-lang/rust/issues/99515). A list of popular crates that read things silently is a good argument for finishing it, and we will offer ours.

## Build scripts

| Level | What a build script may do | Status |
|---|---|---|
| Off | Anything, as today | Cargo's behaviour |
| Report | Anything, and we list what it did not declare | First step |
| Restrict | Write only in its output directory, no network, read only its package, the toolchain and declared paths | Opt-in |

Restricting by default would break real packages that look for system libraries or download binaries. The report level tells us which ones, and how many people it would affect, before anybody proposes a default. Cargo's nightly `host.runner` setting is the natural place to plug this in.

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
