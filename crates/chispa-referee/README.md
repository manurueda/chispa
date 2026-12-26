# chispa-referee

It looks for wrong answers in anything that builds Rust faster than Cargo: a cache, an engine or an
incremental setup. It makes the edits that caches get wrong, builds after each one, and compares with
a clean build of the same files, in the same path, by the stock tools. When something differs, it
finds the shortest way to it without help and writes a report that repeats it.

It shares no code with the comparison that Chispa makes of itself, so that one mistake cannot hide in
both.

```sh
chispa-referee run --system wrapper=target/release/chispa-rustc --seed 1 --steps 40
chispa-referee run --system stock
chispa-referee run --system mine.json --json
chispa-referee replay referee-mine-1.json
```

`stock` is the control: it should find nothing. `--json` is for programs.
It ends with 0 if nothing differs, 1 if something does, and 2 if it could not judge. `--help` has the
other options.

It says each step as it goes, and how long the system took and how long we took to judge it. As soon as something is
wrong it writes the report, with all the steps until then, and it writes it again with each shorter way that it finds. So
whoever stops it halfway has something to repeat. It looks for a shorter way for ten minutes at most (`--patience`), and
the report says whether that was enough. `--minutes 40` goes on with the next seeds while nothing differs.

## What it does

A seed always gives the same steps, in a directory that always has the same name, because the path ends up
in the results and in the names of what a cache keeps. Each step ends with a build and its tests. Ctrl-C
stops the build and leaves nothing behind. After a second one or a `kill -9`, eject the disks that it leaves
(`hdiutil info` lists them) and remove `chispa-referee-<seed>` from the temporary directory, or the next run with that
seed is somewhere else.

| Step | What happens | Who does not survive it |
|---|---|---|
| `edit` | One of the knobs below moves, or several go back to an earlier version at once | Those who do not look at something |
| `disguised` | An edit that keeps the size and the time of the files | Those who believe in times |
| `during-build` | Another edit arrives while the compiler works, and some keep the size and the time of the files | Those who save a result under the name of what is there now |
| `killed` | The build dies, by the clock or in the middle of saving something: with Ctrl-C, told to end, or at once | Those who show results that are not complete |
| `clean` | An empty target directory | Those whose store has something wrong |
| `move` | The worktree gets another name | Those who forget where something was built |
| `switch` | The work goes on in another worktree with the same store | The same, and those who mix both |
| `together` | The same edit in both worktrees, which build at once | Those who prepare two results in one place |
| `damage` | A bit changes in half of the files of the store, or in all of them | Those who do not check what they read |
| `full-disk` | There is no space left for the store (on Linux it needs `sudo` without a password) | Those who need to save, or save half of it |
| `errand` | An edit with another command of Cargo before and after it. The build waits for the second one or not | Those whose key lacks something that no build changes |
| `abandoned` | Cargo dies alone. Another edit is built, and only then its compilers go on | Those who write over what the next build made |
| `cleared` | Somebody empties the store in the middle of a build | Those who believe that what they saved is still there |
| `gone` | The target directory goes away right after a build, and has to stay away | Those who go on working in it when the build is over |
| `there-and-back` | An edit, built or not, and back to what there was, as with `git stash` | Those who remember what they built and not what is there |
| `side-by-side` | Another edit in each worktree, which build at once with what each of them had | Those who mix two builds |
| `made-again` | The second worktree is removed and made again in the same place, and the work goes on there | Those who remember a worktree by its path |
| `pruned` | An edit, and a part of the target directory is gone: `incremental`, `build`, what the compiler has made or what Cargo knows about each crate | Those who believe that what they put there is still there |
| `in-parts` | An edit, `cargo build --package` with the libraries below, and then everything | Those whose files look old to a library above |

The errands are what people type between two builds: `check`, with all the targets or not, `clippy`, `doc`, `run`,
`--release`, with `lto` or not, another profile, `--target`, `--package`, `RUSTFLAGS`, `CARGO_INCREMENTAL` and
`clean --package`. The answer of each one is compared too, with that of the same command from nothing. [`src/errand.rs`](src/errand.rs) has the
list.

In `during-build` and `abandoned` the compiler has to wait in the middle of a crate. A macro of our workspace does that,
with a lock on a file that is always there, and it leaves no trace. Before, it wrote a file. On a Mac our cache sees
what macros write, and keeps nothing of such a compile. So it could not keep anything wrong either, and `during-build`
proved nothing.

### Where

| Layout | Where the worktrees are |
|---|---|
| `plain` | Two copies next to each other, without Git |
| `nested` | The workspace is a folder of a repository, and the second worktree is inside of the first one, in `.claude/worktrees` |
| `far` | The second worktree is deeper than the first one and has spaces in its path. `CARGO_TARGET_DIR` is somewhere else |
| `linked` | The workspace is a folder of a repository, and Cargo gets there by a link, with `--manifest-path` |
| `old-disk` | Two copies on a disk with Mac OS Extended, which only writes whole seconds (only macOS). The workspace is a folder of each one, and there is no Git |

A seed always has the same one, and five seeds in a row have all of them. `--layout` chooses. If something goes wrong,
write `plain` as the `layout` of the report and replay it: that says whether the place matters.

### What

Our own workspace, in `specimen/`, has one knob for each thing that can be stale: a literal, a signature, a generic
function, a macro, a feature, the version of a dependency, a package that is not in the workspace, a library in C, a
file that only the assembler reads, files read with `include!`, by a build script or by a macro, a whole folder,
variables, a file that hides a module, warnings, errors and the configuration of Clippy. Its macros do what those of
others do, as looking for a file from their package upwards. Three of its packages are where Cargo leaves what it
downloads. Nobody edits those. In one, what can be stale is what its build script did with the variables that it reads
and a compiler of C. The other two, `stone` and `wall`, have no script, `wall` uses `stone`, and they have a variable
inside. They are in a `Cargo.lock` from the start, so a cache can have them ready before Cargo looks. Two of its own
packages, `leaf` and `twig`, have code and nothing else, with no macro near. A cache can share those when it shares
nothing that a macro may have read, as ours on Linux. And `between` is a library between the one with the library in C
and `tool`, which knows nothing else of it.

`--other-rust <toolchain>` adds another knob: some edits go to another version of Rust, and back. It can be the path of a
copy of the toolchain that says the same version. `scripts/hunt.sh` makes one, and only one of the two has the sources of
the standard library, whose path the compiler writes in what it makes.

Its program `app` prints one line for each of them, so that a wrong answer has a name. It also says where it was built,
so nobody else can have it. Another one, `tool`, does not, and a cache can give it to another worktree. Some knobs are
`quiet`: nobody tells Cargo that they matter. Cargo cannot notice those, so they come with an empty target directory,
and after every step Cargo itself is right.

There is one exception. In `in-parts`, stock Cargo is wrong from Rust 1.90 to 1.101 if it builds incrementally: after an
edit in a library in C, a program two crates above goes on with the old one
([rustc](https://github.com/rust-lang/rust/issues/148948), [the mend in Cargo](https://github.com/rust-lang/cargo/pull/17732)).
Our cache has to be right there all the same. For `--system stock` with one of those, add `--without in-parts`.

A mistake that we already know hides the next one, because the hunt ends with the first. There are two ways
to go past it. `--without quiet-file,damage` leaves out knobs or kinds of steps. And `--known "bytes /app"`, or `known`
in the file of a system, does not count the differences that have all those words in their name. Between commas there
can be more. Every result says what was known.

Of our own cache we know four, all of them in the bytes, and none changes what a program does:

- `bytes libmacros`: on macOS the library of a macro goes on saying that it lives where it was compiled first. Nobody
  reads that, because rustc opens the file where it is.
- `bytes /app` and `bytes /tool`: on macOS a program that comes from the store names its objects inside of an archive,
  and not one by one. A debugger finds them there. The tests of our workspace are called `app` too.
- `bytes libwords`: rustc puts the names of all the sources of a library in its hash. Those that are in the repository
  and not in the workspace have their whole path, so a library that comes from another worktree has the hash of that
  one.
- `bytes /fetched/ build_script_build`: a small program takes the place of the build script of a downloaded package, and
  runs it if nobody else has. If one run could not be kept, the script itself is there for an hour.

```sh
chispa-referee run --system wrapper=target/release/chispa-rustc \
    --known "bytes libmacros,bytes /app,bytes /tool,bytes libwords,bytes /fetched/ build_script_build"
```

[Every night](../../.github/workflows/referee.yml) five machines with Linux do that for 40 minutes, each with seeds of its
own and with the newest Rust that we know. Two hunts go on at once in each of them: one without incremental builds, and
one with the incremental state that the cache hands from one worktree to another. Before each version there is
[a short one on a Mac](../../docs/releasing.md#what-only-a-mac-can-say), where more is shared. The same runs anywhere, for
so many minutes and from a seed on. `repeat` repeats what a run on GitHub found, given its number, with the cache that is
here:

```sh
scripts/hunt.sh 40 20261224
scripts/hunt.sh repeat 51616732716
```

## How it compares

- **Behaviour, always**: whether it builds, the errors and warnings as a set, each test, and what the
  programs print.
- **What is left for the next one, always**: the same command once more has nothing to do and says the same warnings.
  The `.d` file next to each thing names the files of this worktree. A file that a message sends people to is there.
- **Bytes, if they mean something**: if the first build of the system has the same bytes as a clean build,
  every byte has to be the same from then on. If it makes others, as when it hides the path, it has to
  agree with what it makes itself with nothing in its store. In an incremental build they mean nothing.

Before it accuses anybody because of some bytes, it makes another clean build to know whether they are
always the same. And at the end stock Cargo goes through the same steps, because a mistake that Cargo
also makes may not be the fault of the system.

Some mistakes need two compilers to finish at the same moment, and may not come back. The report says how
many times it repeated the steps and how many of them went wrong. None is not a pardon: it did happen, and
the report says what differed.

## How to add a system

Any `RUSTC_WRAPPER` works as it is, with `wrapper=<program>`. For anything else, write a file.
`chispa-referee systems` prints one to copy. Only `name` is needed, and the rest is what Cargo does:

```json
{
  "name": "mine",
  "build": ["mine", "build", "--message-format=json"],
  "test": ["mine", "test", "--message-format=json"],
  "cargo": ["mine", "cargo"],
  "clean": ["mine", "clean"],
  "version": ["mine", "--version"],
  "env": { "MINE_STORE": "{store}", "CARGO_INCREMENTAL": "0" },
  "known": []
}
```

- The commands run in the workspace. They get more arguments at the end, such as `--features app/extra`, or
  `--manifest-path <file>` in one of the layouts. In another one `CARGO_TARGET_DIR` says where to build.
- `cargo` is how it does what else Cargo does. The errands go after it: `["mine", "cargo"]` runs
  `mine cargo clippy --workspace …`. If it can only build, write `"cargo": []`, and there are no errands.
- They should print the messages of Cargo's `--message-format=json`: that is where the diagnostics and
  the programs come from. Without them only the exit status and the tests count.
- Nothing of yours is in their environment. `HOME`, `CARGO_HOME` and `TMPDIR` are new and empty, and
  `{store}` is a directory in that home. `damage`, `killed` and `full-disk` act on the whole home, so what
  the system keeps has to be there.
- `CARGO_INCREMENTAL=0` says that it is not incremental, and then bytes count.
- Run it against `stock` first. And look at how many files it says that there are in the store: a cache that
  keeps nothing is never wrong.

## What it finds, and how fast

On 24 December 2026 a reviewer found ten wrong results in our cache by hand, and this referee had found none of them.
They are mended. To know whether it would find them now, we put them back, one at a time.

A hunt that finds nothing does not say whether it could have found anything. So first each mistake gets the steps that
should show it, written by hand in a report for `replay`. That is how we saw that five of the seventeen below could not
show, or hardly, however long anybody hunted. Now all of them do, and the table has the time that the steps take. *By
chance* is how long it takes until a hunt gets there by itself, from the first seed whose layout can show it, with 40
steps a seed. The minutes count the seeds that found nothing before.

These are [indications](../../CONTRIBUTING.md#rules-for-claims-and-numbers), from one Mac with 16 cores that was busy with
other work (load averages of 12 to 83). The steps of a seed are the same on any machine, and the times are not.

| What we put back | Layout | Steps that show it | Seconds | By chance |
|---|---|---|---|---|
| With the workspace in a folder of the repository, one worktree gets what a macro found in another | `nested` | `switch` | 11 | seed 1, step 6, 1 min |
| Cargo dies alone, and its compilers write over what the next build made | `plain` | `abandoned` | 12 | seed 1, step 23, 3 min |
| A file that only the assembler reads can be that of another worktree | `plain` | `edit` of `assembled` | 14 | seed 1, step 26, 5 min |
| A library in C with the size and the date of the last one is taken for it | `plain` | `edit` of `native` | 14 | seed 1, step 20, 4 min |
| On a disk that writes whole seconds, a change in the same second is not seen | `old-disk` | `during-build` | 18 | it needs luck, below |
| Behind a link everything is taken for a download, and nobody asks what its macros read | `linked` | `edit` of `quiet-file` | 9 | on Linux, below |
| Something comes back to a target directory that somebody has removed | `plain` | `gone` | 13 | seed 45001, step 36, 10 min |
| A warning in generated code names the folder of another profile | `plain` | `errand`, another profile | 14 | on Linux, below |
| A package that is not in the workspace says how another worktree gets to it | `nested` | `switch` | 6 | on Linux, below |
| A warning sends people to a file that is not there | `plain` | `clean` | 9 | on Linux, below |
| Two toolchains with the same version, and other sources of the standard library, are taken for one | `plain` | `edit` of `toolchain` | 10 | seed 45000, step 36, 5 min |

The one of the link was made as on a machine where nobody sees what macros read, and the one of `gone` in
incremental builds. The last one only shows with `--other-rust`. It is from 26 December, and so is `gone` by chance. Both
seeds are of a hunt with incremental builds. Next to it went another one without them. It found the last one after 20
minutes, and nothing in 27 with `gone`, which does not show there.

The disk that writes whole seconds needs luck. The second edit has to come in the same second in which that compile
began. On 26 December the Mac had load averages of 20 to 50, and the same steps showed nothing in six runs. So nobody
has hunted it by chance: a hunt would wait for that luck again and again.

Then we put them back on machines of GitHub with Linux, 4 cores and Rust 1.100.1, and hunted each with two seeds at once,
one of them incremental, for 4 minutes at most the first time and for 20 the second. These are the seconds of the steps
and of judging them, without those of making the steps fewer. Each number is one run, so they are indications too.

| What we put back | Seconds, usual | Seconds, incremental |
|---|---|---|
| A warning sends people to a file that is not there | 9, 5 | 3, 3 |
| A file that only the assembler reads | 13 | 53 |
| A package that is not in the workspace | 118 | 93 |
| A library in C with the size and the date of the last one | 232 | 63 |
| The folder of another profile | 133, 192 | 219, 55 |
| Behind a link everything is taken for a download | 351 | 342 |

The first time, nobody found the one of the profile in 291 seconds, and the incremental hunt ended early because of a
fault of our own step `pruned`. So a hunt of four minutes that finds nothing says little. One of 20 has found each of
these.

Three more do not show on Linux with the steps that should show them, so there is nothing to hunt. When compilers go on
without Cargo, the step only takes 370 seconds more. Two toolchains with other sources give what they should also if our
cache does not look at the sources. And nothing comes back to a target directory that somebody has removed. Nobody knows
yet why. All three show on a Mac, and on Linux only the tests of the cache look at them. The disk that writes whole seconds is only there on
a Mac.

We also broke some things of our own:

| What we broke | Layout | Steps that show it | Seconds | By chance |
|---|---|---|---|---|
| What a macro found in a folder above one worktree is good for all | `nested` | `switch` | 12 | nobody has measured it |
| What the compiler remembers goes to others with the name of a file that they do not have | `plain` | `switch`, `clean` | 14 | on Linux, 705 and 7 s |
| Only the files of a folder count, and not which ones there are | `plain` | `edit` of `folder` | 8 | nobody has measured it |
| Nobody looks at the configuration of Clippy | `plain` | `errand`, Clippy | 9 | nobody has measured it |
| The `.d` files name the sources of another worktree | `plain` | `switch` | 11 | on Linux, 20 and 7 s |
| What is broken in the store is left out, and nobody says so | `plain` | `damage` | 7 | nobody has measured it |
| What comes from the store is as old as when it was made | `plain` | `clean` | 7 | on Linux, 13 and 6 s |

The other four do not show on Linux. The first and the third are about what macros read, and there nobody sees that.

And it has found what nobody had put there:

| What was wrong in our cache | Seed | Layout | Step | Minutes |
|---|---|---|---|---|
| In an incremental build, the warning about a type that is too long names its file from where rustc runs | 5 | `plain` | 36 | 15 |
| A package that Cargo reaches by a link says where it was before the link led somewhere else | 3 | `linked` | 37 | 19 |
| In two copies without Git, a macro finds a file next to the workspace, and the second copy gets that of the first one | 4 | `old-disk` | 1 | 2 |
| We do not look whether what goes into a build script to see it is damaged. Then the system kills it, and the build fails | 2 | `far` | 3 | 1 |

- The seeds of the first three give other steps now.
- The second one is only in the bytes, and was hunted as on a machine where nobody sees what macros read.
- We saw the third one by hand, and then gave `old-disk` a workspace in a folder so that the referee sees it too.
- Two more we saw by reading the code, and they are the first two of the table above.

All six are mended, and each has a test.

With all of that mended but the last one, two hunts of 40 steps in `nested` and `far` found nothing but [the four
differences that we know](#what). All of them only had the steps that change something during a build or right after it,
because those had tested nothing before. The steps of the two tables above only found that last one there, with
`damage`, and nothing once it was mended. Then a hunt of 40 steps of every kind in `far`, with incremental builds, found
nothing either.

### In what others have published

Others had written about these two, or about where they come from, before this referee looked. It repeats each one with
one step. If it did not, we would not believe it when it finds nothing.

- **Cargo from Rust 1.90 to 1.101** leaves an old library in C inside of a program, in an incremental build where only a part
  is built first. Where that comes from is [published](https://github.com/rust-lang/rust/issues/148948): rustc leaves the
  old date of what comes out the same, and Cargo goes by dates. Others had met work for nothing because of it. We have not
  found anybody who wrote about a program that is wrong. It is
  [mended in 1.102](https://github.com/rust-lang/cargo/pull/17732).
- **sccache 0.22.0** gives the result of before if a file comes that was not there. If it is a second file for one module, the
  build goes on where rustc refuses it. If it is in a folder that a macro reads whole, the program goes on without it.
  [Its documentation says both](https://github.com/mozilla/sccache/blob/v0.22.0/docs/Rust.md). A project
  [met something like the second one](https://github.com/intent-hq/intentd/pull/3876) with 0.17: a file in such a folder got
  another name, and the program went on with the old one.

`replay` ends with 1 for each of these. We ran them on 25 December 2026 on Linux, with Rust 1.100.1 and this file of
sccache, whose checksum is the one that GitHub gives:

```sh
sccache=sccache-v0.22.0-x86_64-unknown-linux-musl
curl -fLO "https://github.com/mozilla/sccache/releases/download/v0.22.0/$sccache.tar.gz"
echo "4b3f16ecc0fb2062961848ec79443fe1a925be80b9d1f9a6985a4fbd839e357c  $sccache.tar.gz" | sha256sum -c -
tar xzf "$sccache.tar.gz"
scripts/hunt.sh build
chispa-referee replay crates/chispa-referee/known/cargo-1.101.json
chispa-referee replay crates/chispa-referee/known/sccache-0.22-module.json --wrapper "$PWD/$sccache/sccache"
chispa-referee replay crates/chispa-referee/known/sccache-0.22-folder.json --wrapper "$PWD/$sccache/sccache"
```

The first one is about the Rust that the referee was compiled for. If ours is newer than 1.101, write
`NEWEST_RUST=1.101.0` in front of `scripts/hunt.sh build`.

## What it does not see

- Code that is different but does the same, when bytes mean nothing. There is no comparison symbol by symbol, and there
  will be none: in an incremental build the code comes from rustc with its own state, every knob of our workspace shows in
  what a program prints or in what the compiler says, and the other hunt of the same night, which is not incremental,
  compares bytes.
- What `chispa test` says, and the commits that go through the hook of its guard: the hunts only put our cache in front
  of Cargo. Two other hunts ask the command in the same nights. [One](../../scripts/hunt_answers.py) reads from the disk
  whether all should pass: it is quick, and finds the kinds of files that do not count and what the guard lets through.
  [The other one](../../scripts/compare_answers.py) runs `cargo test` with the same words: it finds a wrong list of failures
  or number of tests, whatever the options, and a program that is old because only a part was built first.
- A mistake that the next edit repairs, with `--every` larger than one.
- Another compiler, without `--other-rust`.
- On Linux, an edit during a build of something that our cache shares there. A compiler can only wait in a crate that has
  a macro, and those are not shared.
- Downloaded packages with macros of their own, or whose build scripts read files or start anything but `cc` and `ar`.
- Processes that a system leaves running, unless they write where the target directory was. Nobody stops them.
- The same bits of a store going bad on another computer, where the directory has another path.
- More than two worktrees, or more than two commands at once.
- Mistakes that need other code than ours. Once a week
  [another script](../../experiments/0017-projects-nobody-had-tried/README.md#every-week) tries our cache in a large
  project of others.

`tests/fixtures/broken-wrapper.rs` is a cache with seventeen flaws to choose from. The tests check that each
of them is found and explained in a few steps, and that the same cache without any flaw is right to the
last byte. The long hunts take minutes: `cargo test -p chispa-referee -- --ignored`.
