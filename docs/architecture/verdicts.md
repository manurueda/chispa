# Fast answers, confirmed

This is the heart of the design. The other chapters make things faster; this one makes fast things usable.

In late 2026 there are, for the first time, tools that promise to answer in a fraction of a second whether a Rust change works. They are young. [Ohm](https://github.com/astral-experiments/ohm), a fork of the toolchain, asks its users to take [the normal one as the source of truth](https://github.com/astral-experiments/ohm/blob/main/docs/architecture.md). [Blaze](https://github.com/indexable-inc/blaze), a compiler written from scratch, tells its users to [keep running CI with the official toolchain](https://github.com/indexable-inc/blaze/blob/main/packages/site-web/guides/usage.md). [rustd](https://github.com/DioxusLabs/rustd), a resident daemon, [has no borrow checker and says that it has been wrong](https://github.com/DioxusLabs/rustd#status). They are right to say so. It leaves everybody with the same choice after each edit: wait for rustc, or hope.

Chispa removes the choice. **A fast engine answers first. Stock rustc confirms behind it. You always know which of the two you are looking at.**

This works today, with [`quick`](#engines), an engine of our own that adds no new compiler. Where the code does less than this chapter, the chapter says so.

```mermaid
sequenceDiagram
  participant You as You or an agent
  participant C as Chispa
  participant E as Fast engine
  participant R as Stock rustc
  You->>C: test this
  C->>C: name the snapshot
  C->>E: test snapshot 7f3a
  E-->>You: passed, provisional
  Note over You: keep working
  C->>R: confirm 7f3a, when the machine has room
  R-->>C: result
  C-->>You: confirmed, or contradicted
```

## The life of a verdict

```mermaid
stateDiagram-v2
  [*] --> Provisional: engine answered
  [*] --> Unanswered: engine could not
  [*] --> Confirmed: only rustc was asked
  Provisional --> Confirmed: rustc agrees
  Provisional --> Contradicted: rustc disagrees
  Provisional --> Superseded: a newer snapshot matters more
  Unanswered --> Confirmed: rustc answers alone
  Superseded --> Provisional: somebody asks about it again
  Contradicted --> [*]
  Confirmed --> [*]
```

| State | You may | You may not |
|---|---|---|
| **Provisional** | Go on editing, try something else | Commit, push, release, delete the old version |
| **Confirmed** | Everything | |
| **Contradicted** | Go by what rustc says | Trust that engine with this repository until it is understood |
| **Superseded** | Ask again. It was about code that is not there now. | |
| **Unanswered** | Wait for rustc, as today | |

## Rules

| | |
|---|---|
| **V1** | Every verdict names its snapshot, its engine and version, the command, the tests it ran and its state. |
| **V2** | Only stock rustc confirms: the toolchain the project pins, unmodified. It may use the [shared cache](sharing.md), whose own mistakes are hunted [separately](correctness.md). A clean build is [the final judge](#a-clean-build-is-the-judge). |
| **V3** | A provisional verdict is never presented as anything else, in any output, to people or to programs. |
| **V4** | A verdict for an old snapshot is never shown as current. |
| **V5** | A contradiction reaches whoever acted on the provisional answer, and interrupts them. |
| **V6** | "I cannot tell" is an answer. It never becomes "passed". |
| **V7** | Confirming is real work. It is counted, limited and cancellable. |

V5 is only kept in part: the contradiction waits for [their next command](#for-agents).

## Snapshots

A verdict is about one exact version of the source, so that version needs a name, the **snapshot**: a hash over the Git tree plus every modified and untracked file that is not ignored. `Cargo.lock`, the toolchain file and the configuration in `.cargo` count even if Git ignores them, because Cargo obeys them. What is around it has another name, the **environment**. The toolchain, the configuration of Cargo from outside of the worktree and the variables count for that one, with [the usual programs](../rfcs/0000-command-line.md#what-is-wrong-today) that these lead to, and so do the linker, the SDK and the oldest macOS supported: a different linker [has changed how tests end](../nix.md#place-by-place). So does a `clippy.toml` or a `.env` above the worktree, if it has none of its own: Clippy goes up until it finds one, and so do tests with a library such as `dotenvy`. An agent often works in a worktree inside of yours, and what Git ignores is only in yours. If the configuration of Cargo puts a crate from the disk in the place of another one, with `paths` or with a path in `[patch]`, the files of that crate would be in no name. So plain Cargo runs, as when the project itself says so.

What Git ignores and is not a cache counts too, because tests read it: a `.env`, or data that somebody has downloaded. If one of those is a link to another place on the disk, what is there counts too. When all that is more than 1,000 files or 16 MB, nobody reads it each time, and never what is in a folder that a link leads to. Then a file counts by its size and its date, so whoever puts another one there with the same size and the same date has to ask with `--again`. The permissions of a file count too, if they are not those that Git gives: some programs want that nobody else can read their key. No commit says them, so for what you are about to commit they are those that you have. Another repository inside of this worktree counts like what Git ignores, with all that is in its `.git`. Only another worktree of the same repository does not count, because somebody works there on something else. When there are more than 50,000 files, or a link leads to another repository, nobody looks at everything. Then the name does not say whether all is as it was, so no answer is repeated: an engine is asked each time, `chispa wait` asks stock Rust again, and `chispa status` says that nobody can tell. Only the [guard](../rfcs/0000-command-line.md#the-guard) goes by what stock Rust has said before, because those files are not in the commit.

What changes in two runs, one after the other, is left out from then on: the tests write it themselves, or a program does that never stops, and nothing would ever be known. The first time it may have been a person, so the tests run again. What was not there before is most often what the tests leave behind, so they do not run again for it, and it counts as they have left it: if somebody changes it later, that is another question. If it changes before stock Rust confirms an answer, stock Rust answers another question: what it says counts for what it has seen, and whoever waits hears that. If somebody had asked about some packages only, the guard then has all of them tested, because nobody has said that those are enough for this. Until then [`chispa status` goes on giving the answer that waits](../rfcs/0000-command-line.md#what-it-prints), and that one is about what there was before. It is never enough for a commit.

What the tests leave behind makes no other question, or `chispa wait` would not find the one that you asked. But the tests of another command may read it, and in another worktree it is not there. So an answer also says what had been left when it was given, and it is only repeated where that is the same. In your worktree, what you were told goes on counting until you ask again: `chispa status`, `chispa wait` and the guard go by it, and what somebody was told in another one does not count for you. If something new is there after stock Rust has run where you work, nobody knows which of its tests have seen it. Then you hear what it says, and that is not repeated. The price is that some tests run once more: in a new worktree, if they leave something, and with stock Rust each time that they do.

Engines read the live directory, and people do not stop typing. So:

1. Note size, time and inode of every file.
2. Run the engine.
3. Look again. If anything it could have read has changed, the verdict is about nothing in particular: discard it and start over.

Confirmations take longer, so they run elsewhere: in a **shadow copy** of the worktree, brought to the snapshot by updating only the files that differ, with its own target directory. If a link leads somewhere else now, what is behind it gets a new date too, because that is all that Cargo looks at. That way nothing changes under rustc's feet, Cargo's timestamps keep meaning something, and your own `cargo build` never waits for a lock that Chispa holds. For Git, the copy is one more worktree of your repository, at the same commit and with an index of its own, because some build scripts and tests ask which commit this is or what has changed.

Before each command that is confirmed, and before each time that something runs again, what builds and tests have left in the copy goes away, also where Git ignores it, and in the folder that Cargo gives to tests (`CARGO_TARGET_TMPDIR`). So no test passes there thanks to another run. What your worktree has, the copy has too. When something goes that was next to the source, Cargo runs the build scripts of the project again, because one of them may have made it. The price is that a test that downloads something does that again each time, unless it is next to the source and your worktree has it. Two things stay. One is every other cache: the rest of the target directory of Cargo, and whatever says that it is one. The other is what is in a folder that is too large to come along, if it is too much in the copy as well: more than 50,000 files or 4 GB. In those a test can still find what another run has left.

Stock Rust goes on there from what it built the last time, as `cargo test` does where you work. [What we know that Cargo does not notice](../rfcs/0000-engine-interface.md#when-quick-does-without-cargo) it makes again. Cargo does not look again at the sources of a package that is not local, such as those that `cargo vendor` has put in the worktree. And it never empties `OUT_DIR`, so what a build script does not make any more is still there for whoever includes it. In both cases plain `cargo test` goes on with what there was before, and that is why we can say something else. The rest is as with plain Cargo: if a build script or a macro looks at a program, a variable, a database or a file of somewhere else and does not say so, or if there is another linker or another SDK and no source has changed, the program of before runs. Only a clean build can tell. So stock Rust [begins from nothing](#a-clean-build-is-the-judge) before anybody gets the blame, and once in a hundred times when nobody has a doubt.

The copy can be on another disk, and on one that cannot clone files. Then they are copied. Some old formats, such as Mac OS Extended, only keep whole seconds. Cargo builds again what is newer than its last build, so there an edit in the second in which a build starts goes unseen, and wrong code passes. Plain Cargo does that too, where you work. In the copy it does not happen: an update waits up to two seconds before it writes anything.

macOS tells programs about file changes, but [calls that advice, not a complete list](https://developer.apple.com/library/archive/documentation/Darwin/Conceptual/FSEvents_ProgGuide/UsingtheFSEventsFramework/UsingtheFSEventsFramework.html). So nothing of ours listens to it: we look at every file each time. If that ever becomes a visible part of an answer, [this changes](../decisions.md).

## When to confirm

Confirming every edit would cost more than having no fast engine at all. Most edits do not deserve it: they are replaced seconds later.

| Trigger | Why |
|---|---|
| You ask, or a commit hook does | It is about to matter |
| The worktree has been quiet for a while: from 20 to 50 seconds, longer for an engine that has earned more trust | A pause usually means "I think it works" |
| An agent says it has finished a step, with `chispa wait --timeout 0` | The same, said out loud |
| Too many edits or minutes without a confirmation | Do not build on sand for long |
| The edit touches `unsafe`, foreign functions, macros, build scripts or features. Then a pause of 10 seconds is enough. | Where engines are most likely to differ |
| This engine has no record in this repository, or was wrong there | Trust is earned one repository at a time. Until then every answer is confirmed, at once. |

Only the newest snapshot of each worktree is worth confirming. A newer one replaces a queued one, and cancels a running one unless it is nearly done or too much has gone by without a confirmation. What rustc already finished stays in the shared cache, so little is lost.

### What it costs

If a build with stock tools takes *C* CPU-seconds, the engine takes *F*, and we confirm once every *k* edits, then each edit costs about

> *F* + *g* · *C* / *k*

where *g* is a little more than 1, because a confirmation covers several edits at once, and because one in a hundred [begins from nothing](#a-clean-build-is-the-judge). With *k* = 1 we do strictly more work than today. With *k* = 5 and a fast engine, a fraction. This is arithmetic, not a measurement: how many edits agents make between points that matter is the first thing [WP-008](../../DELEGATION.md#wp-008-traces-of-real-agent-sessions) has to find out, and for that somebody has to [record a session](../recording.md). If it turns out to be close to one, this design does not pay, and we stop.

`chispa engines` says what it really took on your machine in the last 30 days: the processor time, for how many answers, and how many of them were wrong.

## Engines

An engine is any program that can turn a snapshot into an answer. Chispa talks to it through a small adapter, so that none of them is special and all can be replaced.

| Engine | What it brings | What it says about itself |
|---|---|---|
| **Stock, tuned** | The baseline. Always available. Its answer is already confirmed. | |
| **`quick`**, ours | Always available. Stock rustc compiles. Stock Cargo says how, and after an edit in a source [it does not have to say it again](../rfcs/0000-engine-interface.md#when-quick-does-without-cargo). Then it runs the test programs at the same time, each one as soon as it is built, and not those that would only [say the same again](sharing.md#results-of-tests), here or in another worktree. Cargo stops at the first program that fails, so what comes after one that failed the last time waits until that one has passed. With `--no-fail-fast` nothing waits. Of a program that takes long, only [the tests that reach what has changed](sharing.md#only-the-tests-that-reach-what-has-changed) run. After an edit that other crates cannot see, it only [links again](identity-and-keys.md#stopping-early), and after a comment or a unit test it leaves them as they are. | Only for tests. Test programs that run at the same time can disturb each other. Of one that fails, the tests that failed run again alone, and all of it does if they do not fail in the same place then. So a test that something disturbs, and that without another one of its program fails in the same place, counts as a failure until stock Rust says otherwise. A program that passes thanks to another is not noticed. If something else does not compile, the tests that have started stop where they are. With `--no-run` none starts. |
| **Ohm** | A fork of rustc and Cargo. The real front end and borrow checker. Does not rebuild crates that cannot see the change, and links again without compiling. | ["May be unsound."](https://github.com/astral-experiments/ohm) It has given [wrong answers](https://github.com/astral-experiments/ohm-rust/issues/475). Its figures come from Linux. |
| **Forge** | rustc with another back end, and a shared cache | By its own report, on an M4 Pro it passes [99.53% of rustc's tests](https://github.com/0xtlt/forge/blob/f5d90ad3ef52f108c407f0822528f3aba1004685/docs/rustc-tests.md?plain=1#L99-L104), and LLVM 99.82%. The released version can generate [wrong code on Apple silicon](https://github.com/0xtlt/forge/pull/1746). |
| **rustc with Cranelift** | The real front end and borrow checker, faster code generation | Nightly. [No supported unwinding on macOS](https://github.com/rust-lang/rustc_codegen_cranelift#not-yet-supported), and as rustup has it, [none on Linux either](../engines.md#rustc-with-cranelift). |
| **rustd** | Types, functions and code kept in memory, shared between worktrees | Prototype. No borrow checker. One Rust version. Its documents [do not agree](../evidence.md#fast-compilers) on whether it runs tests. |
| **Blaze** | No rustc at all. Checks borrows. Skips tests that nothing affected, though [not yet in its releases](https://github.com/indexable-inc/blaze#not-yet). | Does not compile every crate yet. [Does not see what a source forbids.](../engines.md#blaze-and-why-chispa-does-not-ask-it) |

The first two are part of Chispa. Ohm, Forge and Cranelift have an adapter, and [we have run it with each of them](../engines.md): there is what works, what each one cannot do and when it is worth it. Blaze [is not asked for now](../engines.md#blaze-and-why-chispa-does-not-ask-it), and rustd [has to wait](../decisions.md).

An adapter answers with lines of JSON on standard output. [Adding an engine](../adding-an-engine.md) has them all:

```json
{"describe": {"engine": "example", "version": "1.2.0", "checks_borrows": true, "runs_tests": true, "targets": ["aarch64-apple-darwin"]}}
{"unanswered": {"reason": "inline assembly with sym operands", "at": "crates/simd/src/lib.rs:40"}}
{"test": {"program": "crates/parser/src/lib.rs", "name": "tests::empty_input", "result": "passed", "cached": false}}
{"done": {"result": "passed", "tests": 214, "cpu_seconds": 0.0}}
```

Requirements for any engine: it can say "I cannot tell", it never modifies the source, it can be stopped at any moment, and it runs tests with no more permissions than Cargo would. What the engine keeps on disk or in memory is its own business. The only limit that it gets is [how many things to do at once](../rfcs/0000-engine-interface.md#what-it-is-asked) while others are at work.

### Which one first

**`quick`, because it is always there and brings no new compiler.** Of the engines of others, **the ones that keep rustc's front end.** Ohm and Forge replace parts of the toolchain and leave names, types and borrows to rustc. They can be wrong in fewer ways, and they build almost anything that Cargo builds. Fewer is not none. The released Forge can generate [wrong code on Apple silicon](https://github.com/0xtlt/forge/pull/1746), and Ohm has made [a type error disappear](https://github.com/astral-experiments/ohm-cargo/issues/673). So they earn less confirmation like everybody else: with the ledger. Blaze promises much more speed and has much more to prove, and for now it [is not asked](../engines.md#blaze-and-why-chispa-does-not-ask-it). Whoever wants another one can [add it](../adding-an-engine.md) without us.

## Others have tried

We are not the first to think of checking behind a fast answer. Two projects did something similar and took it out. Their reasons are the best criticism of this design that we know:

| Who | What they did | Why they stopped | What is different here |
|---|---|---|---|
| [Vango](https://github.com/kixel-ai/rust2/pull/1934) | Ran the tests while rustc had still not finished its analysis | It "could pass borrow-invalid code". Analysing afterwards "disabled incremental reuse and cost more than checking first". | The answer is labelled as provisional and cannot be committed. The confirmation runs in a copy with its own incremental state, and only for some edits. |
| [rustd](https://github.com/DioxusLabs/rustd/commit/a8db50ab) | Ran `cargo check` beside every build | It competed for the processor with the build somebody was waiting for | Confirmations wait for a pause, few at a time and with lower priority, and a newer edit stops them |

If those differences turn out not to be enough, they were right, and [our gate](../roadmap.md#phase-2-answer-fast-confirm-behind) should say so.

Two more do part of it. [Ohm](https://github.com/astral-experiments/ohm/blob/main/CONTRIBUTING.md) asks people to check the final result with normal Rust, by hand. [kache](https://github.com/kunobi-ninja/kache/blob/main/src/verify_compare.rs) and [mbx](https://github.com/jdx/mr-boxington/blob/main/docs/how-it-works.md) can compile again and compare with what their cache gave, when asked.

## Comparing two answers

| Engine | rustc | Meaning | What happens |
|---|---|---|---|
| Passed | Passed, same tests | Agreement | Confirmed |
| Failed | Failed, same tests or same error | Agreement | Confirmed, shown with rustc's words |
| Passed | Does not compile | The engine is **too permissive** | Contradicted. The most dangerous case for people. |
| Does not compile | Passed | The engine is **too strict** | Contradicted. A nuisance, and useful to its authors. |
| Test passes | Test fails, or the reverse | Wrong code, an unstable test, or a real difference such as timing | Run both again. If it persists, contradicted, and treated as a possible miscompile. |
| Any | Could not run: network, disk, killed | We know nothing | Still provisional. Never contradicted. |

Nobody is contradicted before stock Rust has [begun from nothing](#a-clean-build-is-the-judge).

A linker that finds the disk full says so as it says that something is missing in the program: with an error. So Chispa looks for the words of the system in what the compiler and Cargo say, such as `No space left on device`. The same goes for a procedural macro that panics with those words. If there is nothing else wrong, that is no answer. Nor is a compiler that crashes or that cannot read its own libraries, or a test program that Cargo could not start, and stock Rust can be asked again. After such a program it begins from nothing, because Cargo would start the same one for ever. A test that fails because of a full disk is a test that fails.

Unstable tests would bury everything else, so a test that changes its own mind on the same snapshot is marked as such and stops counting. That takes the blame off an engine, and no more: a confirmed pass always stands on one run of stock Rust in which everything ran and nothing failed.

A contradiction produces a small report: snapshot, command, both answers and versions. It stays on your machine. Sending it to the engine's authors is a separate step that you take, after seeing exactly what is in it. Whoever mends the engine needs one test, and not the whole workspace, and nobody looks for that by itself: ask for less with the same `--engine`, and `chispa wait` says whether it is still wrong.

### A clean build is the judge

Stock Rust can be wrong too. Where something is built already, Cargo may take an old program for a new one, and that one says the same however often somebody asks. The cases that we know are an edit in [a file that only a macro reads](../rfcs/0000-engine-interface.md#when-quick-does-without-cargo), if the macro has looked for it above its package or if Git ignores it; a variable that only a macro reads, such as `DATABASE_URL`, if it has another value now; a library that CMake does not install any more for a build script; and a program that the project does not have any more, if a test starts it by its place, because Cargo never takes one away. Then the engine would be contradicted for being right, and a commit could go through that does not work.

So before anybody gets the blame, stock Rust begins once from an empty target directory in the copy. That is after all the runs above, and only if

- the engine would be contradicted, or
- a test only fails in the copy, or only where somebody works, and nobody knew that about it.

**What stock Rust says then takes the place of all that it had said.** The engine is compared with that, with as much patience as before. So it does not matter whether the second answer is like the first one, like that of the engine or like neither: it is the one of a clean build. If stock Rust has changed its mind, there is a report about it, and `chispa explain` says where. Cargo was wrong then, or what the shared cache had put there.

An engine can miss the same as Cargo, and `quick` builds with Cargo. Then they agree, and nobody has a doubt. So when nobody waits for it, one in a hundred confirmations begins from an empty directory too. `CHISPA_CHECKS` says how many of each hundred, as it does for [the results of the cache](correctness.md#shadow-checks).

It costs a build in which only the shared cache helps, and all the tests once more. In a new copy it costs nothing, because stock Rust has just begun from nothing there. What Cargo has built goes, and so does whatever has a name like its programs, unless the source has it there: a test could start one that Cargo does not build any more. What tests have written there stays.

## Trust is counted

For each engine, in each version and in each repository, a ledger keeps how many answers were compared and how many contradicted. After *n* comparisons with none, the 95% upper limit for the true rate is about 3/*n*. The ledger does three things:

- it chooses the engine for each project, instead of a preference in a file;
- it decides how often to confirm: always at first, less as the count grows, and always again after a contradiction or a new version;
- one day it could be published, by people who want to, without names or source. Nobody else is in a position to say how often each engine is right on real code.

## Sharing one machine

| Priority | Work |
|---|---|
| 1 | A fast answer somebody is waiting for |
| 2 | A confirmation somebody is waiting for |
| 3 | A confirmation started by a pause or a checkpoint |

The [shadow checks](correctness.md#shadow-checks) of the cache are part of a confirmation that nobody waits for, so they have priority 3.

Chispa decides *when to start* a confirmation, and how many run behind at the same time:

- One for every six cores, rounded up.
- Only while they all fit in half of the memory that builds have. What counts for each one is how large its largest process was the last time, in the same repository.
- One by one while macOS says that memory is short.
- A compiler starts in the end even if there is no room, because what is in its way may take long. A confirmation does not. So one that says nothing for half an hour is stopped, or it would keep its place for ever.

These numbers are guesses. What each Cargo does inside, including memory permits and merging identical compiles, belongs to the [shared cache](sharing.md), which goes by the same priorities.

On macOS, work with *background* quality of service [stays on the efficiency cores](https://eclecticlight.co/2025/05/09/what-is-quality-of-service-and-how-does-it-matter/) even when the others are idle. So what runs behind has the next one up, *utility*.

## For agents

Agents are the clients that gain the most and the ones most easily misled, since they believe what a program prints.

- `chispa test --json` puts the state in every message. There is no shorter form that omits it.
- `chispa wait` ends when the current snapshot is confirmed or contradicted. If nobody is doing that, it does it.
- `chispa guard`, as a Git hook, lets a commit through only if stock Rust has confirmed what is staged. It goes after any other hook, because that one can still change what is staged. If nobody has asked stock yet, the guard does. It refuses if something fails, if stock cannot answer, or if what is staged changes while it asks. Whoever goes past it [leaves a trace](../rfcs/0000-command-line.md#the-guard).
- `chispa ahead`, as a hook after each edit, has the answer ready before the question.
- A contradiction that arrives after the agent has moved on is delivered with the next answer, whatever the question was.

## When something of ours breaks

- **The process that confirms dies.** The next command that needs one starts another. Verdicts on disk are complete or absent.
- **The engine dies.** Unanswered. rustc answers.
- **Everything dies.** `cargo test` works exactly as it did before Chispa was installed, because nothing in the project was changed.

## What would make this unnecessary

Two happy endings: rustc becomes fast enough by itself, or an engine becomes so reliable that confirming it locally finds nothing for months. In both cases the confirmation moves to CI, the process behind goes away, and what remains is the evidence that made it safe to do so.
