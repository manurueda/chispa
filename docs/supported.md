# What is supported

**Supported** means that we count on knowing how it works. So a wrong answer with it is our mistake, and [this is what we do then](architecture/correctness.md#when-something-is-wrong).

With anything else Chispa does without what depends on that, and `chispa doctor` says so. It is never an error, and we never take for granted that a new version works like the one before. Your answers take longer, and they are as right: the last word is always of the Rust that your project uses.

## Versions of Rust

| | From | To | What we count on | With any other |
|---|---|---|---|---|
| `rustc` | 1.78 | 1.100 | Which options and variables change what it makes, and what Clippy reads | Every worktree [compiles everything](rfcs/0000-shared-cache.md#who-gets-what) |
| `cargo` | 1.100 | 1.100 | Where it leaves what it builds, and when it builds it again | [`quick`](rfcs/0000-engine-interface.md#when-quick-does-without-cargo) starts it for every answer |
| `rustup` | Any | 1.29 | Where it looks for who chose your Rust | [Every command asks it](rfcs/0000-command-line.md#which-rust-is-yours) |

**How we know.** Somebody has compared what we count on with the sources of Rust 1.78, 1.96 and 1.100. For every change all our tests run with the last of them, and those of the cache also with 1.78, 1.93 and 1.96, on Linux and on a Mac. Nobody has tried the ones in between one by one. [What an older one lacks](architecture/sharing.md#with-older-versions-of-rust) has a table of its own.

**Two faults of Rust itself.** Some versions compile some correct code wrongly when they optimise, and then the last word can be wrong too. `chispa doctor` says so if yours is one of them.

- **Do not use 1.94.0 to 1.96.0.** [Nothing helps there](https://github.com/rust-lang/rust/issues/158206).
- **From 1.99.0 to 1.100.1, leave out one step of LLVM.** The fault is in `opt-level` 2 and 3, and [it is not mended yet](https://github.com/rust-lang/rust/issues/165528). Until then, put this in `.cargo/config.toml`. We compile Chispa with it, and the cache knows it:

```toml
[build]
rustflags = ["-Cllvm-args=-enable-dfa-jump-thread=false"]
```

## Machines

| | Is it supported? | What is different |
|---|---|---|
| A Mac with an Apple processor | Yes. It is what this is for. | |
| Linux on x86-64 | Our tests run there for every change. Nobody that we know uses it. | We cannot watch what a compiler opens, and we do not know the linker, so [less is shared](rfcs/0000-shared-cache.md#who-gets-what) |
| A Mac with an Intel processor | No. Nobody has tried. | We cannot watch there either |
| Windows | No. It does not compile there. | |

**macOS and Xcode** have no numbers here, because nothing in the code goes by them. Our tests run with those that GitHub has in `macos-latest`, and we work with macOS 27. [What an answer is about](rfcs/0000-what-a-verdict-is.md#what-a-verdict-is-about) includes the system, the SDK and the linker, so after an update everything is answered again. `chispa doctor` warns if the C compiler or the SDK is not from Apple.

## When we leave an old version

An old version costs us tests, and exceptions in the code. That it is old is no reason to leave it. A reason is that we would have to guess how it works, or that keeping it takes something from everybody else.

1. One version of Chispa says it in its [changelog](../CHANGELOG.md), under *Before you install it*. The next one does it.
2. The first number of the table goes up, here and in [the code](../crates/chispa-cache/src/toolchain.rs), and [our tests](../.github/workflows/rust.yml) run with that one.
3. Whoever still has the old one goes on, without what was shared. Nobody has to change their Rust because of us.

## When there is a new one

That is every six weeks. Until somebody has looked at it, it is one that we do not know, and that somebody can be you. For `rustc` there is [a list of what to look at](../crates/chispa-cache/src/lib.rs), and for Cargo there is [every reason to build](../crates/chispa-engine/src/quick/reason.rs). Then the second number goes up, here and in the code. [A test](../crates/chispa/tests/supported.rs) compares both.
