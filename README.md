# Chispa

**Fast Rust answers you can trust, on a Mac.**

New Rust compilers answer in a fraction of a second, and nobody can yet say how often they are right. Stock rustc is right and makes you wait. Chispa asks the fast one first, confirms with rustc behind, and always tells you which of the two you are looking at.

It is for people who run several coding agents on one Mac, each in its own Git worktree, and spend the day waiting for `cargo`.

**[See the presentation](https://manurueda.github.io/chispa/)** · [Take a piece of work](DELEGATION.md) · [Checklist](CHECKLIST.md) · [Architecture](docs/architecture/README.md)

> **Status: design.** There is nothing to install. There is a plan, with its evidence, its estimates and its reasons to stop, and one small experiment. Now is the cheapest moment to tell us that we are wrong.

## The idea

```mermaid
flowchart LR
  E["You or an agent<br/>edit"] --> F["Fast engine"]
  F -- "in tenths of a second" --> P["Passed, provisional"]
  P --> G["You keep working"]
  E --> R["Stock rustc,<br/>when there is room"]
  R -- "seconds later" --> C["Confirmed"]
  R -- "or" --> X["Contradicted:<br/>you know at once"]
```

- **Provisional** answers let you go on. They do not let you commit.
- **Confirmed** means that the exact version your project pins, unmodified, agrees.
- **Contradicted** is a bug in a compiler, found on real code, ready to report.

## What we write and what we reuse

| We reuse | We write |
|---|---|
| Fast compilers: Ohm, Forge, [Blaze](docs/blaze.md), rustc with Cranelift | The referee that finds where they are wrong |
| A shared cache: kache or another | The scheduler that decides what runs and when to confirm |
| Cargo and rustc, untouched | The record of how often each engine was right |

The first draft of this project planned to write a compiler back end, a cache and a linker. Then we looked at what 2026 had brought. [What changed](docs/evidence.md#what-the-first-draft-got-wrong).

## How much faster?

We have not measured it. What we [expect](docs/estimates.md), from saving a file to a running test, in a medium project on an M3 Max:

| | Likely | Range |
|---|---|---|
| Stock Rust | 4.1 s | 1.7 to 11 |
| Stock Rust, well tuned | 2.5 s | 1 to 6.5 |
| Fast engine, provisional | 0.2 to 0.6 s | 0.06 to 2.5 |

These are estimates, and they leave out the time your tests take to run. Replacing them with measurements is [Phase 0](docs/roadmap.md#phase-0-measure).

## Take part

There are **63 packages of work and about 600 tasks**, and six packages can start today. Several need no knowledge of compilers. Each one says why it matters, what to deliver and how you know you are done, so a person or a coding agent can take it without asking us anything.

1. Look at [what is ready](DELEGATION.md#ready-to-start-today).
2. Read [how we work](CONTRIBUTING.md).
3. Say that you are taking it.

Or read the part you believe least and [tell us why](https://github.com/manurueda/chispa/issues/new?template=design-challenge.yml).

## Licence

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), whichever you prefer. Chispa is independent: it is not part of the Rust Project, nor endorsed by it, by Apple or by any of the projects mentioned here.

*Chispa* is Spanish for *spark*.
