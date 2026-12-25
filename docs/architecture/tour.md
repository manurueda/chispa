# One edit, followed through the code

The map tells the story of [one edit](README.md#one-edit-from-start-to-end) in six steps. This is the same story with the code open: what happens at each step, which function does it, and what you see meanwhile. It takes about a quarter of an hour, and afterwards you know where to look for almost anything.

Each link opens the file where that function is, so look for its name there. `python3 scripts/check_docs.py` complains when one of them is not in its file any more. What they do was read in the code on 24 December 2026.

## The example

A workspace with three packages, the one that [our own tests](../../crates/chispa/tests/sharing.rs) use:

- `leaf`, a library with a function `add` and a few tests;
- `mid`, a library that calls `leaf::add`, with a test of its own in `mid/tests/outside.rs`;
- `plain`, a program with a test, which uses neither of the other two.

Somebody has asked `chispa test` here before, and stock Rust has confirmed it. Now they change the inside of `add`:

```diff
 pub fn add(a: u64, b: u64) -> u64 {
-    a + b
+    a + b + 1 - 1
 }
```

They save the file, and nothing happens, unless they have asked for [answers before the question](../rfcs/0000-command-line.md#answers-before-the-question). Then they type `chispa test`. This is what that edit costs on a Mac. On Linux [less is shared](../supported.md#machines), and rustc links the programs.

| What | What happens to it | Step |
|---|---|---|
| The library `leaf`, and the program with its unit tests | rustc compiles them | [6](#6-leaf-is-compiled) |
| The library `mid` | Nothing. What it sees of `leaf` is the same. | [7](#7-what-is-above-leaf-is-only-linked) |
| The other test programs with `leaf` inside | They are linked again, without rustc | [7](#7-what-is-above-leaf-is-only-linked) |
| The example in the documentation of `add` | rustdoc compiles it and runs it | [8](#8-the-tests-run) |
| `plain` and its test | Nothing, and the test does not run | [8](#8-the-tests-run) |
| The same command with stock Rust, later | All that Cargo wants, and every test | [12](#12-stock-rust-answers-in-a-copy) |

The test `what_an_edit_does_not_change_for_others_is_not_compiled_for_them` makes this edit, and checks which crates are compiled because of it.

## One program in several places

Nothing of ours is always running. There is one program, `chispa`, and the first thing that `main` does, in [`main.rs`](../../crates/chispa/src/main.rs), is to find out in whose place it is:

| Who starts it | How | What it is there | Where that begins |
|---|---|---|---|
| You, or an agent | `chispa test` | The command | [`cli::parse`](../../crates/chispa/src/cli.rs) |
| Cargo or `quick`, in the place of rustc | `chispa /…/rustc --crate-name leaf …` | The shared cache | [`chispa_cache::stand_in`](../../crates/chispa-cache/src/lib.rs) |
| rustc, in the place of the linker | `cc …`, which is a link to it | What links a program, so that it can be linked again | [`linking::link`](../../crates/chispa-cache/src/linking.rs) |
| Cargo, when `quick` has it build | In the place of rustdoc, or of whoever runs a test program | What tells `quick` how Cargo starts that one | [`by_cargo::helper`](../../crates/chispa-engine/src/quick/by_cargo.rs) |
| `chispa test`, once it has answered | `chispa _confirm …` | The process behind | [`confirmer::run`](../../crates/chispa/src/confirmer.rs) |

They talk to each other through files and locks, and the system frees the locks of whoever dies. [Why there is no daemon](../rfcs/0000-command-line.md#no-daemon).

## In front: until there is an answer

### 1. The command starts

[`main::answer`](../../crates/chispa/src/main.rs) hands the question to [`Asker::ask`](../../crates/chispa/src/ask.rs), with everything that we keep about this worktree, which [`Desk::open`](../../crates/chispa/src/desk.rs) has opened. If you only read one function, read `Asker::ask`: it is steps 2 to 10, in order.

If we cannot work there, for example outside a Git repository, the command says why, and [`plain::cargo`](../../crates/chispa/src/plain.rs) turns this process into Cargo.

### 2. The source gets a name

[`Desk::look`](../../crates/chispa/src/desk.rs) looks at two things at the same time:

- [`Worktree::snapshot`](../../crates/chispa-snapshot/src/worktree.rs) names the files: those that Git knows and those that are new, as they are on the disk now.
- [`Environment::observe`](../../crates/chispa-snapshot/src/environment.rs) names what is around them: the toolchain, the linker, the SDK, the variables that matter and Cargo's configuration outside the worktree.

Together with the command they are the [`verdict::Subject`](../../crates/chispa-verdict/src/verdict.rs) of the question. If any of it changes, it is another question. After this edit the files have a new name: `7f3a`.

### 3. Has somebody answered it already?

All the worktrees write in one book. [`Book::ask`](../../crates/chispa-verdict/src/book.rs) looks there for a verdict about exactly this, and [`Asker::reuse`](../../crates/chispa/src/ask.rs) says whether it will do. After a failure it usually does not: the tests run again, because whoever asks wants to read why.

Nobody has seen `7f3a`. So [`Answers::take_turn`](../../crates/chispa/src/answers.rs) takes the turn to find out. If somebody else asks the same here meanwhile, they read along, and there is one run.

### 4. Who answers

[`ask::choose`](../../crates/chispa/src/ask.rs) goes by the ledger. [`Ledger::choose`](../../crates/chispa-verdict/src/ledger.rs) takes the engine with the lowest [`Trust::error_limit`](../../crates/chispa-verdict/src/ledger.rs): the highest rate of wrong answers that fits what we have seen of it in this repository. One that has been wrong is not chosen until there is a new version of it, or somebody [trusts it again](../rfcs/0000-command-line.md#the-commands).

Here `quick` has been right 412 times of 412, so it is `quick`. Only `test` gets this far: for `check`, `clippy` and `build`, [`ask::candidates`](../../crates/chispa/src/ask.rs) has only stock Rust.

### 5. What has to be made again

[`Quick::ask`](../../crates/chispa-engine/src/quick/mod.rs) builds in a directory of its own, `target/chispa`, which [`place::find`](../../crates/chispa/src/place.rs) has found for it. So it never waits for your `cargo build`.

The first time, `quick` had Cargo build, in [`by_cargo::build`](../../crates/chispa-engine/src/quick/by_cargo.rs), and [`Lesson::learn`](../../crates/chispa-engine/src/quick/again.rs) wrote down what Cargo did: a plan with every part, and how each one is compiled. From then on [`again::build`](../../crates/chispa-engine/src/quick/again.rs) goes by the plan, and Cargo does not start:

1. [`Plan::check`](../../crates/chispa-engine/src/quick/plan.rs) looks whether Cargo would still do the same: the manifests, the names of the files that it looks for, the variables, and what the build scripts look at.
2. [`Work::new`](../../crates/chispa-engine/src/quick/make.rs) goes through the parts, the lowest first. [`Unit::is_good`](../../crates/chispa-engine/src/quick/unit.rs) sees that a source of `leaf` is not the file that rustc read: its size, its dates or its number on the disk are not the same. So `leaf` has to be made again, and what is above it has to wait and see. Everything of `plain` is as it was.

If only Cargo can do it now, there is a [`reason::Reason`](../../crates/chispa-engine/src/quick/reason.rs), and Cargo builds as the first time. With [a Cargo that we do not know](../supported.md#versions-of-rust) that is always so.

### 6. `leaf` is compiled

[`Task::run`](../../crates/chispa-engine/src/quick/make.rs) starts rustc as Cargo had started it, with `chispa` in its place. That process gets to [`serve::compile`](../../crates/chispa-cache/src/serve.rs), which asks these questions in this order:

| Question | Function |
|---|---|
| Is this a program, and is the one that is there already the one that would come out? | [`Unit::reuse_linked`](../../crates/chispa-cache/src/unit/link.rs) |
| Has somebody compiled this very text, in any worktree? | [`Unit::reuse`](../../crates/chispa-cache/src/unit/reuse.rs) |
| Or another one that is the same for rustc, because only a comment or a unit test has changed? | [`Unit::reuse_same`](../../crates/chispa-cache/src/unit/same.rs) |
| Is somebody compiling it at this moment? Then we wait for theirs. | [`Cache::flight`](../../crates/chispa-cache/src/cache.rs) |
| Is there room on this Mac for one more compiler? If not, we wait for that too. | [`Build::turn`](../../crates/chispa-cache/src/queue.rs), and in it [`Permits::ask`](../../crates/chispa-permits/src/permits.rs) |
| Is it a program, and does it only have to be linked again? | [`Unit::link_again`](../../crates/chispa-cache/src/unit/link.rs) |
| None of that. Then rustc compiles it. | [`Unit::compile`](../../crates/chispa-cache/src/unit/mod.rs) |

This `Unit` is not the one of step 5. Here it is one thing that rustc is asked for, and there it is a part that is built already.

Now and then something else comes before all of them: [`serve::check`](../../crates/chispa-cache/src/serve.rs) has rustc compile again something that is in the cache, to see whether the cache is right.

For `leaf` it is the last one. Afterwards [`Unit::keep`](../../crates/chispa-cache/src/unit/keep.rs) puts what came out in the store, for the other worktrees, and [`serve::write_down`](../../crates/chispa-cache/src/serve.rs) adds a line to the journal: `leaf` was compiled, because `leaf/src/lib.rs` changed.

The next step depends on something that happens before rustc has ended. It finishes the metadata of a library before its code, and that is all that other crates see of it when they are compiled. [`Unit::ready`](../../crates/chispa-cache/src/unit/mod.rs) hears when they are there, and [`edge::edge`](../../crates/chispa-edge/src/edge.rs) reads in the source what this version shows to others. The inside of `add` is not part of that, so it shows the same as before. Then [`Unit::lend`](../../crates/chispa-cache/src/unit/mod.rs) puts the metadata that the others have already seen in the place of the new ones. That is only good for an answer that somebody confirms later: [why](identity-and-keys.md#stopping-early).

### 7. What is above `leaf` is only linked

As soon as others can see `leaf`, [`Work::next`](../../crates/chispa-engine/src/quick/make.rs) looks again at what was waiting. The rule is in [`Units::with`](../../crates/chispa-engine/src/quick/unit.rs):

- **A library goes by what those below it show.** For `mid` that is the same as before. So it is as good as it was, and nobody starts rustc for it.
- **What is linked goes by their code.** So the test programs with `leaf` inside wait until rustc has ended, and have to be made again. For each one `chispa` starts once more in the place of rustc. This time [`Unit::link_again`](../../crates/chispa-cache/src/unit/link.rs) sees that rustc would only repeat itself, and [`chispa_link::repeat`](../../crates/chispa-link/src/lib.rs) links the program with the new `leaf`.

If more than one can be made, first comes what most of the others wait for.

Meanwhile you read what Cargo would say. That includes `Compiling mid`, although nothing of `mid` is compiled.

### 8. The tests run

[`Early::built`](../../crates/chispa-engine/src/quick/early.rs) starts a test program as soon as it can, while others are still being built. Cargo stops at the first one that fails, so [`Early::stops_at_a_failure`](../../crates/chispa-engine/src/quick/early.rs) keeps back what comes after one that failed the last time. If one fails, [`Early::look`](../../crates/chispa-engine/src/quick/early.rs) says at once which tests it was. When they all are built, [`Program::known`](../../crates/chispa-engine/src/quick/mod.rs) sets apart those that nothing has touched since they passed: the ones of `plain`.

[`Queue::run`](../../crates/chispa-engine/src/quick/queue.rs) runs the rest at the same time, up to one for every two cores. If one fails while others are running, its tests that failed run again alone before anybody believes it, and all of it does if they do not fail in the same way then. And before it starts one, [`Runner::run`](../../crates/chispa-engine/src/quick/past.rs) asks [`Runs::known`](../../crates/chispa-cache/src/runs.rs): the same program may have passed in another worktree, where everything that it looked at was as it is here.

### 9. You have an answer

[`Snapshot::changed_since`](../../crates/chispa-snapshot/src/snapshot.rs) looks at the files once more. If somebody has saved something meanwhile, nobody can say which source this answer is about, so it all starts again, once. A file that came and went meanwhile [is not seen here](correctness.md#promises).

If not, it is a verdict, a provisional one: [`Verdict::answered`](../../crates/chispa-verdict/src/verdict.rs). [`confirm::write_down`](../../crates/chispa/src/confirm.rs) puts it in the book, and [`show::News`](../../crates/chispa/src/show.rs) is what you read, on standard output. What Cargo and the tests say goes to standard error.

```text
PROVISIONAL  passed, 6 tests (1 from before), says quick 1.100.1
Keep working. Do not commit, push or release until it is confirmed.
```

### 10. Somebody stays behind

[`ask::try_to_take_note`](../../crates/chispa/src/ask.rs) adds a line to the diary of this worktree, with [`Diary::add`](../../crates/chispa/src/diary.rs): which source was answered, whether the edit is of a risky kind ([`policy::is_risky`](../../crates/chispa-verdict/src/policy.rs)), and how often this engine has to be confirmed. After 412 right answers, that is one of every five edits: [`Trust::confirm_every`](../../crates/chispa-verdict/src/ledger.rs).

Then [`confirmer::send_for`](../../crates/chispa/src/confirmer.rs) takes the lock of whoever is in charge of confirming here, starts `chispa _confirm` with that lock in its hands, and does not wait for it. If somebody has the lock already, they will read the diary. `chispa test` ends with 0, and you go on.

## Behind: until it is confirmed

### 11. When it is worth it

[`confirmer::run`](../../crates/chispa/src/confirmer.rs) reads the diary, and [`History::decide`](../../crates/chispa-verdict/src/policy.rs) says what to do. With the trust that `quick` has here, 50 seconds have to pass without a question about another source. After a risky edit it would be 10, and an engine without a record is confirmed at once. If you do ask about a newer source, that is the one that counts now, and this one is left behind. [The other reasons](verdicts.md#when-to-confirm).

Then [`Confirmer::wait_for_turn`](../../crates/chispa/src/confirmer.rs) asks for one of the few places that there are for confirmations on the whole Mac. If the files are not those of `7f3a` any more, there is nothing to confirm, and the process ends.

### 12. Stock Rust answers, in a copy

[`Shadow::update`](../../crates/chispa-snapshot/src/shadow.rs) brings a copy of the worktree to `7f3a`, and writes only the files that differ. [`There::ask`](../../crates/chispa/src/confirm.rs) runs the same command there with stock Cargo and a low priority, so you can go on editing.

It goes through the same shared cache, with stricter rules. The shortcuts of steps 6 and 7 are only for whoever has a certain variable, and [`sharing::relink`](../../crates/chispa/src/sharing.rs) sets it only for `quick`. Without it, [`Unit::reuse_one`](../../crates/chispa-cache/src/unit/reuse.rs) gives nothing but what rustc made of this very text. So:

- **The library `leaf`** is there already. Step 6 has kept what rustc made, and not what it lent to the others.
- **The library `mid`** is not, because `quick` had no need for it. Stock Cargo compiles whatever is above an edit, so rustc compiles it now. If we were wrong about what the edit shows to others, this is where it comes to light.
- **Every test runs,** also the one of `plain`.

What it prints goes to a file, `confirmation.log`, next to the diary.

### 13. The two answers are compared

[`Court::settle`](../../crates/chispa/src/confirm.rs) gives both answers to [`trial::judge`](../../crates/chispa-verdict/src/trial.rs), and [`compare::compare`](../../crates/chispa-verdict/src/compare.rs) goes through them, test by test. They say the same about the same tests: an `Agreement`. If a test had ended in two ways, both sides would run it again, up to three times, before anybody is blamed.

[`confirm::write_down`](../../crates/chispa/src/confirm.rs) puts the confirmed verdict in the book, and [`Ledger::record`](../../crates/chispa-verdict/src/ledger.rs) counts 413. The process looks at the diary once more, with [`Diary::leave`](../../crates/chispa/src/diary.rs). Nothing is left to confirm, so it ends.

### 14. You hear of it

Good news does not interrupt you. `chispa status` says it when you ask, with [`known::status`](../../crates/chispa/src/known.rs):

```text
CONFIRMED  passed, 6 tests, says stock 1.100.1
    That is about `test`.
```

If you do not want to wait for the pause, `chispa wait` does steps 12 and 13 in front of you: [`known::wait`](../../crates/chispa/src/known.rs), and in it [`confirm::confirm_in_front`](../../crates/chispa/src/confirm.rs). The commit hook gets to [`guard::guard`](../../crates/chispa/src/guard.rs), and [`Verdict::allows_commit`](../../crates/chispa-verdict/src/verdict.rs) lets this one through: it is confirmed, it is about exactly what is staged, and it ran every test.

## If it goes another way

| What happens | What we do | Where |
|---|---|---|
| Stock Rust says something else | The next command tells you, whatever you ask. There is a report for the authors of the engine, which stays on your Mac, and that engine is not chosen here any more, as in step 4. | [`Book::alarms`](../../crates/chispa-verdict/src/book.rs), [`confirm::write_report`](../../crates/chispa/src/confirm.rs), [`Ledger::choose`](../../crates/chispa-verdict/src/ledger.rs) |
| A program cannot be linked, because the edit did change something for others | It is all built again without that shortcut | [`Asking::quick`](../../crates/chispa/src/ask.rs), [`relink::undo_relinks`](../../crates/chispa-cache/src/relink.rs) |
| The engine cannot tell | Stock Rust answers there and then | [`Asking::second`](../../crates/chispa/src/ask.rs) |
| Something of ours fails in the place of rustc | rustc runs as if we were not there | [`alone::run`](../../crates/chispa-cache/src/alone.rs) |
| While it is being confirmed, somebody asks about a newer source | It stops, unless it is nearly done or too much has gone by without a confirmation | [`Confirmer::while_it_matters`](../../crates/chispa/src/confirmer.rs) |

## Look at it on your Mac

In a project of yours, ask something, edit, ask again, and then:

| To see | Look at |
|---|---|
| Who answered, why Cargo had to build if it had to, what did not run and what stock Rust is going to do | `chispa explain` |
| Who could have answered, and how often each one was right | `chispa engines` |
| How many crates were compiled, and why | `chispa cache`. For each one, the last lines of `journal`, in the directory that it names. |
| What was asked and confirmed in this worktree | `diary`, in one of the folders of `worktrees`, in [the directory of the verdicts](README.md#where-things-live) |
| What stock Rust printed, the last time that it confirmed something behind | `confirmation.log`, next to it. If `chispa wait` took over, there is only the beginning, and `wait` shows the rest only if the tests did not pass. |

Or have our tests do it, in this repository: `cargo test -p chispa --test sharing what_an_edit_does_not_change`.

The 412 answers and the name `7f3a` are invented, and the pauses were taken from the code. On 24 December 2026 we typed these commands on Linux, with this edit in a workspace much like this one. The lines on the screen were like the ones here, with 5 tests, because it had one less. Nobody has done that on a Mac yet.

## Where to go next

- **Why it is like this:** [verdicts](verdicts.md), [sharing](sharing.md) and [keys](identity-and-keys.md). [Correctness](correctness.md) says how we look for mistakes.
- **What each crate does:** [the table](README.md#crates). The first lines of each `lib.rs` say how it works.
- **Something to do:** [what is ready to start](../../DELEGATION.md#ready-to-start-today).
