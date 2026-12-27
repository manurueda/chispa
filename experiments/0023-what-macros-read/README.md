# 0023: What do popular macros and build scripts look at without saying so?

**20 of 47 popular macros look at something that nobody was told of, and 13 of 41 popular build scripts too.** Eleven of those macros read files or folders of your own project, so you can change one and Cargo goes on with what it had. Our cache saw all of it, and a second worktree still got 685 of 694 results without making them again (*measured* on a Mac on 26 December 2026).

## Why it matters

Cargo decides what to build again by what it has been told. rustc tells it which sources it read and which variables the code asked for with `env!`. A build script says what it wants to say. What a macro reads by itself, and what a script forgets to name, nobody knows. Then a build is not made again when it should be, and a cache can give somebody what was made from something else.

- **Question:** which popular macros and build scripts look at something that nobody was told of, and at what?
- **What depends on it:** [the list that we have promised](../../docs/architecture/untrusted-code.md#watching-what-a-compile-reads), for us, for every other cache and for whoever wants macros to declare what they read. And whether [our own cache](../../docs/architecture/sharing.md#where-it-could-still-be-wrong) treats them well.
- **What would change our mind:** if hardly any of them does it, there is no argument to make.

## Method

**Who is asked.** [`choose.py`](choose.py) asked crates.io on 25 December 2026 for the 450 crates with most downloads in the last 90 days, and read the manifest of the newest version of each one. [`crates.json`](crates.json) has them with their downloads.

- **Build scripts:** the first 40 of that list that have one, without those that are only for Windows and those that need more than Xcode. And `libsqlite3-sys`, which is further down, because it compiles a large file of C.
- **Macros:** chosen by hand, and that is a weakness. They are popular ones, and above all those that may look at files, variables, the manifest or programs. Some are far from the first ones in downloads. All those of [our three projects](../../workloads/README.md) are here, or were seen below others, but for the three of wasmtime, which takes minutes to compile.

[`make.py`](make.py) writes a workspace with a small crate for each of them, called like it. A macro is used as its documentation shows. The versions are exact, and [`Cargo.lock`](Cargo.lock) has the rest.

**How we see it.** [`spy.py`](spy.py) puts a spy into a copy of Chispa. The cache does what it always does, and also writes down all that it sees, with what rustc wrote in its dep-info and what each script said to Cargo. [`run.sh`](run.sh) builds the workspace with plain Cargo and `RUSTC_WRAPPER=chispa` in two worktrees of the same repository, one after the other. What the second one does not get from the first one, and why, is the other half of the answer.

**What counts as said:**

| | Said | Not said |
|---|---|---|
| Macros | The files and variables in rustc's dep-info. Macros get them there with `include_str!` or `env!` in what they make. | All the rest, also the `Cargo.toml`. Cargo goes by a part of what is in it, and nobody tells it that a macro has read it. |
| Build scripts | What is in `cargo::rerun-if-changed` and `cargo::rerun-if-env-changed`. If a script says neither, Cargo goes by all the files of its package. | All the rest. Files of its own package that it does not name are counted apart: in a download nobody changes them. |

The variables that Cargo itself sets are not in the list, nor are the compiler and what is of rustc.

**Classes,** for [the task that asks for them](../../CHECKLIST.md): pure, reads files, reads variables, asks the network, by chance, and a few more that came up. They are about all that somebody looks at, said or not.

**By chance** cannot be seen from outside, because every macro that uses a `HashMap` asks for something random. So each crate with a macro is compiled twice more in the same folder, without our cache, and we compare what comes out. Nobody does that for the build scripts. This part works on Linux too.

**Whether to believe it.** Two macros of ours are among the others. One does one thing of each kind, and if the spy misses any of them [`table.py`](table.py) says so and ends with an error. The other one does nothing, and what it looks at is what all of them do, so it does not count.

## Result

**[The whole list](results/table.md)**, crate by crate, made on 26 December 2026 with Rust 1.100.1 on a Mac with an M3 Max and macOS 27.0. Others were working on that Mac, which matters for times and not for this. An earlier run of that night, with five macros less, said the same of all the others.

**The spy can be believed:** it saw each of the things that our own macro does, and nothing in the one that does nothing.

### Macros

27 of 47 look at nothing but what they are given. Of the 331 crates below them that can use a macro, in one a macro looked at something: `wasm-bindgen`, at a variable. The other 20:

| What nobody was told of | Who looks at it |
|---|---|
| **What there is in a folder** of your project | `diesel_migrations`, `refinery`, `include_dir`, `rust-embed`, `rust-i18n`, `fluent-templates`, `wit-bindgen`, `rstest` with `#[files]` |
| **What is in a file** that is not your `Cargo.toml` | `sqlx` and `dotenvy_macro` (`.env`), `sqlx` (its folder `.sqlx`), `graphql_client` (the schema), `rust-i18n` (the translations), `fluent-templates` (what Git ignores) |
| **Your `Cargo.toml`,** to know how a crate is called there | `num_enum`, `borsh`, `rstest` |
| **That a file is not there** | `askama` (`askama.toml`), `pest_derive` (the grammar next to the manifest), `sqlx`, `wit-bindgen`, and more |
| **A variable** | `strum`, `mockall`, `wit-bindgen` and `rust-i18n` (whether to print what they make), `sqlx` (`DATABASE_URL`), `dotenvy_macro` (the one that you ask for), `rust-embed` (`SOURCE_DATE_EPOCH`), `rstest` (`RSTEST_TIMEOUT`), `wasm-bindgen`, `git-version`, `fluent-templates` |
| **Another program** | `git-version` (`git`), `sqlx`, `num_enum`, `borsh` and `rstest` (`cargo`) |
| **How many processors there are** | `rust-i18n`, `fluent-templates`, because of a library that shares out work |
| **Chance** | `const-random`, which is what it is for |

**What you notice:** you add a migration, a translation or a file to embed, Cargo says that there is nothing to do, and your program has the old ones. The documentation of [`diesel_migrations`](https://docs.rs/diesel_migrations/2.4.0/diesel_migrations/macro.embed_migrations.html#automatic-rebuilds) says so, and what helps: a build script that names the folder with `cargo::rerun-if-changed`. That works for all the others too.

### Build scripts

| What nobody was told of | Who looks at it |
|---|---|
| **Which program stands before rustc** (`RUSTC_WRAPPER`), because they try whether something compiles | `anyhow`, `libc`, `num-traits`, `portable-atomic`, `proc-macro2`, `rustix`, `rustversion`, `thiserror` |
| **All the variables, the C compiler and the headers of Xcode** | `ring`, `aws-lc-sys`, `libsqlite3-sys`, and further down `psm` and `zstd-sys`: all those that compile C |
| **All the variables** | `libm`, and further down `aws-lc-rs` |
| **`git`** | `wasm-bindgen-shared` |

The other 28 look at nothing, or have named all that they look at. The first line hardly matters: whatever stands there, it runs the same rustc. The second one does. If an update of Xcode changes those headers, Cargo does not compile that C again.

### What our cache does with it

It counts all that is in these tables as part of the question, so another worktree only gets a result if all that is the same there. Of 694 compiles and scripts, the second worktree made 9 again, 1.3 s of 214 s of processor:

- `git-version`, `sqlx`, `rust-i18n`, `fluent-templates` and our own macro, because it cannot know whether what they looked at is still the same.
- `rust-embed`, because it writes the dates of the files into the program, and those are others in each worktree.
- `mime_guess`, because the directory where its script writes is inside of it, and each worktree has its own.
- The scripts of `libm` and `aws-lc-rs`, because they look at all the variables.

One goes wrong by design: `const-random` gives the second worktree the number of the first one. [Nobody can see chance from outside](../../docs/architecture/sharing.md#where-it-could-still-be-wrong), and without a cache Cargo does not change it either until something else has to be compiled again.

### What it costs to look

[`cost.py`](cost.py) compiles each crate of a build from nothing five times with our library inside of rustc and five times without it, in turns. In milliseconds, the crate in the middle, and how much more it takes with us. In brackets, without the tenth at each end (*an indication*, on an M3 Max with macOS 27.0 on 27 December 2026, with others at work):

| | Crates | Wait | More with us | Processor | More with us | Of all the processor time |
|---|---:|---:|---:|---:|---:|---:|
| hexyl | 72 | 110 | 1.0 (−3.5 to 2.8) | 134 | 0.5 (−3.4 to 3.3) | 0.2% |
| ripgrep | 80 | 166 | 1.2 (−2.8 to 5.5) | 191 | 0.8 (−3.6 to 5.8) | 0.2% |

So it is about a millisecond for each crate, which is less than what one compile differs from the next. The data are in [`results`](results/).

## What it cannot show

- **What our library does not see.** [The cache has the list](../../docs/architecture/sharing.md#where-it-could-still-be-wrong): among others, who calls the kernel with code that it makes while it runs, and what a program of the system does once a macro or a script has started it. We only see that it started.
- **What a macro does with other options, or with other input.** Each one is used once. That one looks at nothing here does not say that it never does.
- **What a script does on another system,** or when a variable that it knows is there. It runs with hardly any variables on purpose, so that none of a person is in the list.
- **Two scripts of the same package** in two versions or with two sets of features are joined in one line.
- **How often it happens in real projects.** This is a list of who does it, and not of who suffers from it.
- **Times,** but for [the cost of looking](#what-it-costs-to-look). Each folder is built once, and debug information is off.

## Run it

```sh
experiments/0023-what-macros-read/run.sh . HEAD /tmp/what-macros-read
```

It needs Git, Perl, Python 3.9, a C compiler, the network, 8 GB of free disk and the Rust of the commit. It only writes in the folder of the results and in a new temporary one, which goes away at the end. It gives up after 12 minutes, or if its folder takes more than 4 GB. On a machine of GitHub with Linux and 4 processors it took 158 and 206 seconds, and 3.1 GB (*an indication*, two runs). Its first lines say the rest.

`python3 experiments/0023-what-macros-read/test_table.py` tries the tables with lines like those of a Mac.

The versions are those of 25 December 2026. To take newer ones, run `choose.py`, delete `Cargo.lock` and have Cargo make another one in a folder of `make.py`.
