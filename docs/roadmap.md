# Roadmap

Seven phases, in the order in which they are worth most if the project stops halfway. There are no dates: nobody is paid to keep them, and invented dates help nobody.

Every phase has a **reason to start**, a **gate** to pass and a **reason to stop**, all written before it begins. The thresholds are **targets** chosen by judgement. Changing one needs a pull request that says why, *before* the result is known.

```mermaid
flowchart LR
  P0["0 Measure"] --> P1["1 Share"]
  P0 --> P2["2 Answer fast,<br/>confirm behind"]
  P1 --> P2
  P2 --> P3["3 Generate"]
  P2 --> P4["4 Patch"]
  P2 --> P5["5 Remember"]
  P0 -.-> P6["6 Research"]
```

| If we stop after | What remains |
|---|---|
| Phase 0 | A tuned recipe, an honest comparison of the fast compilers, and a benchmark anybody can repeat |
| Phase 1 | Several agents on one Mac without fighting, and a referee that finds wrong results in any cache or compiler |
| Phase 2 | Fast answers that can be trusted |
| Phases 3 to 5 | Improvements that live in Cranelift, TPDE, Wild and rustc, with or without us |

By our [estimates](estimates.md#what-each-thing-would-cost), phases 0 to 2 are within reach of a few volunteers. Phases 3 to 5 are contributions to projects that already exist.

**We have not kept to the order.** Much of the code of phases 1 and 2, and some of phases 4 and 5, was written on 23 and 24 December 2026, before Phase 0 had measured anything. No gate has been passed, and none has moved. If the measurements say that a phase should not have started, its code goes.

## Phase 0: Measure

**Start:** now.

| Gate | Target | Our estimate today |
|---|---|---|
| The benchmark agrees with itself | Two runs of the same setup differ by less than 3% | |
| There is a tuned recipe | Each setting has its measured effect | 4.1 s down to 2.5 s for a medium project |
| Worktrees repeat each other's work | At least half of the processor time of a fresh worktree is the same | 89% (77 to 97%) |
| A fast engine works on a Mac | One of them builds and tests a public workload, three times sooner than the tuned recipe | Likely for small projects, unknown for large ones |
| Not every edit needs confirming | At least three edits between two moments that matter | Unknown |
| Building is what costs | More processor time goes to building the tests than to running them | Unknown. It depends on the project. |

**Stop everything if** the tuned recipe alone gives an answer in under a second for a medium project. Publish it and go home happy.

**Skip Phase 2 for now if** no fast engine can build any of the workloads on a Mac. The referee, the shared cache and the upstream work are still worth it.

**Start with [running fewer tests](../DELEGATION.md#wp-211-run-only-the-tests-that-matter) if** running them costs more than building them. A compiler that took no time at all would not help those projects.

## Phase 1: Share

**Start if** worktrees really repeat work.

| Gate | Target | Our estimate today |
|---|---|---|
| More work per hour with eight clients | At least 1.5 times that of the tuned recipe | 2.4 times (1.3 to 4.5) |
| A fresh worktree | At most half the time | 45 s down to 10 s |
| The machine survives | Swap does not grow during the test | |
| Nothing wrong | No wrong result in 30,000 comparisons | |

**Stop if** Cargo ships its own cache for the whole account and it passes the same gate. Recommend it, and offer the referee to its authors.

## Phase 2: Answer fast, confirm behind

**Start if** a fast engine works on a Mac and not every edit needs confirming.

| Gate | Target | Our estimate today |
|---|---|---|
| Provisional answer, medium project | Half of them within 1 s, 95% within 3 s | 0.2 to 0.6 s in the likely case |
| Processor time per edit | At most 60% of the tuned recipe's | About 46% confirming every fifth edit |
| Never confused | No provisional answer shown as confirmed, no commit let through | |
| Contradictions | Fewer than 2 in 100 answers after the first month, each one with a cause | Unknown. 5 in 100 is our guess for the start. |
| People keep it | Four of five still use it after four weeks | |

**Stop if** confirming costs more than it saves, or if people turn it off.

**Retire it with honours if** an engine agrees with rustc for months. Then confirmation belongs in CI.

## Phase 3: Generate

**Start if** generating code is at least 15% of the wait after Phase 2. Our estimate for a medium project is 17%.

| Gate | Target |
|---|---|
| Accepted upstream | Every contribution is merged, or handed over with a note |
| Worth it | At least 10% less waiting on one public workload, with released versions |
| Right | No new kind of wrong code in a month of random programs |

**Stop if** the maintainers do not want the help, or if the fast engines have made it irrelevant.

## Phase 4: Patch

**Start if** linking and launching are at least 20% of the wait. Our estimate for a medium project is 23%.

| Gate | Target |
|---|---|
| Link and first launch after a small edit | 200 ms or less on a medium project |
| Reliable | No failure in 10,000 patched programs launched |
| Honest | Everything it does not understand is a full link, and the share is published |

**Stop if** linking less and a faster linker already get below 300 ms. The rest is hard to maintain and would gain little.

## Phase 5: Remember

**Start if** rustc's front end is at least 40% of the wait. Our estimate for a medium project is 54%.

| Gate | Target |
|---|---|
| Accepted upstream | At least one improvement is on nightly |
| Worth it | At least 15% less waiting on one public workload |

**Stop if** the compiler team says that it does not help them. It is their project.

## Phase 6: Research

**Start** whenever somebody is curious. Nothing waits for it.

Each package ends with a verdict. **Stop** when [the rule](architecture/accelerators.md#the-rule) says no, and publish the arithmetic.

## How phases change

Phases 0 to 2 are planned in detail. The others are a best guess, made before measuring anything. Each phase ends with a package that applies the gate, writes down the decision and rewrites the next phase. It is normal for that to delete packages.
