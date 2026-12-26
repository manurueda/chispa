# Risks

What could make this project fail, how we would notice, and what we would do. Ordered by how much they worry us.

| | Risk | Early sign | What we do about it |
|---|---|---|---|
| R1 | **Confirming costs too much.** Eight agents may produce edits faster than 16 cores can confirm. [Two projects](architecture/verdicts.md#others-have-tried) checked behind a fast answer and removed it, one of them because it cost more than checking first. | Confirmations pile up in the simulation of WP-205 | Confirm only what matters: before a commit, at pauses. Keep incremental state apart. It is built, and Phase 0 still has to measure it. |
| R2 | **The fast engines do not work on a Mac,** or only for small projects. There are already [reports of it](blaze.md#on-a-mac-today). | WP-011 finds that few public projects build | Start with the engines that keep rustc's front end. Our own, `quick`, needs none of them, and gains less. If none works, that is what remains, with the referee and the shared cache. |
| R13 | **Building is not what costs.** In projects with heavy tests, running them may cost more than compiling, and no compiler helps with that. | WP-006 separates both | Start with [running fewer tests](../DELEGATION.md#wp-211-run-only-the-tests-that-matter) |
| R3 | **One of them becomes so good that nobody needs us** | Months without contradictions | Celebrate, publish the figures, move confirmation to CI. This is a good ending. |
| R4 | **An engine disappears** or stops being about Rust. They are young, and some depend on one person. | Silence in the repository, a change of licence or of direction | At least two engines behind the same interface. We never link their code. |
| R5 | **Somebody trusts a provisional answer** and ships something broken | Agents that commit before confirmation in WP-210 | The state is in every message. [The guard](agents.md) refuses the commit, where somebody has installed it. An alarm reaches whoever acted on it. |
| R14 | **Our own cache gives a wrong result.** Every cache we studied [has done it](evidence.md#shared-build-caches). In ours the confirmation would hardly notice, because [it uses the same cache](architecture/sharing.md#where-it-could-still-be-wrong). | The referee, or a build without the cache, says something else | The referee looks for it with random edits, and behind a confirmation one in a hundred results [is compiled again](architecture/correctness.md#shadow-checks). What the cache does not understand it does not share. CI without it goes on being the judge. |
| R6 | **We are wrong ourselves:** the comparison says "agree" when they do not | The referee disagrees with our own comparison | The referee is a separate program with separate code. A clean build is the final judge. |
| R7 | **macOS changes the rules.** Scanning, signing and sandboxing can change in any release. | Failures on beta versions | Running our tests with each new macOS and Xcode is [task 902.3](../CHECKLIST.md#wp-902-compatibility-and-upstream-drift), and not done yet. Nothing depends on a private interface without a way back. |
| R8 | **Something private gets out.** A report contains code, and [a recording](recording.md#before-you-give-it-to-somebody) says how somebody works. | | Both stay on your machine. Nothing sends them: a person can, after reading one. A report ends with the list of what it contains, and a recording has no place for a name or for code. |
| R9 | **Too much plan, too little done.** 63 packages can scare people away or keep us busy ticking boxes. | Two months without a merged change that is not documentation | Phase 0 first, though [we have not kept to it](roadmap.md). Later phases are rewritten or deleted when their turn comes. |
| R15 | **Much code that few people know.** Coding agents wrote a good part of phases 1 and 2 in two days. | Questions about it that nobody can answer. Mistakes where the tests do not look. | Each crate says at its top what it does, and the two most delicate ones, the cache and what reads the source for it, where they can be wrong. We try it on large projects of others: [eight so far](../experiments/0017-projects-nobody-had-tried/README.md), on Linux, and another one every week. |
| R10 | **A single maintainer** | Reviews that wait more than two weeks | Packages that can be handed over, area leads, no private knowledge |
| R11 | **We annoy upstream** with proposals they did not ask for | Unanswered pull requests | Ask first, offer small finished pieces, take no for an answer |
| R12 | **The figures that justify the project are other people's,** and mostly from Linux | Phase 0 finds something else | Every figure has a label. The gates use our own measurements only. |

## The four assumptions that hold everything up

If one of these is false, the plan changes completely, so Phase 0 tests them first. [What its gates say](roadmap.md#what-the-gates-say), all together:

1. **Agents and people make several edits for each one that matters.** If every edit had to be confirmed, there would be nothing to save. *Nobody has measured it.* WP-008.
2. **A fast engine is right most of the time on real code, on a Mac.** Ours was: in four public projects none of [197 first answers](../experiments/0024-real-commits/README.md#on-a-mac) was wrong because of what it leaves out (*an indication*). WP-011 is about those of others.
3. **Worktrees repeat each other's work.** Published reports support it, and so do three public projects, [on Linux and on a Mac](../experiments/0019-shared-work/README.md) (*an indication*). WP-007.
4. **Building is most of what people wait for,** and not running the tests. It depends on the project: after an edit it is false in two of three, [on Linux](../experiments/0021-baselines/README.md#where-the-time-goes) and [on a Mac](../experiments/0021-baselines/README.md#on-a-mac) (*indications*).
