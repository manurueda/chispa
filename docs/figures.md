# Figures

How long people wait for `cargo test`, and what it takes of the machine, with plain Cargo and with Chispa. **Measured** on 24 December 2026 in hexyl and ripgrep, on machines of GitHub with Linux and 4 processors. helix is an [indication](../CONTRIBUTING.md#rules-for-claims-and-numbers), with five blocks and not ten. There is [no figure of a Mac](#what-they-do-not-say) here, and Chispa is made for Macs. From one we have [indications](../experiments/0022-the-first-launch/README.md#after-an-edit), taken the morning after.

In short, with `chispa test`:

- **You wait longer** for the first edit in a new worktree: 1.32 times as long in ripgrep, and 2.36 in hexyl. When four worktrees ask at once, the last one to have its answer waits 1.07 and 1.24 times as long. In hexyl the first build takes 1.08 times as long.
- **You wait less** for most of the rest. After an edit in the code it is 27 to 53% less in ripgrep, and only 5 to 9% less in hexyl. A second worktree with the same source has its answer at once.
- **It takes more of the machine.** Stock Rust does everything again to confirm the answer. So after an edit the processor works for 1.1 to 2.5 times as long, and for 3.5 and 5.7 times as long after the first one in a new worktree. The disk needs 2.2 to 2.4 times as much at the end.
- **Until it is confirmed** in one worktree, you wait longer than with Cargo alone whenever something has changed: 1.2 to 2.3 times as long after an edit, and 2.7 and 4.9 times after that first one.

With our cache behind plain Cargo, only a new worktree takes less. Nothing else is faster, and what is slower is in the tables.

**helix** goes the same way: 39 to 57% less wait after an edit, 1.20 times as long for the first one in a new worktree, and 2.3 times the disk. There a test that fails also takes longer to say so, 1.30 times.

**All of this is Chispa as it was in the evening of 24 December 2026.** [What has changed since then](#what-has-changed-since-then) is not in the figures.

Everything here comes from [experiment 0002](../experiments/0002-first-figures/), which has the samples, all the tables and the script. Anybody can [repeat it](#repeat-it).

## ripgrep

50,000 lines and 11 packages of its own. **Bold** is what takes longer or more than with plain Cargo.

| | Plain Cargo | `chispa test` | The same, confirmed by stock Rust | Cargo with our cache |
|---|---|---|---|---|
| **You wait longer, with one of the two** | | | | |
| The first edit there: inside a function of `ignore` | 5.45 s (5.42 to 5.52) | **7.17 s (7.15 to 7.24), 1.32 times** | **14.9 s (14.7 to 15.0), 2.74 times** | **7.24 s (7.22 to 7.28), 1.33 times** |
| *That edit and the question before it, together:* a new worktree, asking, editing and asking again | 25.53 s (25.43 to 25.60 s) | 7.20 s (7.18 to 7.27 s), 0.28 times | | 13.05 s (13.01 to 13.15 s), 0.51 times |
| The first build | 19.9 s (19.8 to 20.1) | 20.4 s (20.2 to 20.6), no difference shown | **26.4 s (26.3 to 26.7), 1.32 times** | **21.4 s (21.3 to 21.6), 1.08 times** |
| *Of the four worktrees at once, below:* the one that waits longest | 17.4 s (17.2 to 17.5) | **18.6 s (18.0 to 19.2), 1.07 times** | | **18.7 s (18.5 to 19.0), 1.08 times** |
| **You wait less with `chispa test`** | | | | |
| Nothing has changed | 4.16 s (4.14 to 4.18) | 0.0098 s (0.0097 to 0.0100), less than 0.01 times | 0.0222 s (0.0219 to 0.0225), 0.01 times | 4.22 s (4.21 to 4.25), no difference shown |
| A second worktree with the same source | 20.0 s (20.0 to 20.1) | 0.0281 s (0.0279 to 0.0288), less than 0.01 times | 0.0401 s (0.0398 to 0.0412), less than 0.01 times | 5.80 s (5.76 to 5.87), 0.29 times |
| An edit inside a function of `grep-printer` | 5.35 s (5.33 to 5.37) | 2.91 s (2.89 to 2.94), 0.54 times | **9.75 s (9.64 to 9.80), 1.82 times** | 5.44 s (5.41 to 5.49), no difference shown |
| An edit inside a function of `grep-cli` | 5.01 s (5.00 to 5.04) | 2.37 s (2.35 to 2.38), 0.47 times | **7.57 s (7.53 to 7.59), 1.51 times** | 5.06 s (5.02 to 5.10), no difference shown |
| An edit inside some functions of `grep-searcher` | 5.57 s (5.54 to 5.59) | 3.69 s (3.66 to 3.74), 0.66 times | **9.58 s (9.56 to 9.62), 1.72 times** | 5.68 s (5.59 to 5.73), no difference shown |
| Others see it: another method in `grep-searcher` | 6.43 s (6.42 to 6.46) | 4.65 s (4.62 to 4.70), 0.72 times | **11.1 s (11.0 to 11.1), 1.72 times** | 6.46 s (6.44 to 6.48), no difference shown |
| Others see it: another kind of error in `globset` | 7.07 s (7.03 to 7.12) | 4.80 s (4.76 to 4.82), 0.68 times | **12.4 s (12.3 to 12.4), 1.75 times** | 7.18 s (7.12 to 7.21), no difference shown |
| Others see it: how something of `globset` is shown | 8.53 s (8.47 to 8.58) | 6.22 s (6.16 to 6.27), 0.73 times | **14.1 s (13.9 to 14.2), 1.65 times** | 8.64 s (8.59 to 8.72), no difference shown |
| Only the tests inside `grep-searcher` | 5.37 s (5.34 to 5.42) | 1.31 s (1.28 to 1.33), 0.24 times | **7.11 s (7.02 to 7.21), 1.32 times** | 5.46 s (5.44 to 5.51), no difference shown |
| Only the tests inside `grep-cli` | 5.14 s (5.14 to 5.17) | 0.552 s (0.548 to 0.557), 0.11 times | **5.95 s (5.93 to 5.98), 1.16 times** | 5.26 s (5.21 to 5.28), no difference shown |
| Only a file of `tests/` | 4.94 s (4.90 to 4.96) | 4.64 s (4.60 to 4.70), 0.94 times | **9.70 s (9.66 to 9.75), 1.96 times** | 4.98 s (4.96 to 5.02), no difference shown |
| A test that fails: `globset` does not do what it asks yet | 1.72 s (1.68 to 1.74) | 0.709 s (0.703 to 0.712), 0.41 times | **3.20 s (3.17 to 3.22), 1.86 times** | 1.77 s (1.73 to 1.78), no difference shown |
| The mend in `globset`, and it passes again | 5.74 s (5.68 to 5.80) | 3.16 s (3.14 to 3.17), 0.55 times | **8.92 s (8.87 to 8.99), 1.55 times** | 5.80 s (5.77 to 5.86), no difference shown |
| Two more new worktrees at once, each with an edit | 38.1 s (37.9 to 38.3) | 13.1 s (11.8 to 15.3), 0.35 times | 23.7 s (23.3 to 24.2), 0.62 times | 13.7 s (13.2 to 14.3), 0.36 times |
| Four worktrees at once, each with another edit | 16.8 s (16.6 to 17.1) | 15.7 s (15.3 to 17.1), 0.94 times | **36.2 s (34.8 to 37.0), 2.16 times** | 17.1 s (16.5 to 18.2), no difference shown |
| **No difference shown** | | | | |
| Another edit in `globset`, and it still fails | 2.04 s (2.02 to 2.09) | 2.00 s (1.96 to 2.02), no difference shown | **4.09 s (4.03 to 4.11), 2.00 times** | 2.14 s (2.10 to 2.19), no difference shown |
| **Processor time of everything, with the confirmation** | | | | |
| The first build | 68.2 s (67.8 to 68.7) | **87.6 s (86.8 to 88.2), 1.29 times** | | **72.0 s (71.7 to 72.3), 1.06 times** |
| Nothing has changed | 8.34 s (8.31 to 8.39) | 0.0313 s (0.0300 to 0.0396), less than 0.01 times | | 8.45 s (8.39 to 8.60), no difference shown |
| A second worktree with the same source | 67.8 s (67.7 to 68.1) | 0.0496 s (0.0489 to 0.0507), less than 0.01 times | | 13.9 s (13.7 to 14.6), 0.21 times |
| The first edit there: inside a function of `ignore` | 12.5 s (12.4 to 12.5) | **44.0 s (43.8 to 44.1), 3.53 times** | | **18.4 s (18.3 to 18.5), 1.48 times** |
| An edit inside a function of `grep-printer` | 12.2 s (12.1 to 12.2) | **25.4 s (25.2 to 25.5), 2.08 times** | | 12.2 s (12.1 to 12.2), no difference shown |
| An edit inside a function of `grep-cli` | 11.1 s (11.1 to 11.2) | **17.9 s (17.8 to 18.0), 1.61 times** | | 11.1 s (11.1 to 11.3), no difference shown |
| An edit inside some functions of `grep-searcher` | 13.0 s (12.9 to 13.1) | **26.8 s (26.7 to 27.2), 2.07 times** | | 13.1 s (13.0 to 13.2), no difference shown |
| Others see it: another method in `grep-searcher` | 15.9 s (15.8 to 16.1) | **31.9 s (31.4 to 32.4), 2.01 times** | | 16.0 s (15.8 to 16.1), no difference shown |
| Others see it: another kind of error in `globset` | 18.2 s (18.2 to 18.3) | **35.6 s (35.5 to 35.8), 1.95 times** | | 18.5 s (18.4 to 18.7), no difference shown |
| Others see it: how something of `globset` is shown | 23.1 s (22.9 to 23.2) | **41.5 s (41.5 to 42.0), 1.80 times** | | 23.4 s (23.0 to 23.8), no difference shown |
| Only the tests inside `grep-searcher` | 12.3 s (12.3 to 12.4) | **16.4 s (16.2 to 17.2), 1.33 times** | | 12.5 s (12.4 to 12.5), no difference shown |
| Only the tests inside `grep-cli` | 11.5 s (11.4 to 11.6) | **12.9 s (12.8 to 13.0), 1.12 times** | | 11.6 s (11.5 to 11.7), no difference shown |
| Only a file of `tests/` | 10.6 s (10.6 to 10.7) | **26.4 s (26.3 to 26.5), 2.48 times** | | 10.7 s (10.6 to 10.8), no difference shown |
| A test that fails: `globset` does not do what it asks yet | 5.54 s (5.48 to 5.62) | **9.17 s (9.11 to 9.24), 1.65 times** | | 5.81 s (5.77 to 5.83), no difference shown |
| Another edit in `globset`, and it still fails | 6.85 s (6.82 to 6.90) | **14.2 s (14.0 to 14.3), 2.08 times** | | 7.15 s (7.07 to 7.22), no difference shown |
| The mend in `globset`, and it passes again | 13.6 s (13.5 to 13.6) | **23.6 s (23.6 to 23.8), 1.74 times** | | 13.8 s (13.8 to 13.8), no difference shown |
| Two more new worktrees at once, each with an edit | 146 s (145 to 148) | 86.0 s (85.6 to 86.6), 0.59 times | | 48.3 s (47.9 to 48.5), 0.33 times |
| Four worktrees at once, each with another edit | 66.1 s (65.8 to 66.6) | **140 s (140 to 142), 2.12 times** | | 68.2 s (68.1 to 69.0), no difference shown |
| **The machine** | | | | |
| Memory in the first build, at its highest | 555 MB (547 to 573) | 552 MB (524 to 577), no difference shown | | 545 MB (517 to 578), no difference shown |
| Memory in the last step, at its highest | 1.43 GB (1.37 to 1.46) | 640 MB (606 to 647), 0.45 times | | 570 MB (546 to 595), 0.40 times |
| Disk, after the first build | 1.14 GB (1.14 to 1.14) | **3.05 GB (3.05 to 3.05), 2.67 times** | | **2.19 GB (2.19 to 2.19), 1.92 times** |
| Disk, at the end | 4.58 GB (4.58 to 4.58) | **11.2 GB (11.2 to 11.2), 2.44 times** | | **5.76 GB (5.76 to 5.76), 1.26 times** |

## hexyl

2,400 lines and one package.

| | Plain Cargo | `chispa test` | The same, confirmed by stock Rust | Cargo with our cache |
|---|---|---|---|---|
| **You wait longer, with one of the two** | | | | |
| The first edit there: inside a function of the library | 0.531 s (0.529 to 0.532) | **1.26 s (1.20 to 1.26), 2.36 times** | **2.59 s (2.53 to 2.60), 4.87 times** | 0.553 s (0.546 to 0.558), no difference shown |
| *That edit and the question before it, together:* a new worktree, asking, editing and asking again | 8.07 s (8.04 to 8.09 s) | 1.28 s (1.23 to 1.28 s), 0.16 times | | 1.76 s (1.72 to 1.76 s), 0.22 times |
| *Of the four worktrees at once, below:* the one that waits longest | 1.43 s (1.43 to 1.44) | **1.77 s (1.74 to 1.82), 1.24 times** | | 1.50 s (1.48 to 1.51), no difference shown |
| The first build | 7.56 s (7.53 to 7.57) | **8.17 s (8.17 to 8.19), 1.08 times** | **9.46 s (9.45 to 9.48), 1.25 times** | **8.09 s (8.08 to 8.10), 1.07 times** |
| An edit inside a table of the library | 0.427 s (0.420 to 0.430) | 0.400 s (0.396 to 0.409), 0.94 times | **0.957 s (0.945 to 0.973), 2.24 times** | **0.460 s (0.456 to 0.466), 1.08 times** |
| A test that fails: the library does not do what it asks yet | 0.399 s (0.398 to 0.400) | 0.400 s (0.394 to 0.404), no difference shown | **0.908 s (0.902 to 0.920), 2.28 times** | **0.427 s (0.423 to 0.433), 1.07 times** |
| Only a file of `tests/` | 0.222 s (0.220 to 0.223) | 0.191 s (0.190 to 0.194), 0.86 times | **0.507 s (0.505 to 0.509), 2.29 times** | **0.236 s (0.234 to 0.237), 1.06 times** |
| Another edit in the library, and it still fails | 0.498 s (0.489 to 0.503) | 0.482 s (0.479 to 0.487), no difference shown | **1.09 s (1.08 to 1.10), 2.20 times** | **0.526 s (0.525 to 0.532), 1.06 times** |
| **You wait less with `chispa test`** | | | | |
| Nothing has changed | 0.0831 s (0.0829 to 0.0842) | 0.0049 s (0.0048 to 0.0049), 0.06 times | 0.0105 s (0.0104 to 0.0110), 0.13 times | 0.0827 s (0.0821 to 0.0832), no difference shown |
| A second worktree with the same source | 7.53 s (7.51 to 7.55) | 0.0208 s (0.0207 to 0.0210), less than 0.01 times | 0.0264 s (0.0261 to 0.0265), less than 0.01 times | 1.21 s (1.20 to 1.21), 0.16 times |
| An edit inside a function of the library | 0.497 s (0.475 to 0.501) | 0.467 s (0.465 to 0.469), 0.94 times | **1.08 s (1.07 to 1.09), 2.17 times** | 0.518 s (0.496 to 0.524), no difference shown |
| An edit inside a function of the program | 0.321 s (0.320 to 0.322) | 0.291 s (0.289 to 0.293), 0.91 times | **0.710 s (0.707 to 0.712), 2.21 times** | 0.337 s (0.335 to 0.338), no difference shown |
| Others see it: a type that may get more cases | 0.636 s (0.632 to 0.638) | 0.603 s (0.600 to 0.610), 0.95 times | **1.36 s (1.32 to 1.36), 2.13 times** | 0.651 s (0.609 to 0.664), no difference shown |
| Others see it: a type with another name | 0.678 s (0.668 to 0.684) | 0.644 s (0.634 to 0.649), 0.95 times | **1.43 s (1.39 to 1.44), 2.11 times** | 0.703 s (0.699 to 0.706), no difference shown |
| The mend in the library, and it passes again | 0.490 s (0.479 to 0.492) | 0.456 s (0.447 to 0.460), 0.93 times | **1.06 s (1.05 to 1.07), 2.16 times** | 0.509 s (0.488 to 0.512), no difference shown |
| Two more new worktrees at once, each with an edit | 15.4 s (15.4 to 15.5) | 2.34 s (2.19 to 2.38), 0.15 times | 4.65 s (4.44 to 4.75), 0.30 times | 2.26 s (2.15 to 2.30), 0.15 times |
| Four worktrees at once, each with another edit | 1.26 s (1.19 to 1.36) | 1.14 s (0.952 to 1.56), 0.91 times | **2.57 s (2.30 to 2.88), 2.05 times** | 1.25 s (1.05 to 1.44), no difference shown |
| **Processor time of everything, with the confirmation** | | | | |
| The first build | 27.9 s (27.9 to 28.0) | **32.9 s (32.9 to 32.9), 1.18 times** | | 28.8 s (28.8 to 28.9), no difference shown |
| Nothing has changed | 0.126 s (0.119 to 0.134) | 0.0236 s (0.0235 to 0.0239), 0.19 times | | 0.129 s (0.119 to 0.130), no difference shown |
| A second worktree with the same source | 28.0 s (28.0 to 28.1) | 0.0328 s (0.0325 to 0.0428), less than 0.01 times | | 3.54 s (3.52 to 3.56), 0.13 times |
| The first edit there: inside a function of the library | 1.30 s (1.29 to 1.31) | **7.42 s (7.38 to 7.49), 5.71 times** | | 1.36 s (1.36 to 1.38), no difference shown |
| An edit inside a table of the library | 1.11 s (1.10 to 1.11) | **2.43 s (2.43 to 2.44), 2.20 times** | | 1.16 s (1.15 to 1.17), no difference shown |
| An edit inside a function of the library | 1.25 s (1.24 to 1.26) | **2.73 s (2.72 to 2.74), 2.18 times** | | 1.29 s (1.28 to 1.31), no difference shown |
| An edit inside a function of the program | 0.659 s (0.654 to 0.664) | **1.48 s (1.48 to 1.49), 2.25 times** | | 0.682 s (0.682 to 0.693), no difference shown |
| Others see it: a type that may get more cases | 1.54 s (1.52 to 1.54) | **3.39 s (3.36 to 3.44), 2.20 times** | | **1.62 s (1.60 to 1.66), 1.05 times** |
| Others see it: a type with another name | 1.65 s (1.64 to 1.68) | **3.61 s (3.58 to 3.62), 2.18 times** | | 1.72 s (1.71 to 1.73), no difference shown |
| Only a file of `tests/` | 0.350 s (0.350 to 0.350) | **0.825 s (0.824 to 0.831), 2.36 times** | | 0.366 s (0.361 to 0.371), no difference shown |
| A test that fails: the library does not do what it asks yet | 1.03 s (1.02 to 1.03) | **2.33 s (2.32 to 2.33), 2.27 times** | | **1.08 s (1.07 to 1.09), 1.05 times** |
| Another edit in the library, and it still fails | 1.22 s (1.22 to 1.24) | **2.71 s (2.70 to 2.72), 2.22 times** | | **1.29 s (1.28 to 1.31), 1.06 times** |
| The mend in the library, and it passes again | 1.20 s (1.19 to 1.21) | **2.67 s (2.66 to 2.69), 2.22 times** | | **1.27 s (1.26 to 1.28), 1.06 times** |
| Two more new worktrees at once, each with an edit | 60.6 s (60.5 to 60.6) | 15.6 s (15.4 to 15.8), 0.26 times | | 7.48 s (7.42 to 7.51), 0.12 times |
| Four worktrees at once, each with another edit | 5.03 s (5.01 to 5.07) | **10.6 s (10.6 to 10.7), 2.11 times** | | 4.97 s (4.95 to 5.01), no difference shown |
| **The machine** | | | | |
| Memory in the first build, at its highest | 474 MB (471 to 480) | 471 MB (467 to 475), no difference shown | | 478 MB (470 to 504), no difference shown |
| Memory in the last step, at its highest | 439 MB (418 to 459) | 244 MB (237 to 267), 0.56 times | | 273 MB (266 to 281), 0.62 times |
| Disk, after the first build | 319 MB (319 to 319) | **871 MB (871 to 871), 2.73 times** | | **550 MB (550 to 550), 1.72 times** |
| Disk, at the end | 1.28 GB (1.28 to 1.28) | **2.80 GB (2.80 to 2.80), 2.19 times** | | **1.52 GB (1.51 to 1.52), 1.19 times** |

## helix

96,000 lines and 14 packages of its own. **An indication:** five blocks are too few to call anything a difference by the protocol. The ratios are here all the same, and what is within 5% says *no difference shown*.

| | Plain Cargo | `chispa test` | The same, confirmed by stock Rust | Cargo with our cache |
|---|---|---|---|---|
| **You wait longer, with one of the two** | | | | |
| A test that fails: `helix-core` does not do what it asks yet | 11.1 s (11.0 to 11.3) | **14.4 s (13.9 to 14.9), 1.30 times** | **29.3 s (28.0 to 29.6), 2.64 times** | 11.3 s (11.2 to 11.5), no difference shown |
| The first edit there: inside a function of `helix-lsp` | 43.1 s (42.6 to 43.2) | **51.6 s (51.3 to 51.7), 1.20 times** | **125 s (125 to 126), 2.91 times** | 43.5 s (43.2 to 43.9), no difference shown |
| *That edit and the question before it, together:* a new worktree, asking, editing and asking again | 175.35 s (174.97 to 178.08 s) | 51.68 s (51.31 to 51.74 s), 0.29 times | | 102.25 s (101.98 to 102.55 s), 0.58 times |
| An edit inside a function of `helix-core` | 35.5 s (35.5 to 36.0) | 18.9 s (17.6 to 18.9), 0.53 times | **64.8 s (63.8 to 64.9), 1.82 times** | **38.0 s (38.0 to 39.8), 1.07 times** |
| **You wait less with `chispa test`** | | | | |
| The first build | 133 s (132 to 136) | 120 s (119 to 121), 0.90 times | **182 s (180 to 183), 1.37 times** | 138 s (137 to 139), no difference shown |
| Nothing has changed | 25.3 s (25.2 to 26.3) | 0.0155 s (0.0149 to 0.0164), less than 0.01 times | 0.0321 s (0.0313 to 0.0321), less than 0.01 times | 25.7 s (25.3 to 26.4), no difference shown |
| A second worktree with the same source | 133 s (132 to 135) | 0.0526 s (0.0526 to 0.0536), less than 0.01 times | 0.0692 s (0.0692 to 0.0703), less than 0.01 times | 58.6 s (58.5 to 59.2), 0.44 times |
| An edit inside some functions of `helix-view` | 38.7 s (38.2 to 39.4) | 19.5 s (18.8 to 19.6), 0.50 times | **62.9 s (61.9 to 63.3), 1.62 times** | 39.8 s (38.8 to 40.4), no difference shown |
| An edit inside some functions of `helix-term` | 35.6 s (35.5 to 35.7) | 21.5 s (21.1 to 22.0), 0.60 times | **60.8 s (60.7 to 61.1), 1.71 times** | 36.5 s (36.1 to 36.6), no difference shown |
| Another edit inside a function of `helix-core` | 35.0 s (34.9 to 35.1) | 15.0 s (14.9 to 15.1), 0.43 times | **54.7 s (54.4 to 55.1), 1.56 times** | 35.4 s (35.3 to 35.5), no difference shown |
| Others see it: another method in `helix-core` | 48.1 s (47.0 to 48.9) | 29.5 s (28.6 to 29.9), 0.61 times | **82.8 s (81.4 to 83.0), 1.72 times** | 48.0 s (47.9 to 49.2), no difference shown |
| Others see it: another field in `helix-dap-types` | 40.9 s (40.8 to 41.2) | 19.8 s (19.6 to 20.1), 0.48 times | **64.4 s (63.6 to 65.3), 1.57 times** | 41.3 s (40.9 to 41.9), no difference shown |
| Only the tests inside `helix-core` | 34.7 s (34.7 to 35.4) | 15.2 s (14.8 to 15.3), 0.44 times | **55.6 s (54.8 to 55.8), 1.60 times** | 35.5 s (35.2 to 36.0), no difference shown |
| The mend in `helix-core`, and it passes again | 40.4 s (39.4 to 40.4) | 21.0 s (20.6 to 21.3), 0.52 times | **66.0 s (65.9 to 68.6), 1.63 times** | 40.7 s (40.4 to 40.8), no difference shown |
| **Processor time of everything, with the confirmation** | | | | |
| The first build | 493 s (491 to 505) | **652 s (641 to 652), 1.32 times** | | 502 s (501 to 507), no difference shown |
| Nothing has changed | 82.5 s (81.8 to 85.5) | 0.0711 s (0.0708 to 0.0718), less than 0.01 times | | 83.1 s (81.9 to 89.8), no difference shown |
| A second worktree with the same source | 497 s (491 to 503) | 0.129 s (0.120 to 0.129), less than 0.01 times | | 198 s (197 to 201), 0.40 times |
| The first edit there: inside a function of `helix-lsp` | 143 s (142 to 144) | **391 s (389 to 395), 2.73 times** | | 144 s (144 to 146), no difference shown |
| An edit inside a function of `helix-core` | 116 s (115 to 117) | **175 s (175 to 178), 1.51 times** | | 117 s (116 to 117), no difference shown |
| An edit inside some functions of `helix-view` | 125 s (125 to 128) | **191 s (189 to 195), 1.54 times** | | 126 s (125 to 126), no difference shown |
| An edit inside some functions of `helix-term` | 109 s (108 to 109) | **179 s (178 to 179), 1.65 times** | | 111 s (110 to 112), no difference shown |
| Another edit inside a function of `helix-core` | 115 s (114 to 115) | **177 s (170 to 178), 1.54 times** | | 116 s (116 to 117), no difference shown |
| Others see it: another method in `helix-core` | 157 s (157 to 162) | **260 s (258 to 260), 1.65 times** | | 160 s (160 to 162), no difference shown |
| Others see it: another field in `helix-dap-types` | 132 s (131 to 133) | **199 s (199 to 199), 1.51 times** | | 133 s (132 to 135), no difference shown |
| Only the tests inside `helix-core` | 116 s (116 to 117) | **173 s (172 to 174), 1.49 times** | | 118 s (116 to 119), no difference shown |
| A test that fails: `helix-core` does not do what it asks yet | 34.9 s (34.9 to 35.8) | **76.5 s (75.6 to 77.2), 2.19 times** | | 35.7 s (35.6 to 36.1), no difference shown |
| The mend in `helix-core`, and it passes again | 134 s (132 to 135) | **207 s (207 to 210), 1.54 times** | | 136 s (135 to 136), no difference shown |
| **The machine** | | | | |
| Memory in the first build, at its highest | 2.16 GB (2.00 to 2.16) | 2.18 GB (2.16 to 2.19), no difference shown | | 2.17 GB (2.15 to 2.18), no difference shown |
| Memory in the last step, at its highest | 1.36 GB (1.36 to 1.51) | **1.53 GB (1.51 to 1.56), 1.12 times** | | **1.59 GB (1.41 to 1.60), 1.17 times** |
| Disk, after the first build | 6.38 GB (6.38 to 6.38) | **16.1 GB (16.1 to 16.1), 2.52 times** | | **9.70 GB (9.70 to 9.70), 1.52 times** |
| Disk, at the end | 12.7 GB (12.7 to 12.7) | **28.9 GB (28.9 to 28.9), 2.28 times** | | **16.1 GB (16.1 to 16.1), 1.27 times** |

## Why some of it is slower

- **The first edit in a new worktree.** Chispa answers the first question there with what the other worktree knows, and builds nothing. So the edit pays for that build, and that is why the table has the two together. What it finds in the cache still leaves work to do:
  - rustc remembers what it did last time, and we bring that memory from the other worktree. But before Rust 1.102, on Linux, it [makes all the objects of a program again](https://github.com/rust-lang/rust/pull/166074) if the libraries are in another place. In ripgrep that is all that is lost: with [1.102.0-beta.2](../experiments/0002-first-figures/README.md#with-the-next-rust) the same edit took 0.88 times as long as with plain Cargo, and not 1.27 (*an [indication](../CONTRIBUTING.md#rules-for-claims-and-numbers), five blocks on 25 December 2026*). Rust 1.102 comes out on 4 February 2027, and [Chispa does not accept it yet](new-rust.md#1102-still-a-beta).
  - In hexyl and helix no compile of a crate of their own is shared, or hardly any. They can use a macro, and on Linux [we cannot see what macros read](supported.md#machines). On a Mac we can.
- **A test that fails, in helix.** We do not know why. The machine reads some 1 GB from the disk in that step and nothing with Cargo, maybe because what we keep does not fit in its memory. We have not separated that from the confirmation.
- **Four at once.** All of them also ask for the confirmation, and the first ones begin theirs while the last one still waits for its answer. That is what we think. We have not tried it without them.
- **The first build** also writes everything to the cache.
- **The processor.** The confirmation builds and tests the same thing again with stock Rust, in a copy of the worktree. That is what [a provisional answer](architecture/verdicts.md) costs. It begins after the answer, and whoever is waiting for something goes first.
- **The disk** holds that copy with all that was built in it, and the cache.

## What has changed since then

Of what is slower above, only one thing has a mend, and it is not ours: with Rust 1.102 the first edit after a build that came from the cache no longer makes the objects of programs again. [Experiment 0013](../experiments/0013-several-agents/README.md#the-first-edit-after-a-build-with-two-versions-of-rust) says the same with two and four agents at once. On a Mac, Chispa now has macOS [look through new programs](architecture/image.md#macos-can-look-before) before somebody starts them. Linux does not look, so that changes nothing here. What we cannot see of macros on Linux [stays as it is](decisions.md), by decision D39. Nobody has measured again the four at once, the processor of the confirmation or the disk.

## How to read them

- **Until the answer** is what you wait for in the terminal. `chispa test` gives an answer that is [provisional](architecture/verdicts.md), so there is a second figure: until stock Rust has confirmed it, if you ask for that at once. You do not have to wait for it to go on working.
- **`7.17 s (7.15 to 7.24)`** is the median of ten blocks, and the two values that hold the middle half of them.
- **`1.32 times`** is one median divided by the other. It only says so if it is a difference by [the protocol](benchmark-protocol.md#reading-the-numbers): 5% or more, and an interval that leaves out 1. [The tables of the experiment](../experiments/0002-first-figures/results/) have all the intervals. The row that adds up two steps has none: there it is just one median divided by the other. For the one that waits longest, the interval comes from the samples in the same way as the others.
- **Processor time** is all that the machine worked until everything was quiet again: also what goes on behind after the answer, and the little that the system does by itself.
- There is no figure for everything together. In some steps Chispa does nearly nothing and in others it does more than Cargo, and a mean would hide both.

## What they do not say

- **How it is on a Mac.** Chispa is made for Macs, and there is no figure of one here. These are GitHub's machines with Linux, with 4 processors. A run by [the protocol](benchmark-protocol.md) needs a quiet Mac for itself, and we have not had one. With 12 or 16 processors, whatever goes on behind disturbs less, and there is more to gain from running tests at the same time. [On a Mac with 16](../experiments/0022-the-first-launch/README.md#after-an-edit) that was not quiet, `chispa test` after an edit took 33 to 53% less than `cargo test` in hexyl, and 34 to 93% less in ripgrep. The first edit in a new worktree took a tenth less in the first and 66% less in the second (*indications*).
- **How Linux compares with macOS.** Chispa does less on Linux. It cannot see there what macros do. So a crate that can use one of its own workspace is compiled in each worktree, and after an edit in a crate that uses any, everything above it is [compiled again](architecture/identity-and-keys.md#stopping-early), as with Cargo.
- **How it is while you go on typing.** Each step starts when nothing works behind any more. Whoever asks again after two seconds finds the machine busy with the confirmation of what they asked before. Only the steps with several worktrees at once have something of that.
- **How four agents do if they do not wait for stock Rust.** In the steps with several worktrees, each one asks `chispa wait` right after its answer. So the first confirmations run while others still wait for their answer, and nobody goes before them: they are being waited for too. By itself a confirmation starts later, and [gives way](architecture/verdicts.md#sharing-one-machine). [Experiment 0013](../experiments/0013-several-agents/README.md) has agents that do not wait.
- **How soon an answer is confirmed when nobody asks.** `chispa wait` came right after each answer, and that is the shortest that it can be. By itself Chispa [waits for a pause](rfcs/0000-command-line.md) first.
- **How it is in a project with heavy tests,** or with C code, or with a thousand dependencies. There are only a few projects here, and none of them is like that.
- **How it compares with other caches,** such as sccache or kache.
- **Whether the answers were right in general.** Each one was the same as that of plain Cargo, and with one that was not there would be no page. But these are a few edits. [Other tests look for wrong answers](architecture/correctness.md) every night.
- **How it is without debug information.** All of this is with what Cargo leaves in a `dev` build.

## Where and when

- **When:** 24 December 2026, from 19:19 to 21:22 UTC. Ten blocks for hexyl and ripgrep after one that does not count. helix had five after one, from 21:24 to 01:06. No sample was noisy, no answer was wrong, and nothing was swapped.
- **Machines:** virtual ones of GitHub, one for each project, with 4 processors, 16 GB and Linux 7.0. hexyl had an AMD EPYC 9V74, ripgrep an Intel Xeon Platinum 8573C and helix an AMD EPYC 7763, so do not compare the times of one project with those of another.
- **Versions:** Rust 1.100.1, and Chispa as of commit `c78282d63`. That one is of the copy in which we worked, so you will not find it in this repository. What Chispa has learned since then is not here.

## Repeat it

```console
git clone https://github.com/manurueda/chispa
cd chispa
python3 experiments/0002-first-figures/measure.py hexyl ripgrep
```

It takes hours, and the machine should have nothing else to do. Or have GitHub do it, in a copy of the repository of your own:

```console
gh workflow run bench.yml -f what="hexyl ripgrep"
```

**GitHub sets the variable `CI`, and `measure.py` takes it away.** Since 1.99, Cargo compiles nothing incrementally if it is there, [even if it is empty](https://github.com/rust-lang/cargo/pull/17220). Then an edit takes longer than for anybody at home, whatever it is built with. If you write a script of your own, start with `unset CI`. `CARGO_INCREMENTAL=1` is not the same: it also turns it on for `release`, which nobody has.
