# Documentation

Start with the [presentation](https://manurueda.github.io/chispa/): it tells the whole story in half an hour. Come here for the detail.

| I want to | Read |
|---|---|
| Understand the idea | [Fast answers, confirmed](architecture/verdicts.md) |
| See how the parts fit together | [Architecture](architecture/README.md) |
| Find my way in the code | [One edit, followed through it](architecture/tour.md) |
| Do something | [Work you can take](../DELEGATION.md), then the [checklist](../CHECKLIST.md) |
| Have my coding agents use it | [With coding agents](agents.md) |
| Have several at once on one Mac | [Several agents on one Mac](several-agents.md) |
| Use Ohm, Forge or Cranelift | [The compilers of others](engines.md) |
| Add an engine | [Adding an engine](adding-an-engine.md) |
| Know with which versions, tools and machines it works | [What is supported](supported.md) |
| Look at a new version of Rust | [When a new Rust comes out](new-rust.md) |
| Know what can change with the next version, or go back to an older one | [What a version promises](versions.md) |
| Make a release, or take one back | [How a release is made](releasing.md) |
| Know in what order, and when to stop | [Roadmap](roadmap.md) |
| Know how long people wait, with it and without it | [Figures](figures.md) |
| Know how much faster it could be | [Estimates](estimates.md) |
| Check a figure | [Evidence](evidence.md) |
| Know what we have got wrong | [In the first draft](evidence.md#what-the-first-draft-got-wrong), and [since then](evidence.md#what-we-have-got-wrong-since-then) |
| Know what could go wrong | [Risks](risks.md) |
| Know why something is the way it is | [Decisions](decisions.md), [RFCs](rfcs/README.md) |
| Know what we think of Blaze, and what we reuse | [Blaze](blaze.md) |
| Know why we do not use Nix, and where it would fit | [Nix](nix.md) |
| Find out why a build is slow, and tell you | [A build that takes too long](slow-builds.md) |
| Make stock Rust faster, with or without Chispa | [Stock Rust, with better settings](tuned-stock.md) |
| Measure something | [Benchmark protocol](benchmark-protocol.md), [experiments](../experiments/README.md) |
| Show how a real day of work goes, without its code | [Record a session](recording.md) |
| Know what others are building, and how far it is | [What others are doing](upstream.md) |
| Look up a word | [Glossary](glossary.md) |

## Rules for these documents

- One place for each fact. Everywhere else, a link.
- What exists and what is planned never share a sentence without saying which is which.
- Every figure has a [label](../CONTRIBUTING.md#rules-for-claims-and-numbers).
- `python3 scripts/check_docs.py` checks links, headings and task numbers, and that a function is in the file where a link such as [`Asker::ask`](../crates/chispa/src/ask.rs) says.

The presentation is [`index.html`](index.html), a single file without dependencies. Edit it by hand: each slide is a `<section>`.
