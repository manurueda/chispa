# The compilers of others

Chispa can ask another compiler first, and stock Rust [confirms what it says](architecture/verdicts.md). This page is about the three that it knows: with which release, what each of them cannot do, what it gains and loses after an edit, and when it is worth it. To add another one, read [Adding an engine](adding-an-engine.md).

**None of them comes with Chispa, and Chispa installs none.** If one is on your machine, `chispa engines` shows it. `chispa test --engine ohm` asks it once, and with `export CHISPA_ENGINE=ohm` it is the first one that every command asks.

## What we have tried

| | Release | What it is asked | Linux on x86-64 | A Mac with an Apple processor |
|---|---|---|---|---|
| [**Ohm**](https://github.com/astral-experiments/ohm) | 1.100.0-18, of 14 December 2026 | Everything | It works | Nobody has tried it |
| [**Forge**](https://github.com/0xtlt/forge) | 0.2.3, of 18 December 2026 | `check` | It works | The same |
| [**rustc with Cranelift**](https://github.com/rust-lang/rustc_codegen_cranelift) | `nightly-2026-12-23` | `build` and `test` | It works in a small workspace. In ripgrep it [cannot tell](#rustc-with-cranelift). | The same |

*It works* means three things. It keeps [all our rules](adding-an-engine.md#the-rules). Stock Rust confirms what it says about the program, both when that is right and when something is wrong in it. And when it is the engine that is wrong, because we have made it so, the verdict says it. We saw that on 24 December 2026, on the machines of GitHub, in a small workspace of our own and in ripgrep 16.0.0. Then we asked them about five more public projects: hexyl, fd, just, zoxide and tokei, as they are and with a type that is wrong. They answered in the five, and stock Rust confirmed every answer. [A job](../.github/workflows/engines.yml) looks again every week on Linux, at these releases and at the newest ones, and on a Mac when a maintainer asks for it. *It is written, and it has not run yet.*

On 25 December we asked them about [twenty popular crates](../experiments/fast-compilers/README.md#the-twenty-crates), from itoa to tokio, on Linux. This is how many of them each one answered through Chispa. For the rest it could not tell, and stock Rust answered:

| | What it was asked | The crate as it is | With a type that is wrong |
|---|---|---|---|
| **Ohm** | `test` | 20. In one of them stock Rust [contradicted it](#ohm). | 20 |
| **Forge** | `check` | 20 | 20 |
| **Cranelift** | `test` | 12 | 20 |

In the end the 120 verdicts were what stock Rust says. [One script](../experiments/fast-compilers/README.md) asks all of it again, with these releases or with others.

And we gave them what [the tests of rustc itself](https://github.com/rust-lang/rust/tree/1.100.1/tests/ui) expect to be refused: some 7,000 programs that each fit in one file and need no nightly. A compiler that accepts one of them is wrong in a way that no test of yours would show. Ohm and Forge refused them all. The nightly with Cranelift accepted nine, and it does so with LLVM too, because a newer Rust accepts them. So on Linux and with these releases, **none of the three accepts what its own Rust refuses.** The same script asks for them with `refused`.

How fast they are is not here. We publish that when [their authors have seen it](../DELEGATION.md#wp-207-adapter-ohm-forge-and-cranelift).

## Which Rust answers

Your project pins a version of Rust, and only stock Rust promises to be that one:

| | Its Rust | If the project pins another one |
|---|---|---|
| **Ohm** | [One release of Rust with changes](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/README.md#L79-L82), here 1.100.0. It accepts what only nightly accepts. | It answers with its own |
| **Forge** | As it comes, [yours if it has a back end for it](https://github.com/0xtlt/forge/blob/f5d90ad3ef52f108c407f0822528f3aba1004685/docs/cli.md#L79-L91), and if not another one, without saying so. Under Chispa, always yours. | It answers with yours |
| **Cranelift** | The nightly that it comes with. The newest one that you have. | It answers with its own |

Every verdict has the version of the engine, and that says which Rust it had. [Not all that it says counts](rfcs/0000-engine-interface.md#when-its-rust-is-not-yours) if that is another one than yours.

## What each one cannot do

What an engine cannot build is never a failure of your program. The answer is *cannot tell*, and stock Rust answers in its place.

### Ohm

- Its authors [ask you](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/SECURITY.md?plain=1#L7-L11) not to use it for anything final, because it can leave something old in what it builds. That is what the confirmation is for.
- It says that it is a Rust in development, and takes what only nightly takes. Some crates look at that. In anyhow 1.0.105 it runs two tests that stock Rust leaves out, and one of them fails, so its *fail* is contradicted. rustix 0.37.23, which older projects still have, takes it for a nightly and uses something that has changed since. Then it does not build, Ohm cannot tell, and each time you wait for it in vain. We found no way to tell Ohm to be a stable Rust: with `RUSTC_BOOTSTRAP=-1` it does not start.
- With `-Zohm-defaults=no` it adds nothing to Rust. If stock Rust contradicts it, asking it once more like that by hand tells its authors where to look.
- It compiles again, every time, a crate whose assembly it does not recognise, although nothing has changed. [Its code](evidence.md#fast-compilers) knows more of them on Intel than on Apple processors. On Linux we have seen it compile nothing again, with `zeroize`, `libm`, `memchr` and `sha2`. On a Mac nobody has looked.

### Forge

- It is only asked to check, because 0.2.3 [can generate wrong code](https://github.com/0xtlt/forge/pull/1746) on Apple processors. When there is a release with that mended, it can do more here. On 25 December 2026 there was none, so on Linux we compiled what its authors had that day, and asked that one by itself to test the twenty crates. Every test went as with stock Rust.
- With a stable Rust, its `check` uses [one thread](https://github.com/0xtlt/forge/blob/f5d90ad3ef52f108c407f0822528f3aba1004685/docs/cli.md?plain=1#L75), like the one of Cargo. What it adds is its store, which keeps what was checked in another worktree. [Ours](architecture/sharing.md) does that too.

### rustc with Cranelift

- A panic ends the program, because the one that rustup has [cannot unwind](../experiments/0004-panics-with-cranelift/README.md). So Chispa asks for a process for each test. One that expects a panic passes like that. One that catches a panic, or looks at a thread that has panicked, fails. With all of them in one process, fewer would pass: by what the sources of 19 public projects ask for, 286 of their 335 packages with tests can pass in our way, and 254 in the other.
- Tests that count on being in the same process can also fail. In ripgrep, those of the crate `ignore` count from 0 to find a directory that nobody uses, and in a process each several find the same one. With a process for each test, some of them fail with the code of LLVM too, so it is not the code of Cranelift. One after another they pass, so there you can ask with `RUST_TEST_THREADS=1 chispa test --engine cranelift`, and wait longer for the tests.
- A failure may only mean one of those, so failures do not count, and stock Rust answers.
- In a crate that has a procedural macro, the tests do not build: they use the library of rustc itself, which does unwind. So with `--workspace`, a workspace that has such a crate is always *cannot tell*. Ask for one package with `-p`.
- It comes with a nightly, and some crates notice, as [with Ohm](#ohm). A project with rustix 0.37.23 does not build.
- Assembly with `sym`, some vector instructions and a few other things are missing. If a program has them, it cannot tell. If they are in a library, whoever gets there crashes, which is a failure and does not count either.

## After an edit

What counts while you work is how long the first answer takes after an edit. There, our own [`quick`](architecture/verdicts.md#engines) is the one to beat. It compiles with stock Rust, leaves alone the crates that cannot see the edit, and does not run again the tests that nothing has touched.

| | It gains | It loses |
|---|---|---|
| **Ohm** | It [leaves alone](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/docs/optimizations.md?plain=1#L7-L20) the crates that cannot see the edit too, and only links them again. In what it does compile, its front end [uses several cores](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/docs/optimizations.md?plain=1#L559). On Linux, and not on a Mac, it brings [a faster linker](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/docs/optimizations.md?plain=1#L428-L437) too. | It runs all the tests again |
| **Forge** | Nothing that we have seen. What it does faster is to generate code, and `check` generates none. With a stable Rust, its `check` has one thread, as that of Cargo. | You check everything twice, in two directories |
| **Cranelift** | Less time to generate code. Without debug information, LLVM is at work during [1 to 6% of the wait](roadmap.md#what-the-gate-says-so-far) after edits in three projects, and 13 to 16% in the largest crate of a fourth. There Cranelift saves 5% of the wait on Linux. | It runs all the tests again, with a process for each. And if one fails, you wait for stock Rust too. |

And this is so for the three:

- **What an engine cannot tell costs twice.** You wait for it, and then for stock Rust. In ripgrep on Linux that is so with Cranelift whenever the program compiles. There it only costs.
- **Each one builds the whole project for itself.** It cannot use what stock Rust or our [shared cache](architecture/sharing.md) has, so the first answer is slow, and it takes as much disk again.
- **Stock Rust does its work all the same,** behind. The engine only decides when you hear something for the first time.

## When one is worth it

**For most people, today, none of them is.** `quick` needs nothing else, repeats less after an edit, and has the Rust of your project. We have timed them on the machines of GitHub, against stock Rust with line tables only, after the edits E1 to E9 of [our workloads](../workloads/README.md) in ripgrep and hexyl, and after four of them in wasm-tools. In the first two the debug information was also `unpacked`, which is not among [the lines that we advise](tuned-stock.md#the-lines). Those machines are not quiet and are not Macs, so that supports no claim, and the figures wait [until their authors have seen them](../DELEGATION.md#wp-207-adapter-ohm-forge-and-cranelift). What follows comes from what each one does. Not all that we timed bears it out, and that waits with the figures:

- **Ohm** is the first one to try, and the only one that we ask to build and to test and that has nearly always answered. It should make most sense where one edit makes many crates compile again, and the tests are short. Your project should pin the Rust that Ohm has, or an older one.
- **Forge** is not worth it after an edit while it only checks. By itself, outside of Chispa, it does more.
- **Cranelift** is for a workspace without procedural macros of its own, whose tests do not catch panics and do not count on sharing a process, and where generating code is a large part of the wait.

To know it for your project, ask the same question with `--engine ohm` and with `--engine quick` after a few edits. Look at when the first answer comes, and with `chispa explain` at whether it was the engine that answered.

## Blaze, and why Chispa does not ask it

[Blaze](https://github.com/indexable-inc/blaze) is a compiler written from scratch, and promises more speed than any other. We had an adapter that asked it to `check`, and took it out on 25 December 2026 ([D41](decisions.md)). It only asked release 0.20261222.2, the one that we had looked at, and there is a new one nearly every day. With that one it answered in 1 of the twenty crates as they are. If you try it by yourself, this is what we saw in that release:

- It does not hear what your project forbids or asks of rustc: `#![deny(…)]`, `#![forbid(…)]`, `#![feature(…)]`, `RUSTFLAGS`. All of that passes. So does some of what rustc always refuses, such as [a number that does not fit its type](https://github.com/indexable-inc/blaze/issues/5366).
- Its standard library is [its own](https://github.com/indexable-inc/blaze/blob/65fedaf815200330052c6a59fbc271792f81c3a1/packages/site-web/guides/toolchain.md), and not that of the Rust that your project pins.
- On Linux it cannot run the script of a dependency that compiles C. Its authors [have mended that](https://github.com/indexable-inc/blaze/issues/4889) since.
- `blaze test` runs no tests of the documentation, and its sandbox refuses the network, `sh` and your home. A test that needs one of them fails there.

It can come back when its authors promise to keep a command line as it is, and it answers in most projects. If you want it before, write a program called `chispa-engine-blaze`: [Adding an engine](adding-an-engine.md) says what it has to do.

## To try one

**These projects install themselves in your home**, next to your own Rust, and to take one out you follow what its authors say. If you do not want that, use a machine that you can throw away, as we do.

In a copy of this repository, [`scripts/engine.sh`](../scripts/engine.sh) brings the release of the table above, of `ohm`, `forge` or `cranelift`. First it compares what it downloads with the checksum that it had when we tried it. Then `chispa engines try` says whether the engine keeps our rules on your machine, and in your project you can ask it:

```sh
sh scripts/engine.sh ohm
chispa engines try ohm
chispa test --engine ohm
```

A newer release may work as well, and nobody has looked at it. The job of every week says so, and [a list](../scripts/engine.sh) in the script is what has to change then.
