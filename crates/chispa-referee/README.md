# chispa-referee

It looks for wrong answers in anything that builds Rust faster than Cargo: a cache, an engine or an
incremental setup. It makes the edits that caches get wrong, builds after each one, and compares with
a clean build of the same files, in the same path, by the stock tools. When something differs, it
finds the shortest way to it without help and writes a report that repeats it.

It shares no code with the comparison that Chispa makes of itself, so that one mistake cannot hide in
both.

```sh
chispa-referee run --system wrapper=target/release/chispa-rustc --seed 1 --steps 40
chispa-referee run --system stock                 # the control: it should find nothing
chispa-referee run --system mine.json --json      # for programs
chispa-referee replay referee-mine-1.json
```

It ends with 0 if nothing differs, 1 if something does, and 2 if it could not judge. `--help` has the
other options.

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
| `during-build` | Another edit arrives while the compiler works | Those who save a result under the name of what is there now |
| `killed` | The build dies, by the clock or in the middle of saving something | Those who show results that are not complete |
| `clean` | An empty target directory | Those whose store has something wrong |
| `move` | The worktree gets another name | Those who forget where something was built |
| `switch` | The work goes on in another worktree with the same store | The same, and those who mix both |
| `together` | The same edit in both worktrees, which build at once | Those who prepare two results in one place |
| `damage` | A bit changes in half of the files of the store, or in all of them | Those who do not check what they read |
| `full-disk` | There is no space left for the store (only macOS lets us do it) | Those who need to save, or save half of it |
| `errand` | An edit with another command of Cargo before and after it. The build waits for the second one or not | Those whose key lacks something that no build changes |
| `abandoned` | Cargo dies alone. Another edit is built, and only then its compilers go on | Those who write over what the next build made |
| `cleared` | Somebody empties the store in the middle of a build | Those who believe that what they saved is still there |
| `gone` | The target directory goes away right after a build, and has to stay away | Those who go on working in it when the build is over |

The errands are what people type between two builds: `check`, with all the targets or not, `clippy`, `doc`, `run`,
`--release`, another profile, `--target`, `--package`, `RUSTFLAGS`, `CARGO_INCREMENTAL` and `clean --package`. The
answer of each one is compared too, with that of the same command from nothing. [`src/errand.rs`](src/errand.rs) has the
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
others do, as looking for a file from their package upwards. One of its packages is where Cargo leaves what it
downloads. Nobody edits that one, and what can be stale is what its build script did with the variables that it reads
and a compiler of C.

Its program `app` prints one line for each of them, so that a wrong answer has a name. It also says where it was built,
so nobody else can have it. Another one, `tool`, does not, and a cache can give it to another worktree. Some knobs are
`quiet`: nobody tells Cargo that they matter. Cargo cannot notice those, so they come with an empty target directory,
and after every step Cargo itself is right.

With `--git <repository>` the versions are the commits of a repository, which is only read. Its programs are not run,
only its tests. It never downloads anything: `CARGO_HOME=<dir> cargo fetch` prepares a directory for `--cargo-home`.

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

[Every night](../../.github/workflows/referee.yml) it does that with other seeds, and with the incremental state that
the cache hands from one worktree to another.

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
| On a disk that writes whole seconds, a change in the same second is not seen | `old-disk` | `during-build` | 18 | nobody has measured it |
| Behind a link everything is taken for a download, and nobody asks what its macros read | `linked` | `edit` of `quiet-file` | 9 | nobody has measured it |
| Something comes back to a target directory that somebody has removed | `plain` | `gone` | 13 | nobody has measured it |
| A warning in generated code names the folder of another profile | `plain` | `errand`, another profile | 14 | nobody has measured it |
| A package that is not in the workspace says how another worktree gets to it | `nested` | `switch` | 6 | nobody has measured it |
| A warning sends people to a file that is not there | `plain` | `clean` | 9 | nobody has measured it |

The one of the link was made as on a machine where nobody sees what macros read, and the one of `gone` in
incremental builds.

One of the ten it cannot find: two toolchains with the same version and other sources of the standard library. All its
steps have the same compiler. The cache has a test for that one.

We also broke some things of our own:

| What we broke | Layout | Steps that show it | Seconds | By chance |
|---|---|---|---|---|
| What a macro found in a folder above one worktree is good for all | `nested` | `switch` | 12 | nobody has measured it |
| What the compiler remembers goes to others with the name of a file that they do not have | `plain` | `switch`, `clean` | 14 | nobody has measured it |
| Only the files of a folder count, and not which ones there are | `plain` | `edit` of `folder` | 8 | nobody has measured it |
| Nobody looks at the configuration of Clippy | `plain` | `errand`, Clippy | 9 | nobody has measured it |
| The `.d` files name the sources of another worktree | `plain` | `switch` | 11 | nobody has measured it |
| What is broken in the store is left out, and nobody says so | `plain` | `damage` | 7 | nobody has measured it |
| What comes from the store is as old as when it was made | `plain` | `clean` | 7 | nobody has measured it |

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

## What it does not see

- Code that is different but does the same, when bytes mean nothing. There is no comparison symbol by
  symbol.
- A mistake that the next edit repairs, with `--every` larger than one.
- Another compiler. All the steps have the same one, with the components that it has when it starts.
- Downloaded packages with macros of their own, or whose build scripts read files or start anything but `cc` and `ar`.
- Processes that a system leaves running, unless they write where the target directory was. Nobody stops them.
- The same bits of a store going bad on another computer, where the directory has another path.
- More than two worktrees, or more than two commands at once.
- Mistakes that need other code than ours, unless you give it a repository.

`tests/fixtures/broken-wrapper.rs` is a cache with fifteen flaws to choose from. The tests check that each
of them is found and explained in a few steps, and that the same cache without any flaw is right to the
last byte. The long hunts take minutes: `cargo test -p chispa-referee -- --ignored`.
