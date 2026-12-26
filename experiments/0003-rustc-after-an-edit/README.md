# 0003: What does rustc do with its time after a small edit?

**Label:** measured, on 24 December 2026, on a machine of GitHub with Linux. It is about how the time of one program divides, and not about which of two programs is faster, so not all of the [benchmark protocol](../../docs/benchmark-protocol.md) fits. [What is not as it says](#what-is-not-as-the-protocol-says) is below. [What a Mac does](#on-a-mac) and [the changes of people in a large crate](#after-the-changes-of-people-in-a-large-crate) are from two days later, and what comes from the Mac are indications, because others were at work there.

## Why it matters

**The decision:** whether anybody should write a faster code generator for tests. One of our own would cost [12 to 60 person-months](../../docs/estimates.md#what-each-thing-would-cost), and it makes one thing shorter: turning what rustc has understood into machine code. Reading the source, checking it, choosing which functions need code, remembering for the next time and linking stay as they are.

**What would change our mind:** 15% or more of what somebody waits for. That is where [Phase 3](../../docs/roadmap.md#phase-3-generate) starts.

## Method

[`run.py`](run.py) takes two public projects, each one at a fixed commit, and four of their libraries:

| Library | Project | Lines | What an edit has rustc make again in its package |
|---|---|---:|---|
| `grep-cli` | ripgrep | 2,100 | The library and its unit tests |
| `globset` | ripgrep | 3,700 | The library and its unit tests |
| `helix-core` | helix | 17,000 | The library, its unit tests, and two test programs more |
| `helix-term` | helix | 27,000 | The library, its unit tests, the program `hx`, its unit tests, and one test program more |

It builds the tests of each library with `cargo test --no-run`, and then changes one line inside a function, again and again, always into something that it was not before. Nobody outside of the function can see the change. There are two kinds:

- **number:** another number in an expression;
- **line:** the same, and one more line above it, so that everything below it in the file moves.

After each edit it builds the tests again, with stock Cargo and stock Rust 1.100.1, incrementally, and one job at a time, so that nothing waits for a processor. The first edit warms up. The second one is built without a profile, to see what that costs. The other three are built with rustc's own profiler (`-Zself-profile`), and the table has the middle one of the three. All of it is done without debug information (`debug = 0`) and with all of it (`debug = 2`, what Cargo does if nobody says anything).

The profiler says how long each thing took without the others that it asked for. `run.py` puts them in groups, and its list is in the script:

| Group | What it is |
|---|---|
| Front end | Reading, macros, names, types and borrows, and asking other crates about theirs |
| Choosing | Which functions need code here, generic ones of others included, what they are called, and which of them can stay as they were |
| **Code** | Building the representation that LLVM reads, and LLVM. **This is all that another code generator would replace.** |
| Remembering | Reading what rustc wrote down the last time, and writing it for the next one |
| Metadata | What the crates above need to know |
| Linking | Putting the library together, or having the linker make a program |

### What is not as the protocol says

- **There is no baseline,** because no two setups are compared, and so there are no blocks and nothing at random.
- **Three profiles for each edit,** and not ten. What all the compiles of a build took together is at most 3.1% away from the middle one, and the wait at most 3.3%. For a library alone it is at most 3.6%, except for one profile of `grep-cli`, with 16% of 0.1 seconds. The edit without a profile was built only once.
- **The machine is virtual.** Nothing else of ours ran in it, and what its neighbours do we cannot see. `results.json` says which one it was and how busy it was before.
- **The Mac was busy.** It is an M3 Max with 16 cores, and the work of others gave it load averages of 13 to 98. We ran this below it, with four jobs for what does not count.

## Result

This is all that rustc did after an edit, for the library and for its tests. *Work* is what all its threads took together, in milliseconds, and the shares are of that. *Wait* is what somebody waits for Cargo, in milliseconds too. *LLVM at work* is the part of the wait from the first thing that LLVM got until the last one was ready, so it is about the most that any other code generator could save.

| Library | Edit | Debug | Work | Front end | Choosing | **Code** | Linking | Wait | LLVM at work |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| grep-cli | number | 0 | 504 | 23% | 5% | 2% | 60% | 665 | 4% |
| grep-cli | line | 0 | 538 | 25% | 5% | 4% | 58% | 679 | 5% |
| globset | number | 0 | 835 | 37% | 7% | 6% | 39% | 968 | 6% |
| globset | line | 0 | 1814 | 54% | 4% | 19% | 18% | 1867 | 12% |
| helix-core | number | 0 | 4018 | 22% | 8% | 0% | 60% | 4432 | 1% |
| helix-core | line | 0 | 4066 | 24% | 8% | 1% | 58% | 4463 | 1% |
| helix-term | number | 0 | 13957 | 11% | 14% | 2% | 65% | 14396 | 2% |
| helix-term | line | 0 | 17819 | 19% | 12% | 13% | 51% | 17406 | 15% |
| grep-cli | number | 2 | 715 | 16% | 4% | 2% | 70% | 863 | 3% |
| grep-cli | line | 2 | 747 | 18% | 4% | 4% | 67% | 880 | 4% |
| globset | number | 2 | 1082 | 29% | 6% | 8% | 48% | 1205 | 7% |
| globset | line | 2 | 2196 | 45% | 3% | 24% | 24% | 2189 | 15% |
| helix-core | number | 2 | 5995 | 15% | 6% | 0% | 72% | 6437 | 1% |
| helix-core | line | 2 | 6119 | 16% | 6% | 1% | 70% | 6522 | 1% |
| helix-term | number | 2 | 22110 | 7% | 10% | 2% | 75% | 22573 | 3% |
| helix-term | line | 2 | 44869 | 12% | 5% | 44% | 36% | 34177 | 29% |

And this is the library alone, in milliseconds:

| Library | Edit | Debug | Front end | Choosing | Code | Remembering | Metadata | Linking | Share of code |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| grep-cli | number | 0 | 53 | 14 | 5 | 21 | 4 | 4 | 5% |
| grep-cli | line | 0 | 55 | 14 | 7 | 21 | 4 | 4 | 7% |
| globset | number | 0 | 68 | 20 | 26 | 28 | 5 | 5 | 17% |
| globset | line | 0 | 92 | 20 | 25 | 29 | 5 | 5 | 14% |
| helix-core | number | 0 | 333 | 130 | 4 | 136 | 38 | 19 | 1% |
| helix-core | line | 0 | 360 | 128 | 10 | 140 | 36 | 19 | 1% |
| helix-term | number | 0 | 705 | 1022 | 112 | 504 | 58 | 82 | 5% |
| helix-term | line | 0 | 1647 | 1044 | 1236 | 512 | 57 | 82 | 27% |
| grep-cli | number | 2 | 54 | 15 | 6 | 23 | 4 | 6 | 6% |
| grep-cli | line | 2 | 54 | 15 | 10 | 22 | 4 | 5 | 9% |
| globset | number | 2 | 69 | 21 | 39 | 29 | 5 | 7 | 23% |
| globset | line | 2 | 94 | 22 | 38 | 30 | 5 | 7 | 19% |
| helix-core | number | 2 | 339 | 138 | 6 | 144 | 38 | 30 | 1% |
| helix-core | line | 2 | 371 | 137 | 15 | 143 | 38 | 31 | 2% |
| helix-term | number | 2 | 742 | 1076 | 209 | 560 | 59 | 189 | 7% |
| helix-term | line | 2 | 2822 | 1140 | 11283 | 600 | 58 | 190 | 70% |

A line more costs `helix-term` 11 seconds of code with debug information, and 1.1 without. In `globset` it is the unit tests that take more than twice as long, and not the library.

### How often a change moves lines

[`moves.py`](moves.py) reads the last 500 commits of four public projects that change a file of Rust that was there before, or all of them if there are fewer. A piece of a change moves what is below it in the file if it has more lines than were there, or fewer.

| Project | Pieces | Of those, move lines | Files in a commit | Of those, move lines | Commits | Of those, move lines |
|---|---:|---:|---:|---:|---:|---:|
| hexyl | 1,494 | 56% | 312 | 72% | 246 | 78% |
| ripgrep | 5,381 | 63% | 1,149 | 71% | 500 | 81% |
| wasm-tools | 13,169 | 52% | 2,500 | 69% | 500 | 87% |
| helix | 4,297 | 66% | 1,061 | 81% | 500 | 87% |

So a change that moves nothing is the exception. A commit is more than what somebody changes between two builds, and one piece can be less, so what we want to know is between the first share and the last one.

### After the edits of our workloads

The [pinned workloads](../../workloads/README.md) have edits that are like those of people, and 15 of these 18 leave more lines than there were. [`pinned.py`](pinned.py) makes E1 to E9 in hexyl and in ripgrep, always in a project where everything is built, and builds all its tests. There is one profile of each, so a difference of a few points says nothing.

| Project | Edit | Debug | rustc ran | All, ms | Code | Front end | Linking | Wait, ms | LLVM |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|
| hexyl | E1 | 0 | 3 | 702 | 6% | 29% | 57% | 842 | 3% |
| hexyl | E2 | 0 | 3 | 675 | 7% | 26% | 59% | 811 | 4% |
| hexyl | E3 | 0 | 6 | 940 | 6% | 28% | 56% | 1195 | 3% |
| hexyl | E4 | 0 | 6 | 1196 | 9% | 40% | 44% | 1554 | 4% |
| hexyl | E5 | 0 | 6 | 954 | 6% | 29% | 56% | 1215 | 4% |
| hexyl | E6 | 0 | 6 | 872 | 6% | 23% | 61% | 1138 | 4% |
| hexyl | E7 | 0 | 6 | 984 | 7% | 30% | 54% | 1233 | 4% |
| hexyl | E8 | 0 | 1 | 220 | 7% | 43% | 44% | 369 | 2% |
| hexyl | E9 | 0 | 6 | 932 | 6% | 29% | 56% | 1198 | 3% |
| hexyl | E1 | 2 | 3 | 1097 | 6% | 19% | 70% | 1226 | 4% |
| hexyl | E2 | 2 | 3 | 1069 | 7% | 17% | 71% | 1301 | 4% |
| hexyl | E3 | 2 | 6 | 1448 | 7% | 19% | 68% | 1688 | 3% |
| hexyl | E4 | 2 | 6 | 1594 | 10% | 22% | 61% | 1794 | 5% |
| hexyl | E5 | 2 | 6 | 1531 | 6% | 19% | 68% | 1794 | 4% |
| hexyl | E6 | 2 | 6 | 1358 | 6% | 15% | 72% | 1626 | 3% |
| hexyl | E7 | 2 | 6 | 1497 | 7% | 20% | 66% | 1735 | 4% |
| hexyl | E8 | 2 | 1 | 283 | 8% | 17% | 70% | 347 | 3% |
| hexyl | E9 | 2 | 6 | 1437 | 6% | 19% | 68% | 1689 | 3% |
| ripgrep | E1 | 0 | 3 | 1888 | 3% | 27% | 54% | 2053 | 5% |
| ripgrep | E2 | 0 | 3 | 1798 | 2% | 26% | 55% | 1979 | 3% |
| ripgrep | E3 | 0 | 8 | 3185 | 6% | 28% | 52% | 3515 | 4% |
| ripgrep | E4 | 0 | 8 | 3462 | 16% | 29% | 44% | 3569 | 9% |
| ripgrep | E5 | 0 | 3 | 2295 | 12% | 31% | 43% | 2372 | 7% |
| ripgrep | E6 | 0 | 11 | 4210 | 6% | 26% | 52% | 4622 | 5% |
| ripgrep | E7 | 0 | 8 | 4269 | 21% | 29% | 39% | 4105 | 10% |
| ripgrep | E8 | 0 | 3 | 2059 | 7% | 29% | 49% | 2176 | 5% |
| ripgrep | E9 | 0 | 3 | 2365 | 8% | 36% | 42% | 2484 | 6% |
| ripgrep | E1 | 2 | 3 | 2859 | 5% | 19% | 64% | 3089 | 5% |
| ripgrep | E2 | 2 | 3 | 2689 | 3% | 19% | 66% | 2866 | 3% |
| ripgrep | E3 | 2 | 8 | 4550 | 7% | 19% | 64% | 4817 | 5% |
| ripgrep | E4 | 2 | 8 | 5087 | 18% | 20% | 53% | 5013 | 11% |
| ripgrep | E5 | 2 | 3 | 3305 | 13% | 23% | 54% | 3304 | 8% |
| ripgrep | E6 | 2 | 11 | 5989 | 7% | 20% | 63% | 6584 | 6% |
| ripgrep | E7 | 2 | 8 | 6340 | 24% | 21% | 47% | 5779 | 11% |
| ripgrep | E8 | 2 | 3 | 3043 | 8% | 21% | 60% | 3145 | 5% |
| ripgrep | E9 | 2 | 3 | 3396 | 10% | 26% | 54% | 3488 | 7% |

LLVM is at work in 2 to 10% of the wait without debug information, and in 3 to 11% with it. None of them gets to 15%. In wasm-tools, which is larger, the nine edits give 1 to 7% and 1 to 12% ([`pinned-wasm-tools.json`](pinned-wasm-tools.json), two days later).

### After the changes of people in a large crate

The edit in `helix-term` is one that we made up, in the one crate where LLVM has much to do. So [`people.py`](people.py) takes the last 20 commits of helix that change that crate and only files of Rust, 40 lines at most. All of them repair something, and 18 leave more or fewer lines than there were. What was there before each one is built, then the commit comes, and rustc says where the time went. There is one profile of each.

| LLVM at work, of the wait | Debug | The middle commit | Lowest and highest | At 15% or more |
|---|---|---:|---:|---:|
| Linux, 4 cores and nobody else | 0 | 13% | 2 to 21% | 1 of 20 |
| Mac, load average of 29 when it began | 0 | 14% | 3 to 28% | 8 of 20 |
| The same Mac, half an hour later, with 13 | 0 | **16%** | 5 to 23% | 12 of 20 |
| Linux | 2 | 23% | 2 to 47% | 14 of 20 |
| Mac, load average of 29 | 2 | 32% | 5 to 59% | 16 of 20 |

*From [`people.json`](people.json) and [`mac/people.json`](mac/people.json).*

### On a Mac

The first table of the results again, for three of the four libraries:

| Library | Edit | Debug | Work | Front end | Choosing | **Code** | Linking | Wait | LLVM at work |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| grep-cli | number | 0 | 620 | 16% | 3% | 2% | 22% | 716 | 7% |
| grep-cli | line | 0 | 661 | 15% | 2% | 3% | 18% | 663 | 7% |
| globset | number | 0 | 914 | 24% | 3% | 4% | 14% | 922 | 8% |
| globset | line | 0 | 1459 | 43% | 3% | 16% | 10% | 1453 | 11% |
| helix-term | number | 0 | 5418 | 22% | 21% | 3% | 23% | 5737 | 6% |
| helix-term | line | 0 | 9066 | 24% | 22% | 22% | 12% | 9158 | **24%** |
| grep-cli | number | 2 | 640 | 14% | 2% | 2% | 22% | 753 | 9% |
| grep-cli | line | 2 | 601 | 16% | 3% | 4% | 18% | 679 | 9% |
| globset | number | 2 | 1087 | 20% | 3% | 5% | 10% | 904 | 10% |
| globset | line | 2 | 1696 | 30% | 2% | 18% | 6% | 1300 | 18% |
| helix-term | number | 2 | 4992 | 21% | 24% | 5% | 21% | 5184 | 7% |
| helix-term | line | 2 | 29259 | 18% | 6% | 62% | 7% | 22395 | **48%** |

After the edits of the workloads, nine in each project, LLVM is at work in this part of the wait: the middle one, and in brackets the lowest and the highest.

| | Without debug information | With all of it |
|---|---:|---:|
| hexyl | 5% (2 to 6) | 4% (1 to 8) |
| ripgrep | 5% (3 to 13) | 11% (4 to 20) |
| wasm-tools | 6% (1 to 10) | 7% (4 to 21) |

Linking takes much less of rustc's time than with GNU `ld`, 6 to 23% and not 18 to 75%, so what is left counts for more.

*From [`mac/results.json`](mac/results.json) and [`mac/pinned.json`](mac/pinned.json).*

## What we conclude

- **One project of four reaches the limit, and by little.** After changes like those of people, without debug information, LLVM is at work in 5 or 6% of the wait on a Mac in hexyl, ripgrep and wasm-tools. In the largest crate of helix it is 14 to 16%. The limit is 15. What a back end that exists would save there is in [experiment 0005](../0005-cranelift-after-an-edit/README.md).
- **It depends on the edit.** When only a number changes, code is at most 8% of the work on Linux, and LLVM is at work in at most 7% of the wait. With one more line it is up to 19% and 15% without debug information, and up to 44% and 29% with it.
- **An edit that only changes a number is the best case, and no more than that.** The first edits that we looked at were all like that, and from them these documents concluded that nobody should write a code generator. That was too soon. People add and take away lines: from 78 to 87% of the commits of four projects do.
- **The other three are far from it.** After 27 edits like those of people, LLVM is at work in at most 13% of the wait without debug information, and 21% with it, on both systems. The only place where we have seen more is a crate of 27,000 lines.
- **Two crates of one project can say the opposite.** In `helix-core` code is never more than 1% of the work, and in `helix-term` it goes up to 44%.
- **To leave out the debug information saves as much as any code generator could, or more.** After an edit that adds a line, the wait is 15 to 49% shorter with `debug = 0`, and LLVM is at work in 1 to 29% of it with `debug = 2`. That is only a setting.
- **Linking is more than code in 13 of the 16 rows.** In `globset` with one more line they are about the same, and in `helix-term` with one more line and debug information code is more. This is with GNU `ld`.
- **Moving a line also gives the front end more to do.** In `globset` it has three times the work: types and borrows are checked again in functions that nobody touched. In `helix-term` it has two to three times the work. We do not know yet why.

## What it does not show

- **What happens on a Mac that does nothing else.** With less work of others the share went up, from 14 to 16%, and we do not know where it ends. `helix-core` was not measured there.
- **How much another code generator would save.** It also needs time, and what it makes can take longer to link and to run.
- **What the usual edit is.** There is one place in each of four libraries, two kinds of edits there, nine edits in each of three projects, and 20 commits of another one. The commits say how often lines move, but not how many are below them, and comments and tests count as everything else.
- **What somebody waits for with all the cores.** Cargo had one job at a time. With several, the parts of a build overlap in another way.
- **The time without a profile.** The profile costs 4 to 13% more processor time, and it is in all these figures.
- **A clean line between code and the rest.** What rustc has to find out because the code generator asks for it, such as how a type is laid out, counts as front end. In `helix-term` with one more line and no debug information that is some 0.4 seconds of 17.8. What LLVM gets built counts as code, and which functions it gets counts as choosing.
- **Every name.** In `results.json`, what took less than 1% of a compile is only in the sums. For some small compiles that was so for LLVM too, and its share of the wait can be a little too small there. Since then the script keeps it always.

## Run it

```console
cargo install --git https://github.com/rust-lang/measureme summarize
python3 run.py /path/to/an/empty/folder
```

It needs `rustup`, the network for two small clones and what they depend on, and about 14 minutes. It prints the two tables. [`results.json`](results.json) has a line for each build, the ones that warm up included.

The others take 3 minutes, 20, half an hour and less than one, each in another empty folder, and their results are in [`pinned.json`](pinned.json), [`pinned-wasm-tools.json`](pinned-wasm-tools.json), [`people.json`](people.json) and [`moves.json`](moves.json):

```console
python3 pinned.py /path/to/an/empty/folder ../../workloads hexyl ripgrep
python3 pinned.py /path/to/an/empty/folder ../../workloads wasm-tools
python3 people.py /path/to/an/empty/folder
python3 moves.py /path/to/an/empty/folder
```

What they left on the Mac is in [`mac`](mac/). To keep the files small, those of 26 December only have LLVM's own time with its name, and all the rest in the sums.
