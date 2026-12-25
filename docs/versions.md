# What a version promises

What you can count on from one version of Chispa to the next, while the first number is 0. What is new in each one is in the [changelog](../CHANGELOG.md). Which versions of Rust it knows is [another question](supported.md).

## The number

In `0.2.5`:

- **The last one** goes up when nothing that you have has to change. Something is mended, or there is something more.
- **The one in the middle** goes up when something in [the first column](#what-stays-as-it-is) is not kept. The changelog says what to do, under *Before you install it*.
- **The first one** stays at 0. Nobody has decided what 1 would promise.

**The number does not keep a change away from you.** A program that its author has signed [takes every newer version](rfcs/0000-updates.md), whichever number goes up. So nothing goes away from one day to the next: one version says it in its changelog and a later one does it, as with [an old version of Rust](supported.md#when-we-leave-an-old-version). To stay with the one that you have, set `CHISPA_UPDATE=off`.

## What stays as it is

| | Goes on meaning the same | Can change with any version |
|---|---|---|
| **The command line** | Commands, options, variables and [how each command ends](rfcs/0000-command-line.md#the-commands) | There can be more of them. The words for people: a program should ask for `--json`. |
| **JSON** | What is there, as long as `schema` has the same number. If it has another one, do not guess. | There can be [more fields, and more words for a verdict](rfcs/0000-what-a-verdict-is.md#what-programs-read) |
| **[Engines](adding-an-engine.md)** | How one is called, and the five lines that it can print | There can be more fields. It has [no number](rfcs/0000-engine-interface.md#when-it-is-not-an-answer), and what one side does not know never becomes *passed*. |
| **What we remember**: verdicts, trust, what waits to be confirmed | A newer version reads what an older one has written. [The rules](rfcs/0000-command-line.md#migration-and-exit) are for whoever changes it. | A version that looks at something more, such as another variable, asks about every source once more. And `quick` has the number of Chispa in its own, so it [earns its trust](rfcs/0000-what-a-verdict-is.md#trust) again with each one. |
| **What is compiled**, in the cache and in target directories | Nothing. It can always be made again. | A version may not find what another one has left, and then the next build takes longer |
| **Our crates** | Nothing. They are only for us, and not on crates.io. | |

An older version leaves alone what a newer one has written. If it cannot do without that, it says so and becomes plain Cargo. To go back to one, [follow these steps](#going-back-to-an-older-version).

## Going back to an older version

Nothing has been released yet, so an older version is an older commit. This is also the way to a newer one. First, `chispa guard remove` in each repository where you installed the guard. Then, in your copy of this one:

```sh
git checkout COMMIT
cargo install --path crates/chispa --locked
```

Afterwards, `chispa guard install` where you want it again. If you have a release, set `CHISPA_UPDATE=off`, and instead of those two [install it](../README.md#try-it) from `releases/download/v0.1.0`, with the number that you want. Without that variable you have the newest one again a day later.

You do not have to stop anything first. Whatever was working behind finishes or gives up, and nothing is confirmed by halves.

If the older one says that a file is from another version, delete what the newer one has confirmed. Every engine loses the trust that it had earned.

```sh
rm -rf ~/Library/"Application Support"/chispa
```

If the [changelog](../CHANGELOG.md) says that the newer one gave wrong answers, delete that and also what it has compiled. Then run `cargo clean` in your projects.

```sh
rm -rf ~/Library/Caches/chispa
```

If `rm` says that a directory is not empty, whoever was working behind wrote something there at that moment: type it once more. Nothing of yours is in either of them. [On Linux](architecture/README.md#where-things-live) they have other names.

## Two versions at the same time

This happens in every update: whoever was at work goes on as the old one, and what starts is the new one. They never talk. One finds the files and the locks of the other, or starts it with some words and variables. None of that is for anybody else, so it can change with any version, with one rule: **what one does not understand, it leaves alone, and it never guesses.**

- An answer may be asked for again, or come from plain Cargo. It is not wrong for that, and no engine is to blame. [What happens in each case](rfcs/0000-command-line.md#how-it-fails) has [its tests](../crates/chispa/tests/versions.rs), which play the other version, because there is only one yet.
- Whoever asks for [a turn](architecture/sharing.md#threads) may not see that somebody else has one. Then more things run at once than should, until they end.

The exception are the small programs that take the place of build scripts in your target directories. They stay there for months, so what they say to Chispa never changes.

## Where the numbers are

Whoever changes one of these raises its number in the same pull request:

| What | Its number |
|---|---|
| The JSON of a verdict | `SCHEMA` in [`message.rs`](../crates/chispa-verdict/src/message.rs). The other commands have theirs, and all of them are 1. |
| The book with the verdicts | `SCHEMA` in [`book.rs`](../crates/chispa-verdict/src/book.rs). It is 2, and [what the first one wrote](../crates/chispa-verdict/src/first-book.txt) is not read, because nobody but us has had it: everybody asks again. From the first release on, a test has to read what that one wrote. |
| What has a name in the cache, or what is stored under it | `SCHEMA` in [`key.rs`](../crates/chispa-cache/src/key.rs) |
| How the store is laid out | `FORMAT` in [`chispa-store`](../crates/chispa-store/src/lib.rs) |
| What is next to a program that is linked in two parts, and the part that several share | `FORMAT` in [`record.rs`](../crates/chispa-link/src/record.rs), and in [`part.rs`](../crates/chispa-link/src/part.rs) |
| What `quick` leaves in target directories | In the names of the files: `plans-7`, `unit-3.chispa`, `recipe-2.chispa` |

The files where every line is a fact have none. There, something new gets [a new word](rfcs/0000-command-line.md#migration-and-exit).
