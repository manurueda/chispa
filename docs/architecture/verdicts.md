# Fast answers, confirmed

This is the heart of the design. The other chapters make things faster; this one makes fast things usable.

In late 2026 there are, for the first time, tools that promise to answer in a fraction of a second whether a Rust change works. They are young. [Ohm](https://github.com/astral-experiments/ohm), a fork of the toolchain, asks its users to take [the normal one as the source of truth](https://github.com/astral-experiments/ohm/blob/main/docs/architecture.md). [Blaze](https://github.com/indexable-inc/blaze), a compiler written from scratch, tells its users to [keep running CI with the official toolchain](https://github.com/indexable-inc/blaze/blob/main/packages/site-web/guides/usage.md). [rustd](https://github.com/DioxusLabs/rustd), a resident daemon, [has no borrow checker and says that it has been wrong](https://github.com/DioxusLabs/rustd#status). They are right to say so. It leaves everybody with the same choice after each edit: wait for rustc, or hope.

Chispa removes the choice. **A fast engine answers first. Stock rustc confirms behind it. You always know which of the two you are looking at.**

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
  Provisional --> Confirmed: rustc agrees
  Provisional --> Contradicted: rustc disagrees
  Provisional --> Superseded: a newer snapshot matters more
  Unanswered --> Confirmed: rustc answers alone
  Contradicted --> [*]
  Confirmed --> [*]
  Superseded --> [*]
```

| State | You may | You may not |
|---|---|---|
| **Provisional** | Go on editing, try something else | Commit, push, release, delete the old version |
| **Confirmed** | Everything | |
| **Contradicted** | Read what rustc says, and fix it | Trust that engine with this crate until it is understood |
| **Superseded** | Nothing. It was about code that no longer exists. | |
| **Unanswered** | Wait for rustc, as today | |

## Rules

| | |
|---|---|
| **V1** | Every verdict names its snapshot, its engine and version, the command, the tests it ran and its state. |
| **V2** | Only stock rustc confirms: the toolchain the project pins, unmodified. It may use the [shared cache](sharing.md), whose own mistakes are hunted [separately](correctness.md). A clean build is the final judge. |
| **V3** | A provisional verdict is never presented as anything else, in any output, to people or to programs. |
| **V4** | A verdict for an old snapshot is never shown as current. |
| **V5** | A contradiction reaches whoever acted on the provisional answer, and interrupts them. |
| **V6** | "I cannot tell" is an answer. It never becomes "passed". |
| **V7** | Confirming is real work. It is counted, limited and cancellable. |

V6 has a precedent that we can use: `blaze check` ends with status 2 when something could not be checked, instead of 0 or 1.

## Snapshots

A verdict is about one exact version of the source, so that version needs a name: a hash over the Git tree plus every modified and untracked file that is not ignored, the lockfile, the toolchain and the build configuration. The linker, the SDK and the oldest macOS supported are part of it: a different linker [has changed how tests end](../nix.md#place-by-place).

Engines read the live directory, and people do not stop typing. So:

1. Note size, time and inode of every tracked file, from the file watcher or by looking.
2. Run the engine.
3. Look again. If anything it could have read has changed, the verdict is about nothing in particular: discard it and start over.

Confirmations take longer, so they run elsewhere: in a **shadow copy** of the worktree, brought to the snapshot by updating only the files that differ, with its own target directory. That way nothing changes under rustc's feet, Cargo's timestamps keep meaning something, and your own `cargo build` never waits for a lock that Chispa holds.

macOS tells programs about file changes, but [calls that advice, not a complete list](https://developer.apple.com/library/archive/documentation/Darwin/Conceptual/FSEvents_ProgGuide/UsingtheFSEventsFramework/UsingtheFSEventsFramework.html). When it says it dropped events, we look at everything again.

## When to confirm

Confirming every edit would cost more than having no fast engine at all. Most edits do not deserve it: they are replaced seconds later.

| Trigger | Why |
|---|---|
| You ask, or a commit hook does | It is about to matter |
| The worktree has been quiet for a few seconds | A pause usually means "I think it works" |
| An agent says it has finished a step | The same, said out loud |
| Too many edits or minutes without a confirmation | Do not build on sand for long |
| The edit touches `unsafe`, foreign functions, macros, build scripts or features | Where engines are most likely to differ |
| This engine has been wrong about this crate before | Trust is earned per crate |

Only the newest snapshot of each worktree is worth confirming. A newer one replaces a queued one, and cancels a running one unless it is nearly done. What rustc already finished stays in the shared cache, so little is lost.

### What it costs

If a build with stock tools takes *C* CPU-seconds, the engine takes *F*, and we confirm once every *k* edits, then each edit costs about

> *F* + *g* · *C* / *k*

where *g* is a little more than 1, because a confirmation covers several edits at once. With *k* = 1 we do strictly more work than today. With *k* = 5 and a fast engine, a fraction. This is arithmetic, not a measurement: how many edits agents make between points that matter is the first thing [WP-008](../../DELEGATION.md#wp-008-traces-of-real-agent-sessions) has to find out. If it turns out to be close to one, this design does not pay, and we stop.

## Engines

An engine is any program that can turn a snapshot into an answer. Chispa talks to it through a small adapter, so that none of them is special and all can be replaced.

| Engine | What it brings | What it says about itself |
|---|---|---|
| **Stock, tuned** | The baseline. Always available. Its answer is already confirmed. | |
| **Ohm** | A fork of rustc and Cargo. The real front end and borrow checker. Does not rebuild crates that cannot see the change, and links again without compiling. | ["May be unsound."](https://github.com/astral-experiments/ohm) It has given [wrong answers](https://github.com/astral-experiments/ohm-rust/issues/475). Its figures come from Linux. |
| **Forge** | rustc with another back end, and a shared cache | Passes [99.53% of the rustc tests that LLVM passes](https://github.com/0xtlt/forge/blob/main/docs/rustc-tests.md), on an M4 Pro. The released version can generate [wrong code on Apple silicon](https://github.com/0xtlt/forge/pull/1746). |
| **rustc with Cranelift** | The real front end and borrow checker, faster code generation | Nightly. [No supported unwinding on macOS.](https://github.com/rust-lang/rustc_codegen_cranelift#not-yet-supported) |
| **rustd** | Types, functions and code kept in memory, shared between worktrees | Prototype. No borrow checker. One Rust version. [Cannot run `cargo test` yet.](https://github.com/DioxusLabs/rustd#what-is-not-supported) |
| **Blaze** | No rustc at all. Checks borrows. Skips tests that nothing affected, though [not yet in its releases](https://github.com/indexable-inc/blaze#not-yet). | Does not compile every crate yet |

An adapter answers four questions, as lines of JSON on standard output:

```json
{"describe": {"engine": "example", "version": "1.2.0", "checks_borrows": true, "runs_tests": true, "targets": ["aarch64-apple-darwin"]}}
{"unanswered": {"reason": "inline assembly with sym operands", "at": "crates/simd/src/lib.rs:40"}}
{"test": {"name": "parser::tests::empty_input", "result": "passed", "cached": false}}
{"done": {"result": "passed", "tests": 214, "cpu_seconds": 0.0}}
```

Requirements for any engine: it can say "I cannot tell", it never modifies the source, it can be stopped at any moment, and it runs tests with no more permissions than Cargo would. What the engine keeps on disk or in memory is its own business, within the limits Chispa gives it.

### Which one first

**The ones that keep rustc's front end.** Ohm and Forge replace parts of the toolchain and leave names, types and borrows to rustc. They can be wrong in fewer ways, and they build almost anything that Cargo builds. Fewer is not none. The released Forge can generate [wrong code on Apple silicon](https://github.com/0xtlt/forge/pull/1746), and Ohm has made [a type error disappear](https://github.com/astral-experiments/ohm-cargo/issues/673). So they earn less confirmation like everybody else: with the ledger. Blaze promises much more speed and has much more to prove. An adapter costs little, so the order is about where to look first, not about choosing one.

## Others have tried

We are not the first to think of checking behind a fast answer. Two projects did something similar and took it out. Their reasons are the best criticism of this design that we know:

| Who | What they did | Why they stopped | What is different here |
|---|---|---|---|
| [Vango](https://github.com/kixel-ai/rust2/pull/1934) | Ran the tests while rustc had still not finished its analysis | It "could pass borrow-invalid code". Analysing afterwards "disabled incremental reuse and cost more than checking first". | The answer is labelled as provisional and cannot be committed. The confirmation runs in a copy with its own incremental state, and only for some edits. |
| [rustd](https://github.com/DioxusLabs/rustd/commit/a8db50ab) | Ran `cargo check` beside every build | It competed for the processor with the build somebody was waiting for | Confirmations wait for a pause, one at a time and with lower priority |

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

Unstable tests would bury everything else, so a test that changes its own mind on the same snapshot is marked as such and stops counting.

A contradiction produces a small report: snapshot, both answers, versions, and the reduced case if it can be reduced. It stays on your machine. Sending it to the engine's authors is a separate step that you take, after seeing exactly what is in it.

## Trust is counted

For each engine version and crate, a ledger keeps how many answers were compared and how many contradicted. After *n* comparisons with none, the 95% upper limit for the true rate is about 3/*n*. The ledger does three things:

- it chooses the engine for each project, instead of a preference in a file;
- it decides how often to confirm: always at first, less as the count grows, and always again after a contradiction or a new version;
- it can be published, by people who want to, without names or source. Nobody else is in a position to say how often each engine is right on real code.

## Sharing one machine

| Priority | Work |
|---|---|
| 1 | A fast answer somebody is waiting for |
| 2 | A confirmation somebody is waiting for |
| 3 | A confirmation started by a pause or a checkpoint |
| 4 | Shadow checks of the cache |

Chispa decides *when to start* an engine or a Cargo, and how many run at the same time. By default that is one confirmation at a time per machine. What each Cargo does inside, including memory permits and merging identical compiles, belongs to the [shared cache](sharing.md).

On macOS, work with *background* quality of service [stays on the efficiency cores](https://eclecticlight.co/2025/05/09/what-is-quality-of-service-and-how-does-it-matter/) even when the others are idle. That is right for priority 4 and wrong for the rest.

## For agents

Agents are the clients that gain the most and the ones most easily misled, since they believe what a program prints.

- `chispa test --json` puts the state in every message. There is no shorter form that omits it.
- `chispa wait --confirmed` blocks until the current snapshot is confirmed or contradicted.
- `chispa guard`, as a Git hook, refuses a commit whose snapshot is not confirmed.
- A contradiction that arrives after the agent has moved on is delivered with the next answer, whatever the question was.

## When something of ours breaks

- **The daemon dies.** The next command starts another. Verdicts on disk are complete or absent.
- **The engine dies.** Unanswered. rustc answers.
- **Everything dies.** `cargo test` works exactly as it did before Chispa was installed, because nothing in the project was changed.

## What would make this unnecessary

Two happy endings: rustc becomes fast enough by itself, or an engine becomes so reliable that confirming it locally finds nothing for months. In both cases the confirmation moves to CI, the daemon is retired, and what remains is the evidence that made it safe to do so.
