# Stock Rust, with better settings

A few lines for `Cargo.toml` that make `cargo test` faster after an edit, what each one takes away, and how to undo them. You do not need Chispa for this. It is also [what Chispa has to beat](benchmark-protocol.md#what-counts-as-the-baseline): being faster than a Rust that nobody has set up proves little.

**Our figures are [indications](../CONTRIBUTING.md#rules-for-claims-and-numbers), and those of the tables are from Linux.** They are from 24 December 2026, with Rust 1.100.1, in public projects, on machines of GitHub with four cores. [How we measured](#how-we-measured). **[On a Mac](#on-a-mac) they give much less after an edit,** and as much in the first build.

## The lines

At the end of the `Cargo.toml` of your workspace. If it has these tables already, add only the lines below them:

```toml
[profile.dev]
debug = "line-tables-only"

[profile.dev.package."*"]
debug = false
```

- **The tests have them too.** What nobody has changed for the profile `test`, Cargo takes from `dev`.
- **To have them in all your projects and in nobody's repository,** put them in `~/.cargo/config.toml`. What is there wins over every `Cargo.toml`.
- **The first build after it compiles everything again.** From then on, only what you edit, as always.

To try them before you write anything, make an edit, and give them to Cargo only this time:

```sh
cargo test --no-run --config 'profile.dev.debug="line-tables-only"' --config 'profile.dev.package."*".debug=false'
```

## What each one gives

Against what Cargo does if nothing is set, in three projects of 9, 14 and 1 crates of their own. Each range goes from the project and the kind of edit where it gave least to the one where it gave most:

| | Waiting after an edit | Processor time after an edit | First build, waiting | Room in `target` |
|---|---|---|---|---|
| **Both lines, as above** | **1 to 35% less** | **14 to 32% less** | 14 to 24% less | 45 to 57% less |
| Only `debug = "line-tables-only"` | 4 to 31% less | 14 to 29% less | 10 to 20% less | 33 to 49% less |
| `debug = false` for everything | 9 to 38% less | 18 to 37% less | 17 to 29% less | 50 to 65% less |

- **The larger the project, the more it gave.** In the largest one the lines took the wait from 12.2 to 8.0 seconds. In the one where it gave least, only the processor worked less.
- **Memory too, in the larger ones.** The largest process, with all that it does after an edit, took 57% less in one, 23% less in another, and the same in the smallest. That counts if several agents build at once.
- **The second line is mostly for the disk.** After an edit it changes little. Leave it out if you want files and lines of your dependencies in a backtrace.

## Debug information

It is what a debugger reads, and what a backtrace needs to say files and lines. rustc writes it for each function, and the linker reads it again for each program.

| | `true`, which is what you get now | `"line-tables-only"` | `false` |
|---|---|---|---|
| What a panic says, with its line | Yes | Yes | Yes |
| The backtrace, with `RUST_BACKTRACE=1` | Files, lines and names | The same, but the names of functions that were inlined are shorter | Of your own functions, only names. Those that were inlined are missing. |
| Variables in a debugger (*code*) | Yes | No | No |

A test that compares the text of a backtrace can change with either of the last two. The first two rows we have seen on Linux. We have tried no debugger.

`package."*"` is every crate that is not of your workspace. With `false` there, a backtrace has no files and lines inside of your dependencies.

**When you need a debugger,** ask for all of it only that time:

```sh
cargo test --no-run --config profile.dev.debug=true --config 'profile.dev.package."*".debug=true'
```

Cargo keeps both sets in `target`, so going from one to the other and back compiles nothing twice. It does take the disk of both.

## Chispa does not do it for you

Its fast engine could leave out the debug information by itself, and only the confirmation would build with all of it. We tried: what both do after an edit took 7 to 26% less processor time with only the lines, and 13 to 26% with none. If the project says it for everybody, it is 17 to 57%. *An indication: a few edits of ripgrep and helix-term, on Linux, against `debug = 2`.*

So it is better to write it down. And then both build the same: a test that compares the text of a backtrace cannot pass in one and fail in the other. [That is why](decisions.md) Chispa does not touch it.

## Macros

Cargo compiles macros without optimising them. If you have a crate with hundreds of `derive`, this makes them run faster:

```toml
[profile.dev.build-override]
opt-level = 1
```

In a library that is almost only types for `serde` an edit took 6 to 8% less. In a program with a hundred structures of settings, it gave nothing. And the first build, or the one in each new worktree, took 32 and 47% longer. So we do not recommend it to everybody: measure it in your project first.

**Not 2 or 3.** There [some versions of Rust compile correct code wrongly](supported.md#versions-of-rust), and a macro writes the code of all the other crates. In the one project where we tried 3, it was no faster than 1.

## The linker, on Linux with arm64

rustc uses GNU ld there. With LLD, linking the programs of three projects again took [13 to 20% of the time](../experiments/0010-floors/README.md#larger-programs). Install LLD, and write this in `.cargo/config.toml`:

```toml
[target.aarch64-unknown-linux-gnu]
rustflags = ["-Clink-arg=-fuse-ld=lld"]
```

We tried the LLD that comes with Rust, and not one of a distribution. On x86-64 rustc uses it [since 1.90](https://blog.rust-lang.org/2025/09/01/rust-lld-on-1.90.0-stable/), so there is nothing to write.

## What gave us nothing

- **Fewer groups of functions, or more** (`codegen-units`). With fewer an edit in a large crate took [37 to 55% longer](../experiments/0012-groups-of-functions/README.md), and with more [the same](../experiments/0012-groups-of-functions/README.md#more-than-256-groups). Leave it as it is.
- **Another directory for what Cargo builds in between** (`build.build-dir`). The same time, on Linux and on a Mac.
- **Fewer features of your own project.** We tried one project without its default features. The first build has less to do, and an edit took the same or longer.
- **Only one version of each package.** The older ones took [0 to 4%](../experiments/0014-settings-of-stock-rust/README.md#result) of the processor time of the first build in four projects, and nothing after an edit.
- **Large pages for the memory of rustc**, on Linux only (`MALLOC_CONF=thp:always,metadata_thp:always`). It gave 4 to 7% less processor time in two projects, and less waiting that we can tell from chance only in one. It is a variable that your tests would see too, so it is not among the lines.

There is one that costs much and that nobody sees: **if the variable `CI` exists, Cargo compiles nothing incrementally** since 1.99 (*code*), and it is enough that it is there, without a value. If your edits are slow only in a container or in the sandbox of an agent, type `env | grep '^CI='` there. If you cannot take it away, `incremental = true` under `[build]` in `.cargo/config.toml` counts for more than it, for `--release` too. In a profile it does not. We tried it with Cargo 1.100.1.

## Undo them

Delete the lines. What was built before is still in `target`, so if nothing has changed since, Cargo does not even compile again. To have the room back that the other set takes, use `cargo clean`.

## On a Mac

*Indications*, from an M3 Max with macOS 27 where [others were at work](../experiments/0014-settings-of-stock-rust/README.md#on-a-mac):

- **After a small edit the lines gave nothing** in two projects of 9 and 14 crates: 1 or 2% less processor time. The linker does not copy the debug information there. The program says [in which object files it is](architecture/back-end.md#debugging).
- **After larger changes in a large crate they did give something.** What people had changed in 20 commits took [about a third less processor time](../experiments/0005-cranelift-after-an-edit/README.md#after-the-changes-of-people) with only the lines.
- **The first build has less to do,** and so has each new worktree without a cache: 10 and 20% less processor time with both lines, and 23 and 35% less room in `target`.
- **Macros at level 1** gave nothing that we can tell in the library for `serde`, and its first build took 44% more processor time.
- **`-no_deduplicate` for Apple's linker,** which Xcode uses in its own debug builds, gave nothing either.
- **LLD instead of Apple's linker** took [54 to 56% of its processor time](../experiments/0010-floors/README.md#larger-programs) in the links of three programs, and people waited 11 to 32% longer. So we do not recommend it.
- **With `debug = false` everywhere, Cargo also strips each program** (*code*), which is one more step after each link. That is why the first two lines say `"line-tables-only"` for your own crates.
- **What macOS does with each new program** is not a setting of Cargo. [The first launch](architecture/image.md#the-first-launch) says what it costs, how [our cache](architecture/image.md#macos-can-look-before) avoids most of it, and how to [exempt your terminal](architecture/image.md#a-terminal-that-is-exempt).

**More threads in the compiler** are not a line that you can write: [stable Rust has no option for them](architecture/front-end.md#more-threads).

## How we measured

[Experiment 0014](../experiments/0014-settings-of-stock-rust/README.md) has the script, every build and what it does not show. To repeat it in a project of yours, [make a few edits like the ones you make all day](slow-builds.md#2-how-long-and-how-much-work), with and without the lines, taking turns.
