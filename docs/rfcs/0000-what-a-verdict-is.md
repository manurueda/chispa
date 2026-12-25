# RFC 0000: What a verdict is

- **Status:** draft
- **Author:** Manu Rueda, with Claude
- **Opened:** 2026-12-23
- **Work packages:** WP-201

## The problem

A fast engine answers before anybody knows whether it is right. If a person or an agent reads *passed* and misses *provisional*, they commit something that stock Rust refuses, and the tool that had to save them time has done harm. Agents and commit hooks will depend on these words, so changing later what one of them means breaks all of them at once.

[The chapter about verdicts](../architecture/verdicts.md) has the idea, the states and the [rules V1 to V7](../architecture/verdicts.md#rules). It leaves open who may turn one state into another, what a program reads, what a commit may rely on, and what to do with answers that its table does not mention. This document closes those. It describes what the code in [`crates/chispa-verdict`](../../crates/chispa-verdict/src/lib.rs) does today.

## The proposal

### What a verdict is about

Four things together. If one of them changes, it is another verdict.

- The **snapshot**: the name of the source, made only of what its files contain.
- The **environment**: the name of what is around it. Toolchain, linker, SDK, system, Cargo's configuration, the variables that could change a result, the programs that they name, [some thirty more](../../crates/chispa-snapshot/src/tools.rs) that builds and tests often start by their name, and what Git ignores around the source, such as a `.env` or data that somebody has downloaded. A `.env` or a `clippy.toml` [above the worktree](../architecture/verdicts.md#snapshots) counts too. Caches do not count, nor what editors and agents leave, nor what changes whenever the tests run, as the log of a server does. [Any other program that a test finds in `PATH`, and any other file from outside](0000-command-line.md#what-is-wrong-today), do not count either, and they should. If only this is not the same, `chispa wait` [says what it is](0000-command-line.md#what-it-prints).
- What tests have **left** since then where Git ignores it. It has a name of its own, because [the tests of another command may read it](../architecture/verdicts.md#snapshots).
- The **command**, with the directory where somebody typed it. `chispa test` and `chispa test -p parser` have a verdict each.

If we cannot look at some of it right now, because the system has too many files open for example, that is an error, and there is no name. With one that leaves something out, nobody would find the answer again. What is on a disk that does not answer, as a directory of `PATH` on another computer, counts as files that are not there: a build does not find them either.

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

The last but one is for whoever undoes an edit or goes back to a branch. They have that source again, and the answer was about it.

Everything else is refused. Three rules hold the table up:

- **Only stock confirms.** The answer has to come from the engine called `stock`, in the version that `rustc` gives in that directory, and stock must have run everything itself. Stock is whatever `cargo` is there, with the project's own configuration. If there is a cache in front of rustc, its mistakes are confirmed too, and [ours is there](0000-shared-cache.md#the-confirmation-uses-it-too) unless somebody turns it off. V2 accepts that, and [the referee](../architecture/correctness.md#edit-fuzzing) hunts them.
- **Nobody can pose as stock.** An engine that gives itself that name has not answered.
- **What stock said stays.** Something less sure never replaces it. A newer answer of stock does, because a test may change its mind. Any newer answer does when [nobody can look at all that is around the source](../architecture/verdicts.md#snapshots), because that may have changed.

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

What a compiler refuses is not tried again in this way. Tests are, because one run of each side cannot tell wrong code from an unstable test. Both run the ones in doubt again, in the same copy, up to three more times. Before each run, [what the last one has left there](../architecture/verdicts.md#snapshots) goes away:

- If a test changes its mind on either side, in the same place and in the same way, it is **unstable**. It is no evidence for or against the engine, and it is remembered for 30 days in that repository.
- If the engine always says one thing about it where somebody asked and the other one in the copy, it **depends on the place**, as with a socket whose path is too long there. That is no evidence against the engine either.
  - If stock fails it in the copy, it fails, and the answer says that it passed where somebody asked. The next answers about that source say the same, unless somebody asks stock there, with `chispa test --engine stock`: that is the last word.
  - If it fails where somebody asked and stock passes it in the copy, stock has not seen it fail, and nobody can say that it passes. So the engine runs everything there once more. If the test passes now, it is unstable. If not, we know as much as before, and `chispa test --engine stock` has the last word. That run only happens in front, in `chispa wait` or `chispa guard`: behind, nothing runs in anybody's files.
  - Nobody believes what is remembered about it for 30 days in that repository. It is not in the list of the unstable ones, because then it would not count any more.
- What was asked is how all the tests end together. If stock ends one in another way when it runs without the others, **it depends on the way**, and from then on everything runs again.
- `cargo test` stops at the first program with a test that fails, so the tests after it only run when everything runs again. If one of those ends in two ways then, it is one more in doubt, with three times of its own. There are six in all at most.
- What the engine only remembered from before was not a run. If the test runs now with the engine, and always says something else, it has not changed its mind: the memory was wrong. That counts against the engine, and for 30 days nothing that anybody remembers about that test is believed in that repository.
- **Stock only passes if it has run everything once and nothing failed that time.** If each time another test fails, nobody has seen it pass. A test that stock never passes fails, also if it is unstable. So the mark can take the blame off an engine, and never turns a failure into a pass.
- If each side always says the same, and not what the other says, the engine is contradicted.
- **But first stock begins from nothing.** Cargo can take an old program for a new one, and then stock always says the same and is wrong. So before an engine is contradicted, also for what a compiler says, and before a test depends on the place, stock runs everything once more [from an empty target directory](../architecture/verdicts.md#a-clean-build-is-the-judge). That takes the place of all that it had said, whoever agrees with it, and what is in doubt then has three times of its own. It happens once for each answer, not in a copy that is new, and not for a test that is already known to depend on the place.
- If they cannot run again on both sides, we know as much as before.

### Twenty-nine examples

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
| 26 | *a* passes, and *b* fails in the program after it | *a* fails, and Cargo stops there. When everything runs again, *a* passes and *b* fails. | `confirmed_fail`, and *a* is unstable | No |
| 27 | Passes | The same, and *b* fails three more times | `contradicted`: different behaviour | No |
| 28 | Passes | *a* fails. When everything runs again, *a* passes and *b* fails, and the next time it is *a* again. | `confirmed_fail`, and both are unstable | No |
| 29 | *b* fails | *b* passes, and three more times. From an empty target directory it fails. | `confirmed_fail`, and a report about stock | No |

### What programs read

One object on one line, here on several. The time and the milliseconds are invented:

```json
{
  "schema": 1,
  "verdict": "provisional_fail",
  "may_commit": false,
  "next": "Look at what fails. Stock Rust has not confirmed it yet.",
  "alarms": [],
  "snapshot": "5585aaa0c1d2e3f4",
  "environment": "98fba0c0a1b2c3d4",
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

Once stock agrees, `verdict` is `confirmed_fail`, `next` is "Fix what fails: stock Rust says so.", and there are two more fields: `stock`, with the same form as `engine`, and `settled_at`. `tests` and `errors` are always in the words of whoever spoke last. If there is something to explain, `why` does it in a sentence. [`message.rs`](../../crates/chispa-verdict/src/message.rs) has every field. `snapshot` and `environment` are the first 16 digits of two names, enough to see whether two messages are about the same. What tests have left is in neither of them, so with the same names a later answer can be another one.

For whoever reads it:

- Ignore the fields that you do not know. There will be more.
- Take a `verdict` that you do not know as one that is not confirmed.
- `schema` changes only when something that exists changes its meaning.
- A verdict about another source always says `superseded`, whatever it was.
- Look at `alarms` first. They are earlier answers to this worktree that were wrong, as complete messages with their own word.

### What a commit may rely on

`may_commit` is true when stock had the last word about exactly this source, what was asked runs every test of the packages it names, and it passes. It can be true after a contradiction, if only the engine failed. It is false for a `test` that chooses tests by name, because perhaps none has that name, and for one that leaves some out, as with `--lib`, `--test`, `--all-targets` (no doc tests) or `-- --skip`. With an option that Chispa does not know, on either side of `--`, nobody can tell, so there it is false as well: a new one of Cargo, what `-Z` takes in some nightly, or one of your own harness may leave tests out. It is false too for one about some of the packages, as with `-p`, if Chispa has only [repeated it after an edit](0000-command-line.md#answers-before-the-question) and nobody has asked it about this source. The [guard](0000-command-line.md#the-guard) goes by the same rule, for what is staged, and nothing else about it may be waiting:

| When | The commit |
|---|---|
| Stock has not spoken yet about something that was asked | Waits. The guard asks stock now. |
| Nobody has asked for every test of anything | Waits. The guard asks stock about the whole workspace at the top of the repository, and refuses if there is none. |
| Stock cannot answer: no network, no disk, killed | Is refused, with the reason |
| Stock says that something fails | Is refused, with what fails |
| What is staged changes while the guard asks, or somebody chooses another toolchain or other settings for it | Is refused. Whoever commits again has the guard ask about what is there now. |
| Git was told to leave files out of the worktree, as with `git sparse-checkout` | Waits. Whatever somebody asks there is about the files that are there, and a commit has the others too. So `may_commit` is always false, and the guard asks stock about the whole commit. |
| Git or Git LFS does not have those files either, as in a partial clone | Is refused, with the name of one. They could ask a server for them, and we do not let them. `git lfs fetch` brings those of Git LFS. In a partial clone `git show HEAD:FILE` brings one, and `git sparse-checkout disable` all of them. |
| Git was told not to look at a file, as with `git update-index --skip-worktree`, and somebody has edited it | Waits. A commit goes on having the file without that edit. So `may_commit` is false until both say the same, and the guard asks stock about the commit. |
| Git was told not to believe who can execute a file, with `core.fileMode=false`, and a script can be executed here and not in the commit | Waits, for the same reason. `git update-index --chmod=+x FILE` makes both the same. |
| Only the engine was wrong | Goes through |
| Somebody uses `git commit --no-verify` | Goes through, and [leaves a trace](0000-command-line.md#the-guard) if stock had not confirmed it |

A submodule that was never checked out is an empty folder for stock too, as it is for whoever clones the project without asking for more.

`may_commit` is about what is on disk, and the guard about what the commit will have. In two cases these are not the same even after `git add -A`, and only the guard sees that:

- **Somebody has edited a submodule and not committed that there.** A commit outside only has the name of one of its commits.
- **Git changes a file on its way into a commit,** and leaves the one on disk as it is. That is so for the ends of lines with `core.autocrlf=input` or `* text=auto`.

What is around the source is the same for both, and no commit has it: what Git ignores, such as a `.env`, an empty folder, who can read a file, and your tools. So a commit can go through that only works where you are. A clean build somewhere else, as in CI, is what tells.

When [nobody can look at all that is around the source](../architecture/verdicts.md#snapshots), what stock has said is only news once. From then on `chispa status` says that nobody can tell, and `may_commit` is false until `chispa wait` has asked again. The guard goes by what stock has said before, because the rest is not in the commit.

A contradiction can still come after a commit, if there was no guard or somebody skipped it. It arrives like any other, and nothing is undone.

### Being told

The book remembers what each worktree was told about each source. When stock says that it was wrong, an alarm waits for that worktree and travels with its next answer, whatever the question was. It ends when somebody has seen it, or when stock speaks again and they turn out to be right. `chispa status` shows alarms without ending them, because programs ask for it all the time.

There is no alarm for somebody who was told that a test fails, if that test was only unstable. They would be too many, and nobody would read the others.

### Trust

The ledger works as [the chapter says](../architecture/verdicts.md#trust-is-counted). It counts for each repository and not for each crate, because one command covers several crates. After a contradiction the engine is not used in that repository until somebody runs `chispa engines trust NAME`, or until it has a new version. Confirmations that prove nothing are not counted.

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
- **Have stock always begin from nothing.** Nothing of before could be wrong then. But each confirmation would run every build script, link every program and compile again what cannot be shared. So only one in a hundred does, and those in which somebody would get the blame.
- **Count two different refusals as a contradiction.** Any engine that stops at the first error would be thrown out for being right.
- **Compare errors by their words.** Two versions of the same compiler do not use the same ones.
- **A seal that a build script cannot forge.** It needs a key that programs of the same user cannot read: another user, or a question at each use. It would be the only protected thing in a directory full of things that the same script can change.

## Evidence

- Each of the examples has a test, most of them in [`trial.rs`](../../crates/chispa-verdict/src/trial.rs). Nobody has yet classified them with only this text in front, which is what WP-201 asks for.
- A test that fails half of the time looks stable, and different, once in 64 (modelled: six more runs that all repeat the first two). With two rounds it would be once in 16. In a copy that is not new it has to happen again after stock has begun from nothing, so there it is once in 8,192.
- Three rounds and 30 days are choices, not measurements. Nobody knows how many tests change their mind in real projects, or how often an engine is contradicted. If most alarms of the first month are unstable tests, both numbers are wrong.

## Migration and exit

Nobody uses this yet, so there is nothing to move. From the first release on, a reader that follows the rules above survives new fields and new words, and `schema` announces the rest.

Undoing it is deleting one directory. All that is in the book can be found out again, except the trust that engines have earned.

## Open questions

1. The tests of one package are enough for a commit, if that is what somebody asked. Should it need the whole workspace, or at least what the change touches? And in a project where some tests cannot pass everywhere, the guard refuses until those have `#[ignore]`. Should somebody be able to say once, for the repository, which ones do not count?
2. V3 says that a provisional verdict is never presented as anything else, in any output. Is the exit code an output?
3. V5 says that a contradiction interrupts. Today it waits for the next command. An agent that has finished may never run one.
4. Is trust for each repository too coarse? One crate with inline assembly can take an engine away from all the others.
5. Has somebody who builds coding agents read this? WP-201 is not done before that.
