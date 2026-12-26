# Experiments

Each folder answers one question and holds everything needed to check the answer: the question, the method, the script, the raw data, the conclusion and what it does not show. Timings follow the [benchmark protocol](../docs/benchmark-protocol.md).

| Number | Question | Kind | Answer in a line |
|---|---|---|---|
| [0001](0001-worktree-artifacts/) | Which Cargo artifacts can two worktrees of one commit share? | Byte comparison, no timing | 4 of 15 as things are; 12 of 15 once paths are neutralised, and the other 3 rightly differ |
| [0002](0002-first-figures/) | How long do people wait for `cargo test`, and what does it take? | Times, on Linux | After an edit, 27 to 53% less with `chispa test` in ripgrep and 5 to 9% in hexyl. The first edit in a new worktree takes longer: 1.32 and 2.36 times. The processor works about twice as long. |
| [0003](0003-rustc-after-an-edit/) | Where does rustc's time go after a small edit? | Times, on Linux | Making code is 0 to 8% of the work if a number changes and 1 to 44% if a line is added, so it is not decided whether to write another code generator |
| [0004](0004-panics-with-cranelift/) | What does a panic do in code from Cranelift? | What it prints, no timing | It cleans up after none of five, on Linux too |
| [0005](0005-cranelift-after-an-edit/) | How much sooner is an edit ready with Cranelift? | Times, on Linux | 12 and 6% in two libraries, and no difference in the other two |
| [0006](0006-rust-analyzer-in-each-worktree/) | What does rust-analyzer cost in each worktree, and what does our cache take away? | Times, on Linux | With 8 at once they are ready in 14 s instead of 68. After an edit each one waits as long as without us |
| [0008](0008-a-compiler-that-waits/) | What would it save to have a rustc before one needs it? | Times, on Linux | Its start, 4 to 5 ms for each compile, and nothing else |
| [0009](0009-when-only-cargo-is-killed/) | If somebody kills only Cargo, does its rustc write over the next build? | What a program says, no timing | Not with stock Rust. It did with us, behind a program that waits, and that is mended |
| [0010](0010-floors/) | What is the least that the system takes for each thing a build does? | Times, on Linux | Cargo with nothing to do and the smallest program are 99 ms on x86-64 and 188 on arm64, so 100 ms needs a way without Cargo |
| [0011](0011-caches-on-github/) | Does our cache help on the machines of GitHub? | Times, on Linux | No. With Rust 1.96 it takes longer than keeping the compiled crates of others, and with 1.101 just as long |
| [0012](0012-groups-of-functions/) | Is an edit ready sooner with another number of groups of functions? | Times, on Linux | No: with fewer it takes 37 to 55% longer in a large crate, and with more it takes the same |
| [0013](0013-several-agents/) | What happens when several agents edit and test at once? | Times, an indication, on Linux | From nothing, eight wait 69 s with `chispa test` and 200 with Cargo. After an edit, four wait 5.5 s and 8.4, with nearly twice the processor. The first edit in a new worktree takes 10.7 s and 26.1. |
| [0014](0014-settings-of-stock-rust/) | Which settings of stock Rust make an edit faster? | Times, on Linux | Less debug information: 14 to 37% less processor time. Optimised macros: 6 to 8% less waiting in one project, nothing in the other |
| [0015](0015-edits-that-stop-at-the-edge/) | How many edits leave the crates above as they were? | A count, no timing | In twelve projects, a third of the libraries that a commit changes, and at least that |
| [0016](0016-what-rustc-repeats/) | How much of what rustc does after an edit has it done before? | Times, an indication, on Linux | 39 to 90% of its time in `check`, and the largest part of that is reading the source again. Vector instructions could not save 1%. |
| [0017](0017-projects-nobody-had-tried/) | Are we right in large projects that nobody of us had tried, and [how much of an edit is running the tests](0017-projects-nobody-had-tried/tests.md)? | Files compared, and times as an indication, on Linux | In eight projects the cache gave no wrong result, and `chispa test` one wrong first answer, which was contradicted. After most edits running the tests takes longer than the build in two of three projects |
| [0018](0018-our-own-linker/) | What does a linker of our own save on a Mac, and does it write the same programs? | Times, an indication, on a Mac | One link takes 2 to 23 ms instead of 29 to 88. Of 238 programs 237 are equivalent, and the other one was a mistake of our checker |
| [0019](0019-shared-work/) | How much compile work do worktrees share? | Shares, and times as an indication, on Linux | After a pull request 54 to 97% without paths, and our cache saves 57 to 87%. After a week, from nothing to nearly all |
| [0020](0020-tests-left-out/) | Would a test that we leave out have failed? | A count, an indication, on Linux | None, in 77 commits and with 256 mutants. Some test failed with 133 of those |
| [0021](0021-baselines/) | What does stock Rust take, and where does the time go? | Times, an indication, on Linux | After a small edit, in running the tests, then in linking. From nothing with 4 processors, in waiting for one of them |
| [0022](0022-the-first-launch/) | Can macOS look through a new program before somebody starts it? | Times, an indication, on a Mac | Yes. After an edit `cargo test` with only our cache waits a third less in hexyl, and `chispa test` a fifth. Until then the cache did not make edits faster |
| [0023](0023-what-macros-read/) | What do popular macros and build scripts look at without saying so? | A list, no timing, on a Mac | 20 of 47 macros and 13 of 41 build scripts do. Eleven macros read files or folders of your project, and Cargo does not see when those change |
| [0024](0024-real-commits/) | In real projects, does the first answer ever say something else than stock Rust? | Answers compared, no timing, on Linux | In 507 real commits and small edits of seven projects none was wrong. One was another than the last, because of the name of a temporary folder |

[`fast-compilers`](fast-compilers/) asks the compilers of others about twenty popular crates. It has no results here, because their authors see them first.

To add one, copy the structure of `0001`, take the next number, and add a row here.
