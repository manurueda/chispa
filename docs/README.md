# Documentation

Start with the [presentation](https://manurueda.github.io/chispa/): it tells the whole story in half an hour. Come here for the detail.

| I want to | Read |
|---|---|
| Understand the idea | [Fast answers, confirmed](architecture/verdicts.md) |
| See how the parts fit together | [Architecture](architecture/README.md) |
| Do something | [Work you can take](../DELEGATION.md), then the [checklist](../CHECKLIST.md) |
| Add an engine | [Adding an engine](adding-an-engine.md) |
| Know with which versions and machines it works | [What is supported](supported.md) |
| Know what can change with the next version | [What a version promises](versions.md) |
| Make a release, or take one back | [How a release is made](releasing.md) |
| Know in what order, and when to stop | [Roadmap](roadmap.md) |
| Know how much faster it could be | [Estimates](estimates.md) |
| Check a figure | [Evidence](evidence.md) |
| Know what could go wrong | [Risks](risks.md) |
| Know why something is the way it is | [Decisions](decisions.md), [RFCs](rfcs/README.md) |
| Know what we think of Blaze, and what we reuse | [Blaze](blaze.md) |
| Know why we do not use Nix, and where it would fit | [Nix](nix.md) |
| Measure something | [Benchmark protocol](benchmark-protocol.md), [experiments](../experiments/README.md) |
| Look up a word | [Glossary](glossary.md) |

## Rules for these documents

- One place for each fact. Everywhere else, a link.
- What exists and what is planned never share a sentence without saying which is which.
- Every figure has a [label](../CONTRIBUTING.md#rules-for-claims-and-numbers).
- `python3 scripts/check_docs.py` checks links, headings and task numbers.

The presentation is [`index.html`](index.html), a single file without dependencies. Edit it by hand: each slide is a `<section>`.
