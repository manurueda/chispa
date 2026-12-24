# RFC 0000: The engine interface

- **Status:** draft
- **Author:** Manu Rueda, with Claude
- **Opened:** 2026-12-23
- **Work packages:** WP-202

## The problem

The tools that answer fast are young. They change every day, they crash, and [any of them can disappear](../decisions.md). If Chispa knew how each one works, every change of theirs would be one of ours, and nobody else could add an engine. The answers have a problem too: a tool that is not sure and says *passed* is worse than no tool, and most of them have no way to say that they are not sure.

Cargo's own output cannot be the common language. Its JSON says what does not compile, and nothing about each test. What happened to the tests is text for people, which can change with any version.

## The proposal

An engine does two things. It says who it is, and it answers one question about the files that are on disk now. It can be a program of its own or a few lines inside Chispa, and the rest of Chispa cannot tell which.

[Adding an engine](../adding-an-engine.md) has the command line and every line that an engine may print, with examples. This document does not repeat them. It says why they are like that, and what Chispa does with them.

### What it is asked

One question has the worktree, the directory where the person is, what to do (`check`, `clippy`, `build` or `test`), Cargo's arguments as somebody typed them, and optionally where to build and [a name for the tools around it](#when-quick-does-without-cargo). The code is [`engine.rs`](../../crates/chispa-engine/src/engine.rs).

**Where to build.** Each engine has a directory of its own in every worktree, and [another one](../architecture/verdicts.md#snapshots) in the copy where stock confirms. Those that keep rustc's front end read and write the same files as Cargo, under the same names. In one directory, an engine could find what stock has built and run that, or the other way round, and then two answers that agree prove nothing. The price is that the first build of each engine begins from nothing, also in the copy, where it only builds if a test is in doubt. Only stock builds where `cargo` does. A test that looks for a program in `target/debug` finds there the one of stock, or none.

`--again` means: run also what has not changed since the last time. A person can ask for it, and Chispa always does when it confirms something or runs a test again, because what somebody remembers from before proves nothing now.

An engine of ours gets one thing more: the names of the test programs that have to run in any case, because some test in them is [unstable, depends on the place, or was remembered wrongly](0000-what-a-verdict-is.md#when-two-answers-are-not-the-same). The engines of others do not get that list. Those that remember something would need an argument for it, and none has asked for one.

A question can also carry variables, which an adapter finds in its environment. `CHISPA_PRIORITY` is for [our shared cache](0000-shared-cache.md) and says that nobody is waiting for this answer. Whoever does not use that cache can ignore it. The program that takes the place of rustc is only for `stock` and `quick`. The other engines have their own ways to reuse what is compiled, and would lose them.

**How many things to do at once.** The compilers of `stock` and `quick` ask for [a turn](../architecture/sharing.md#threads) one by one. Those of the other engines do not, and each of them would take the whole machine. So Chispa asks for the engine as a whole, when it starts. If others are at work, it gets its share of the cores in `CARGO_BUILD_JOBS` and `RUST_TEST_THREADS`. Cargo and Rust's test programs already go by them, so an adapter that starts a Cargo has nothing to do. If nobody else is at work, or if the person has chosen how many, we say nothing.

That is the only limit that an engine hears about. We [left out](#what-we-considered-instead) memory and time.

### What it answers

Five kinds of line, one more than [the chapter](../architecture/verdicts.md#engines) shows. The fifth is `error`. Two refusals can only be [compared](0000-what-a-verdict-is.md#when-two-answers-are-not-the-same) by their code and their place, so an engine has to say both.

Some fields exist for one reason only:

| Field | Reason |
|---|---|
| `describe`, in every answer | The version that ran may not be the one that somebody chose, and trust is counted for each version |
| `program` of a test | Two programs of one workspace can have a test with the same name |
| `cached` of a test | So that a result from before is never shown as one from now |
| `tests` of `done` | If a line is lost on the way, the numbers do not match |
| `cpu_seconds` of `done` | [V7](../architecture/verdicts.md#rules): the work is counted |
| `exit_code` of `done` | So that `chispa test` can end like `cargo test`. An engine leaves it out if it is not sure. |
| `warnings` of `done` | So that a known answer with warnings runs again, and whoever asks can read them. Whoever leaves it out has not looked. |

`exit_code` has a second use. If an engine cannot tell and yet knows how Cargo would end, it was Cargo itself that refused the command, as with a package that does not exist. Asking stock would only say the same again, so nobody asks it.

### When it is not an answer

The whole answer becomes *cannot tell*, with the reason, in these cases. None of them ever becomes *passed*.

| What Chispa sees | Why it does not believe the rest |
|---|---|
| A line that says `unanswered` | The engine says so. It wins over anything else that it says. |
| A line that is not one of the five | It may have been important |
| Something after `done` | It had not finished |
| No `done` | It died, or somebody stopped it |
| No `describe` | Nobody can trust an answer from nobody |
| `done` counts other tests than those that were named | A line was lost |
| `done` says that it passed, and an error or a failed test came before | It contradicts itself |
| It did not start, or a signal ended it | It may have concluded something, and not everything it started was done |
| It calls itself `stock` | [Nobody can](0000-what-a-verdict-is.md#who-may-change-it-and-where-that-is-written) |

Then the command asks stock, and says why.

There is no number for the version of this protocol. A field that nobody knows is ignored, so adding one is free. A kind of line that nobody knows makes the answer *cannot tell*, so adding one costs a wait with an older Chispa, and never a wrong answer.

### Two kinds of engine

| | Behaves like Cargo | A program in the `PATH` |
|---|---|---|
| What it is | A few fields in [`cargo/mod.rs`](../../crates/chispa-engine/src/cargo/mod.rs): the program, its flags and variables, and its limits | An executable called `chispa-engine-NAME` |
| Who turns its output into lines | Chispa, in the same way for all of them | The program itself |
| Who knows when it cannot tell | Its limits: what it is never asked, which words in its output mean that the problem is its own, and whether a test that fails means anything | The program itself |
| Who can add one | Whoever changes Chispa | Anybody |

If two programs in the `PATH` have the same name, the first one wins, as in a shell. No program replaces an engine of ours.

These exist today:

| Engine | It is there if | What it is not asked, and why |
|---|---|---|
| `stock` | Always | Nothing. Its answers are final. |
| `quick` | Always | `check`, `clippy` and `build`. It is stock Rust that runs all the test programs at once, and not those that nothing has touched. After an edit in a source that it knows, it does not start Cargo either ([below](#when-quick-does-without-cargo)). If the project already chooses who starts its tests, or its own rustdoc, it cannot tell. |
| `ohm` | rustup has a toolchain called `ohm` with its version in it | Nothing |
| `forge` | `~/.forge/bin/forge` says that it is Forge. Foundry has a program with that name too. | `build` and `test`, because the released version [can generate wrong code](../evidence.md#fast-compilers), and `clippy`. It checks, and stock rustc compiles the macros. |
| `cranelift` | Some nightly has the component. The newest one is used. | `check` and `clippy`, where it would gain nothing. A test that fails does not count, because there a panic does not clean up after itself. |

### When `quick` does without Cargo

To find out what there is to compile, Cargo reads every manifest, chooses versions and looks at everything that was built. Then it starts each test program and each documentation test through us, one after another. In a large workspace that takes seconds. So while Cargo builds, `quick` writes down what it finds and what it does: what it leaves, what that was made of, how it starts rustc for each crate of the person, and how each test starts.

The next time that somebody asks the same, `quick` looks at what has changed:

- **Nothing.** Cargo would find the same, and the tests can start.
- **Sources that were already there.** `quick` starts rustc itself, as Cargo did, for the crates that have them. Cargo goes by dates, so it compiles everything above those again. `quick` goes by what there is: a library is only compiled again if one that it uses shows something else now, and a program is only linked again if some code in it is different. [`make.rs`](../../crates/chispa-engine/src/quick/make.rs) does it.
- **Anything else.** Cargo builds.

If a source does not compile, people read what they would read with Cargo, and whatever was being made is made again the next time. That is only for mistakes that rustc finds in a source. If it crashes, if the linker fails or if a library cannot be read, it can be about how we have started it, so Cargo builds and has the last word.

It has to be a very good reason not to ask Cargo, so the question is the other way round: [`reason.rs`](../../crates/chispa-engine/src/quick/reason.rs) is the whole list of what makes Cargo build, and in doubt there is always one. These are the ideas behind it:

- The same question means the same arguments and directory, and the same tools and settings around the source. For those a question can carry a name, `around`, which is a secret of the person. Whoever asks without it always gets Cargo. Arguments that we do not know are for Cargo too.
- Each terminal and each agent has variables of its own, such as `TERM_PROGRAM`, `PATH` or `SDKROOT`. If they counted, each one would begin again from nothing. So a question is the same whatever they have, and `around` says which variables are not in its name. A build can read one of those all the same, with `option_env!` or because a build script says that it looks at it. Then a hash of what it saw is in its note, and with another value rustc makes it again. For a build script, or for something that Cargo has downloaded, Cargo builds.
- What decides which programs there are cannot change: manifests, lock files, configurations, the names of sources and of directories. A new empty directory counts, because it can be a member of the workspace without a manifest, and that is an error.
- What Cargo compares by date, we compare by size, date and identity. A source that changed after rustc had started counts as changed. What a build script looks at is read in what it printed, as Cargo does, and if that cannot be known, Cargo builds.
- Next to each thing that was built there is a note of what it was made of: sources, libraries, tools, variables and settings. So it does not matter which question made it last. What was made with an older library is made again, and if a file is not the one of its note, Cargo builds.
- rustc starts as Cargo started it: the same arguments, directory and variables, and the same program in its place. If a manifest or a configuration has changed since then, nobody knows whether that is still right, so Cargo compiles the crate the first time that somebody edits it. What somebody has built there without us, such as an older Chispa, is compiled once more by Cargo after the first edit, so that we hear how.
- Only Cargo knows what to do with what a build script says. So if somebody edits one, or something that one looks at, Cargo builds.
- Cargo never takes for its own what we have made. Before rustc starts, we delete what Cargo had noted of that crate, so it makes it again the next time that it runs. The same happens if somebody stops us halfway. With the cache that costs little.
- We know all this from the sources of Cargo, up to [the last version that we have read](../supported.md#versions-of-rust). A newer one is always asked, because it may have one more reason.
- We hold the locks that Cargo holds, so nobody builds there meanwhile. If somebody is building, `quick` waits for them, as Cargo would. If it left that to Cargo, Cargo would make again what `quick` has just made for the other one, whose tests may be using it.
- The locks are gone when the tests run. If a test program fails, and it or a library that it was built from is not what the build left, somebody has built there since then. That failure says nothing about the source, so `quick` cannot tell.

If any of our notes is damaged, or is from another version, it is as if it was not there. All of this needs a Cargo that gives each crate a directory of its own. We have seen 1.100.1 do that, and 1.96.1 not. With one that does not, Cargo always builds.

### How `quick` tests the documentation

rustdoc makes a program for each example, and links all the libraries into every one. For the edition of 2024 it does it in another way: it compiles all the examples together, once, and starts that program again for each of them, so nothing that one does is there when the next one starts. From Rust 1.94 on it can do the same for the older editions, with an option that is not stable yet, `--merge-doctests=auto`. `quick` uses it.

| What was tested | Each one by itself | Together |
|---|--:|--:|
| tokio 1.55.0, 756 examples | 128 s | 15 s |
| tokio-stream 0.1.19 and tokio-util 0.7.20, 170 examples | 38 s | 5 s |

*Measured, one run of each: processor time of Cargo and all that it starts, with the libraries already compiled, Rust 1.100.1 on an Apple silicon Mac that had much else to do. For how long somebody waits, we have no figures from a quiet machine yet.*

What does not compile together, rustdoc compiles apart by itself. The rest is the same for almost every example, and these are the exceptions:

| An example that | What happens |
|---|---|
| Says what its own module is called, or looks at `RUSTC_BOOTSTRAP`, the variable without which a stable rustdoc does not take that option | It fails, and one that fails is compiled apart before `quick` believes it. If it passes then, the next twenty times it is apart from the beginning. |
| Must not compile, because it uses something that is not stable | The same |
| Uses something that is not stable, and should compile | It passes, and it should not. Stock says so. |

If the person has chosen their own rustdoc, or has given `RUSTC_BOOTSTRAP` a value, nothing of this happens.

### The text that nobody promises

Cargo does not say in its JSON which test program it starts or how each test ended, and stable Rust has nothing better than text. So all the engines that behave like Cargo depend on these, which are not a stable format:

- the lines of Cargo `Running …`, `Doc-tests …` and `error: test failed, to rerun pass …`;
- the lines of a test program `test NAME ... ok` and `test result: …`, and the names below `failures:`.

The totals check the names. If they do not match, because a test wrote in the middle of a line, as with `--nocapture`, Chispa keeps how many there were and the names of those that failed, which come again at the end. If there are no totals, because the program crashed, it keeps only whether the program as a whole passed.

### What an engine has to respect

`chispa engines try NAME` puts one through some rules, each on a small project of its own. [`kit.rs`](../../crates/chispa-engine/src/kit.rs) has them, and the guide says [which are easiest to break](../adding-an-engine.md#the-rules). An engine may say that it cannot tell in any of them except one: a plain project. If it cannot answer even that, it is of no use.

An engine that keeps all the rules is not right because of that. It only has manners. Whether it is right is what [the ledger](0000-what-a-verdict-is.md#trust) counts.

## How it fails

| What happens | What it does | How it is noticed |
|---|---|---|
| The engine crashes halfway | *Cannot tell*, and stock answers | The command says that it asks stock, and why |
| The engine never ends | In front, nothing stops it by itself. Ctrl-C kills it with its whole process group. Behind, where stock confirms, it is over after [half an hour without a word](../architecture/verdicts.md#sharing-one-machine). | Somebody waits, or `chispa explain` says it |
| It never ends when it has to say who it is | Before each `chispa test` all the engines are asked that, so after 10 seconds it is stopped and does not answer this time | `chispa engines` says that it did not say who it is |
| A full disk | An answer that is cut is not an answer. An engine that takes its own trouble for a failure of the program will say `failed`. | Stock contradicts it |
| Two clients at once | Two processes of the engine run, perhaps in the same target directory. Those that behave like Cargo wait for its lock. The others have to take care of it. | It depends on the engine |
| A hostile build script | It runs with your permissions, as with Cargo. An adapter that lets the output of a script through to its own can be made to say anything, which is why everything for people goes to standard error. | Stock contradicts it, unless the script [forges that too](0000-what-a-verdict-is.md#how-it-fails) |
| An engine newer than Chispa | Fields that nobody knows are ignored, and a new kind of line is *cannot tell* | Stock answers more often than it should |
| Somebody updates the engine between its answer and the confirmation | If a test is in doubt it cannot run again with the same engine, so we know as much as before | `chispa explain` has the reason |
| The text of Cargo or of a test program changes | Tests are lost, and the program as a whole still passes or fails | The kit fails for `stock` itself |

## What we considered instead

- **Do nothing.** Each person learns the command of each engine, and compares by eye. It works for one engine and one afternoon.
- **Load engines as libraries.** It would save starting a process. A crash of theirs would then be ours, and each version of each engine would have to be compiled with us.
- **Cargo's JSON as the language.** It exists and it is stable. It has no tests, and no way to say *I do not know*.
- **The JSON of libtest.** It has the tests, only on nightly.
- **A conversation with a process that stays,** as editors have with language servers. An engine that keeps itself in memory can do that behind its adapter without us. If starting an adapter ever takes a visible part of an answer, this comes back.
- **A limit of memory in the question.** A compiler cannot be told to use less. What helps is to start fewer at once, and that is a number of threads.
- **A limit of time in the question.** The engine would have nothing to do with it, because Chispa can stop it without asking. And nobody can say how long an answer may take: a test that hangs with an engine hangs with Cargo too. In front there is somebody who sees it. Behind there is not, so there is [a limit](../architecture/verdicts.md#sharing-one-machine).
- **A version number in `describe`.** With the two rules about what nobody knows, there is nothing yet that a number would decide. The first time that a line has to change its meaning, there will be.

## Evidence

- The tests put [`stock`](../../crates/chispa-engine/tests/kit.rs), [`quick`](../../crates/chispa/tests/quick.rs) and the example of the guide through all the rules. An engine that lies in nine ways is caught by a rule that is about each lie. The ninth, not stopping, takes long, so that test only runs if somebody asks for it.
- Ohm, Forge and Cranelift have never run under this interface. The tests have scripts in their place. If a real one prints something else, this changes, and more likely its limits than the lines.
- No adapter for Blaze or rustd exists. Until there is one, nothing shows that five kinds of line are enough for an engine that is not a Cargo.

## Migration and exit

Nobody depends on this yet. An engine is added by installing a program and removed by deleting it. What it has earned stays in the ledger, under its name and version.

If the interface turns out to be wrong, the engines that behave like Cargo do not notice, because only Chispa sees their lines. The programs of others would have to change, so it is better to find out before there are many.

## Open questions

1. How long may an engine take to say who it is? It should be a small fraction of the fastest answer.
2. `checks_borrows` and `targets` decide nothing outside the kit. Should an engine without a borrow checker ever go first?
3. A program that says `unanswered` with an `exit_code` keeps stock from being asked. Should only our own engines be able to?
4. An engine is found by the name of its file, and the ledger uses the name that it gives itself. Should they have to be the same?
5. An engine hears its share of the threads once, when it starts. If the others end, it goes on with that. Is it worth telling it?
