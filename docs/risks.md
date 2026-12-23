# Risks

What could make this project fail, how we would notice, and what we would do. Ordered by how much they worry us.

| | Risk | Early sign | What we do about it |
|---|---|---|---|
| R1 | **Confirming costs too much.** Eight agents may produce edits faster than 16 cores can confirm. | Confirmations pile up in the simulation of WP-205 | Confirm only what matters: before a commit, at pauses. Phase 0 measures it before we build it. |
| R2 | **The fast engines do not work on a Mac,** or only for small projects | WP-011 finds that few public projects build | Skip Phase 2 for now. The referee and the shared cache do not depend on them. |
| R3 | **One of them becomes so good that nobody needs us** | Months without contradictions | Celebrate, publish the figures, move confirmation to CI. This is a good ending. |
| R4 | **An engine disappears** or stops being about Rust. Both are young, and each depends on one person. | Silence in the repository, a change of licence or of direction | At least two engines behind the same interface. We never link their code. |
| R5 | **Somebody trusts a provisional answer** and ships something broken | Agents that commit before confirmation in WP-210 | The state is in every message. The commit hook refuses. An alarm reaches whoever acted on it. |
| R6 | **We are wrong ourselves:** the comparison says "agree" when they do not | The referee disagrees with our own comparison | The referee is a separate program with separate code. A clean build is the final judge. |
| R7 | **macOS changes the rules.** Scanning, signing and sandboxing can change in any release. | Failures on beta versions | WP-902 tests betas. Nothing depends on a private interface without a way back. |
| R8 | **The comparison spreads something private.** A report contains code. | | Reports stay on your machine. Sending one is a separate step, with a preview of everything in it. |
| R9 | **Too much plan, too little done.** 63 packages can scare people away or keep us busy ticking boxes. | Two months without a merged change that is not documentation | Phase 0 first. Later phases are rewritten or deleted when their turn comes. |
| R10 | **A single maintainer** | Reviews that wait more than two weeks | Packages that can be handed over, area leads, no private knowledge |
| R11 | **We annoy upstream** with proposals they did not ask for | Unanswered pull requests | Ask first, offer small finished pieces, take no for an answer |
| R12 | **The figures that justify the project are other people's,** and mostly from Linux | Phase 0 finds something else | Every figure has a label. The gates use our own measurements only. |

## The three assumptions that hold everything up

If one of these is false, the plan changes completely, so Phase 0 tests them first:

1. **Agents and people make several edits for each one that matters.** If every edit had to be confirmed, there would be nothing to save. *Nobody has measured it.* WP-008.
2. **A fast engine is right most of the time on real code, on a Mac.** WP-011.
3. **Worktrees repeat each other's work.** Published reports support it, on other people's projects. WP-007.
