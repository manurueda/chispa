# Experiments

Each folder answers one question and holds everything needed to check the answer: the question, the method, the script, the raw data, the conclusion and what it does not show. Timings follow the [benchmark protocol](../docs/benchmark-protocol.md).

| Number | Question | Kind | Answer in a line |
|---|---|---|---|
| [0001](0001-worktree-artifacts/) | Which Cargo artifacts can two worktrees of one commit share? | Byte comparison, no timing | 4 of 15 as things are; 12 of 15 once paths are neutralised, and the other 3 rightly differ |

To add one, copy the structure of `0001`, take the next number, and add a row here.
