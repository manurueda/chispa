# 0024: In real projects, does the first answer ever say something else than stock Rust?

**Label:** an *indication*, taken on 25 December 2026 on machines of GitHub with Linux (x86-64, 4 processors), and on the 26th on one Mac (M3 Max, macOS 27.0), with Rust 1.100.1. Only on a Mac does `quick` link programs in two parts, so on Linux that column says 0.

## Why it matters

[`quick`](../../docs/architecture/verdicts.md#engines) answers first and leaves work out: it compiles without Cargo, links on a Mac in [two parts](../../docs/architecture/image.md#two-parts-instead), runs programs at the same time, and does not run a test again that nothing has touched. Our own tests and [the hunts](../../docs/architecture/correctness.md) look at all of that in projects that we made for them. Here are real ones, with the changes that people have made in them.

**What would change our mind:** one first answer that stock Rust contradicts, and that nothing outside of the test explains. Whatever let that happen would be off until it is mended.

## Method

[`replay.py`](replay.py) works in a copy of a project, as somebody would. At each step it changes the source, asks `chispa test`, and then `chispa wait`, which is stock Rust with every program built and linked as Cargo does. It compares both: whether it compiles, and which tests fail.

1. **Commits:** the last ones that touch a source or a manifest, one after the other, along the main line.
2. **Small edits:** one line of the code by chance, where it changes a comparison, a number or a word. Then that goes back, and another line is next. Real commits hardly ever break a test, and these do.

Nothing is timed. So it may run while somebody else works.

## Result

| Project | Steps | Of them, a test fails | Do not compile | Tests, in all of them | Known from before | Programs linked in two parts | Not compared | **Wrong first answers** |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| bat, commits | 30 | 0 | 0 | 16,085 | 0% | 0 | 0 | **0** |
| bat, edits | 60 | 40 | 0 | 24,730 | 0% | 0 | 10 | **0** |
| chrono, commits | 30 | 30 | 0 | 17,123 | 0% | 0 | 0 | **0** |
| chrono, edits | 27 | 25 | 2 | 10,696 | 0% | 0 | 2 | **0** |
| fd, commits | 30 | 0 | 0 | 8,696 | 0% | 0 | 0 | **0** |
| fd, edits | 60 | 40 | 0 | 15,960 | 0% | 0 | 19 | **1** |
| hexyl, commits | 30 | 0 | 0 | 1,341 | 0% | 0 | 0 | **0** |
| hexyl, edits | 49 | 34 | 1 | 1,061 | 0% | 0 | 18 | **0** |
| just, commits | 30 | 30 | 0 | 76,088 | 0% | 0 | 0 | **0** |
| just, edits | 47 | 44 | 3 | 69,300 | 0% | 0 | 4 | **0** |
| ripgrep, commits | 30 | 0 | 0 | 38,099 | 26% | 0 | 0 | **0** |
| ripgrep, edits | 60 | 30 | 3 | 58,098 | 28% | 0 | 7 | **0** |
| tokio, commits | 30 | 0 | 0 | 5,437 | 10% | 0 | 0 | **0** |
| tokio, edits | 60 | 8 | 6 | 9,283 | 0% | 0 | 6 | **0** |

In all, 573 steps and 352,000 tests. A test failed in 281 of the steps, and 15 did not compile. In `chrono` three tests fail on that machine whatever the source is, and in `just` one does, with stock Rust too. So almost each of their steps has a failure.

**One first answer was another than the last, and both were right.** In `src/hyperlink.rs` of `fd` a `b'0'` had become `b'1'`, so the program no longer wrote a zero as it is. The test looks for the path of its temporary folder in what the program writes. In the copy where stock Rust confirms, the name of that folder has to have had a zero, and where somebody worked none. We did not see the names, but nothing else in that test is different there. `chispa wait` said as much: that the test "ends in another way in the copy than where somebody asked".

**66 steps were not compared.** In 58 the dice had chosen the same edit once more, so the final answer was already known. In 8 the edit made a test go on for ever, and nobody answered in ten minutes.

### On a Mac

Four of the projects, for at most 25 minutes each, while others were working on that Mac:

| Project | Steps | Of them, a test fails | Do not compile | Tests, in all of them | Known from before | Programs linked in two parts | Not compared | **Wrong first answers** |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| bat, commits | 30 | 0 | 0 | 16,055 | 1% | 435 | 0 | **0** |
| bat, edits | 11 | 8 | 0 | 4,514 | 2% | 182 | 0 | **0** |
| fd, commits | 30 | 30 | 0 | 8,588 | 13% | 75 | 0 | **0** |
| fd, edits | 30 | 30 | 0 | 7,704 | 29% | 58 | 2 | **1** |
| hexyl, commits | 30 | 0 | 0 | 1,341 | 19% | 107 | 0 | **0** |
| hexyl, edits | 16 | 11 | 0 | 291 | 5% | 75 | 6 | **0** |
| ripgrep, commits | 30 | 0 | 0 | 37,769 | 57% | 217 | 0 | **0** |
| ripgrep, edits | 30 | 12 | 1 | 30,930 | 68% | 197 | 2 | **0** |

In 207 steps, 1,346 programs were linked in two parts, and 43% of the tests did not run again, because nothing that they reach had changed. In `fd` one test fails on that Mac whatever the source is, with stock Rust too.

**The one that differs is the same as on Linux:** the dice chose the same edit, `b'0'` for `b'1'`, and the name of the temporary folder decides again.

## What we conclude

**None of the 704 first answers that we could compare was wrong because `quick` had left something out,** neither on Linux nor on a Mac, where it leaves out more. So nothing goes off, and nothing has to be mended.

## What it does not show

- **That the tests of a project say everything that a program does.** A program that is wrong in a way that no test sees looks right here. For that there is [the comparison of programs](../0018-our-own-linker/README.md#are-they-the-same-programs), and [the checker of images](../../docs/rfcs/0000-image-checker.md).
- **Edits that nobody makes by changing one line,** such as another version of a dependency, except where a commit did.

## Run it

It needs Rust 1.100.1, the network, and some gigabytes of disk. An edit can make a test go on for ever or ask for all the memory, and the script ends what does that.

```console
cargo build --release -p chispa
python3 experiments/0024-real-commits/replay.py target/release/chispa ~/real-commits results --projects ripgrep --commits 30 --edits 50
python3 experiments/0024-real-commits/replay.py table results
```
