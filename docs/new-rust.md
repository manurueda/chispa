# When a new Rust comes out

That is every six weeks. With a version that nobody has looked at, the shared cache shares nothing and `quick` starts Cargo for every answer. [It has to be so](supported.md): an option may mean something else there, or the compiler may read one variable more, and nothing would tell us. But whoever moves to that version loses most of what Chispa gives them. So look at each one while it is still the beta. That is six weeks before.

## 1. See what has changed

```sh
python3 -I scripts/new_rust.py 1.101 beta > changes.md
```

[The script](../scripts/new_rust.py) reads the sources of both versions, takes out of them what our code counts on, and shows what is not the same: options, variables, calls to the system, syntax, what rustc writes for Cargo, why Cargo builds again. Each part says where our code has it, and what to think about. At the end there are the parts in which nothing has changed, and what Rust says of the new version.

It fails if something is not where it was, and says what. Then change its table, `WATCHES`, and run it again. A part that looks in the wrong place says that nothing has changed.

What becomes stable was in the sources before, behind a flag. So the script shows its name, and not what it does. Look for that yourself: which options does it give to rustc, and which variables does it set?

## 2. Ask the same of each line

1. **Can it make something of ours wrong?** That is so if rustc, Clippy or Cargo read something new, or if a word in one of our lists means something else now. Nothing else will ever tell us, so this is what the reading is for. Our list has to change first.
2. **Does it take something from everybody?** What we do not know is not shared, so it does no harm. But if Cargo says it by itself, or every program calls it, nobody has the cache any more. Then learn it.
3. **Everything else can stay as it is.** No list needs an option that nobody uses.

If you cannot tell, it is the first. For each thing that you change, write the test before, and see it fail.

## 3. Say that we know it

Raise `NEWEST` in [`toolchain.rs`](../crates/chispa-cache/src/toolchain.rs) and `NEWEST_CARGO` in [`reason.rs`](../crates/chispa-engine/src/quick/reason.rs). Then `cargo test -p chispa --test supported` says which documents have to follow, and that [our tests](../.github/workflows/tests.yml) and [the referee](../.github/workflows/referee.yml) have to run with it. While it is a beta, it is called something like `1.102.0-beta.2` there. Below, write down what you have found, and the day. The same day goes in [the table](supported.md#versions-of-rust).

## 4. Run the tests with it

```sh
rustup toolchain install beta --profile minimal --component clippy
RUSTUP_TOOLCHAIN=beta cargo test --workspace
```

On Linux [a workflow](../.github/workflows/weekly.yml) does this every Monday with the stable version, the beta and the nightly, as if we had already said that we know them. Its summary has the tests that fail with each one, and it keeps what the script of the first step says. For one more version:

```sh
python3 -I scripts/try_rust.py 1.102.0-beta.2
```

One test only looks at [where Cargo leaves what it builds](../crates/chispa-engine/tests/layout.rs), and with which options it starts rustc. It says line by line what is new and what is gone.

Then do it on a Mac with an Apple processor, because only there we can watch what a compiler does. If a test finds something that the script did not show, add it to `WATCHES` too.

## 5. Ask what is wrong with it

The last word is always of Rust, so its faults are ours.

- `cargo test -p chispa --test faults` compiles code that some versions break. Without the options that we use against that, it only says whether they are still needed.
- Look through the [open reports of code that it compiles wrongly](https://github.com/rust-lang/rust/issues?q=is%3Aissue%20state%3Aopen%20label%3AI-miscompile%20label%3Aregression-from-stable-to-stable). If ordinary code can meet one, it goes to `FAULTS` in [`doctor.rs`](../crates/chispa/src/doctor.rs) and to [what is supported](supported.md#versions-of-rust).

## 6. Look again on the day that it comes out

```sh
python3 -I scripts/new_rust.py 1.102.0-beta 1.102
```

The final version comes from the last beta, so this list is short. Put its number in the place of the beta in [the files that run our tests](#3-say-that-we-know-it).

## What does not come every six weeks

- **A version that repairs the last one,** such as 1.101.1, counts as the one that we know. Put its number in the place of the old one in [the files that run our tests](#3-say-that-we-know-it), and ask again [what is wrong with it](#5-ask-what-is-wrong-with-it). Perhaps we can tell people something less.
- **What Chispa itself is compiled with** is in [`rust-toolchain.toml`](../rust-toolchain.toml). It moves in a change of its own, because then what we hand out can change without anybody touching our code.
- **rustup** has its own numbers. Compare where it looks for the toolchain, in its `src/config.rs` and `src/settings.rs`, and raise `NEWEST_RUSTUP` in [`asked.rs`](../crates/chispa-snapshot/src/asked.rs).
- **What macOS does** changes with macOS: what [its own programs](../crates/chispa-cache/src/closed.rs) read, and how each [function of the system](../crates/chispa-witness/library/shared/names.rs) works.

## What we have found

The newest first, always against the one before.

### 1.103, still a nightly

It comes out on 18 March 2027. Nobody has read it yet, but one thing was there already on 24 December 2026:

- **Cargo [leaves the metadata out of every library](https://github.com/rust-lang/cargo/pull/17533),** without anybody asking for it. The nightly has done so since August with `-Zembed-metadata=no`. On 24 December 2026 it was merged for everybody, so 1.103 does it on stable too, with `-C embed-metadata=no`. Our cache knows both.
  - **What is different:** the library only has a stub inside, with the hash of the crate. What the crate shows is in the `.rmeta`. Whoever is linked gets both files, and rustc refuses them if the hashes are not the same.
  - **What counts:** both files, for whoever is linked, and also those of the libraries that Cargo does not name. The stub alone does not say [what others see](../crates/chispa-cache/src/rlib.rs).
  - **What is still not shared:** another value, the option twice, or a program or a macro that has it. Cargo does none of that. Neither is what is linked with such libraries when they are all in one folder, as with a Cargo from before 1.100.
  - **What we have seen:** with the nightly of 23 December, a second worktree of ripgrep took 80 of its 84 compiles from the first one, and all 32 programs had the same code as those of stock Rust. The 80 came out the same when they were made once more from nothing. With 1.101.0 and `-C` it was the same number (one try of each, on Linux, on 25 December 2026). No Cargo that says `-C` by itself was there to try. Nobody has tried it on a Mac.
  - **`quick` needs nothing for it.** Its tests pass with that nightly. One test [counts what questions cost](../crates/chispa/tests/costs.md), and with that nightly they read and write less (we have not looked why), so that table has to change with `NEWEST`.
  - **Nobody has this yet:** with 1.103 nothing is shared until somebody has read the rest of it and [says that we know it](#3-say-that-we-know-it).

### 1.102, still a beta

It comes out on 4 February 2027. We have read 1.102.0-beta.2 on 24 December 2026, and this is what it needs:

- **Cargo [empties the folder](https://github.com/rust-lang/cargo/pull/17675) where rustc leaves a crate before it compiles it again.** We had things of ours in it: what we know of its files, and the second names of [what can stay as it is](../crates/chispa-cache/src/unit/stay.rs). Without them nothing came out wrong, but whoever edited something waited longer. Now those of libraries are in [a folder of our own](../crates/chispa-cache/src/beside.rs) next to that one. Those of a program are not, because without its object files it is not whole. So a program is made again more often, and when Cargo asks for one that has not changed, the cache gives it back as a new file and its tests run again. Until it is made again, the one that people have from before may lack [what it needs to start](../crates/chispa-link/src/record.rs).
- **Cargo goes by the date of [one file of its own](https://github.com/rust-lang/cargo/pull/17732),** and not by those of what rustc has made. The file [has another name too](https://github.com/rust-lang/cargo/pull/17718). `quick` did not find it, so it had Cargo build everything. Now it takes the newest file with that ending.
- **Cargo leaves no copy of a library [where people find the programs](https://github.com/rust-lang/cargo/issues/17278).** Only some of our tests looked for one.
- **What rustc leaves for a moment has other names.** The folder of a compile that is over ends in `-final`, and those of its parts in `-main` or `-lto`. `symbols.o` and `rmeta.o` are next to what comes out, and no longer in a folder that begins with `rustc`. Look at what [knows those names](../crates/chispa-cache/src/session.rs) and at how we link.
- **The file that says when something started has another name and, for a build script, another place.** Whoever makes a second target directory with `cp -l` has the same files in both, and [we keep them apart](../crates/chispa-cache/src/apart.rs) by that file. So with 1.102 the cache left a wrong program there. Now it knows all the names.
- **There is only [the new trait solver](https://github.com/rust-lang/rust/pull/164209).** No option and no file is different because of it, but look twice at [what is wrong with it](#5-ask-what-is-wrong-with-it).

### 1.101

Read on 24 December 2026, the day that it came out. None of our lists had to change. Our tests found one thing in Cargo and one in rustc.

- **Cargo sees less of what a link leads to.** Of a source outside of the package it notes now [where the file really is](https://github.com/rust-lang/cargo/pull/17573), and not the path that rustc took. So it does not see any more that the link leads somewhere else, or that a file has taken its place, however new that is. Inside the package [it never did](https://github.com/rust-lang/cargo/issues/17903). So a confirmation repeated the answer of before. Now what is behind a link that changes gets a new date in the copy. For `quick`, and where stock Rust builds in the project itself, Cargo has to forget what it had made with it. If the link is in no package, that is all that was made with something outside of its own package.
- **rustc makes [another number of a path](https://github.com/rust-lang/rust/pull/164458),** and so of where its outputs go. We have to put [that number](../crates/chispa-cache/src/filenames.rs) in what it remembers when that comes from a target directory with another name. With the old one nothing came out wrong, but in a new worktree the first edit of a crate started from nothing. At first we took the test that said so for one that comes and goes. It failed each time with 1.101 and never with 1.100.
- **An option of rustc is stable now, `-C embed-metadata`.** Cargo does not use it [yet](#1103-still-a-nightly). Our cache knows its value `no`, and leaves alone what has another one.
- **`trim-paths` is stable in Cargo.** It is off unless somebody asks for it. With it Cargo gives rustc options that we do not know, so nothing is shared. If many people use it one day, learn them.
- **Cargo gives one option more to the unit tests of each library,** `-Adead_code_pub_in_binary`. We know that kind.
- **Cargo does not tell the tests any more what `OUT_DIR` is.** `quick` gives them what Cargo says, so it does not either.
- **What a library has inside is of version 12,** and was of version 11. Our tests that put other metadata in it pass.
- **LLVM has the same fault.** It is 23.1.8 and was 23.1.5, but the file for that step has not changed. What we tell people [about it](supported.md#versions-of-rust) is true for 1.101 too.
