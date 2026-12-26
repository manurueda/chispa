# Blaze: what it is and what we can reuse

[Blaze](https://ix.dev/blaze/) is a Rust compiler written from scratch by a company called Indexable. It uses neither rustc, Cargo, LLVM nor a linker. It is the most ambitious project in this field and the one closest to what the first draft of Chispa wanted to be.

This page says what we found, why it does not make this project unnecessary, and which of its pieces we can build on. We read its code, documents and issues on **23 and 24 December 2026**. **Nothing here is something we measured.** It is what the project says, or what its code shows. Since then we have asked its release to check under Chispa, and [Chispa does not ask it any more](engines.md#blaze-and-why-chispa-does-not-ask-it).

## Which Blaze

There are three, and what is true of one is often not true of another:

| | What it is | What it lacks |
|---|---|---|
| **The release**, [0.20261222.2](https://github.com/indexable-inc/blaze/tree/383e7f5fbb64feb04d624d967d9d57f57949ca17) | What people install. A new compiler, in Zig. | It runs all the tests each time. No documentation tests, no `blaze session`, no report of what build scripts depend on. |
| **`main`**, [on 24 December](https://github.com/indexable-inc/blaze/tree/65fedaf815200330052c6a59fbc271792f81c3a1) | What comes next. It has all of that. | A release |
| **The older compiler**, in Rust | It travels in the release, but not in the one for Linux on x86-64. The published speeds are of "Blaze v1", [says the README](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/README.md?plain=1#L35). | It is no longer in `main` |

The release hands `check`, `build` and `run` [to the older compiler](https://github.com/indexable-inc/blaze/blob/383e7f5fbb64feb04d624d967d9d57f57949ca17/compiler/src/main.zig#L24) when it does not know one of the options, and says nothing. `blaze --new` prevents that.

## At a glance

| | |
|---|---|
| **Speed it claims** | ripgrep rebuilt in 62 ms after a one-function edit, against 1.18 s with Cargo. bevy in 884 ms against 22.81 s. |
| **Measured where** | By its authors, on Linux with 16 ARM cores, in October, with an earlier version of the compiler. For a Mac, see [below](#on-a-mac-today). |
| **Memory it needs** | About 12 times that of Cargo at its peak, in its authors' own table for a Mac: 2.9 GB for ripgrep, 12.5 GB for nushell, 26.1 GB for bun |
| **Runs on** | macOS on Apple silicon, and Linux. Windows [comes with the next release](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/README.md?plain=1#L49). |
| **Licence** | MIT or Apache 2.0, the same as ours |
| **Started** | October 2026. About 16,600 commits by one account, written with coding agents. |
| **Written in** | Zig, and before that in Rust: see [which Blaze](#which-blaze) |
| **Lists as [*not yet*](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/README.md?plain=1#L45)** | "Every crate", Windows, skipping tests in its releases, and "a stable language" |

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

- **It admits what it cannot do.** `blaze check` [ends with status 2](https://github.com/indexable-inc/blaze/blob/383e7f5fbb64feb04d624d967d9d57f57949ca17/compiler/src/project/commands.zig#L333) when something could not be checked, instead of saying yes or no. Few tools are that honest, and our design depends on it. It is not perfect: until 21 December, `blaze test` could [report as passed a test whose macro had failed](https://github.com/indexable-inc/blaze/issues/3347).
- **It compares itself with rustc.** It runs the tests of popular crates with both compilers, and feeds itself the programs that rustc's own tests expect to be refused.
- **It keeps results by function,** and worktrees share them without a resident process.
- **It repeats a test only if something it can reach has changed.** This is in `main` and [not in the release](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/README.md?plain=1#L48).
- **It does not trust the code it builds.** Scripts, macros and tests run in a sandbox that refuses everything that was not granted.

## Why it does not replace this project

1. **It checks against its own version of the standard library,** and [ignores the version your project pins](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/packages/site-web/guides/toolchain.md?plain=1#L14). Its answer is about a slightly different Rust.
2. **Its authors say to keep testing with rustc.** *"Keep testing with the project's own Rust toolchain in CI."* We agree, and we want that to happen on your machine, by itself, a few seconds after the fast answer.
3. **It accepts programs that rustc rejects.** Its new front end says nothing about [2,278 of the 21,146 errors](https://github.com/indexable-inc/blaze/pull/4799) that rustc reports in its own tests. Its authors publish the count and work on it. In the release, `blaze check` accepts [a number that does not fit its type](https://github.com/indexable-inc/blaze/issues/5366) and [a function used as a value whose signature names a private type](https://github.com/indexable-inc/blaze/issues/5427). Both reports were closed on 24 December, and no release has come since.
4. **It has given wrong results in silence.** [One case](https://github.com/indexable-inc/blaze/issues/906) kept an old closure after an edit; [another](https://github.com/indexable-inc/blaze/issues/5014) kept the old output of a build script on macOS. Both are fixed. Every compiler has had bugs like these, and only a comparison finds them.
5. **It is becoming a language of its own.** The project [has decided](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/design/one-blaze.md?plain=1#L9) that `.bl` files are Blaze and `.rs` files are Rust. It is not built yet. Rust support is there to stay for now, but it is not where the company is heading.
6. **It depends on one person and one company,** both very active and both very young.

Reasons 2, 3 and 4 are what Chispa is for. The others are reasons not to depend on Blaze alone.

## What we can reuse

Licences allow all of this, as long as we keep the notices. The question is what is worth it.

| Piece | In | What it does | What we do with it | For |
|---|---|---|---|---|
| **The program itself** | The release | Checks, builds and tests Rust projects | **Leave** it for now ([D41](decisions.md)). We had an adapter for one release, only to check. [What would bring it back](engines.md#blaze-and-why-chispa-does-not-ask-it). | |
| **Report of script inputs** | `main` | `blaze build --script-inputs` says what each script [was allowed to read, and what it asked Cargo to watch](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/rust/host/README.md?plain=1#L33). It is ["not a claim that the script opened any one file"](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/rust/host/script_inputs.zig#L1). | **Leave** it. We had read it as a list of what scripts read. [Our cache](architecture/sharing.md#what-build-scripts-do) writes that down itself, on Macs with Apple processors. | |
| **Sandbox** | Both | [Two profiles](#what-its-sandbox-allows) for macOS that refuse everything, plus what each program needs | **Copy**, with its notice, when something uses it. It took many attempts to get right. | [WP-103](../DELEGATION.md#wp-103-observed-inputs-on-macos), WP-901 |
| **Library that makes the sandbox bearable** | Both | When a script asks about the folders above its own, [it always gets the same answer](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/rust/host/parents.c#L1), where the sandbox would refuse | **Copy**, together with the profile for scripts | WP-103 |
| **Kinds of read** | The older compiler | Told apart [reading a file, asking about it, listing a directory and finding nothing](https://github.com/indexable-inc/blaze/blob/60bb38789eb1bb0437102a33197b675d6bc971e3/crates/blaze-cli/src/engine_script_reads.rs) | The idea. It is the right model for our own records. | WP-103 |
| **Programs that must be refused** | Both | [Takes rustc's tests](https://github.com/indexable-inc/blaze/blob/383e7f5fbb64feb04d624d967d9d57f57949ca17/compiler/src/ladder/reject.zig#L1) that expect an error, with the recorded answer, and checks that the compiler refuses them too, with the same code on the same line | The method. It measures how permissive an engine is, without running rustc. We do not have it yet. | [WP-011](../DELEGATION.md#wp-011-first-look-at-the-fast-compilers), [WP-104](../DELEGATION.md#wp-104-the-referee) |
| **Tests of real crates, twice** | Both | [Every test that passes with rustc](https://github.com/indexable-inc/blaze/blob/383e7f5fbb64feb04d624d967d9d57f57949ca17/compiler/src/ladder/own_tests.zig#L1) must pass with Blaze | The method | WP-011, WP-206 |
| **Random edits** | Both | [Edits a copy of a package](https://github.com/indexable-inc/blaze/blob/383e7f5fbb64feb04d624d967d9d57f57949ca17/compiler/src/ladder/edits.zig#L1) from a seed, in [twelve ways](https://github.com/indexable-inc/blaze/blob/383e7f5fbb64feb04d624d967d9d57f57949ca17/compiler/src/ladder/edits.zig#L16), and compares with a fresh check by Blaze itself after each one | The method. [Our referee](../crates/chispa-referee/README.md) makes edits too, but not random ones in the text of any project. | WP-104 |
| **Reducer with two judges** | Both | [Cuts a failing program down](https://github.com/indexable-inc/blaze/blob/383e7f5fbb64feb04d624d967d9d57f57949ca17/compiler/src/ladder/reduce.zig#L1) while rustc still accepts it and Blaze still refuses it, or the other way round. Only programs of one file. | The method. Our referee makes the list of steps shorter, and not the program. | WP-104 |
| **Rule for skipping tests** | `main` | A test is skipped if [everything it can reach is unchanged](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/project/passed.zig#L1) and it touches nothing outside the program | The idea, for provisional answers only: [when it is valid](#when-a-test-may-be-skipped) | [WP-211](../DELEGATION.md#wp-211-run-only-the-tests-that-matter) |
| **Mach-O writer** | Both, the links are to `main` | Writes signed macOS programs without a linker | As a reference: [what it knows](#what-its-mach-o-writer-knows) | [WP-403](../DELEGATION.md#wp-403-image-checker) |

Nearly all of these live inside the compiler and are written in Zig, so "the method" means writing it again in Rust, for any engine, with credit. The value is in knowing that it works and what it found.

### What its sandbox allows

Both use the sandbox of macOS, refuse by default, and are part of the release. This is how they are in `main`:

| | [Programs and tests](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/project/confined.zig#L338) | [Build scripts and macros](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/rust/host/worker.c#L98) |
|---|---|---|
| Read | Its package, the libraries of the system, `/dev`, and when a file changed and how large it is, for every file | Its source, its output and the dependencies that it was given. A script that is a program also gets the loader and `/dev/null`. |
| Write | Its package, but not the programs that it runs | Its output |
| Start | [A test](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/project/confined.zig#L611), the programs of its package. Any other program, nothing. | Only [stand-ins of Blaze](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/rust/host/worker.c#L115), if it was given them, and what it has compiled itself |
| Network | No, unless it was [granted](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/project/confined.zig#L468) | No |

So a test that runs `git`, or opens a port, fails there and passes with Cargo. That is no contradiction with rustc, and whoever writes an adapter has to tell the two apart.

### When a test may be skipped

Blaze goes ["by what code could do, never by what a run did"](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/rust/mono/footprint.zig#L5). For each test it takes the content of every function, constant and static that the test can reach. It skips the test if that passed before, and if:

- nothing that it reaches [asks something outside](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/rust/mono/footprint.zig#L31): the clock, random numbers, threads, the network, other programs. A function of the system that it does not know counts as outside, and so does [assembly or C](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/rust/mono/footprint.zig#L377). For files it can keep [the answers](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/rust/mono/footprint.zig#L3), and look whether they still hold;
- the compiler, the system, the processor, the number of cores and the variables `RUST*` and `CARGO_*` [are the same](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/project/passed.zig#L231);
- there are no [backtraces, no number of threads that somebody set, and more than one core](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/project/passed.zig#L157). Otherwise every test runs;
- the tests that share memory with it can be skipped too: they [go together](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/project/passed.zig#L44).

One thing it says that it does not see: a test that depends on an address as a number.

The rule is as good as the list of what a test can reach. Blaze has it because it compiles everything, the standard library too. We [read it in the object files](architecture/sharing.md#only-the-tests-that-reach-what-has-changed) that stock Rust leaves, only for provisional answers and never for the confirmation.

### What its Mach-O writer knows

These are rules that a writer has to keep, so a [checker](architecture/image.md#what-must-stay-true) can look at them:

- **Unwind table.** Blaze's own says ["see `__eh_frame`"](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/codegen/macho_unwind.zig#L1) for every function. The rows are [in order](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/codegen/macho_unwind.zig#L73), at most [511 on a page](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/codegen/macho_unwind.zig#L11), and [each one counts until the next](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/codegen/macho_unwind.zig#L16).
- **Thread-local variables.** Their two sections [must follow each other](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/codegen/macho_layout.zig#L99), because the loader copies them as one.
- **Libraries.** The loader reads the numbers [above 240](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/codegen/macho_layout.zig#L238) as something else, and the kernel refuses [a path that is too long](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/codegen/macho_layout.zig#L235).
- **Pointers.** Those in the data need the loader [even if nothing is imported](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/compiler/src/codegen/macho_layout.zig#L447).

### What we leave

- **The compiler as code.** It is far too large to fork and changes several times a day.
- **The language and its libraries.** Not our subject.
- **Its first version in Rust.** Tempting, because it is in our language, but its authors abandoned it. We may read it. We should not inherit it.

## How we reuse

1. **The program before the code.** A released version with a documented output is the cheapest thing to depend on, and to leave.
2. **The idea before the code.** With a link to where it came from.
3. **Code only if it is small and stable.** It goes in a directory of its own, with the original notice, the commit it came from and a sentence saying why.
4. **Ask first.** Not because the licence requires it, but because the authors may know a better way, or be about to change it.
5. **Give back.** We could offer measurements on Macs that are not theirs, and, if Chispa asks it again one day, each contradiction with rustc that somebody finds.

[WP-012](../DELEGATION.md#wp-012-what-we-reuse-from-blaze-and-others) turns this page into decisions, for Blaze and for the other projects in [the architecture](architecture/README.md#what-already-exists).

## What would change our mind

If Blaze agreed with stock rustc for months, on the code of many people and on their Macs, confirming its answers on your machine would find nothing, and it would be time to do it only in CI. We would be happy to publish the figures that prove it. Nobody else is placed to collect them.
