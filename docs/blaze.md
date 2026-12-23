# Blaze: what it is and what we can reuse

[Blaze](https://ix.dev/blaze/) is a Rust compiler written from scratch by a company called Indexable. It uses neither rustc, Cargo, LLVM nor a linker. It is the most ambitious project in this field and the one closest to what the first draft of Chispa wanted to be.

This page says what we found, why it does not make this project unnecessary, and which of its pieces we can build on. We read its code, documents and issues on **23 December 2026**, at commit [`c7b822d`](https://github.com/indexable-inc/blaze/tree/c7b822d253dd26ea58616c9c15b88f6ab056e625). **We have not run it.** Everything below is what the project says or what its code shows, not something we measured.

## At a glance

| | |
|---|---|
| **Speed it claims** | ripgrep rebuilt in 62 ms after a one-function edit, against 1.18 s with Cargo. bevy in 884 ms against 22.81 s. |
| **Measured where** | By its authors, on Linux with 16 ARM cores, in October, with an earlier version of the compiler. For a Mac, see [below](#on-a-mac-today). |
| **Memory it needs** | About 12 times that of Cargo at its peak, in its authors' own table for a Mac: 2.9 GB for ripgrep, 12.5 GB for nushell, 26.1 GB for bun |
| **Runs on** | macOS on Apple silicon, Linux, and soon Windows |
| **Licence** | MIT or Apache 2.0, the same as ours |
| **Started** | October 2026. About 16,600 commits by one account, written with coding agents. |
| **Written in** | Zig. A first version in Rust still travels in each release, and answers what the new one cannot do yet. |
| **Lists as *not yet*** | "Every crate", Windows, skipping tests in its releases, and "a stable language" |

## On a Mac today

This is what matters to us, and it is the least clear part.

| Who measured | What | Result |
|---|---|---|
| Its authors, [in October](https://github.com/indexable-inc/blaze/blob/4d5d4804035d8fc79bece393f76215b61fb09262/docs/benchmarks.md), M5 Max, earlier version | One edit in ripgrep, fd, nushell and bun | 126, 109, 454 and 362 ms, against 993 ms, 630 ms, 1.81 s and 7.55 s with Cargo |
| A user, [on 19 December](https://github.com/indexable-inc/blaze/issues/4503), M3 Pro | A project of nine crates | It "never finishes" |
| The same user | One constant changed in a small test | 66 s, against 0.57 s with Cargo |
| Its author, in answer, M5 Max | The same small test, two edits | 0.83 and 2.55 s. The project of nine crates is still to be checked. |
| [Another project](https://github.com/kixel-ai/rust2/blob/main/bench/build/README.md), November, M5 Pro | Its own server | Does not build. Two of the errors are borrow errors that rustc does not report. |

So on a Mac it goes from excellent to useless, depending on the project, and nobody can tell you in advance which one is yours. The issue is open and its author answers within days, so this table will age quickly. Finding out is the job of [WP-011](../DELEGATION.md#wp-011-first-look-at-the-fast-compilers).

## What it does well

- **It admits what it cannot do.** `blaze check` ends with status 2 when something could not be checked, instead of saying yes or no. Few tools are that honest, and our design depends on it. It is not perfect: until 21 December, `blaze test` could [report as passed a test whose macro had failed](https://github.com/indexable-inc/blaze/issues/3347).
- **It compares itself with rustc, constantly.** It runs the tests of popular crates with both compilers, and feeds itself the programs that rustc's own tests expect to be refused.
- **It keeps results by function,** and worktrees share them without a resident process.
- **It repeats a test only if something it can reach has changed.** This works in its latest code and not yet in its releases.
- **It does not trust the code it builds.** Scripts, macros and tests run in a sandbox that refuses everything that was not granted.

## Why it does not replace this project

1. **It checks against its own version of the standard library,** and [ignores the version your project pins](https://github.com/indexable-inc/blaze/blob/main/packages/site-web/guides/toolchain.md). Its answer is about a slightly different Rust.
2. **Its authors say to keep testing with rustc.** *"Keep testing with the project's own Rust toolchain in CI."* We agree, and we want that to happen on your machine, by itself, a few seconds after the fast answer.
3. **It accepts programs that rustc rejects.** Its new front end says nothing about [2,278 of the 21,146 errors](https://github.com/indexable-inc/blaze/pull/4799) that rustc reports in its own tests. Its authors publish the count and work on it.
4. **It has given wrong results in silence.** [One case](https://github.com/indexable-inc/blaze/issues/906) kept an old closure after an edit; [another](https://github.com/indexable-inc/blaze/issues/5014) kept the old output of a build script on macOS. Both are fixed. Every compiler has had bugs like these, and only a comparison finds them.
5. **It is becoming a language of its own.** The project [has decided](https://github.com/indexable-inc/blaze/blob/main/compiler/design/one-blaze.md) that `.bl` files are Blaze and `.rs` files are Rust. Rust support is there to stay for now, but it is not where the company is heading.
6. **It depends on one person and one company,** both very active and both very young.

Reasons 2, 3 and 4 are what Chispa is for. The others are reasons not to depend on Blaze alone.

## What we can reuse

Licences allow all of this, as long as we keep the notices. The question is what is worth it.

| Piece | What it does | How we reuse it | For |
|---|---|---|---|
| **The program itself** | Checks, builds and tests Rust projects | As a [fast engine](architecture/verdicts.md#engines), through its command line. We pin a version and never link its code. | [WP-208](../DELEGATION.md#wp-208-adapter-blaze) |
| **Report of script inputs** | [`blaze build --script-inputs`](https://github.com/indexable-inc/blaze/blob/main/compiler/src/rust/host/README.md) prints, as JSON, what each build script depends on, including files that do not exist | As it is, to find out which scripts read things they do not declare | WP-007, WP-103 |
| **Sandbox for tests and scripts** | [A macOS profile](https://github.com/indexable-inc/blaze/blob/main/compiler/src/project/confined.zig) that refuses everything, plus what each program needs | Copy the profile and adapt it. It is short, and it took many attempts to get right. | [WP-103](../DELEGATION.md#wp-103-observed-inputs-on-macos), WP-901 |
| **Library that makes the sandbox bearable** | [About a hundred lines of C](https://github.com/indexable-inc/blaze/blob/main/compiler/src/rust/host/parents.c) that answer harmless questions about parent directories, which the sandbox would refuse | Copy, with its notice | WP-103 |
| **Kinds of read** | Its first version told apart [reading a file, asking about it, listing a directory and finding nothing](https://github.com/indexable-inc/blaze/blob/60bb38789eb1bb0437102a33197b675d6bc971e3/crates/blaze-cli/src/engine_script_reads.rs) | The idea. It is the right model for our own records. | WP-103 |
| **Programs that must be refused** | [Takes rustc's tests](https://github.com/indexable-inc/blaze/blob/main/compiler/src/ladder/reject.zig) that expect an error, with the recorded answer, and checks that the compiler refuses them too | The method. It measures how permissive an engine is, without running rustc. | [WP-011](../DELEGATION.md#wp-011-first-look-at-the-fast-compilers), [WP-104](../DELEGATION.md#wp-104-the-referee) |
| **Tests of real crates, twice** | [Every test that passes with rustc](https://github.com/indexable-inc/blaze/blob/main/compiler/src/ladder/own_tests.zig) must pass with Blaze | The method | WP-011, WP-206 |
| **Random edits** | [Edits a copy of a package](https://github.com/indexable-inc/blaze/blob/main/compiler/src/ladder/edits.zig) from a seed, and compares with a fresh check after each one | The method | WP-104 |
| **Reducer with two judges** | [Cuts a failing program down](https://github.com/indexable-inc/blaze/blob/main/compiler/src/ladder/reduce.zig) while rustc still accepts it and the other compiler still fails | The method | WP-104, WP-206 |
| **Rule for skipping tests** | A test is skipped if [everything it can reach is unchanged](https://github.com/indexable-inc/blaze/blob/main/compiler/src/project/passed.zig) and it touches nothing outside the program | The idea, for provisional answers only | [WP-211](../DELEGATION.md#wp-211-run-only-the-tests-that-matter) |
| **Mach-O writer** | [Writes signed macOS programs](https://github.com/indexable-inc/blaze/blob/main/compiler/src/codegen/macho_layout.zig) without a linker | As a reference for the rules that our [image checker](architecture/image.md#what-must-stay-true) must verify | [WP-403](../DELEGATION.md#wp-403-image-checker) |

Most of these live inside the compiler and are written in Zig, so "the method" means writing it again in Rust, for any engine, with credit. The value is in knowing that it works and what it found.

### What we leave

- **The compiler as code.** It is far too large to fork and changes several times a day.
- **The language and its libraries.** Not our subject.
- **Its first version in Rust.** Tempting, because it is in our language, but its authors abandoned it. We may read it. We should not inherit it.

## How we reuse

1. **The program before the code.** A released version with a documented output is the cheapest thing to depend on, and to leave.
2. **The idea before the code.** With a link to where it came from.
3. **Code only if it is small and stable.** It goes in a directory of its own, with the original notice, the commit it came from and a sentence saying why.
4. **Ask first.** Not because the licence requires it, but because the authors may know a better way, or be about to change it.
5. **Give back.** We can offer what they do not have: measurements on Macs that are not theirs, and every contradiction with rustc that our users find, reduced and ready to fix.

[WP-012](../DELEGATION.md#wp-012-what-we-reuse-from-blaze-and-others) turns this page into decisions, for Blaze and for the other projects in [the architecture](architecture/README.md#what-already-exists).

## What would change our mind

If Blaze agreed with stock rustc for months, on the code of many people and on their Macs, confirming its answers on your machine would find nothing, and it would be time to do it only in CI. We would be happy to publish the figures that prove it. Nobody else is placed to collect them.
