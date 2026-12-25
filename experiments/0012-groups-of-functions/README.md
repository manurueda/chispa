# 0012: Is an edit ready sooner with another number of groups of functions?

**Label:** measured on machines of GitHub with Linux, 4 cores and stock Rust 1.100.1: fewer groups on 24 December 2026 (arm64), and more on the day after (x86-64). Such a machine is shared and there are four rounds, so the times are [indications](../../CONTRIBUTING.md#rules-for-claims-and-numbers). Nothing here comes from a Mac.

## Why it matters

rustc cuts each crate into groups of functions (`codegen-units`), up to 256 of them when it compiles incrementally. After an edit it makes the groups that changed again, and copies the object files of the others. On a Mac that copying was 5 to 8% of its time in [two edits of helix](../../docs/roadmap.md#what-the-gate-says-so-far). Fewer groups are fewer files to copy, and more code to make again in each one. It is a setting of stock Rust, so if fewer were better, it would be a line in the recipe.

More groups could help too, because what an edit makes again would be smaller. rustc begins with at most two groups for each module whose functions a crate compiles, and joins the smallest ones until there are 256. So a larger number only changes the crates that begin with more.

## Method

[`run.py`](run.py) builds all the tests of a project (`cargo test --no-run --workspace`) after an edit, with `codegen-units = 64`, with 16, and with nothing set. That last one is there twice, so that the difference between the two says how much the machine changes by itself. Then it does the same with 1024 and 4096, only for the packages of the workspace, without optimisations and with `opt-level = 1`. Each setup has its own target directory. All of them build the same edits, taking turns, and in each round another one goes first. No debug information.

There are three places in two public projects, and two more in ruff for the larger numbers. And there are two kinds of edits: with one more line above the change, and without. Every edit has another amount of code than the one before. The first edit of each kind does not count.

## Result

Against what Cargo does if nothing is set: the middle one of four rounds, and in brackets the lowest and the highest.

| Edit with one more line | Setup | Wait | Processor | Object files made, of those kept |
|---|---|---:|---:|---:|
| helix, in `helix-core`, under almost all the others | not set | 10.74 s | 34.11 s | 30 of 4,677 |
| | 64 | +15% (+3 to +19) | +11% (+10 to +15) | 40 of 2,067 |
| | 16 | +6% (0 to +16) | +11% (+10 to +13) | 31 of 929 |
| | not set, again | +5% (-2 to +15) | +1% (-1 to +2) | 30 of 4,677 |
| helix, in `helix-term`, at the top | not set | 9.00 s | 17.86 s | 10 of 4,677 |
| | 64 | **+37%** (+28 to +44) | **+62%** (+57 to +66) | 82 of 2,067 |
| | 16 | **+55%** (+48 to +59) | **+104%** (+99 to +108) | 29 of 929 |
| | not set, again | +1% (-2 to +4) | 0% (-1 to +2) | 10 of 4,677 |
| ripgrep, in `globset` | not set | 2.55 s | 8.13 s | 5 of 2,746 |
| | 64 | +4% (0 to +6) | 0% (-1 to 0) | 5 of 1,461 |
| | 16 | -4% (-8 to -1) | -5% (-6 to -2) | 5 of 453 |
| | not set, again | -2% (-3 to 0) | -1% (-1 to -1) | 5 of 2,746 |

When no line moves it goes the same way. In `helix-term` the wait is then 44% longer with 64 and 72% with 16, and in `globset` it is 10% shorter with 16.

### More than 256 groups

With 4096 the largest crate has 2,152 groups in ruff, 762 in helix and 319 in ripgrep. With `opt-level = 1` they are 2,152, 416 and 142, so there the number changes nothing in ripgrep. How long an edit with one more line waits, the middle one of four rounds:

| Edit | Not set | 1024 | 4096 | Not set, again | `opt-level = 1`, not set | 1024 | 4096 | Not set, again |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| ruff, in one rule of the linter | 8.87 s | +2% | +1% | -1% | 10.00 s | 0% | +1% | -2% |
| ruff, in what all the rules use | 8.90 s | +3% | +5% | 0% | 10.82 s | -7% | -5% | -5% |
| helix, in `helix-core`, under almost all the others | 6.57 s | +7% | +1% | 0% | 4.69 s | -2% | -3% | 0% |
| helix, in `helix-term`, at the top | 4.66 s | +3% | +5% | -1% | 28.91 s | 0% | -1% | +1% |
| ripgrep, in `globset` | 1.65 s | -1% | +3% | +2% | 2.69 s | 0% | 0% | 0% |

None of that is a difference: the same setting, twice, is as far apart. When no line moves, the wait goes from 2% shorter to 8% longer. The processor has from 1% less to 7% more to do, and in most of them it has more. From nothing ruff takes 4 to 8% longer, in one build of each.

## What we conclude

- **Leave it as it is.** In a large crate fewer groups cost far more than they can save: 11 seconds of processor more after each edit in `helix-term` with 64 groups, and 18 with 16.
- **More than 256 give nothing either,** also in projects that test with optimisations. After most of these edits rustc makes fewer than a dozen groups again, however many there are, so most of the wait is for something else.
- **What a setting cannot do is cut the group of one module.** rustc never does. Ohm [does](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/docs/optimizations.md?plain=1#L611), and says that with `opt-level = 1` an edit takes [33% less in one project and 46% in another](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/docs/optimizations.md?plain=1#L657) (*claimed*). Whoever wants that from stock Rust can cut the module.
- **In a small project 16 groups save a little:** 5% of the processor in ripgrep. That is not worth a setting that somebody has to take back when the project grows.
- **A Mac hardly changes this for `helix-term`** (*modelled*). What it can save there is the copying: at most some 0.19 seconds in each rustc of helix, by the profiles behind [the first three edits](../../docs/roadmap.md#what-the-gate-says-so-far), taken on a Mac of GitHub, and that edit starts about six. That is 1.1 seconds against the 11.

## What it does not show

- **What a Mac does.** For the edit in `helix-core` the model says nothing clear: it starts many more rustcs, so there the copying could be as much as what the larger groups cost.
- **Why 64 groups make more files again than 16** in `helix-term`, 82 against 29. rustc chooses by size what goes in each group, so an edit may move functions from one to another. We have not looked.
- **What happens with debug information.**
- **How fast the tests run.**

## Run it

```console
RUNNER_TEMP=/path/to/an/empty/folder python3 run.py 8
```

It needs Rust 1.100.1, the network, and some 10 GB of disk, and it took 23 minutes. It leaves its table in the folder `out`. [`results.json`](results.json) has each build. Since that run the script lets one say where Cargo has its files, which projects to build and with which numbers.

For more than 256 groups, and then once more with `UNITS_OPTIMIZED=1`:

```console
UNITS_SETUPS="1024 4096" UNITS_PROJECTS="ruff helix ripgrep" RUNNER_TEMP=/path/to/an/empty/folder python3 run.py 8
```

Its builds are in [`more-groups.json`](more-groups.json) and [`more-groups-optimized.json`](more-groups-optimized.json). Each time one machine had ruff and another one had helix and ripgrep, for 14 to 32 minutes.
