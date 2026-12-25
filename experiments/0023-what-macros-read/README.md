# 0023: What do popular macros and build scripts look at without saying so?

**It has not run on a Mac yet, so there is no result.** On Linux everything below has been tried except the part that matters, because only on a Mac with an Apple processor can our cache look into macros and build scripts.

## Why it matters

Cargo decides what to build again by what it has been told. rustc tells it which sources it read and which variables the code asked for with `env!`. A build script says what it wants to say. What a macro reads by itself, and what a script forgets to name, nobody knows. Then a build is not made again when it should be, and a cache can give somebody what was made from something else.

- **Question:** which popular macros and build scripts look at something that nobody was told of, and at what?
- **What depends on it:** [the list that we have promised](../../docs/architecture/untrusted-code.md#watching-what-a-compile-reads), for us, for every other cache and for whoever wants macros to declare what they read. And whether [our own cache](../../docs/architecture/sharing.md#where-it-could-still-be-wrong) treats them well.
- **What would change our mind:** if hardly any of them does it, there is no argument to make.

## Method

**Who is asked.** [`choose.py`](choose.py) asked crates.io on 25 December 2026 for the 450 crates with most downloads in the last 90 days, and read the manifest of the newest version of each one. [`crates.json`](crates.json) has them with their downloads.

- **Build scripts:** the first 40 of that list that have one, without those that are only for Windows and those that need more than Xcode. And `libsqlite3-sys`, which is further down, because it compiles a large file of C.
- **Macros:** chosen by hand, and that is a weakness. They are popular ones, and above all those that may look at files, variables, the manifest or programs. Some are far from the first ones in downloads.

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

Nothing yet. This is the place for it, with the machine and the date. The tables go to `results`.

## What it cannot show

- **What our library does not see.** [The cache has the list](../../docs/architecture/sharing.md#where-it-could-still-be-wrong): among others, who calls the kernel with code that it makes while it runs, and what a program of the system does once a macro or a script has started it. We only see that it started.
- **What a macro does with other options, or with other input.** Each one is used once. That one looks at nothing here does not say that it never does.
- **What a script does on another system,** or when a variable that it knows is there. It runs with hardly any variables on purpose, so that none of a person is in the list.
- **Two scripts of the same package** in two versions or with two sets of features are joined in one line.
- **How often it happens in real projects.** This is a list of who does it, and not of who suffers from it.
- **Times.** Each folder is built once, and debug information is off.

## Run it

```sh
experiments/0023-what-macros-read/run.sh . HEAD /tmp/what-macros-read
```

It needs Git, Perl, Python 3.9, a C compiler, the network, 8 GB of free disk and the Rust of the commit. It only writes in the folder of the results and in a new temporary one, which goes away at the end. It gives up after 12 minutes, or if its folder takes more than 4 GB. On a machine of GitHub with Linux and 4 processors it took 158 and 206 seconds, and 3.1 GB (*an indication*, two runs). Its first lines say the rest.

`python3 experiments/0023-what-macros-read/test_table.py` tries the tables with lines like those of a Mac.

The versions are those of 25 December 2026. To take newer ones, run `choose.py`, delete `Cargo.lock` and have Cargo make another one in a folder of `make.py`.
