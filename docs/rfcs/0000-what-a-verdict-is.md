# RFC 0000: What a verdict is

- **Status:** draft
- **Author:** Manu Rueda, with Claude
- **Opened:** 2026-12-23
- **Work packages:** WP-201

## The problem

A fast engine answers before anybody knows whether it is right. If a person or an agent reads *passed* and misses *provisional*, they commit something that stock Rust refuses, and the tool that had to save them time has done harm. Agents and commit hooks will depend on these words, so changing later what one of them means breaks all of them at once.

[The chapter about verdicts](../architecture/verdicts.md) has the idea, the states and the [rules V1 to V7](../architecture/verdicts.md#rules). It leaves open who may turn one state into another, what a program reads, what a commit may rely on, and what to do with answers that its table does not mention. This document closes those. It describes what the code in [`crates/chispa-verdict`](../../crates/chispa-verdict/src/lib.rs) does today, and says where that is not what the chapter says.

## The proposal

### What a verdict is about

Three things together. If one of them changes, it is another verdict.

- The **snapshot**: the name of the source, made only of what its files contain.
- The **environment**: the name of what is around it. Toolchain, linker, SDK, system, Cargo's configuration, the variables that could change a result, and what Git ignores around the source, such as a `.env` or data that somebody has downloaded. Caches do not count, nor what editors and agents leave, nor what changes whenever the tests run, as the log of a server does.
- The **command**, with the directory where somebody typed it. `chispa test` and `chispa test -p parser` have a verdict each.

### Seven words

Inside there are the five states of [the chapter](../architecture/verdicts.md#the-life-of-a-verdict). Outside there is one word, which also says how it went:

| Word | Who has spoken | What it allows |
|---|---|---|
| `provisional_pass` | A fast engine: it passes | Go on working |
| `provisional_fail` | A fast engine: it does not | Look at what fails, knowing that nobody has confirmed it |
| `confirmed_pass` | Stock: it passes | Commit, if what was asked is [every test](#what-a-commit-may-rely-on) |
| `confirmed_fail` | Stock: it does not | Fix it |
| `contradicted` | Both, and the engine was wrong | Stop, and go by what stock says. It may be that only the engine failed, and then there is nothing to fix. |
| `superseded` | A fast engine, about another source | Ask again |
| `unanswered` | Nobody could tell | Wait for stock |

Nothing says only that it passed. In the code a verdict has no `passed()`, and the only way to give one to a program is the message [below](#what-programs-read), which has the word.

### Who may change it, and where that is written

| From | To | Who causes it | What is written |
|---|---|---|---|
| | Provisional | An engine that is not stock answers | The book, with who was told. The diary of the worktree, and [somebody is sent](0000-command-line.md#no-daemon) to confirm it. |
| | Unanswered | The engine cannot tell, or [breaks a rule](0000-engine-interface.md#when-it-is-not-an-answer) | The book. The command then asks stock at once, so people rarely see this one. |
| | Confirmed | Only stock was asked, and it answered | The book |
| Provisional | Confirmed or contradicted | Stock answers about the same subject, and the [comparison](#when-two-answers-are-not-the-same) decides. Behind, or in `chispa wait`, `chispa guard` or `chispa test`. | The book, the ledger, the list of unstable tests and, after a contradiction, a report. |
| Provisional | Superseded | Whoever confirms finds a newer source, and no worktree that asked still has this one | The book, with the name of the newer source |
| Superseded | Provisional | Somebody asks again about exactly that source | The book |
| Unanswered | Confirmed | Stock answers alone | The book. There is nothing to compare, so the ledger does not change. |

The last but one is not in the chapter, where *superseded* is an end. Whoever undoes an edit or goes back to a branch has that source again, and the answer was about it.

Everything else is refused. Three rules hold the table up:

- **Only stock confirms.** The answer has to come from the engine called `stock`, in the version that `rustc` gives in that directory, and stock must have run everything itself. Stock is whatever `cargo` is there, with the project's own configuration. If there is a cache in front of rustc, its mistakes are confirmed too, and [ours is there](0000-shared-cache.md#the-confirmation-uses-it-too) unless somebody turns it off. V2 accepts that, and [the referee](../architecture/correctness.md#edit-fuzzing) hunts them.
- **Nobody can pose as stock.** An engine that gives itself that name has not answered.
- **What stock said stays.** Something less sure never replaces it. A newer answer of stock does, because a test may change its mind.

### When two answers are not the same

The [table of the chapter](../architecture/verdicts.md#comparing-two-answers) holds. It leaves these cases open:

| Case | Rule | Why |
|---|---|---|
| Both refuse the program, for different reasons | Confirmed, and it earns no trust | That it does not build is true. But a compiler often stops before it reaches what the other one reports. |
| The same error in other words | It is the same if place and code are the same, and one error in common is enough. Without codes, the place decides. | Words change with every version |
| A test that only one side ran | If both conclude the same, confirmed without trust. If that test is why they do not, different behaviour. | An engine that quietly runs fewer tests should not earn anything |
| Ignored tests | The same as absent | They claim nothing |
| Two tests with one name in one program | They stand together, and the name fails if one of them fails | Nobody can tell them apart |
| One side knows only how a whole program ended, or does not say in which program a test lives | Both are compared at that level | It is the most that both say |
| The engine reused a result | It is a claim like any other | Claims are what we check |
| Stock reused a result | Stock has said nothing | It was not checked now |
| While compiling, stock does not find a file or a variable that the engine found | Not comparable, so still provisional | Stock works in a copy. That says something about the copy, and nothing about the engine. |
| Only the exit codes differ | The same | They are for people and scripts |

What a compiler refuses is not tried again. Tests are, because one run of each side cannot tell wrong code from an unstable test. Both run the ones in doubt again, in the same copy, up to three more times:

- If a test changes its mind on either side, in the same place and in the same way, it is **unstable**. It is no evidence for or against the engine, and it is remembered for 30 days in that repository.
- If the engine always says one thing about it where somebody asked and the other one in the copy, it **depends on the place**, as with a socket whose path is too long there. That is no evidence against the engine either.
  - If stock fails it in the copy, it fails, and the answer says that it passed where somebody asked. The next answers about that source say the same, unless somebody asks stock there, with `chispa test --engine stock`: that is the last word.
  - If it fails where somebody asked and stock passes it in the copy, stock has not seen it fail, and nobody can say that it passes. So the engine runs everything there once more. If the test passes now, it is unstable. If not, we know as much as before, and `chispa test --engine stock` has the last word. That run only happens in front, in `chispa wait` or `chispa guard`: behind, nothing runs in anybody's files.
  - Nobody believes what is remembered about it for 30 days in that repository. It is not in the list of the unstable ones, because then it would not count any more.
- What was asked is how all the tests end together. If stock ends one in another way when it runs without the others, **it depends on the way**, and from then on everything runs again.
- What the engine only remembered from before was not a run. If the test runs now with the engine, and always says something else, it has not changed its mind: the memory was wrong. That counts against the engine, and for 30 days nothing that anybody remembers about that test is believed in that repository.
- For whoever asked, a test that stock passes at least once passes, if everything ran that time. One that stock never passes fails, also if it is unstable. So the mark can take the blame off an engine, and never turns a failure into a pass.
- If each side always says the same, and not what the other says, the engine is contradicted.
- If they cannot run again on both sides, we know as much as before.

### Twenty-five examples

The command is `chispa test` and the source has not changed, unless the row says something else.

| | The engine | Stock | Verdict | May be committed |
|---|---|---|---|---|
| 1 | Passes | Not yet | `provisional_pass` | No |
| 2 | One test fails | Not yet | `provisional_fail` | No |
| 3 | Cannot tell: inline assembly | Not yet | `unanswered` | No |
| 4 | Says that it passed, and then a signal kills it | Not yet | `unanswered` | No |
| 5 | Passes, and calls itself `stock` | Not yet | `unanswered` | No |
| 6 | Passes | The same tests pass | `confirmed_pass` | Yes |
| 7 | Test *b* fails | Test *b* fails | `confirmed_fail` | No |
| 8 | E0308 at `lib.rs:3` | E0308 at `lib.rs:3`, in other words | `confirmed_fail` | No |
| 9 | E0308 at `lib.rs:3` | E0502 at `lib.rs:9` | `confirmed_fail`, and no trust | No |
| 10 | Passes | E0502 at `lib.rs:9` | `contradicted`: too permissive | No |
| 11 | E0308 at `lib.rs:3` | Passes | `contradicted`: too strict | Yes |
| 12 | *b* passes, and three more times | *b* fails, and three more times | `contradicted`: a possible miscompile | No |
| 13 | *b* passes | *b* fails, and passes when it runs again | `confirmed_pass`, and *b* is unstable | Yes |
| 14 | *b* passes, and in the copy it passes once and fails once | *b* fails every time | `confirmed_fail`, and *b* is unstable | No |
| 15 | Passes | Killed, or without network | `provisional_pass`, as before | No |
| 16 | Passes | Does not compile: `couldn't read` a file that is not in the copy | `provisional_pass`, as before | No |
| 17 | Passes five tests | Passes those and one more | `confirmed_pass`, and no trust | Yes |
| 18 | Cannot tell | Passes | `confirmed_pass`, with nothing to compare | Yes |
| 19 | Nobody asked one: it was `chispa check` | Passes | `confirmed_pass` | No, the tests have to pass too |
| 20 | Passes, and then somebody edits and asks about the new source | Not yet | `superseded` | No |
| 21 | Remembers that *b* passed. When it runs, it fails, and three more times. | *b* fails, and three more times | `contradicted`: different behaviour | No |
| 22 | *b* passes, and always fails in the copy | *b* fails, and three more times | `confirmed_fail`, and *b* only fails in the copy | No |
| 23 | *b* fails, and passes in the copy. Where somebody asked it fails again. | *b* passes | `provisional_fail`, as before | No |
| 24 | *b* fails, and passes in the copy. Where somebody asked it passes now too. | *b* passes | `confirmed_pass`, and *b* is unstable | Yes |
| 25 | *b* passes | *b* fails, passes without the others, and always fails with them | `contradicted`: different behaviour | No |

### What programs read

One object on one line, here on several. The hashes are cut, and the time and the milliseconds are invented:

```json
{
  "schema": 1,
  "verdict": "provisional_fail",
  "may_commit": false,
  "next": "Look at what fails. Stock Rust has not confirmed it yet.",
  "alarms": [],
  "snapshot": "5585aaa0…",
  "environment": "98fba0c0…",
  "command": {"dir": "", "args": ["test"]},
  "engine": {"name": "quick", "version": "1.100.1 (20ddd0171 2026-11-25) with chispa 0.0.0", "cpu_ms": 100},
  "tests": {
    "ran": 3, "reused": 0, "ignored": 1,
    "failed": [{"program": "leaf/src/lib.rs", "name": "tests::wrong"}],
    "unstable": [],
    "failed_only_in_copy": []
  },
  "errors": [],
  "warnings": 0,
  "answered_at": 1798000000000
}
```

Once stock agrees, `verdict` is `confirmed_fail`, `next` is "Fix what fails: stock Rust says so.", and there are two more fields: `stock`, with the same form as `engine`, and `settled_at`. `tests` and `errors` are always in the words of whoever spoke last. If there is something to explain, `why` does it in a sentence. [`message.rs`](../../crates/chispa-verdict/src/message.rs) has every field.

For whoever reads it:

- Ignore the fields that you do not know. There will be more.
- Take a `verdict` that you do not know as one that is not confirmed.
- `schema` changes only when something that exists changes its meaning.
- A verdict about another source always says `superseded`, whatever it was.
- Look at `alarms` first. They are earlier answers to this worktree that were wrong, as complete messages with their own word.

### What a commit may rely on

`may_commit` is true when stock had the last word about exactly this source, what was asked runs every test of the packages it names, and it passes. It can be true after a contradiction, if only the engine failed. It is false for a `test` that chooses tests by name, because perhaps none has that name. The [guard](0000-command-line.md#the-guard) goes by the same rule, for what is staged, and nothing else about it may be waiting:

| When | The commit |
|---|---|
| Stock has not spoken yet about something that was asked | Waits. The guard asks stock now. |
| Nobody has asked for every test of anything | Waits. The guard asks stock about the whole workspace. |
| Stock cannot answer: no network, no disk, killed | Is refused, with the reason |
| Stock says that something fails | Is refused, with what fails |
| Only the engine was wrong | Goes through |
| Somebody uses `git commit --no-verify` | Goes through, and [leaves a trace](0000-command-line.md#the-guard) if stock had not confirmed it |

A contradiction can still come after a commit, if there was no guard or somebody skipped it. It arrives like any other, and nothing is undone.

### Being told

The book remembers what each worktree was told about each source. When stock says that it was wrong, an alarm waits for that worktree and travels with its next answer, whatever the question was. It ends when somebody has seen it, or when stock speaks again and they turn out to be right. `chispa status` shows alarms without ending them, because programs ask for it all the time.

There is no alarm for somebody who was told that a test fails, if that test was only unstable. They would be too many, and nobody would read the others.

### Trust

The ledger works as [the chapter says](../architecture/verdicts.md#trust-is-counted), with one difference: it counts for each **repository** and not for each crate, because one command covers several crates. After a contradiction the engine is not used in that repository until somebody runs `chispa engines trust NAME`, or until it has a new version. Confirmations that prove nothing are not counted.

## How it fails

| What happens | What it does | How it is noticed |
|---|---|---|
| A crash halfway | An entry of the book is written elsewhere and then takes its name, with a seal over its content and its place. What does not fit its seal is not there. Alarms are written before the verdict and removed after it. | An answer is asked for again. An alarm may arrive twice, and none is lost. |
| A full disk | Nothing can be written down, so there is no verdict and plain Cargo runs | The command says why, before Cargo starts |
| Two clients at once | One writes at a time, and the surer of the two verdicts stays | It is not |
| A hostile build script | It runs as you, so it can read the key of the seal and forge a `confirmed_pass`. The seal stops accidents and other users, and not this. | It is not. [Untrusted code](../architecture/untrusted-code.md) says what we do not promise, and CI is still there. |
| An older version reading newer data | It leaves a book of another version alone, and a list with a line that it does not understand. Plain Cargo runs. | The command says so |
| A script that looks only at the exit code | `chispa test` ends like Cargo, so a provisional pass ends with 0. The script takes it for a pass. | It is not, until something is contradicted. `chispa wait` ends with 0 only when it is confirmed. |
| A program that does not know a new word | It takes it as not confirmed, if it follows the rules above | It waits more than it had to |

## What we considered instead

- **Do nothing.** Everybody runs the fast tool and then the slow one, by hand, when they remember. It is what the engines ask for today, and it is what people forget.
- **Two fields, `passed` and `confirmed`.** It is the obvious form. A program that reads the first and misses the second is exactly the mistake to avoid.
- **An exit code of its own for a provisional pass.** Safer for scripts. But then `chispa test` could not take the place of `cargo test` in any of them, which is how people will try it.
- **Blame the engine at the first difference.** Unstable tests would raise most of the alarms, and soon nobody would listen to them.
- **Count two different refusals as a contradiction.** Any engine that stops at the first error would be thrown out for being right.
- **Compare errors by their words.** Two versions of the same compiler do not use the same ones.
- **A seal that a build script cannot forge.** It needs a key that programs of the same user cannot read: another user, or a question at each use. It would be the only protected thing in a directory full of things that the same script can change.

## Evidence

- Each of the examples was checked by reading [`compare.rs`](../../crates/chispa-verdict/src/compare.rs), [`trial.rs`](../../crates/chispa-verdict/src/trial.rs), [`verdict.rs`](../../crates/chispa-verdict/src/verdict.rs) and their tests. Nobody has yet classified them with only this text in front, which is what WP-201 asks for.
- A test that fails half of the time looks stable, and different, once in 64 (modelled: six more runs that all repeat the first two). With two rounds it would be once in 16.
- Three rounds and 30 days are choices, not measurements. Nobody knows how many tests change their mind in real projects, or how often an engine is contradicted. If most alarms of the first month are unstable tests, both numbers are wrong.

## Migration and exit

Nobody uses this yet, so there is nothing to move. From the first release on, a reader that follows the rules above survives new fields and new words, and `schema` announces the rest.

Undoing it is deleting one directory. All that is in the book can be found out again, except the trust that engines have earned.

## Open questions

1. The tests of one package are enough for a commit, if that is what somebody asked. Should it need the whole workspace, or at least what the change touches?
2. V3 says that a provisional verdict is never presented as anything else, in any output. Is the exit code an output?
3. V5 says that a contradiction interrupts. Today it waits for the next command. An agent that has finished may never run one.
4. Is trust for each repository too coarse? One crate with inline assembly can take an engine away from all the others.
5. Task 210.3 asks that skipping the guard leaves a trace. Where, and who reads it?
6. Has somebody who builds coding agents read this? WP-201 is not done before that.
