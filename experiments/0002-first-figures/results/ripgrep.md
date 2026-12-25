### What costs more

| Step | What | With | It takes | Without | Times as much |
| --- | --- | --- | --- | --- | --- |
| The first edit there: inside a function of `ignore` | Processor time of everything, until the machine is quiet | chispa-test | 44.0 s (43.8 s to 44.1 s) | 12.5 s (12.4 s to 12.5 s) | 3.53 times (3.51 to 3.55) |
| The first edit there: inside a function of `ignore` | Wait until stock Rust has confirmed it | chispa-test | 14.9 s (14.7 s to 15.0 s) | 5.45 s (5.42 s to 5.52 s) | 2.74 times (2.67 to 2.76) |
| The mend in `globset`, and it passes again | More on the disk than before the first step | chispa-test | 6.13 GB (6.12 GB to 6.13 GB) | 2.29 GB (2.29 GB to 2.29 GB) | 2.68 times (2.68 to 2.68) |
| The first build | More on the disk than before the first step | chispa-test | 3.05 GB (3.05 GB to 3.05 GB) | 1.14 GB (1.14 GB to 1.14 GB) | 2.67 times (2.67 to 2.67) |
| Nothing has changed | More on the disk than before the first step | chispa-test | 3.05 GB (3.05 GB to 3.05 GB) | 1.14 GB (1.14 GB to 1.14 GB) | 2.67 times (2.67 to 2.67) |
| Another edit in `globset`, and it still fails | More on the disk than before the first step | chispa-test | 6.10 GB (6.10 GB to 6.10 GB) | 2.29 GB (2.29 GB to 2.29 GB) | 2.67 times (2.67 to 2.67) |
| A test that fails: `globset` does not do what it asks yet | More on the disk than before the first step | chispa-test | 6.07 GB (6.07 GB to 6.07 GB) | 2.29 GB (2.29 GB to 2.29 GB) | 2.65 times (2.65 to 2.66) |
| Only the tests inside `grep-cli` | More on the disk than before the first step | chispa-test | 6.01 GB (6.00 GB to 6.01 GB) | 2.29 GB (2.29 GB to 2.29 GB) | 2.62 times (2.62 to 2.63) |
| Only a file of `tests/` | More on the disk than before the first step | chispa-test | 6.01 GB (6.00 GB to 6.01 GB) | 2.29 GB (2.29 GB to 2.29 GB) | 2.62 times (2.62 to 2.62) |
| Only the tests inside `grep-searcher` | More on the disk than before the first step | chispa-test | 5.97 GB (5.97 GB to 5.98 GB) | 2.28 GB (2.28 GB to 2.28 GB) | 2.62 times (2.62 to 2.62) |
| Others see it: how something of `globset` is shown | More on the disk than before the first step | chispa-test | 5.96 GB (5.95 GB to 5.96 GB) | 2.28 GB (2.28 GB to 2.28 GB) | 2.61 times (2.61 to 2.61) |
| Others see it: another kind of error in `globset` | More on the disk than before the first step | chispa-test | 5.93 GB (5.93 GB to 5.93 GB) | 2.28 GB (2.28 GB to 2.28 GB) | 2.60 times (2.60 to 2.60) |
| Only a file of `tests/` | Processor time of everything, until the machine is quiet | chispa-test | 26.4 s (26.3 s to 26.5 s) | 10.6 s (10.6 s to 10.7 s) | 2.48 times (2.47 to 2.52) |
| Others see it: another method in `grep-searcher` | More on the disk than before the first step | chispa-test | 5.66 GB (5.66 GB to 5.66 GB) | 2.28 GB (2.28 GB to 2.28 GB) | 2.48 times (2.48 to 2.48) |
| An edit inside some functions of `grep-searcher` | More on the disk than before the first step | chispa-test | 5.65 GB (5.65 GB to 5.65 GB) | 2.28 GB (2.28 GB to 2.28 GB) | 2.48 times (2.48 to 2.48) |
| Four worktrees at once, each with another edit | More on the disk than before the first step | chispa-test | 11.2 GB (11.2 GB to 11.2 GB) | 4.58 GB (4.58 GB to 4.58 GB) | 2.44 times (2.44 to 2.44) |
| An edit inside a function of `grep-cli` | More on the disk than before the first step | chispa-test | 5.57 GB (5.57 GB to 5.57 GB) | 2.28 GB (2.28 GB to 2.28 GB) | 2.44 times (2.44 to 2.44) |
| An edit inside a function of `grep-printer` | More on the disk than before the first step | chispa-test | 5.54 GB (5.54 GB to 5.54 GB) | 2.28 GB (2.28 GB to 2.28 GB) | 2.43 times (2.43 to 2.43) |
| The first edit there: inside a function of `ignore` | More on the disk than before the first step | chispa-test | 5.32 GB (5.32 GB to 5.32 GB) | 2.28 GB (2.28 GB to 2.28 GB) | 2.33 times (2.33 to 2.33) |
| Two more new worktrees at once, each with an edit | More on the disk than before the first step | chispa-test | 10.2 GB (10.2 GB to 10.2 GB) | 4.57 GB (4.57 GB to 4.57 GB) | 2.23 times (2.23 to 2.23) |
| Four worktrees at once, each with another edit | Wait until stock Rust has confirmed it | chispa-test | 36.2 s (34.8 s to 37.0 s) | 16.8 s (16.6 s to 17.1 s) | 2.16 times (2.12 to 2.18) |
| Four worktrees at once, each with another edit | Processor time of everything, until the machine is quiet | chispa-test | 140 s (140 s to 142 s) | 66.1 s (65.8 s to 66.6 s) | 2.12 times (2.10 to 2.14) |
| An edit inside a function of `grep-printer` | Processor time of everything, until the machine is quiet | chispa-test | 25.4 s (25.2 s to 25.5 s) | 12.2 s (12.1 s to 12.2 s) | 2.08 times (2.05 to 2.11) |
| Another edit in `globset`, and it still fails | Processor time of everything, until the machine is quiet | chispa-test | 14.2 s (14.0 s to 14.3 s) | 6.85 s (6.82 s to 6.90 s) | 2.08 times (2.04 to 2.10) |
| An edit inside some functions of `grep-searcher` | Processor time of everything, until the machine is quiet | chispa-test | 26.8 s (26.7 s to 27.2 s) | 13.0 s (12.9 s to 13.1 s) | 2.07 times (2.05 to 2.10) |
| Others see it: another method in `grep-searcher` | Processor time of everything, until the machine is quiet | chispa-test | 31.9 s (31.4 s to 32.4 s) | 15.9 s (15.8 s to 16.1 s) | 2.01 times (1.97 to 2.05) |
| Another edit in `globset`, and it still fails | Wait until stock Rust has confirmed it | chispa-test | 4.09 s (4.03 s to 4.11 s) | 2.04 s (2.02 s to 2.09 s) | 2.00 times (1.94 to 2.04) |
| Only a file of `tests/` | Wait until stock Rust has confirmed it | chispa-test | 9.70 s (9.66 s to 9.75 s) | 4.94 s (4.90 s to 4.96 s) | 1.96 times (1.94 to 1.99) |
| Others see it: another kind of error in `globset` | Processor time of everything, until the machine is quiet | chispa-test | 35.6 s (35.5 s to 35.8 s) | 18.2 s (18.2 s to 18.3 s) | 1.95 times (1.94 to 1.97) |
| The first build | More on the disk than before the first step | cargo-test-with-our-cache | 2.19 GB (2.19 GB to 2.19 GB) | 1.14 GB (1.14 GB to 1.14 GB) | 1.92 times (1.91 to 1.92) |
| Nothing has changed | More on the disk than before the first step | cargo-test-with-our-cache | 2.19 GB (2.19 GB to 2.19 GB) | 1.14 GB (1.14 GB to 1.14 GB) | 1.91 times (1.91 to 1.92) |
| A test that fails: `globset` does not do what it asks yet | Wait until stock Rust has confirmed it | chispa-test | 3.20 s (3.17 s to 3.22 s) | 1.72 s (1.68 s to 1.74 s) | 1.86 times (1.82 to 1.92) |
| An edit inside a function of `grep-printer` | Wait until stock Rust has confirmed it | chispa-test | 9.75 s (9.64 s to 9.80 s) | 5.35 s (5.33 s to 5.37 s) | 1.82 times (1.80 to 1.83) |
| Others see it: how something of `globset` is shown | Processor time of everything, until the machine is quiet | chispa-test | 41.5 s (41.5 s to 42.0 s) | 23.1 s (22.9 s to 23.2 s) | 1.80 times (1.78 to 1.82) |
| Others see it: another kind of error in `globset` | Wait until stock Rust has confirmed it | chispa-test | 12.4 s (12.3 s to 12.4 s) | 7.07 s (7.03 s to 7.12 s) | 1.75 times (1.73 to 1.76) |
| The mend in `globset`, and it passes again | Processor time of everything, until the machine is quiet | chispa-test | 23.6 s (23.6 s to 23.8 s) | 13.6 s (13.5 s to 13.6 s) | 1.74 times (1.73 to 1.76) |
| Others see it: another method in `grep-searcher` | Wait until stock Rust has confirmed it | chispa-test | 11.1 s (11.0 s to 11.1 s) | 6.43 s (6.42 s to 6.46 s) | 1.72 times (1.71 to 1.74) |
| An edit inside some functions of `grep-searcher` | Wait until stock Rust has confirmed it | chispa-test | 9.58 s (9.56 s to 9.62 s) | 5.57 s (5.54 s to 5.59 s) | 1.72 times (1.71 to 1.74) |
| A test that fails: `globset` does not do what it asks yet | Processor time of everything, until the machine is quiet | chispa-test | 9.17 s (9.11 s to 9.24 s) | 5.54 s (5.48 s to 5.62 s) | 1.65 times (1.63 to 1.68) |
| Others see it: how something of `globset` is shown | Wait until stock Rust has confirmed it | chispa-test | 14.1 s (13.9 s to 14.2 s) | 8.53 s (8.47 s to 8.58 s) | 1.65 times (1.63 to 1.67) |
| An edit inside a function of `grep-cli` | Processor time of everything, until the machine is quiet | chispa-test | 17.9 s (17.8 s to 18.0 s) | 11.1 s (11.1 s to 11.2 s) | 1.61 times (1.60 to 1.62) |
| The mend in `globset`, and it passes again | Wait until stock Rust has confirmed it | chispa-test | 8.92 s (8.87 s to 8.99 s) | 5.74 s (5.68 s to 5.80 s) | 1.55 times (1.53 to 1.58) |
| An edit inside a function of `grep-cli` | Wait until stock Rust has confirmed it | chispa-test | 7.57 s (7.53 s to 7.59 s) | 5.01 s (5.00 s to 5.04 s) | 1.51 times (1.49 to 1.52) |
| The first edit there: inside a function of `ignore` | Processor time of everything, until the machine is quiet | cargo-test-with-our-cache | 18.4 s (18.3 s to 18.5 s) | 12.5 s (12.4 s to 12.5 s) | 1.48 times (1.46 to 1.48) |
| The mend in `globset`, and it passes again | More on the disk than before the first step | cargo-test-with-our-cache | 3.37 GB (3.37 GB to 3.37 GB) | 2.29 GB (2.29 GB to 2.29 GB) | 1.47 times (1.47 to 1.47) |
| Another edit in `globset`, and it still fails | More on the disk than before the first step | cargo-test-with-our-cache | 3.34 GB (3.34 GB to 3.34 GB) | 2.29 GB (2.29 GB to 2.29 GB) | 1.46 times (1.46 to 1.46) |
| A test that fails: `globset` does not do what it asks yet | More on the disk than before the first step | cargo-test-with-our-cache | 3.31 GB (3.31 GB to 3.31 GB) | 2.29 GB (2.29 GB to 2.29 GB) | 1.45 times (1.45 to 1.45) |
| Only the tests inside `grep-searcher` | More on the disk than before the first step | cargo-test-with-our-cache | 3.28 GB (3.27 GB to 3.28 GB) | 2.28 GB (2.28 GB to 2.28 GB) | 1.44 times (1.44 to 1.44) |
| Only the tests inside `grep-cli` | More on the disk than before the first step | cargo-test-with-our-cache | 3.29 GB (3.29 GB to 3.29 GB) | 2.29 GB (2.29 GB to 2.29 GB) | 1.44 times (1.44 to 1.44) |
| Only a file of `tests/` | More on the disk than before the first step | cargo-test-with-our-cache | 3.29 GB (3.29 GB to 3.29 GB) | 2.29 GB (2.29 GB to 2.29 GB) | 1.44 times (1.44 to 1.44) |
| Others see it: how something of `globset` is shown | More on the disk than before the first step | cargo-test-with-our-cache | 3.27 GB (3.27 GB to 3.27 GB) | 2.28 GB (2.28 GB to 2.28 GB) | 1.44 times (1.43 to 1.44) |
| Others see it: another kind of error in `globset` | More on the disk than before the first step | cargo-test-with-our-cache | 3.24 GB (3.24 GB to 3.24 GB) | 2.28 GB (2.28 GB to 2.28 GB) | 1.42 times (1.42 to 1.42) |
| Others see it: another method in `grep-searcher` | More on the disk than before the first step | cargo-test-with-our-cache | 3.22 GB (3.22 GB to 3.22 GB) | 2.28 GB (2.28 GB to 2.28 GB) | 1.41 times (1.41 to 1.41) |
| An edit inside some functions of `grep-searcher` | More on the disk than before the first step | cargo-test-with-our-cache | 3.21 GB (3.21 GB to 3.21 GB) | 2.28 GB (2.28 GB to 2.28 GB) | 1.41 times (1.41 to 1.41) |
| An edit inside a function of `grep-cli` | More on the disk than before the first step | cargo-test-with-our-cache | 3.21 GB (3.21 GB to 3.21 GB) | 2.28 GB (2.28 GB to 2.28 GB) | 1.41 times (1.41 to 1.41) |
| An edit inside a function of `grep-printer` | More on the disk than before the first step | cargo-test-with-our-cache | 3.21 GB (3.20 GB to 3.21 GB) | 2.28 GB (2.28 GB to 2.28 GB) | 1.41 times (1.41 to 1.41) |
| The first edit there: inside a function of `ignore` | More on the disk than before the first step | cargo-test-with-our-cache | 3.20 GB (3.20 GB to 3.20 GB) | 2.28 GB (2.28 GB to 2.28 GB) | 1.40 times (1.40 to 1.40) |
| A second worktree with the same source | More on the disk than before the first step | chispa-test | 3.06 GB (3.06 GB to 3.06 GB) | 2.28 GB (2.28 GB to 2.29 GB) | 1.34 times (1.34 to 1.34) |
| A second worktree with the same source | More on the disk than before the first step | cargo-test-with-our-cache | 3.05 GB (3.05 GB to 3.05 GB) | 2.28 GB (2.28 GB to 2.29 GB) | 1.34 times (1.34 to 1.34) |
| Only the tests inside `grep-searcher` | Processor time of everything, until the machine is quiet | chispa-test | 16.4 s (16.2 s to 17.2 s) | 12.3 s (12.3 s to 12.4 s) | 1.33 times (1.32 to 1.41) |
| The first edit there: inside a function of `ignore` | Wait until the answer | cargo-test-with-our-cache | 7.24 s (7.22 s to 7.28 s) | 5.45 s (5.42 s to 5.52 s) | 1.33 times (1.31 to 1.34) |
| The first edit there: inside a function of `ignore` | Wait until stock Rust has confirmed it | cargo-test-with-our-cache | 7.24 s (7.22 s to 7.28 s) | 5.45 s (5.42 s to 5.52 s) | 1.33 times (1.31 to 1.34) |
| The first build | Wait until stock Rust has confirmed it | chispa-test | 26.4 s (26.3 s to 26.7 s) | 19.9 s (19.8 s to 20.1 s) | 1.32 times (1.31 to 1.34) |
| Only the tests inside `grep-searcher` | Wait until stock Rust has confirmed it | chispa-test | 7.11 s (7.02 s to 7.21 s) | 5.37 s (5.34 s to 5.42 s) | 1.32 times (1.30 to 1.34) |
| The first edit there: inside a function of `ignore` | Wait until the answer | chispa-test | 7.17 s (7.15 s to 7.24 s) | 5.45 s (5.42 s to 5.52 s) | 1.32 times (1.30 to 1.34) |
| The first build | Processor time of everything, until the machine is quiet | chispa-test | 87.6 s (86.8 s to 88.2 s) | 68.2 s (67.8 s to 68.7 s) | 1.29 times (1.27 to 1.30) |
| Four worktrees at once, each with another edit | More on the disk than before the first step | cargo-test-with-our-cache | 5.76 GB (5.76 GB to 5.76 GB) | 4.58 GB (4.58 GB to 4.58 GB) | 1.26 times (1.26 to 1.26) |
| Two more new worktrees at once, each with an edit | More on the disk than before the first step | cargo-test-with-our-cache | 5.63 GB (5.62 GB to 5.63 GB) | 4.57 GB (4.57 GB to 4.57 GB) | 1.23 times (1.23 to 1.23) |
| Others see it: how something of `globset` is shown | Memory of everything at its highest | chispa-test | 528 MB (520 MB to 541 MB) | 456 MB (445 MB to 493 MB) | 1.16 times (1.04 to 1.24) |
| Only the tests inside `grep-cli` | Wait until stock Rust has confirmed it | chispa-test | 5.95 s (5.93 s to 5.98 s) | 5.14 s (5.14 s to 5.17 s) | 1.16 times (1.15 to 1.17) |
| Others see it: another method in `grep-searcher` | Memory of everything at its highest | chispa-test | 477 MB (465 MB to 482 MB) | 422 MB (378 MB to 446 MB) | 1.13 times (1.03 to 1.29) |
| Others see it: another kind of error in `globset` | Memory of everything at its highest | chispa-test | 500 MB (487 MB to 520 MB) | 446 MB (422 MB to 461 MB) | 1.12 times (1.06 to 1.21) |
| Only the tests inside `grep-cli` | Processor time of everything, until the machine is quiet | chispa-test | 12.9 s (12.8 s to 13.0 s) | 11.5 s (11.4 s to 11.6 s) | 1.12 times (1.11 to 1.13) |
| An edit inside some functions of `grep-searcher` | Memory of everything at its highest | chispa-test | 416 MB (399 MB to 443 MB) | 382 MB (361 MB to 391 MB) | 1.09 times (1.03 to 1.20) |
| The first build | Wait until the answer | cargo-test-with-our-cache | 21.4 s (21.3 s to 21.6 s) | 19.9 s (19.8 s to 20.1 s) | 1.08 times (1.06 to 1.09) |
| The first build | Wait until stock Rust has confirmed it | cargo-test-with-our-cache | 21.4 s (21.3 s to 21.6 s) | 19.9 s (19.8 s to 20.1 s) | 1.08 times (1.06 to 1.09) |
| The first build | Processor time of everything, until the machine is quiet | cargo-test-with-our-cache | 72.0 s (71.7 s to 72.3 s) | 68.2 s (67.8 s to 68.7 s) | 1.06 times (1.04 to 1.07) |

### ripgrep-usual-debug, `ripgrep@6670aede458f62440fc8a9aab753230902860e0e`

How long do people wait for `cargo test`, and what does it take, with plain Cargo and with Chispa?

**Wait until the answer**

| Step | cargo-test | chispa-test | Against cargo-test | cargo-test-with-our-cache | Against cargo-test |
| --- | --- | --- | --- | --- | --- |
| The first build | 19.9 s (19.8 s to 20.1 s) | 20.4 s (20.2 s to 20.6 s) | 1.02 times (1.01 to 1.04), no difference shown | 21.4 s (21.3 s to 21.6 s) | **1.08 times (1.06 to 1.09)** |
| Nothing has changed | 4.16 s (4.14 s to 4.18 s) | 0.0098 s (0.0097 s to 0.0100 s) | **0.00 times (0.00 to 0.00)** | 4.22 s (4.21 s to 4.25 s) | 1.01 times (1.01 to 1.02), no difference shown |
| A second worktree with the same source | 20.0 s (20.0 s to 20.1 s) | 0.0281 s (0.0279 s to 0.0288 s) | **0.00 times (0.00 to 0.00)** | 5.80 s (5.76 s to 5.87 s) | **0.29 times (0.29 to 0.29)** |
| The first edit there: inside a function of `ignore` | 5.45 s (5.42 s to 5.52 s) | 7.17 s (7.15 s to 7.24 s) | **1.32 times (1.30 to 1.34)** | 7.24 s (7.22 s to 7.28 s) | **1.33 times (1.31 to 1.34)** |
| An edit inside a function of `grep-printer` | 5.35 s (5.33 s to 5.37 s) | 2.91 s (2.89 s to 2.94 s) | **0.54 times (0.54 to 0.55)** | 5.44 s (5.41 s to 5.49 s) | 1.02 times (1.01 to 1.03), no difference shown |
| An edit inside a function of `grep-cli` | 5.01 s (5.00 s to 5.04 s) | 2.37 s (2.35 s to 2.38 s) | **0.47 times (0.47 to 0.48)** | 5.06 s (5.02 s to 5.10 s) | 1.01 times (1.00 to 1.02), no difference shown |
| An edit inside some functions of `grep-searcher` | 5.57 s (5.54 s to 5.59 s) | 3.69 s (3.66 s to 3.74 s) | **0.66 times (0.66 to 0.68)** | 5.68 s (5.59 s to 5.73 s) | 1.02 times (1.00 to 1.03), no difference shown |
| Others see it: another method in `grep-searcher` | 6.43 s (6.42 s to 6.46 s) | 4.65 s (4.62 s to 4.70 s) | **0.72 times (0.71 to 0.74)** | 6.46 s (6.44 s to 6.48 s) | 1.00 times (0.99 to 1.01), no difference shown |
| Others see it: another kind of error in `globset` | 7.07 s (7.03 s to 7.12 s) | 4.80 s (4.76 s to 4.82 s) | **0.68 times (0.67 to 0.68)** | 7.18 s (7.12 s to 7.21 s) | 1.02 times (1.00 to 1.02), no difference shown |
| Others see it: how something of `globset` is shown | 8.53 s (8.47 s to 8.58 s) | 6.22 s (6.16 s to 6.27 s) | **0.73 times (0.72 to 0.74)** | 8.64 s (8.59 s to 8.72 s) | 1.01 times (1.00 to 1.02), no difference shown |
| Only the tests inside `grep-searcher` | 5.37 s (5.34 s to 5.42 s) | 1.31 s (1.28 s to 1.33 s) | **0.24 times (0.24 to 0.25)** | 5.46 s (5.44 s to 5.51 s) | 1.02 times (1.01 to 1.02), no difference shown |
| Only the tests inside `grep-cli` | 5.14 s (5.14 s to 5.17 s) | 0.552 s (0.548 s to 0.557 s) | **0.11 times (0.11 to 0.11)** | 5.26 s (5.21 s to 5.28 s) | 1.02 times (1.01 to 1.03), no difference shown |
| Only a file of `tests/` | 4.94 s (4.90 s to 4.96 s) | 4.64 s (4.60 s to 4.70 s) | **0.94 times (0.93 to 0.96)** | 4.98 s (4.96 s to 5.02 s) | 1.01 times (1.00 to 1.02), no difference shown |
| A test that fails: `globset` does not do what it asks yet | 1.72 s (1.68 s to 1.74 s) | 0.709 s (0.703 s to 0.712 s) | **0.41 times (0.40 to 0.43)** | 1.77 s (1.73 s to 1.78 s) | 1.03 times (0.99 to 1.08), no difference shown |
| Another edit in `globset`, and it still fails | 2.04 s (2.02 s to 2.09 s) | 2.00 s (1.96 s to 2.02 s) | 0.98 times (0.95 to 0.99), no difference shown | 2.14 s (2.10 s to 2.19 s) | 1.05 times (1.00 to 1.08), no difference shown |
| The mend in `globset`, and it passes again | 5.74 s (5.68 s to 5.80 s) | 3.16 s (3.14 s to 3.17 s) | **0.55 times (0.54 to 0.56)** | 5.80 s (5.77 s to 5.86 s) | 1.01 times (0.99 to 1.03), no difference shown |
| Two more new worktrees at once, each with an edit | 38.1 s (37.9 s to 38.3 s) | 13.1 s (11.8 s to 15.3 s) | **0.35 times (0.34 to 0.36)** | 13.7 s (13.2 s to 14.3 s) | **0.36 times (0.36 to 0.36)** |
| Four worktrees at once, each with another edit | 16.8 s (16.6 s to 17.1 s) | 15.7 s (15.3 s to 17.1 s) | **0.94 times (0.92 to 0.96)** | 17.1 s (16.5 s to 18.2 s) | 1.02 times (1.00 to 1.04), no difference shown |

**Wait until stock Rust has confirmed it**

| Step | cargo-test | chispa-test | Against cargo-test | cargo-test-with-our-cache | Against cargo-test |
| --- | --- | --- | --- | --- | --- |
| The first build | 19.9 s (19.8 s to 20.1 s) | 26.4 s (26.3 s to 26.7 s) | **1.32 times (1.31 to 1.34)** | 21.4 s (21.3 s to 21.6 s) | **1.08 times (1.06 to 1.09)** |
| Nothing has changed | 4.16 s (4.14 s to 4.18 s) | 0.0222 s (0.0219 s to 0.0225 s) | **0.01 times (0.01 to 0.01)** | 4.22 s (4.21 s to 4.25 s) | 1.01 times (1.01 to 1.02), no difference shown |
| A second worktree with the same source | 20.0 s (20.0 s to 20.1 s) | 0.0401 s (0.0398 s to 0.0412 s) | **0.00 times (0.00 to 0.00)** | 5.80 s (5.76 s to 5.87 s) | **0.29 times (0.29 to 0.29)** |
| The first edit there: inside a function of `ignore` | 5.45 s (5.42 s to 5.52 s) | 14.9 s (14.7 s to 15.0 s) | **2.74 times (2.67 to 2.76)** | 7.24 s (7.22 s to 7.28 s) | **1.33 times (1.31 to 1.34)** |
| An edit inside a function of `grep-printer` | 5.35 s (5.33 s to 5.37 s) | 9.75 s (9.64 s to 9.80 s) | **1.82 times (1.80 to 1.83)** | 5.44 s (5.41 s to 5.49 s) | 1.02 times (1.01 to 1.03), no difference shown |
| An edit inside a function of `grep-cli` | 5.01 s (5.00 s to 5.04 s) | 7.57 s (7.53 s to 7.59 s) | **1.51 times (1.49 to 1.52)** | 5.06 s (5.02 s to 5.10 s) | 1.01 times (1.00 to 1.02), no difference shown |
| An edit inside some functions of `grep-searcher` | 5.57 s (5.54 s to 5.59 s) | 9.58 s (9.56 s to 9.62 s) | **1.72 times (1.71 to 1.74)** | 5.68 s (5.59 s to 5.73 s) | 1.02 times (1.00 to 1.03), no difference shown |
| Others see it: another method in `grep-searcher` | 6.43 s (6.42 s to 6.46 s) | 11.1 s (11.0 s to 11.1 s) | **1.72 times (1.71 to 1.74)** | 6.46 s (6.44 s to 6.48 s) | 1.00 times (0.99 to 1.01), no difference shown |
| Others see it: another kind of error in `globset` | 7.07 s (7.03 s to 7.12 s) | 12.4 s (12.3 s to 12.4 s) | **1.75 times (1.73 to 1.76)** | 7.18 s (7.12 s to 7.21 s) | 1.02 times (1.00 to 1.02), no difference shown |
| Others see it: how something of `globset` is shown | 8.53 s (8.47 s to 8.58 s) | 14.1 s (13.9 s to 14.2 s) | **1.65 times (1.63 to 1.67)** | 8.64 s (8.59 s to 8.72 s) | 1.01 times (1.00 to 1.02), no difference shown |
| Only the tests inside `grep-searcher` | 5.37 s (5.34 s to 5.42 s) | 7.11 s (7.02 s to 7.21 s) | **1.32 times (1.30 to 1.34)** | 5.46 s (5.44 s to 5.51 s) | 1.02 times (1.01 to 1.02), no difference shown |
| Only the tests inside `grep-cli` | 5.14 s (5.14 s to 5.17 s) | 5.95 s (5.93 s to 5.98 s) | **1.16 times (1.15 to 1.17)** | 5.26 s (5.21 s to 5.28 s) | 1.02 times (1.01 to 1.03), no difference shown |
| Only a file of `tests/` | 4.94 s (4.90 s to 4.96 s) | 9.70 s (9.66 s to 9.75 s) | **1.96 times (1.94 to 1.99)** | 4.98 s (4.96 s to 5.02 s) | 1.01 times (1.00 to 1.02), no difference shown |
| A test that fails: `globset` does not do what it asks yet | 1.72 s (1.68 s to 1.74 s) | 3.20 s (3.17 s to 3.22 s) | **1.86 times (1.82 to 1.92)** | 1.77 s (1.73 s to 1.78 s) | 1.03 times (0.99 to 1.08), no difference shown |
| Another edit in `globset`, and it still fails | 2.04 s (2.02 s to 2.09 s) | 4.09 s (4.03 s to 4.11 s) | **2.00 times (1.94 to 2.04)** | 2.14 s (2.10 s to 2.19 s) | 1.05 times (1.00 to 1.08), no difference shown |
| The mend in `globset`, and it passes again | 5.74 s (5.68 s to 5.80 s) | 8.92 s (8.87 s to 8.99 s) | **1.55 times (1.53 to 1.58)** | 5.80 s (5.77 s to 5.86 s) | 1.01 times (0.99 to 1.03), no difference shown |
| Two more new worktrees at once, each with an edit | 38.1 s (37.9 s to 38.3 s) | 23.7 s (23.3 s to 24.2 s) | **0.62 times (0.62 to 0.63)** | 13.7 s (13.2 s to 14.3 s) | **0.36 times (0.36 to 0.36)** |
| Four worktrees at once, each with another edit | 16.8 s (16.6 s to 17.1 s) | 36.2 s (34.8 s to 37.0 s) | **2.16 times (2.12 to 2.18)** | 17.1 s (16.5 s to 18.2 s) | 1.02 times (1.00 to 1.04), no difference shown |

**Processor time of everything, until the machine is quiet**

| Step | cargo-test | chispa-test | Against cargo-test | cargo-test-with-our-cache | Against cargo-test |
| --- | --- | --- | --- | --- | --- |
| The first build | 68.2 s (67.8 s to 68.7 s) | 87.6 s (86.8 s to 88.2 s) | **1.29 times (1.27 to 1.30)** | 72.0 s (71.7 s to 72.3 s) | **1.06 times (1.04 to 1.07)** |
| Nothing has changed | 8.34 s (8.31 s to 8.39 s) | 0.0313 s (0.0300 s to 0.0396 s) | **0.00 times (0.00 to 0.02)** | 8.45 s (8.39 s to 8.60 s) | 1.01 times (1.00 to 1.04), no difference shown |
| A second worktree with the same source | 67.8 s (67.7 s to 68.1 s) | 0.0496 s (0.0489 s to 0.0507 s) | **0.00 times (0.00 to 0.00)** | 13.9 s (13.7 s to 14.6 s) | **0.21 times (0.20 to 0.22)** |
| The first edit there: inside a function of `ignore` | 12.5 s (12.4 s to 12.5 s) | 44.0 s (43.8 s to 44.1 s) | **3.53 times (3.51 to 3.55)** | 18.4 s (18.3 s to 18.5 s) | **1.48 times (1.46 to 1.48)** |
| An edit inside a function of `grep-printer` | 12.2 s (12.1 s to 12.2 s) | 25.4 s (25.2 s to 25.5 s) | **2.08 times (2.05 to 2.11)** | 12.2 s (12.1 s to 12.2 s) | 1.00 times (0.99 to 1.01), no difference shown |
| An edit inside a function of `grep-cli` | 11.1 s (11.1 s to 11.2 s) | 17.9 s (17.8 s to 18.0 s) | **1.61 times (1.60 to 1.62)** | 11.1 s (11.1 s to 11.3 s) | 1.00 times (0.99 to 1.01), no difference shown |
| An edit inside some functions of `grep-searcher` | 13.0 s (12.9 s to 13.1 s) | 26.8 s (26.7 s to 27.2 s) | **2.07 times (2.05 to 2.10)** | 13.1 s (13.0 s to 13.2 s) | 1.01 times (1.00 to 1.02), no difference shown |
| Others see it: another method in `grep-searcher` | 15.9 s (15.8 s to 16.1 s) | 31.9 s (31.4 s to 32.4 s) | **2.01 times (1.97 to 2.05)** | 16.0 s (15.8 s to 16.1 s) | 1.01 times (0.99 to 1.02), no difference shown |
| Others see it: another kind of error in `globset` | 18.2 s (18.2 s to 18.3 s) | 35.6 s (35.5 s to 35.8 s) | **1.95 times (1.94 to 1.97)** | 18.5 s (18.4 s to 18.7 s) | 1.02 times (1.01 to 1.02), no difference shown |
| Others see it: how something of `globset` is shown | 23.1 s (22.9 s to 23.2 s) | 41.5 s (41.5 s to 42.0 s) | **1.80 times (1.78 to 1.82)** | 23.4 s (23.0 s to 23.8 s) | 1.01 times (0.99 to 1.03), no difference shown |
| Only the tests inside `grep-searcher` | 12.3 s (12.3 s to 12.4 s) | 16.4 s (16.2 s to 17.2 s) | **1.33 times (1.32 to 1.41)** | 12.5 s (12.4 s to 12.5 s) | 1.01 times (1.00 to 1.02), no difference shown |
| Only the tests inside `grep-cli` | 11.5 s (11.4 s to 11.6 s) | 12.9 s (12.8 s to 13.0 s) | **1.12 times (1.11 to 1.13)** | 11.6 s (11.5 s to 11.7 s) | 1.01 times (1.00 to 1.06), no difference shown |
| Only a file of `tests/` | 10.6 s (10.6 s to 10.7 s) | 26.4 s (26.3 s to 26.5 s) | **2.48 times (2.47 to 2.52)** | 10.7 s (10.6 s to 10.8 s) | 1.01 times (1.00 to 1.01), no difference shown |
| A test that fails: `globset` does not do what it asks yet | 5.54 s (5.48 s to 5.62 s) | 9.17 s (9.11 s to 9.24 s) | **1.65 times (1.63 to 1.68)** | 5.81 s (5.77 s to 5.83 s) | 1.05 times (1.03 to 1.06), no difference shown |
| Another edit in `globset`, and it still fails | 6.85 s (6.82 s to 6.90 s) | 14.2 s (14.0 s to 14.3 s) | **2.08 times (2.04 to 2.10)** | 7.15 s (7.07 s to 7.22 s) | 1.04 times (1.03 to 1.06), no difference shown |
| The mend in `globset`, and it passes again | 13.6 s (13.5 s to 13.6 s) | 23.6 s (23.6 s to 23.8 s) | **1.74 times (1.73 to 1.76)** | 13.8 s (13.8 s to 13.8 s) | 1.02 times (1.01 to 1.02), no difference shown |
| Two more new worktrees at once, each with an edit | 146 s (145 s to 148 s) | 86.0 s (85.6 s to 86.6 s) | **0.59 times (0.58 to 0.59)** | 48.3 s (47.9 s to 48.5 s) | **0.33 times (0.33 to 0.33)** |
| Four worktrees at once, each with another edit | 66.1 s (65.8 s to 66.6 s) | 140 s (140 s to 142 s) | **2.12 times (2.10 to 2.14)** | 68.2 s (68.1 s to 69.0 s) | 1.03 times (1.03 to 1.04), no difference shown |

**Memory of everything at its highest**

| Step | cargo-test | chispa-test | Against cargo-test | cargo-test-with-our-cache | Against cargo-test |
| --- | --- | --- | --- | --- | --- |
| The first build | 555 MB (547 MB to 573 MB) | 552 MB (524 MB to 577 MB) | 0.99 times (0.93 to 1.05), no difference shown | 545 MB (517 MB to 578 MB) | 0.98 times (0.90 to 1.06), no difference shown |
| Nothing has changed | 76.2 MB (76.0 MB to 76.2 MB) | 166 kB (147 kB to 252 kB) | **0.00 times (0.00 to 0.02)** | 76.2 MB (76.1 MB to 76.3 MB) | 1.00 times (1.00 to 1.00), no difference shown |
| A second worktree with the same source | 543 MB (520 MB to 556 MB) | 3.62 MB (3.58 MB to 3.69 MB) | **0.01 times (0.01 to 0.01)** | 298 MB (289 MB to 316 MB) | **0.55 times (0.52 to 0.61)** |
| The first edit there: inside a function of `ignore` | 463 MB (455 MB to 530 MB) | 507 MB (501 MB to 533 MB) | 1.09 times (0.96 to 1.16), no difference shown | 414 MB (399 MB to 462 MB) | 0.89 times (0.76 to 1.00), no difference shown |
| An edit inside a function of `grep-printer` | 423 MB (405 MB to 433 MB) | 435 MB (416 MB to 457 MB) | 1.03 times (0.97 to 1.11), no difference shown | 439 MB (436 MB to 468 MB) | 1.04 times (0.99 to 1.14), no difference shown |
| An edit inside a function of `grep-cli` | 406 MB (370 MB to 417 MB) | 375 MB (360 MB to 388 MB) | 0.92 times (0.88 to 1.04), no difference shown | 378 MB (355 MB to 387 MB) | 0.93 times (0.85 to 1.02), no difference shown |
| An edit inside some functions of `grep-searcher` | 382 MB (361 MB to 391 MB) | 416 MB (399 MB to 443 MB) | **1.09 times (1.03 to 1.20)** | 368 MB (363 MB to 371 MB) | 0.96 times (0.92 to 1.03), no difference shown |
| Others see it: another method in `grep-searcher` | 422 MB (378 MB to 446 MB) | 477 MB (465 MB to 482 MB) | **1.13 times (1.03 to 1.29)** | 429 MB (381 MB to 435 MB) | 1.02 times (0.87 to 1.16), no difference shown |
| Others see it: another kind of error in `globset` | 446 MB (422 MB to 461 MB) | 500 MB (487 MB to 520 MB) | **1.12 times (1.06 to 1.21)** | 414 MB (408 MB to 436 MB) | **0.93 times (0.89 to 0.99)** |
| Others see it: how something of `globset` is shown | 456 MB (445 MB to 493 MB) | 528 MB (520 MB to 541 MB) | **1.16 times (1.04 to 1.24)** | 441 MB (433 MB to 501 MB) | 0.97 times (0.88 to 1.12), no difference shown |
| Only the tests inside `grep-searcher` | 363 MB (345 MB to 393 MB) | 368 MB (346 MB to 384 MB) | 1.02 times (0.90 to 1.09), no difference shown | 358 MB (349 MB to 376 MB) | 0.99 times (0.88 to 1.07), no difference shown |
| Only the tests inside `grep-cli` | 418 MB (401 MB to 421 MB) | 341 MB (306 MB to 370 MB) | **0.81 times (0.73 to 0.93)** | 388 MB (365 MB to 415 MB) | 0.93 times (0.86 to 1.03), no difference shown |
| Only a file of `tests/` | 347 MB (328 MB to 392 MB) | 394 MB (385 MB to 430 MB) | 1.14 times (0.99 to 1.30), no difference shown | 337 MB (321 MB to 382 MB) | 0.97 times (0.82 to 1.14), no difference shown |
| A test that fails: `globset` does not do what it asks yet | 379 MB (370 MB to 397 MB) | 328 MB (324 MB to 332 MB) | **0.87 times (0.81 to 0.90)** | 393 MB (377 MB to 419 MB) | 1.04 times (0.95 to 1.13), no difference shown |
| Another edit in `globset`, and it still fails | 466 MB (434 MB to 507 MB) | 478 MB (446 MB to 505 MB) | 1.03 times (0.86 to 1.16), no difference shown | 463 MB (443 MB to 480 MB) | 0.99 times (0.90 to 1.09), no difference shown |
| The mend in `globset`, and it passes again | 396 MB (382 MB to 451 MB) | 430 MB (422 MB to 460 MB) | 1.09 times (0.92 to 1.21), no difference shown | 381 MB (335 MB to 437 MB) | 0.96 times (0.76 to 1.18), no difference shown |
| Two more new worktrees at once, each with an edit | 985 MB (963 MB to 1.03 GB) | 524 MB (522 MB to 551 MB) | **0.53 times (0.49 to 0.58)** | 543 MB (523 MB to 555 MB) | **0.55 times (0.50 to 0.57)** |
| Four worktrees at once, each with another edit | 1.43 GB (1.37 GB to 1.46 GB) | 640 MB (606 MB to 647 MB) | **0.45 times (0.42 to 0.47)** | 570 MB (546 MB to 595 MB) | **0.40 times (0.37 to 0.43)** |

**More on the disk than before the first step**

| Step | cargo-test | chispa-test | Against cargo-test | cargo-test-with-our-cache | Against cargo-test |
| --- | --- | --- | --- | --- | --- |
| The first build | 1.14 GB (1.14 GB to 1.14 GB) | 3.05 GB (3.05 GB to 3.05 GB) | **2.67 times (2.67 to 2.67)** | 2.19 GB (2.19 GB to 2.19 GB) | **1.92 times (1.91 to 1.92)** |
| Nothing has changed | 1.14 GB (1.14 GB to 1.14 GB) | 3.05 GB (3.05 GB to 3.05 GB) | **2.67 times (2.67 to 2.67)** | 2.19 GB (2.19 GB to 2.19 GB) | **1.91 times (1.91 to 1.92)** |
| A second worktree with the same source | 2.28 GB (2.28 GB to 2.29 GB) | 3.06 GB (3.06 GB to 3.06 GB) | **1.34 times (1.34 to 1.34)** | 3.05 GB (3.05 GB to 3.05 GB) | **1.34 times (1.34 to 1.34)** |
| The first edit there: inside a function of `ignore` | 2.28 GB (2.28 GB to 2.28 GB) | 5.32 GB (5.32 GB to 5.32 GB) | **2.33 times (2.33 to 2.33)** | 3.20 GB (3.20 GB to 3.20 GB) | **1.40 times (1.40 to 1.40)** |
| An edit inside a function of `grep-printer` | 2.28 GB (2.28 GB to 2.28 GB) | 5.54 GB (5.54 GB to 5.54 GB) | **2.43 times (2.43 to 2.43)** | 3.21 GB (3.20 GB to 3.21 GB) | **1.41 times (1.41 to 1.41)** |
| An edit inside a function of `grep-cli` | 2.28 GB (2.28 GB to 2.28 GB) | 5.57 GB (5.57 GB to 5.57 GB) | **2.44 times (2.44 to 2.44)** | 3.21 GB (3.21 GB to 3.21 GB) | **1.41 times (1.41 to 1.41)** |
| An edit inside some functions of `grep-searcher` | 2.28 GB (2.28 GB to 2.28 GB) | 5.65 GB (5.65 GB to 5.65 GB) | **2.48 times (2.48 to 2.48)** | 3.21 GB (3.21 GB to 3.21 GB) | **1.41 times (1.41 to 1.41)** |
| Others see it: another method in `grep-searcher` | 2.28 GB (2.28 GB to 2.28 GB) | 5.66 GB (5.66 GB to 5.66 GB) | **2.48 times (2.48 to 2.48)** | 3.22 GB (3.22 GB to 3.22 GB) | **1.41 times (1.41 to 1.41)** |
| Others see it: another kind of error in `globset` | 2.28 GB (2.28 GB to 2.28 GB) | 5.93 GB (5.93 GB to 5.93 GB) | **2.60 times (2.60 to 2.60)** | 3.24 GB (3.24 GB to 3.24 GB) | **1.42 times (1.42 to 1.42)** |
| Others see it: how something of `globset` is shown | 2.28 GB (2.28 GB to 2.28 GB) | 5.96 GB (5.95 GB to 5.96 GB) | **2.61 times (2.61 to 2.61)** | 3.27 GB (3.27 GB to 3.27 GB) | **1.44 times (1.43 to 1.44)** |
| Only the tests inside `grep-searcher` | 2.28 GB (2.28 GB to 2.28 GB) | 5.97 GB (5.97 GB to 5.98 GB) | **2.62 times (2.62 to 2.62)** | 3.28 GB (3.27 GB to 3.28 GB) | **1.44 times (1.44 to 1.44)** |
| Only the tests inside `grep-cli` | 2.29 GB (2.29 GB to 2.29 GB) | 6.01 GB (6.00 GB to 6.01 GB) | **2.62 times (2.62 to 2.63)** | 3.29 GB (3.29 GB to 3.29 GB) | **1.44 times (1.44 to 1.44)** |
| Only a file of `tests/` | 2.29 GB (2.29 GB to 2.29 GB) | 6.01 GB (6.00 GB to 6.01 GB) | **2.62 times (2.62 to 2.62)** | 3.29 GB (3.29 GB to 3.29 GB) | **1.44 times (1.44 to 1.44)** |
| A test that fails: `globset` does not do what it asks yet | 2.29 GB (2.29 GB to 2.29 GB) | 6.07 GB (6.07 GB to 6.07 GB) | **2.65 times (2.65 to 2.66)** | 3.31 GB (3.31 GB to 3.31 GB) | **1.45 times (1.45 to 1.45)** |
| Another edit in `globset`, and it still fails | 2.29 GB (2.29 GB to 2.29 GB) | 6.10 GB (6.10 GB to 6.10 GB) | **2.67 times (2.67 to 2.67)** | 3.34 GB (3.34 GB to 3.34 GB) | **1.46 times (1.46 to 1.46)** |
| The mend in `globset`, and it passes again | 2.29 GB (2.29 GB to 2.29 GB) | 6.13 GB (6.12 GB to 6.13 GB) | **2.68 times (2.68 to 2.68)** | 3.37 GB (3.37 GB to 3.37 GB) | **1.47 times (1.47 to 1.47)** |
| Two more new worktrees at once, each with an edit | 4.57 GB (4.57 GB to 4.57 GB) | 10.2 GB (10.2 GB to 10.2 GB) | **2.23 times (2.23 to 2.23)** | 5.63 GB (5.62 GB to 5.63 GB) | **1.23 times (1.23 to 1.23)** |
| Four worktrees at once, each with another edit | 4.58 GB (4.58 GB to 4.58 GB) | 11.2 GB (11.2 GB to 11.2 GB) | **2.44 times (2.44 to 2.44)** | 5.76 GB (5.76 GB to 5.76 GB) | **1.26 times (1.26 to 1.26)** |

10 blocks after 1 to warm up, with the seed 3395766927.
The first build: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
Nothing has changed: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
A second worktree with the same source: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
The first edit there: inside a function of `ignore`: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
An edit inside a function of `grep-printer`: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
An edit inside a function of `grep-cli`: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
An edit inside some functions of `grep-searcher`: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
Others see it: another method in `grep-searcher`: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
Others see it: another kind of error in `globset`: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
Others see it: how something of `globset` is shown: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
Only the tests inside `grep-searcher`: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
Only the tests inside `grep-cli`: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
Only a file of `tests/`: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
A test that fails: `globset` does not do what it asks yet: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
Another edit in `globset`, and it still fails: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
The mend in `globset`, and it passes again: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
Two more new worktrees at once, each with an edit: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 2 to warm up.
Four worktrees at once, each with another edit: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 4 to warm up.

### Where ripgrep-usual-debug was measured

|  |  |
| --- | --- |
| cargo-test | CARGO_NET_OFFLINE=true CARGO_TERM_COLOR=never RUSTUP_TOOLCHAIN=1.100.1 cargo test --workspace --locked<br>rustc 1.100.1 (20ddd0171 2026-11-25)<br>cargo 1.100.1 (3acc79c0c 2026-11-05)<br>oldest macOS: cannot be read |
| chispa-test | CARGO_NET_OFFLINE=true CARGO_TERM_COLOR=never CHISPA_HOME={store}/chispa CHISPA_UPDATE=off RUSTUP_TOOLCHAIN=1.100.1 {here}/chispa test --json --workspace --locked<br>rustc 1.100.1 (20ddd0171 2026-11-25)<br>cargo 1.100.1 (3acc79c0c 2026-11-05)<br>oldest macOS: cannot be read |
| cargo-test-with-our-cache | CARGO_NET_OFFLINE=true CARGO_TERM_COLOR=never CHISPA_HOME={store}/chispa CHISPA_UPDATE=off RUSTC_WRAPPER={here}/chispa RUSTUP_TOOLCHAIN=1.100.1 cargo test --workspace --locked<br>rustc 1.100.1 (20ddd0171 2026-11-25)<br>cargo 1.100.1 (3acc79c0c 2026-11-05)<br>oldest macOS: cannot be read |
| seed | 3395766927 |
| longest wait for a build | 1800 s |
| what measuring costs | 0.0000 s more in each sample, and 5.4% of a processor while a build runs |
| cargo settings outside | none |
| chip | INTEL(R) XEON(R) PLATINUM 8573C |
| cores | 4 alike |
| developer tools exemption | cannot be read |
| file cache | as the system had it: nobody empties it |
| free disk | 91.1 GB |
| harness commit | 7c846ccfba5768243ac46c047b64415faf3b09d8 |
| lid | none or cannot be read |
| linker | cannot be read |
| load | 1.78955078125 |
| low power mode | no |
| macos | cannot be read |
| memory | 16.8 GB |
| power | plugged in |
| priority | normal |
| processors at work when idle | 0.008 |
| sdk | cannot be read |
| spotlight | it skips the directory where everything is built |
| system | Linux 7.0.0-1024-azure x86_64 |
| thermal state | cannot be read |
| virtual machine | yes |
| xcode | cannot be read |


### Two steps together

| Samples | Setup | Blocks | Asking, editing and asking again in a new worktree |
|---|---|---|---|
| ripgrep-usual-debug | cargo-test-with-our-cache | 10 | 13.05 s (13.01 to 13.15 s) |
| ripgrep-usual-debug | cargo-test | 10 | 25.53 s (25.43 to 25.60 s) |
| ripgrep-usual-debug | chispa-test | 10 | 7.20 s (7.18 to 7.27 s) |
