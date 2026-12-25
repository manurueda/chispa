# Contributing to Chispa

Chispa is [very young](README.md). That makes this a cheap moment to change its mind, and the most useful contributions right now are projects where it gives a wrong answer, measurements, arguments and small, well-bounded pieces of work.

## Ways to help

| You have | Do this |
|---|---|
| A Rust project | [Try Chispa on it](README.md#try-it) and tell us what went wrong. `chispa explain` and `chispa cache` say why things happened. If it is slow, [here is what to look at and what to send](docs/slow-builds.md). |
| An hour | Read the [presentation](https://manurueda.github.io/chispa/) and open a [design challenge](https://github.com/manurueda/chispa/issues/new/choose) about the part you believe least. |
| A few evenings | Take a work package from [DELEGATION.md](DELEGATION.md). Each one says why it exists, what to deliver and how you know you are done. |
| A day of work, yours or of your agents | [Record how it goes](docs/recording.md), without names or code. When to confirm an answer was chosen with invented sessions, because we have no real ones. |
| A quiet Apple Silicon Mac | Run one of the planned measurements and share the raw numbers, including the ones that contradict us. |

You do not need to be a compiler engineer. Several packages only need shell, Python, statistics or careful reading, and they are labelled that way.

## How a piece of work goes from idea to merged

1. **Claim it.** Comment on the package's issue saying you are taking it. If it has no issue yet, open one with the *Work package* form. One person per package; a claim with no news for 14 days is free again, no hard feelings.
2. **Say your plan in three lines** on the issue: what you will change, how you will prove it works, what you are unsure about. For a package of size L, wait for a maintainer's reply before writing code.
3. **Open a draft pull request early.** Half-finished and visible beats finished and surprising.
4. **Finish the "Done when" list.** It is the definition of done, not a suggestion. If a condition turns out to be wrong, change it in the same pull request and say why.
5. **Tick the boxes** in [CHECKLIST.md](CHECKLIST.md) in the same pull request that completes the task.
6. **Review and merge.** A maintainer reviews, you both fix what is real, and it is squash-merged.

If you have to stop halfway, leave a [handoff note](DELEGATION.md#handing-work-over). Unfinished work with a good note is a contribution; unfinished work in silence is lost.

## What needs an RFC first

Most changes only need a pull request. These need a short design document in [`docs/rfcs/`](docs/rfcs/) before code, because undoing them later is expensive or dangerous:

- what a verdict means, or when it may be called confirmed;
- the interface between Chispa and its engines;
- anything that decides whether an earlier result may be reused;
- the rules that the image checker enforces;
- a trust boundary: who may write what, and which code runs with which permissions;
- the public command line.

Copy [`docs/rfcs/0000-template.md`](docs/rfcs/0000-template.md), open a pull request, and expect at least seven days of discussion. An accepted RFC becomes an entry in [`docs/decisions.md`](docs/decisions.md).

## Rules for claims and numbers

This project lives or dies by honest numbers, so every figure in the repository carries one of these labels:

| Label | Means |
|---|---|
| **measured** | We ran it. The method, machine and raw data are in `experiments/`. |
| **published** | Somebody else ran it. There is a link, and the exact configuration if they gave it. |
| **claimed** | Published by the project it praises, and not confirmed by anybody else that we know of. |
| **code** | Read in the source code or the documentation of a project. Not run. |
| **modelled** | Arithmetic on stated assumptions. |
| **estimated** | A judgement with a range and a reason. |
| **target** | What we want. Not evidence of anything. |

A timing that did not follow the protocol below is none of these. We call it an **indication**, say how it was taken, and prove nothing with it.

If something that we said turns out to be wrong, do not only take it out. [Write it down](docs/evidence.md#what-we-have-got-wrong-since-then), with why we believed it.

A pull request that claims to make something faster needs measurements that follow the [benchmark protocol](docs/benchmark-protocol.md), against a *tuned* stock setup. Beating an untuned baseline does not count.

## Code

You need Git and rustup, which installs the version of Rust in [`rust-toolchain.toml`](rust-toolchain.toml) by itself. On a Mac you also need the Command Line Tools: `xcode-select --install`. Without an Apple processor, the tests of `chispa-ld` need clang and `rustup target add aarch64-apple-darwin`.

```sh
cargo build
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
```

Most tests are quick. Those that start Cargo and rustc on small projects of their own take longer and keep the machine busy. To work on one crate, `cargo test -p chispa-store`. To leave room for other things, add `-j 4`. The tests work in temporary directories, so they do not touch the Chispa that you use. Some need a Mac, or one with an Apple processor, and say so elsewhere. A few take minutes or mount disk images, so they only run with `cargo test -- --ignored`, on a Mac.

If you have not seen the code yet, [follow one edit through it](docs/architecture/tour.md) first: a quarter of an hour. [The architecture](docs/architecture/README.md) has a table with what each crate does, and the first lines of each crate say how it works. If you change the shared cache, read *For whoever changes it* in [its documentation](crates/chispa-cache/src/lib.rs), and run [the referee](crates/chispa-referee/README.md) against your version.

- The four commands above pass before review. The same checks run on every pull request, on Linux.
- What only a Mac can say is tried [before each version](docs/releasing.md#what-only-a-mac-can-say), on the Mac of whoever makes it. If you have one and your change is large, or Linux cannot try it, run `scripts/check_mac.sh` and say in the pull request what it said. If you have none, say so there: a maintainer can ask [a Mac of GitHub](.github/workflows/mac.yml), which can take long to come.
- The links in the comments lead somewhere. Every pull request is checked with `RUSTDOCFLAGS="-D warnings -A rustdoc::private-intra-doc-links" cargo doc --no-deps --document-private-items`.
- Every `unsafe` block has a `// SAFETY:` comment that a reviewer can check.
- What people ask all the time costs what [this table](crates/chispa/tests/costs.md) says: programs that start, files that are opened, bytes that are read. A test counts it again on the Linux of GitHub. If you make a number larger or smaller it fails, says where that comes from and prints the new table. On your own Linux, with `strace`, `cargo test -p chispa --test costs` prints the table and compares nothing. Put the one of GitHub in the file, and if something costs more, say in the pull request what people get for it.
- Chispa never breaks a build. If anything of ours fails, plain Cargo runs.
- An integrity error (a wrong hash, a truncated file, a missing input) always means doing the work again, never "probably fine".
- Whoever writes a reader of something that comes from outside also gives it damaged files, with [`chispa-vandal`](crates/chispa-vandal/src/lib.rs). `CHISPA_VANDAL=200000 cargo test damaged` tries a hundred times more of them than usual.
- New dependencies need a sentence in the pull request saying why the standard library is not enough.
- Our lists of what rustc, Cargo and Clippy do are true for the versions that somebody has looked at. [When a new Rust comes out](docs/new-rust.md), somebody has to look again. If you write a new list, [the script for that](scripts/new_rust.py) has to know it.
- Prefer improving another project over carrying a private patch. See [upstream first](GOVERNANCE.md#upstream-first).
- Code copied from another project goes in its own directory, with its notice, the commit it came from and the reason. See [how we reuse](docs/blaze.md#how-we-reuse).

## Documentation

- One place per fact. Link to it instead of repeating it.
- Say what is true now, and mark what is planned as planned.
- If somebody who uses Chispa can notice your change, say it in the [changelog](CHANGELOG.md#how-we-write-this).
- Run `python3 scripts/check_docs.py` before pushing. It takes under a second and checks links, task numbers and dependencies between packages. The same check runs on every pull request.

## Work done with AI assistants

Welcome, with three conditions. You have read and understood every line you submit. You say in the pull request that an assistant was used and what you verified yourself. And you do not open issues or reviews generated in bulk. Each package in `DELEGATION.md` is written so that it can be handed to a person or to a coding agent without extra context.

### When you write to another project

Many of our tasks end with a question, a report or a change for somebody else. **A person writes it, in their own words.** An assistant can search, measure and check, and leave notes of facts with their links. What it wrote is not what you send, not even corrected: ["no amount of editing"](https://github.com/rust-lang/rust-forge/blob/50b29488a939cf37441a23be05d1ae74ab51395a/src/policies/llm-usage.md#the-meaning-of-originally-created-by-an-llm) changes that, says Rust. Not everybody is so strict. We do the same with all of them, so that nobody has to think about which one it is.

Each one asks for something more. This is how it was on 24 December 2026, so read the rules of yours again before you send anything:

| Project | Code written with an assistant | And besides |
|---|---|---|
| [Rust, Cargo, Clippy, rustfmt](https://github.com/rust-lang/rust-forge/blob/50b29488a939cf37441a23be05d1ae74ab51395a/src/policies/llm-usage.md) | Only if a reviewer has agreed to it before, with many tests, and in nothing critical. The query system counts as critical. | Say that you used one. Documentation and the messages of the compiler are never an assistant's. A fault that it finds is welcome once you have checked it yourself. |
| [rust-analyzer](https://github.com/rust-lang/rust-analyzer/blob/ccf1f4271bd2c72c4e70e963361b5c093e00cbbf/AI_POLICY.md) | Only if somebody of the team has agreed to review it | Say it, also if it only searched. Whatever changes how it understands Rust cites the code of rustc. |
| [LLVM and its linker](https://github.com/llvm/llvm-project/blob/dfb8bcb18e2a417b6847b278f593d12bf0b0819c/llvm/docs/AIToolPolicy.md) | Yes, if you have reviewed it | Say it. Nothing for what is labelled `good first issue`. |
| [Cranelift](https://github.com/bytecodealliance/governance/blob/2f2030ce081b1193ed13a10132020cf9697b4ebc/AI_TOOL_POLICY.md) | Yes, if you have reviewed it | No assistant is an author of a commit, not even together with you. Nothing for `good first issue`. |
| [Wild](https://github.com/wild-linker/wild/blob/7481fb03ad2b580ef04fe8ae261018a8f324ee85/CONTRIBUTING.md#llm--ai-use-policy) | Yes, if you understand it | Begin with one pull request, and a small one. |
| [sccache](https://github.com/mozilla/sccache/blob/cb39ffe5a6b6194145ddad7794843e9ce7685f08/AGENTS.md) | Yes, with tests | A short description. |
| [nextest](https://github.com/nextest-rs/nextest/blob/8b3952d96a137ae1530ffdd1e8645fcec000475b/site/src/docs/contributing.md#llm-and-ai-policy) | Yes, if it is better than without one | What an assistant found out about a fault can go in a part that is folded. |
| [Bevy](https://github.com/bevyengine/bevy-website/blob/55d698a34d6f325885f5998667b3402d93acd55f/content/learn/contribute/policies/ai.md) | With care | Say it. No documentation, no pictures, and no assistant as an author of a commit. |
| [Homebrew](https://github.com/Homebrew/brew/blob/95c8bd7561aa889b08b6d452efd730954ec22bc8/CONTRIBUTING.md#artificial-intelligencelarge-language-model-aillm-usage) | Yes, one pull request at a time | Say it, and with which model. |
| [Ohm](https://github.com/astral-sh/.github/blob/67d94f575ef4ac347b77724a219b3d4b6c4a982c/AI_POLICY.md) | Yes, if you understand it | [Talk first](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/CONTRIBUTING.md) if it changes how Ohm behaves. |
| [mbx](https://github.com/jdx/mr-boxington/blob/ba500a23d7d816249c26d455647bab9ccf342315/CONTRIBUTING.md) | Yes | Say it. A report is only for what happened to you while you used it. What somebody finds by reading the code is closed. |
| Blaze | It does not say | [Say when an assistant sorted a problem](https://github.com/indexable-inc/blaze/blob/da19a7ea81bb2bb33c3083ef083de531dea1a336/.github/CONTRIBUTING.md#review-and-issues), and tell what you reproduced apart from what you only read. |
| rustd | [Yes](https://github.com/DioxusLabs/rustd/blob/ebcd234a02f769e380875b8b80e18164bba1b353/docs/contributing.md#ai-use), if you understand it and ran its tests | Say what you ran and what you did not. |
| kache, Forge, TPDE, mold, and the part of Cranelift that is in rustc | We found no rule | Forge wants [its author's agreement](https://github.com/0xtlt/forge/blob/f1f01fa1be793941d5d5b0ef464257a4d76b0422/.github/pull_request_template.md) first, unless it is very small. |

## Licence of your contributions

Chispa is dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), like Rust itself. Unless you say otherwise, any contribution you intentionally submit for inclusion, as defined in the Apache-2.0 licence, is dual-licensed the same way, with no extra terms. There is no contributor agreement to sign.

Do not copy code from GPL projects such as GCC or gccrs. Reading them to understand an idea is fine; say so in the pull request.

## Getting help

Ask in [Discussions](https://github.com/manurueda/chispa/discussions), or on the issue you are working on. A question that took you more than half an hour is a bug in our documentation, so please ask it in public.
