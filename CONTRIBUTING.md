# Contributing to Chispa

Chispa is [very young](README.md). That makes this a cheap moment to change its mind, and the most useful contributions right now are projects where it gives a wrong answer, measurements, arguments and small, well-bounded pieces of work.

## Three ways to help

| You have | Do this |
|---|---|
| A Rust project | [Try Chispa on it](README.md#try-it) and tell us what went wrong. `chispa explain` and `chispa cache` say why things happened. |
| An hour | Read the [presentation](https://manurueda.github.io/chispa/) and open a [design challenge](https://github.com/manurueda/chispa/issues/new/choose) about the part you believe least. |
| A few evenings | Take a work package from [DELEGATION.md](DELEGATION.md). Each one says why it exists, what to deliver and how you know you are done. |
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

A pull request that claims to make something faster needs measurements that follow the [benchmark protocol](docs/benchmark-protocol.md), against a *tuned* stock setup. Beating an untuned baseline does not count.

## Code

You need Git and rustup, which installs the version of Rust in [`rust-toolchain.toml`](rust-toolchain.toml) by itself. On a Mac you also need the Command Line Tools: `xcode-select --install`.

```sh
cargo build
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
```

Most tests are quick. Those that start Cargo and rustc on small projects of their own take longer and keep the machine busy. To work on one crate, `cargo test -p chispa-store`. To leave room for other things, add `-j 4`. The tests work in temporary directories, so they do not touch the Chispa that you use. Some need a Mac, or one with an Apple processor, and say so elsewhere. A few take minutes or mount disk images, so they only run with `cargo test -- --ignored`, on a Mac.

[The architecture](docs/architecture/README.md) has a table with what each crate does, and the first lines of each crate say how it works. If you change the shared cache, read *For whoever changes it* in [its documentation](crates/chispa-cache/src/lib.rs), and run [the referee](crates/chispa-referee/README.md) against your version.

- The four commands above pass before review. The same checks run on every pull request.
- The links in the comments lead somewhere. Every pull request is checked with `RUSTDOCFLAGS="-D warnings -A rustdoc::private-intra-doc-links" cargo doc --no-deps --document-private-items`.
- Every `unsafe` block has a `// SAFETY:` comment that a reviewer can check.
- Chispa never breaks a build. If anything of ours fails, plain Cargo runs.
- An integrity error (a wrong hash, a truncated file, a missing input) always means doing the work again, never "probably fine".
- Whoever writes a reader of something that comes from outside also gives it damaged files, with [`chispa-vandal`](crates/chispa-vandal/src/lib.rs). `CHISPA_VANDAL=200000 cargo test damaged` tries a hundred times more of them than usual.
- New dependencies need a sentence in the pull request saying why the standard library is not enough.
- Prefer improving another project over carrying a private patch. See [upstream first](GOVERNANCE.md#upstream-first).
- Code copied from another project goes in its own directory, with its notice, the commit it came from and the reason. See [how we reuse](docs/blaze.md#how-we-reuse).

## Documentation

- One place per fact. Link to it instead of repeating it.
- Say what is true now, and mark what is planned as planned.
- If somebody who uses Chispa can notice your change, say it in the [changelog](CHANGELOG.md#how-we-write-this).
- Run `python3 scripts/check_docs.py` before pushing. It takes under a second and checks links, task numbers and dependencies between packages. The same check runs on every pull request.

## Work done with AI assistants

Welcome, with three conditions. You have read and understood every line you submit. You say in the pull request that an assistant was used and what you verified yourself. And you do not open issues or reviews generated in bulk. Each package in `DELEGATION.md` is written so that it can be handed to a person or to a coding agent without extra context.

## Licence of your contributions

Chispa is dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), like Rust itself. Unless you say otherwise, any contribution you intentionally submit for inclusion, as defined in the Apache-2.0 licence, is dual-licensed the same way, with no extra terms. There is no contributor agreement to sign.

Do not copy code from GPL projects such as GCC or gccrs. Reading them to understand an idea is fine; say so in the pull request.

## Getting help

Ask in [Discussions](https://github.com/manurueda/chispa/discussions), or on the issue you are working on. A question that took you more than half an hour is a bug in our documentation, so please ask it in public.
