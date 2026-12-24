# Changelog

What changes for you when you install another version of Chispa, the newest first. Before you go back to an older one, read [how](README.md#going-back-to-an-older-version).

**Nothing has been released yet.** The first section is what 0.1.0 will say.

## 0.1.0, not released yet

The first one. It is for Macs with an Apple processor, and with [these versions of Rust](docs/supported.md) it does all that it can. We have tried it on one large project, and nobody else has tried it.

### Before you install it

- **Rust 1.99.0 to 1.100.1 can compile correct code wrongly** when it optimises, with Chispa and without it. [One line in Cargo's configuration](docs/supported.md#versions-of-rust) helps, and `chispa doctor` tells you whether you need it.
- What it keeps on your disk can change with the next version. An older one [leaves alone](README.md#going-back-to-an-older-version) what a newer one has written.
- It has mistakes that we know: [in the command](docs/rfcs/0000-command-line.md#what-is-wrong-today) and [in the cache](docs/architecture/sharing.md#where-it-could-still-be-wrong).

### New

- **`chispa test` instead of `cargo test`,** with the same arguments. What it says first is *provisional*. Stock Rust confirms it behind, in a copy of your files, and if it was wrong the next command tells you.
- **`chispa wait` says when it is confirmed.** With `chispa guard install`, `git commit` waits for that too.
- **A new worktree does not compile what another one has compiled,** and the first edit there starts from what rustc remembers in another one. With `RUSTC_WRAPPER=chispa`, that is so for plain `cargo` too.
- **Tests that nothing has touched do not run again** for a provisional answer.
- **Several builds at once take turns** for the cores and the memory of the Mac.
- **For coding agents,** `--json` says in JSON what there is to tell, and `chispa ahead` has the answer ready before the question.
- **Other compilers can answer first:** Ohm, Forge, rustc with Cranelift, or any program called `chispa-engine-NAME`. The first three have an adapter that nobody has run with the real compiler.
- **`chispa review` is for a branch that is not yours.** From then on, what you build in that worktree is not shared with the others.
- **The shared cache is checked at random.** Behind a confirmation, one in a hundred results is compiled again and compared. If one was wrong, your next command says so, and nothing that depended on it counts any more.
- **It keeps itself up to date.** Once a day it asks GitHub whether there is a newer version, and takes only one that the author has signed. The next command says so. `chispa update` does it now, `CHISPA_UPDATE=off` turns it off, and one that you have built never asks.
- **`chispa doctor`, `explain`, `engines` and `cache` say what happens and why.**

## How we write this

Whoever changes something that you can notice adds a line to the first section, in the same pull request. It says what you will see, and not how it is done. A version has only the parts that it needs, in this order:

| Part | What is in it |
|---|---|
| Wrong before | Each wrong answer that somebody may have got: with which versions, how to know whether you did, and what it can have left on your disk |
| Before you install it | What you have to do, and what a program that reads our JSON has to know |
| New | What you can do now |
| Different | What does something else than before |
| Mended | The rest of what did not work |
