# Blaze: what it is and what we can reuse

[Blaze](https://ix.dev/blaze/) is a Rust compiler written from scratch by a company called Indexable. It uses neither rustc, Cargo, LLVM nor a linker. It is the most ambitious project in this field and the one closest to what the first draft of Chispa wanted to be.

This page says what we found, why it does not make this project unnecessary, and which of its pieces we can build on. We read its code, documents and issues on **23 December 2026**, at commit [`c7b822d`](https://github.com/indexable-inc/blaze/tree/c7b822d253dd26ea58616c9c15b88f6ab056e625). **We have not run it.** Everything below is what the project says or what its code shows, not something we measured.

## At a glance

| | |
|---|---|
| **Speed it claims** | ripgrep rebuilt in 62 ms after a one-function edit, against 1.18 s with Cargo. bevy in 884 ms against 22.81 s. |
| **Measured where** | By its authors, on Linux with 16 ARM cores, in October, with an earlier version of the compiler. We found no figures for macOS and no independent ones. |
| **Runs on** | macOS on Apple silicon, Linux, and soon Windows |
| **Licence** | MIT or Apache 2.0, the same as ours |
| **Started** | October 2026. About 16,600 commits by one account, written with coding agents. |
| **Written in** | Zig, since a second version replaced the first one, which was in Rust |
| **Lists as *not yet*** | "Every crate", Windows, skipping tests in its releases, and "a stable language" |

## What it does well

- **It admits what it cannot do.** `blaze check` ends with status 2 when something could not be checked, instead of saying yes or no. Few tools are that honest, and our design depends on it.
- **It compares itself with rustc, constantly.** It runs the tests of popular crates with both compilers, and feeds itself the programs that rustc's own tests expect to be refused.
- **It keeps results by function,** and worktrees share them without a resident process.
- **It repeats a test only if something it can reach has changed.** This works in its latest code and not yet in its releases.
- **It does not trust the code it builds.** Scripts, macros and tests run in a sandbox that refuses everything that was not granted.

## Why it does not replace this project

1. **It checks against its own version of the standard library,** and [ignores the version your project pins](https://github.com/indexable-inc/blaze/blob/main/packages/site-web/guides/toolchain.md). Its answer is about a slightly different Rust.
2. **Its authors say to keep testing with rustc.** *"Keep testing with the project's own Rust toolchain in CI."* We agree, and we want that to happen on your machine, by itself, a few seconds after the fast answer.
3. **It has given wrong results in silence.** [One case](https://github.com/indexable-inc/blaze/issues/906) kept an old closure after an edit; [another](https://github.com/indexable-inc/blaze/issues/5014) kept the old output of a build script on macOS. Both are fixed. Every compiler has had bugs like these, and only a comparison finds them.
4. **It is becoming a language of its own.** The project [has decided](https://github.com/indexable-inc/blaze/blob/main/compiler/design/one-blaze.md) that `.bl` files are Blaze and `.rs` files are Rust. Rust support is there to stay for now, but it is not where the company is heading.
5. **It depends on one person and one company,** both very active and both very young.

Reasons 2 and 3 are what Chispa is for. The others are reasons not to depend on Blaze alone.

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
