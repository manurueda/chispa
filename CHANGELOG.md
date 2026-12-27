# Changelog

What changes for you when you install another version of Chispa, the newest first. Before you go back to an older one, read [how](docs/versions.md#going-back-to-an-older-version).

**Nothing has been released yet.** The first section is what 0.1.0 will say.

## 0.1.0, not released yet

The first one. It is for Macs with an Apple processor, and with [these versions of Rust](docs/supported.md) it does all that it can. We have tried it with two large projects of ours on a Mac, and with [eight of others](experiments/0017-projects-nobody-had-tried/README.md) on Linux. Nobody else has tried it.

### Before you install it

- **Rust can compile correct code wrongly from 1.99.0 on** when it optimises, with Chispa and without it. [One line in Cargo's configuration](docs/supported.md#versions-of-rust) helps, and `chispa doctor` tells you whether you need it.
- What it keeps on your disk can change with the next version. An older one [leaves alone](docs/versions.md#going-back-to-an-older-version) what a newer one has written.
- It has mistakes that we know: [in the command](docs/rfcs/0000-command-line.md#what-is-wrong-today) and [in the cache](docs/architecture/sharing.md#where-it-could-still-be-wrong).

### New

- **`chispa test` instead of `cargo test`,** with the same arguments. What it says first is *provisional*. Stock Rust confirms it behind, in a copy of your files, and if it was wrong the next command tells you.
- **`chispa wait` says when it is confirmed.** With `chispa guard install`, `git commit` waits for that too.
- **A new worktree does not compile what another one has compiled,** and the first edit there starts from what rustc remembers in another one. With `RUSTC_WRAPPER=chispa`, that is so for plain `cargo` too. It does not matter whether you did it in a terminal, however wide it is, or an agent that has none. Only a crate with warnings is compiled again for another width, because rustc draws them for yours. On Linux, programs, tests and build scripts are shared too if the GCC of your distribution links them, but not above a crate of yours that can use a macro.
- **An edit in C is never lost if you build only a part first.** With Rust 1.90 to 1.101, `cargo build -p` for a library below and then `cargo build` can leave a program as it was before the edit. With the shared cache it does not. Cargo itself [mends it in 1.102](https://github.com/rust-lang/cargo/pull/17732).
- **Your editor and other tools can use the shared cache too,** such as rust-analyzer, nextest and cargo-llvm-cov, with `RUSTC_WRAPPER=chispa`. [This is what each one gets](docs/supported.md#tools-that-call-cargo).
- **Rust can also come from Homebrew,** with `brew install rustup` or `brew install rust`. If nothing can be shared because of how Rust is installed, as with the `rustc` of nixpkgs, `chispa doctor` says so.
- **An update of what your compiler loads is like another compiler.** That is the LLVM of Homebrew or of your distribution, and on Linux also the library of C. Nothing from before counts after it, neither for `chispa test` nor in the shared cache. If you have built Chispa on Linux before, that happens once with this version too.
- **After an edit, a linker of our own links your programs** for the provisional answer, on a Mac with an Apple processor. It only writes the part that changes. Apple's links the rest, and whole programs if ours does not know something in them. What stock Rust confirms is linked by Apple's, as always. `CHISPA_LINKER=apple` [turns ours off](docs/rfcs/0000-shared-cache.md#linking-without-the-compiler).
- **You wait less while macOS looks through new programs.** It does so before the first launch of each one, for some 80 to 150 ms, and longer if it is large. Chispa has it look as soon as a program with tests is there, also behind plain `cargo test` with `RUSTC_WRAPPER=chispa`. In one small project an edit in its library then took [a third less](experiments/0022-the-first-launch/README.md#after-an-edit) (*an indication*). Nothing is looked at less than before.
- **On a Mac, an edit costs the compiler less.** It gives another name to each piece of code that is as it was, and for macOS a copy that shares all its blocks is faster. So Chispa gives it copies, also behind plain `cargo` with `RUSTC_WRAPPER=chispa`. In the middle of 27 edits [that saves](experiments/0026-copies-instead-of-names/#an-edit) 24% of the processor time and 13% of the wait (*indications*). Tools such as `du` count such a copy whole, though it takes hardly any room.
- **Another filter does not start Cargo again.** After `chispa test parser::`, `chispa test lexer::` goes straight to the tests, also after an edit.
- **A new module does not start Cargo either,** such as `src/parser/lexer.rs`: the provisional answer goes straight to the compiler.
- **Tests that nothing has touched do not run again** for a provisional answer. If you edit a function, in a program that takes longer than a second only the tests that can get to it run, if it does not take too long to find out which ones.
- **A variable that is another one in each worktree does not have all the C code compiled again,** if neither the build script nor Apple's tools have its name inside.
- **Several builds at once take turns** for the cores and the memory of the Mac.
- **For coding agents,** `--json` says in JSON what there is to tell, and `chispa ahead` has the answer ready before the question.
- **Other compilers can answer first:** Ohm, Forge, rustc with Cranelift, or any program called `chispa-engine-NAME`. We have run the first three, each in one release: [what works and what does not](docs/engines.md).
- **`chispa clean` lists what Cargo has left behind:** target directories whose worktree is gone, or where nothing has been compiled for a week. With `--yes` it deletes what Cargo can make again, and nothing else. Chispa never does that by itself.
- **`chispa review` is for a branch that is not yours.** From then on, what you build in that worktree is not shared with the others.
- **The shared cache does not fill the disk.** It takes 30 GB at most, or what `CHISPA_CACHE_LIMIT` says, and never more than what it leaves free. On a Mac, what one of your worktrees has too takes no room, so it does not count. `chispa cache` says how much would really come back.
- **The shared cache is checked at random.** Behind a confirmation, one in a hundred results is compiled again and compared. If one was wrong, your next command says so, and nothing that depended on it counts any more.
- **It keeps itself up to date.** Once a day it asks GitHub whether there is a newer version, and takes only one that the author has signed. The next `chispa test` says so. `chispa update` does it now. `CHISPA_UPDATE=off` turns it off, and so does `CI`, which servers set. One that you have built never asks.
- **You can delete the target directory while something compiles.** With plain Cargo, every edit after that can fail with `cached cgu … should have an object file, but doesn't`, until you delete it again. With the shared cache, that crate is compiled from nothing and you see no error.
- **What nobody needs any more goes by itself,** once an hour while you work, also if you only use the cache with Cargo.
- **`chispa doctor`, `explain`, `engines` and `cache` say what happens and why.**
- **`chispa cache --no-names` is for whoever wants to tell us that something is slow:** figures, versions and reasons, without what your crates, files, variables and machines are called.
- **You can record how a session goes,** to help us choose when to confirm. If `CHISPA_RECORD` is the name of a file, [these times and numbers](docs/recording.md) are written there, with no names and no code. Nothing sends them anywhere.

## How we write this

Whoever changes something that you can notice adds a line to the first section, in the same pull request. It says what you will see, and not how it is done. A version has only the parts that it needs, in this order:

| Part | What is in it |
|---|---|
| Wrong before | Each wrong answer that somebody may have got: with which versions, how to know whether you did, and what it can have left on your disk |
| Before you install it | What you have to do, and what a program that reads our JSON has to know |
| New | What you can do now |
| Different | What does something else than before |
| Mended | The rest of what did not work |
