# 0014: Which settings of stock Rust make an edit faster?

**Label:** measured on 24 December 2026, on machines of GitHub with Linux (x86-64, 4 cores) and stock Rust 1.100.1. Such a machine is shared and there are 5 to 7 rounds, so the times are [indications](../../CONTRIBUTING.md#rules-for-claims-and-numbers). Nothing here comes from a Mac.

## Why it matters

Chispa has to be faster than stock Rust [with good settings](../../docs/benchmark-protocol.md#what-counts-as-the-baseline), and not only than what one gets without looking. The settings also help whoever never installs Chispa. They are in [a page to copy from](../../docs/tuned-stock.md).

## Method

[`stock.py`](stock.py) builds the tests of a project (`cargo test --no-run`) after an edit, with each setting. All the settings of a project are in one job. They take turns, in another order in each round. `nothing` is there twice, so that the difference between the two says how much the machine changes by itself. There are two kinds of edits: one changes a number in a function, and the other one also adds a line above and changes the size of the function. The first round does not count.

| Project | What it is | The edit is in |
|---|---|---|
| ripgrep | 9 crates, and almost no macros | `globset`, which others use |
| starship | One program with a structure for each of its hundred settings, for `serde` | `src/utils/mod.rs` |
| helix | 14 crates | `helix-core`, under almost all the others |
| octocrab | A library that is almost only types for `serde`. Only its own tests. | `src/lib.rs` |

[`levels.sh`](levels.sh) shows the backtrace of a small program with each amount of debug information, and what it costs to change and go back.

## Result

Against `nothing`, in the same round: the middle one, and in brackets the lowest and the highest. Below 1 is faster.

| Project | Setting | Edit | Wait | Processor |
|---|---|---|---:|---:|
| ripgrep | nothing, again | A line more | 1.00 (0.93 to 1.04) | 0.99 (0.97 to 1.04) |
| ripgrep | nothing, again | Only a number | 0.98 (0.92 to 1.09) | 0.99 (0.94 to 1.03) |
| ripgrep | lines | A line more | 0.89 (0.83 to 0.91) | 0.86 (0.85 to 0.87) |
| ripgrep | lines | Only a number | 0.88 (0.83 to 0.91) | 0.86 (0.79 to 0.88) |
| ripgrep | lines, and none below | A line more | 0.89 (0.86 to 0.90) | 0.84 (0.83 to 0.87) |
| ripgrep | lines, and none below | Only a number | 0.84 (0.81 to 0.89) | 0.80 (0.76 to 0.84) |
| ripgrep | none | A line more | 0.79 (0.78 to 0.84) | 0.77 (0.76 to 0.84) |
| ripgrep | none | Only a number | 0.80 (0.75 to 0.84) | 0.77 (0.71 to 0.79) |
| ripgrep | all, in files apart | A line more | 0.89 (0.85 to 0.90) | 0.89 (0.85 to 0.96) |
| ripgrep | all, in files apart | Only a number | 0.89 (0.81 to 1.01) | 0.87 (0.79 to 0.96) |
| ripgrep | another build directory | A line more | 0.98 (0.94 to 1.05) | 0.99 (0.98 to 1.03) |
| ripgrep | another build directory | Only a number | 1.01 (0.95 to 1.04) | 1.00 (0.93 to 1.02) |
| ripgrep | large pages | A line more | 0.91 (0.86 to 1.00) | 0.93 (0.90 to 0.99) |
| ripgrep | large pages | Only a number | 0.92 (0.86 to 0.94) | 0.93 (0.84 to 0.96) |
| starship | lines | A line more | 0.90 (0.87 to 0.99) | 0.85 (0.73 to 0.89) |
| starship | lines | Only a number | 0.96 (0.92 to 1.06) | 0.86 (0.85 to 0.88) |
| starship | lines, and none below | A line more | 0.93 (0.75 to 1.10) | 0.86 (0.67 to 1.03) |
| starship | lines, and none below | Only a number | 0.99 (0.93 to 1.08) | 0.85 (0.84 to 0.85) |
| starship | none | A line more | 0.87 (0.79 to 0.97) | 0.77 (0.70 to 0.98) |
| starship | none | Only a number | 0.91 (0.86 to 1.03) | 0.82 (0.80 to 0.84) |
| starship | together | A line more | 0.89 (0.78 to 0.94) | 0.81 (0.76 to 0.88) |
| starship | together | Only a number | 0.92 (0.88 to 0.95) | 0.81 (0.80 to 0.82) |
| starship | fewer features | A line more | 1.11 (1.03 to 1.24) | 1.19 (0.98 to 1.37) |
| starship | fewer features | Only a number | 1.04 (0.85 to 1.13) | 0.98 (0.95 to 1.00) |
| helix | nothing, again | A line more | 0.96 (0.83 to 1.22) | 1.00 (0.98 to 1.02) |
| helix | nothing, again | Only a number | 1.15 (0.79 to 1.16) | 1.00 (1.00 to 1.02) |
| helix | lines | A line more | 0.69 (0.63 to 0.77) | 0.71 (0.70 to 0.73) |
| helix | lines | Only a number | 0.78 (0.62 to 0.80) | 0.71 (0.70 to 0.71) |
| helix | lines, and none below | A line more | 0.65 (0.61 to 0.77) | 0.68 (0.67 to 0.69) |
| helix | lines, and none below | Only a number | 0.73 (0.61 to 0.77) | 0.68 (0.67 to 0.69) |
| helix | none | A line more | 0.62 (0.58 to 0.71) | 0.63 (0.63 to 0.66) |
| helix | none | Only a number | 0.72 (0.59 to 0.73) | 0.64 (0.63 to 0.65) |
| helix | together | A line more | 0.67 (0.63 to 0.74) | 0.68 (0.67 to 0.69) |
| helix | together | Only a number | 0.75 (0.61 to 0.77) | 0.68 (0.67 to 0.69) |
| helix | large pages | A line more | 0.92 (0.80 to 1.10) | 0.96 (0.94 to 0.98) |
| helix | large pages | Only a number | 1.09 (0.81 to 1.16) | 0.96 (0.96 to 0.97) |

*Lines* is `debug = "line-tables-only"`. *None below* is `debug = false` for all that is not of the workspace, and *none* is `debug = false` for everything. *Together* is lines, none below and macros at 1. *All, in files apart* is `split-debuginfo = "unpacked"`. *Fewer features* is `--no-default-features`. *Large pages* is for the memory of rustc itself. The exact words are in `SETUPS`, in the script.

**Everything from nothing,** one build of each:

| Project | Setting | Wait, s | Processor, s | In `target`, MB |
|---|---|---:|---:|---:|
| ripgrep | nothing | 14 | 51 | 1,168 |
| ripgrep | lines | 12 | 43 | 785 |
| ripgrep | none | 10 | 39 | 484 |
| ripgrep | lines, and none below | 11 | 42 | 642 |
| ripgrep | all, in files apart | 14 | 51 | 894 |
| ripgrep | another build directory | 14 | 51 | 1,168 |
| starship | nothing | 94 | 333 | 3,253 |
| starship | macros at 1 | 138 | 505 | 3,257 |
| starship | lines | 85 | 294 | 2,115 |
| starship | none | 78 | 272 | 1,611 |
| starship | lines, and none below | 81 | 281 | 1,780 |
| starship | together | 126 | 455 | 1,791 |
| starship | fewer features | 82 | 288 | 2,973 |
| helix | nothing | 114 | 423 | 6,425 |
| helix | lines | 91 | 345 | 3,261 |
| helix | none | 81 | 312 | 2,231 |
| helix | lines, and none below | 87 | 331 | 2,764 |
| helix | together | 123 | 468 | 2,820 |
| octocrab | nothing | 104 | 224 | 2,331 |
| octocrab | macros at 1 | 137 | 364 | 2,309 |
| octocrab | macros at 3 | 163 | 470 | 2,319 |

**Macros compiled with `opt-level` 1 and 3:**

| Project | Setting | Edit | Wait | Processor |
|---|---|---|---:|---:|
| octocrab | nothing, again | A line more | 1.00 (1.00 to 1.01) | 1.00 (1.00 to 1.01) |
| octocrab | nothing, again | Only a number | 1.00 (0.99 to 1.01) | 1.00 (0.99 to 1.01) |
| octocrab | macros at 1 | A line more | 0.94 (0.93 to 0.96) | 0.95 (0.94 to 0.95) |
| octocrab | macros at 1 | Only a number | 0.92 (0.92 to 0.94) | 0.93 (0.92 to 0.94) |
| octocrab | macros at 3 | A line more | 0.93 (0.92 to 0.94) | 0.94 (0.94 to 0.95) |
| octocrab | macros at 3 | Only a number | 0.93 (0.91 to 0.97) | 0.93 (0.91 to 0.98) |
| starship | macros at 1 | A line more | 1.05 (0.91 to 1.09) | 0.99 (0.98 to 1.06) |
| starship | macros at 1 | Only a number | 1.01 (0.97 to 1.11) | 0.98 (0.96 to 1.03) |

**The largest process after an edit,** in MB, with a line more: ripgrep 359 with `nothing` and 357 with both lines, starship 1,582 and 1,322, helix 1,935 and 830. In starship it is 1,583 and 1,222 when only a number changes.

**Going back costs nothing.** `levels.sh` built three amounts of debug information, and then the same three again: Cargo compiled none of them a second time.

**A backtrace** says the same files and lines with `line-tables-only`. With `false` it has only names. The program of `levels.sh` inlines nothing. In another one we saw that functions that were inlined have shorter names with `line-tables-only`, and are missing with `false`.

## What we conclude

- **Less debug information is worth it everywhere,** in processor time. In waiting it is clear in ripgrep and helix, and in starship it is hardly more than what the machine changes by itself.
- **Macros at 1 are for few projects.** octocrab saves 1.2 seconds in each edit and pays 33 more in the first build. starship pays 44 and saves nothing. So Chispa does not set it by itself.
- **3 is no better than 1,** and [some versions of Rust compile wrongly there](../../docs/supported.md#versions-of-rust).
- **Another build directory and fewer features** change nothing that we can see after an edit.

## What was wrong with our first runs

`nothing` and `nothing, again` have one target directory. At first the size of the edit went by the round, so whoever came second in a round found the size there already, and had less to do: in starship 11 seconds of processor in the place of 17. That made `nothing` look better than it is. Now each directory has its own sizes.

The runs of ripgrep and starship are from before that. For starship we count only the first build of each round in that directory. In ripgrep the second one was no faster than the first, so all of them count. helix and octocrab ran with the script as it is here.

## What it does not show

- **What a Mac does.** There the linker does not copy debug information, and a new program has to be looked at.
- **What a debugger can still do.** We have tried none.
- **A new worktree,** except for what its first build takes without a cache.
- **Macros together with less debug information in octocrab,** and duplicate versions of a dependency.
- **How long macros themselves take.** The script asks rustc, and in the two projects with many macros there was no time left for it.

## Run it

```console
cargo install --git https://github.com/rust-lang/measureme summarize
RUNNER_TEMP=/path/to/an/empty/folder python3 stock.py 26 helix
```

It needs Rust 1.100.1, the network, and some 20 GB of disk (estimated). After 26 minutes it begins nothing else. It leaves its tables in the folder `out`. [`results.json`](results.json) has a line for each build of the four projects.
