### What costs more

Nothing that these samples can show.

### helix-usual-debug, `helix@92ba4c070e79e8c1cfaf609dc3588dac0ef187a6`

How long do people wait for `cargo test`, and what does it take, with plain Cargo and with Chispa?

**Wait until the answer**

| Step | cargo-test | chispa-test | Against cargo-test | cargo-test-with-our-cache | Against cargo-test |
| --- | --- | --- | --- | --- | --- |
| The first build | 133 s (132 s to 136 s) | 120 s (119 s to 121 s) | 0.90 times (0.89 to 0.91), too few blocks to tell | 138 s (137 s to 139 s) | 1.04 times (1.02 to 1.05), too few blocks to tell |
| Nothing has changed | 25.3 s (25.2 s to 26.3 s) | 0.0155 s (0.0149 s to 0.0164 s) | 0.00 times (0.00 to 0.00), too few blocks to tell | 25.7 s (25.3 s to 26.4 s) | 1.02 times (0.96 to 1.06), too few blocks to tell |
| A second worktree with the same source | 133 s (132 s to 135 s) | 0.0526 s (0.0526 s to 0.0536 s) | 0.00 times (0.00 to 0.00), too few blocks to tell | 58.6 s (58.5 s to 59.2 s) | 0.44 times (0.44 to 0.45), too few blocks to tell |
| The first edit there: inside a function of `helix-lsp` | 43.1 s (42.6 s to 43.2 s) | 51.6 s (51.3 s to 51.7 s) | 1.20 times (1.18 to 1.21), too few blocks to tell | 43.5 s (43.2 s to 43.9 s) | 1.01 times (1.00 to 1.03), too few blocks to tell |
| An edit inside a function of `helix-core` | 35.5 s (35.5 s to 36.0 s) | 18.9 s (17.6 s to 18.9 s) | 0.53 times (0.47 to 0.57), too few blocks to tell | 38.0 s (38.0 s to 39.8 s) | 1.07 times (1.04 to 1.17), too few blocks to tell |
| An edit inside some functions of `helix-view` | 38.7 s (38.2 s to 39.4 s) | 19.5 s (18.8 s to 19.6 s) | 0.50 times (0.47 to 0.52), too few blocks to tell | 39.8 s (38.8 s to 40.4 s) | 1.03 times (1.00 to 1.06), too few blocks to tell |
| An edit inside some functions of `helix-term` | 35.6 s (35.5 s to 35.7 s) | 21.5 s (21.1 s to 22.0 s) | 0.60 times (0.57 to 0.65), too few blocks to tell | 36.5 s (36.1 s to 36.6 s) | 1.03 times (0.98 to 1.03), too few blocks to tell |
| Another edit inside a function of `helix-core` | 35.0 s (34.9 s to 35.1 s) | 15.0 s (14.9 s to 15.1 s) | 0.43 times (0.40 to 0.45), too few blocks to tell | 35.4 s (35.3 s to 35.5 s) | 1.01 times (0.99 to 1.06), too few blocks to tell |
| Others see it: another method in `helix-core` | 48.1 s (47.0 s to 48.9 s) | 29.5 s (28.6 s to 29.9 s) | 0.61 times (0.59 to 0.65), too few blocks to tell | 48.0 s (47.9 s to 49.2 s) | 1.00 times (0.98 to 1.05), too few blocks to tell |
| Others see it: another field in `helix-dap-types` | 40.9 s (40.8 s to 41.2 s) | 19.8 s (19.6 s to 20.1 s) | 0.48 times (0.48 to 0.52), too few blocks to tell | 41.3 s (40.9 s to 41.9 s) | 1.01 times (0.99 to 1.05), too few blocks to tell |
| Only the tests inside `helix-core` | 34.7 s (34.7 s to 35.4 s) | 15.2 s (14.8 s to 15.3 s) | 0.44 times (0.40 to 0.45), too few blocks to tell | 35.5 s (35.2 s to 36.0 s) | 1.02 times (0.96 to 1.04), too few blocks to tell |
| A test that fails: `helix-core` does not do what it asks yet | 11.1 s (11.0 s to 11.3 s) | 14.4 s (13.9 s to 14.9 s) | 1.30 times (1.08 to 1.49), too few blocks to tell | 11.3 s (11.2 s to 11.5 s) | 1.02 times (0.99 to 1.07), too few blocks to tell |
| The mend in `helix-core`, and it passes again | 40.4 s (39.4 s to 40.4 s) | 21.0 s (20.6 s to 21.3 s) | 0.52 times (0.50 to 0.53), too few blocks to tell | 40.7 s (40.4 s to 40.8 s) | 1.01 times (1.00 to 1.04), too few blocks to tell |

**Wait until stock Rust has confirmed it**

| Step | cargo-test | chispa-test | Against cargo-test | cargo-test-with-our-cache | Against cargo-test |
| --- | --- | --- | --- | --- | --- |
| The first build | 133 s (132 s to 136 s) | 182 s (180 s to 183 s) | 1.37 times (1.34 to 1.37), too few blocks to tell | 138 s (137 s to 139 s) | 1.04 times (1.02 to 1.05), too few blocks to tell |
| Nothing has changed | 25.3 s (25.2 s to 26.3 s) | 0.0321 s (0.0313 s to 0.0321 s) | 0.00 times (0.00 to 0.00), too few blocks to tell | 25.7 s (25.3 s to 26.4 s) | 1.02 times (0.96 to 1.06), too few blocks to tell |
| A second worktree with the same source | 133 s (132 s to 135 s) | 0.0692 s (0.0692 s to 0.0703 s) | 0.00 times (0.00 to 0.00), too few blocks to tell | 58.6 s (58.5 s to 59.2 s) | 0.44 times (0.44 to 0.45), too few blocks to tell |
| The first edit there: inside a function of `helix-lsp` | 43.1 s (42.6 s to 43.2 s) | 125 s (125 s to 126 s) | 2.91 times (2.88 to 2.98), too few blocks to tell | 43.5 s (43.2 s to 43.9 s) | 1.01 times (1.00 to 1.03), too few blocks to tell |
| An edit inside a function of `helix-core` | 35.5 s (35.5 s to 36.0 s) | 64.8 s (63.8 s to 64.9 s) | 1.82 times (1.67 to 1.83), too few blocks to tell | 38.0 s (38.0 s to 39.8 s) | 1.07 times (1.04 to 1.17), too few blocks to tell |
| An edit inside some functions of `helix-view` | 38.7 s (38.2 s to 39.4 s) | 62.9 s (61.9 s to 63.3 s) | 1.62 times (1.55 to 1.67), too few blocks to tell | 39.8 s (38.8 s to 40.4 s) | 1.03 times (1.00 to 1.06), too few blocks to tell |
| An edit inside some functions of `helix-term` | 35.6 s (35.5 s to 35.7 s) | 60.8 s (60.7 s to 61.1 s) | 1.71 times (1.66 to 1.76), too few blocks to tell | 36.5 s (36.1 s to 36.6 s) | 1.03 times (0.98 to 1.03), too few blocks to tell |
| Another edit inside a function of `helix-core` | 35.0 s (34.9 s to 35.1 s) | 54.7 s (54.4 s to 55.1 s) | 1.56 times (1.52 to 1.63), too few blocks to tell | 35.4 s (35.3 s to 35.5 s) | 1.01 times (0.99 to 1.06), too few blocks to tell |
| Others see it: another method in `helix-core` | 48.1 s (47.0 s to 48.9 s) | 82.8 s (81.4 s to 83.0 s) | 1.72 times (1.67 to 1.76), too few blocks to tell | 48.0 s (47.9 s to 49.2 s) | 1.00 times (0.98 to 1.05), too few blocks to tell |
| Others see it: another field in `helix-dap-types` | 40.9 s (40.8 s to 41.2 s) | 64.4 s (63.6 s to 65.3 s) | 1.57 times (1.53 to 1.63), too few blocks to tell | 41.3 s (40.9 s to 41.9 s) | 1.01 times (0.99 to 1.05), too few blocks to tell |
| Only the tests inside `helix-core` | 34.7 s (34.7 s to 35.4 s) | 55.6 s (54.8 s to 55.8 s) | 1.60 times (1.49 to 1.62), too few blocks to tell | 35.5 s (35.2 s to 36.0 s) | 1.02 times (0.96 to 1.04), too few blocks to tell |
| A test that fails: `helix-core` does not do what it asks yet | 11.1 s (11.0 s to 11.3 s) | 29.3 s (28.0 s to 29.6 s) | 2.64 times (2.16 to 2.86), too few blocks to tell | 11.3 s (11.2 s to 11.5 s) | 1.02 times (0.99 to 1.07), too few blocks to tell |
| The mend in `helix-core`, and it passes again | 40.4 s (39.4 s to 40.4 s) | 66.0 s (65.9 s to 68.6 s) | 1.63 times (1.59 to 1.70), too few blocks to tell | 40.7 s (40.4 s to 40.8 s) | 1.01 times (1.00 to 1.04), too few blocks to tell |

**Processor time of everything, until the machine is quiet**

| Step | cargo-test | chispa-test | Against cargo-test | cargo-test-with-our-cache | Against cargo-test |
| --- | --- | --- | --- | --- | --- |
| The first build | 493 s (491 s to 505 s) | 652 s (641 s to 652 s) | 1.32 times (1.28 to 1.33), too few blocks to tell | 502 s (501 s to 507 s) | 1.02 times (0.99 to 1.03), too few blocks to tell |
| Nothing has changed | 82.5 s (81.8 s to 85.5 s) | 0.0711 s (0.0708 s to 0.0718 s) | 0.00 times (0.00 to 0.00), too few blocks to tell | 83.1 s (81.9 s to 89.8 s) | 1.01 times (0.91 to 1.11), too few blocks to tell |
| A second worktree with the same source | 497 s (491 s to 503 s) | 0.129 s (0.120 s to 0.129 s) | 0.00 times (0.00 to 0.00), too few blocks to tell | 198 s (197 s to 201 s) | 0.40 times (0.39 to 0.40), too few blocks to tell |
| The first edit there: inside a function of `helix-lsp` | 143 s (142 s to 144 s) | 391 s (389 s to 395 s) | 2.73 times (2.67 to 2.77), too few blocks to tell | 144 s (144 s to 146 s) | 1.01 times (1.00 to 1.05), too few blocks to tell |
| An edit inside a function of `helix-core` | 116 s (115 s to 117 s) | 175 s (175 s to 178 s) | 1.51 times (1.49 to 1.55), too few blocks to tell | 117 s (116 s to 117 s) | 1.00 times (0.98 to 1.08), too few blocks to tell |
| An edit inside some functions of `helix-view` | 125 s (125 s to 128 s) | 191 s (189 s to 195 s) | 1.54 times (1.47 to 1.58), too few blocks to tell | 126 s (125 s to 126 s) | 1.01 times (0.98 to 1.02), too few blocks to tell |
| An edit inside some functions of `helix-term` | 109 s (108 s to 109 s) | 179 s (178 s to 179 s) | 1.65 times (1.63 to 1.72), too few blocks to tell | 111 s (110 s to 112 s) | 1.02 times (0.98 to 1.08), too few blocks to tell |
| Another edit inside a function of `helix-core` | 115 s (114 s to 115 s) | 177 s (170 s to 178 s) | 1.54 times (1.45 to 1.60), too few blocks to tell | 116 s (116 s to 117 s) | 1.01 times (0.99 to 1.03), too few blocks to tell |
| Others see it: another method in `helix-core` | 157 s (157 s to 162 s) | 260 s (258 s to 260 s) | 1.65 times (1.59 to 1.67), too few blocks to tell | 160 s (160 s to 162 s) | 1.02 times (0.99 to 1.03), too few blocks to tell |
| Others see it: another field in `helix-dap-types` | 132 s (131 s to 133 s) | 199 s (199 s to 199 s) | 1.51 times (1.50 to 1.54), too few blocks to tell | 133 s (132 s to 135 s) | 1.01 times (0.99 to 1.05), too few blocks to tell |
| Only the tests inside `helix-core` | 116 s (116 s to 117 s) | 173 s (172 s to 174 s) | 1.49 times (1.41 to 1.51), too few blocks to tell | 118 s (116 s to 119 s) | 1.02 times (0.93 to 1.03), too few blocks to tell |
| A test that fails: `helix-core` does not do what it asks yet | 34.9 s (34.9 s to 35.8 s) | 76.5 s (75.6 s to 77.2 s) | 2.19 times (2.00 to 2.21), too few blocks to tell | 35.7 s (35.6 s to 36.1 s) | 1.02 times (0.96 to 1.04), too few blocks to tell |
| The mend in `helix-core`, and it passes again | 134 s (132 s to 135 s) | 207 s (207 s to 210 s) | 1.54 times (1.53 to 1.63), too few blocks to tell | 136 s (135 s to 136 s) | 1.01 times (0.99 to 1.03), too few blocks to tell |

**Memory of everything at its highest**

| Step | cargo-test | chispa-test | Against cargo-test | cargo-test-with-our-cache | Against cargo-test |
| --- | --- | --- | --- | --- | --- |
| The first build | 2.16 GB (2.00 GB to 2.16 GB) | 2.18 GB (2.16 GB to 2.19 GB) | 1.01 times (0.99 to 1.12), too few blocks to tell | 2.17 GB (2.15 GB to 2.18 GB) | 1.01 times (0.94 to 1.11), too few blocks to tell |
| Nothing has changed | 946 MB (945 MB to 947 MB) | 2.44 MB (2.21 MB to 2.47 MB) | 0.00 times (0.00 to 0.00), too few blocks to tell | 943 MB (943 MB to 947 MB) | 1.00 times (0.99 to 1.00), too few blocks to tell |
| A second worktree with the same source | 2.02 GB (2.01 GB to 2.14 GB) | 1.98 MB (1.95 MB to 3.09 MB) | 0.00 times (0.00 to 0.00), too few blocks to tell | 1.47 GB (1.43 GB to 1.61 GB) | 0.73 times (0.59 to 0.80), too few blocks to tell |
| The first edit there: inside a function of `helix-lsp` | 1.51 GB (1.48 GB to 1.55 GB) | 1.92 GB (1.90 GB to 1.96 GB) | 1.27 times (1.13 to 1.33), too few blocks to tell | 1.54 GB (1.53 GB to 1.54 GB) | 1.02 times (0.92 to 1.08), too few blocks to tell |
| An edit inside a function of `helix-core` | 1.34 GB (1.21 GB to 1.44 GB) | 1.35 GB (1.30 GB to 1.39 GB) | 1.00 times (0.90 to 1.26), too few blocks to tell | 1.47 GB (1.35 GB to 1.49 GB) | 1.09 times (0.94 to 1.34), too few blocks to tell |
| An edit inside some functions of `helix-view` | 1.67 GB (1.61 GB to 1.83 GB) | 1.86 GB (1.79 GB to 1.96 GB) | 1.12 times (1.04 to 1.17), too few blocks to tell | 1.70 GB (1.66 GB to 1.76 GB) | 1.02 times (0.90 to 1.14), too few blocks to tell |
| An edit inside some functions of `helix-term` | 1.09 GB (1.09 GB to 1.10 GB) | 1.51 GB (1.48 GB to 1.52 GB) | 1.38 times (1.25 to 1.48), too few blocks to tell | 1.11 GB (1.10 GB to 1.13 GB) | 1.01 times (0.99 to 1.04), too few blocks to tell |
| Another edit inside a function of `helix-core` | 1.31 GB (1.28 GB to 1.32 GB) | 1.44 GB (1.39 GB to 1.49 GB) | 1.10 times (1.00 to 1.14), too few blocks to tell | 1.31 GB (1.30 GB to 1.48 GB) | 1.00 times (0.86 to 1.14), too few blocks to tell |
| Others see it: another method in `helix-core` | 1.77 GB (1.75 GB to 1.84 GB) | 1.79 GB (1.78 GB to 1.82 GB) | 1.01 times (0.93 to 1.07), too few blocks to tell | 1.81 GB (1.80 GB to 1.83 GB) | 1.02 times (0.95 to 1.08), too few blocks to tell |
| Others see it: another field in `helix-dap-types` | 1.68 GB (1.64 GB to 1.72 GB) | 1.68 GB (1.67 GB to 1.74 GB) | 1.00 times (0.97 to 1.04), too few blocks to tell | 1.64 GB (1.63 GB to 1.66 GB) | 0.98 times (0.95 to 1.03), too few blocks to tell |
| Only the tests inside `helix-core` | 1.32 GB (1.30 GB to 1.43 GB) | 1.42 GB (1.38 GB to 1.49 GB) | 1.07 times (1.03 to 1.12), too few blocks to tell | 1.41 GB (1.29 GB to 1.44 GB) | 1.06 times (0.90 to 1.09), too few blocks to tell |
| A test that fails: `helix-core` does not do what it asks yet | 1.36 GB (1.35 GB to 1.43 GB) | 1.34 GB (1.32 GB to 1.47 GB) | 0.98 times (0.87 to 1.10), too few blocks to tell | 1.36 GB (1.32 GB to 1.47 GB) | 1.00 times (0.86 to 1.14), too few blocks to tell |
| The mend in `helix-core`, and it passes again | 1.36 GB (1.36 GB to 1.51 GB) | 1.53 GB (1.51 GB to 1.56 GB) | 1.12 times (0.96 to 1.22), too few blocks to tell | 1.59 GB (1.41 GB to 1.60 GB) | 1.17 times (0.89 to 1.20), too few blocks to tell |

**More on the disk than before the first step**

| Step | cargo-test | chispa-test | Against cargo-test | cargo-test-with-our-cache | Against cargo-test |
| --- | --- | --- | --- | --- | --- |
| The first build | 6.38 GB (6.38 GB to 6.38 GB) | 16.1 GB (16.1 GB to 16.1 GB) | 2.52 times (2.52 to 2.52), too few blocks to tell | 9.70 GB (9.70 GB to 9.70 GB) | 1.52 times (1.52 to 1.52), too few blocks to tell |
| Nothing has changed | 6.38 GB (6.38 GB to 6.38 GB) | 16.1 GB (16.1 GB to 16.1 GB) | 2.52 times (2.52 to 2.52), too few blocks to tell | 9.70 GB (9.70 GB to 9.70 GB) | 1.52 times (1.52 to 1.52), too few blocks to tell |
| A second worktree with the same source | 12.8 GB (12.8 GB to 12.8 GB) | 16.1 GB (16.1 GB to 16.1 GB) | 1.26 times (1.26 to 1.26), too few blocks to tell | 16.1 GB (16.1 GB to 16.1 GB) | 1.26 times (1.26 to 1.26), too few blocks to tell |
| The first edit there: inside a function of `helix-lsp` | 12.7 GB (12.7 GB to 12.7 GB) | 28.8 GB (28.8 GB to 28.8 GB) | 2.26 times (2.26 to 2.26), too few blocks to tell | 16.1 GB (16.1 GB to 16.1 GB) | 1.26 times (1.26 to 1.26), too few blocks to tell |
| An edit inside a function of `helix-core` | 12.7 GB (12.7 GB to 12.7 GB) | 28.8 GB (28.8 GB to 28.8 GB) | 2.27 times (2.27 to 2.27), too few blocks to tell | 16.0 GB (16.0 GB to 16.0 GB) | 1.26 times (1.26 to 1.26), too few blocks to tell |
| An edit inside some functions of `helix-view` | 12.7 GB (12.7 GB to 12.7 GB) | 28.8 GB (28.8 GB to 28.8 GB) | 2.27 times (2.27 to 2.27), too few blocks to tell | 16.1 GB (16.1 GB to 16.1 GB) | 1.26 times (1.26 to 1.26), too few blocks to tell |
| An edit inside some functions of `helix-term` | 12.7 GB (12.7 GB to 12.7 GB) | 28.8 GB (28.8 GB to 28.8 GB) | 2.27 times (2.27 to 2.27), too few blocks to tell | 16.1 GB (16.1 GB to 16.1 GB) | 1.26 times (1.26 to 1.26), too few blocks to tell |
| Another edit inside a function of `helix-core` | 12.7 GB (12.7 GB to 12.7 GB) | 28.8 GB (28.8 GB to 28.8 GB) | 2.27 times (2.27 to 2.27), too few blocks to tell | 16.1 GB (16.1 GB to 16.1 GB) | 1.27 times (1.27 to 1.27), too few blocks to tell |
| Others see it: another method in `helix-core` | 12.7 GB (12.7 GB to 12.7 GB) | 28.9 GB (28.9 GB to 28.9 GB) | 2.27 times (2.27 to 2.27), too few blocks to tell | 16.1 GB (16.1 GB to 16.1 GB) | 1.27 times (1.27 to 1.27), too few blocks to tell |
| Others see it: another field in `helix-dap-types` | 12.7 GB (12.7 GB to 12.7 GB) | 28.9 GB (28.9 GB to 28.9 GB) | 2.27 times (2.27 to 2.27), too few blocks to tell | 16.1 GB (16.1 GB to 16.1 GB) | 1.27 times (1.27 to 1.27), too few blocks to tell |
| Only the tests inside `helix-core` | 12.7 GB (12.7 GB to 12.7 GB) | 28.9 GB (28.9 GB to 28.9 GB) | 2.27 times (2.27 to 2.27), too few blocks to tell | 16.1 GB (16.1 GB to 16.1 GB) | 1.27 times (1.27 to 1.27), too few blocks to tell |
| A test that fails: `helix-core` does not do what it asks yet | 12.7 GB (12.7 GB to 12.7 GB) | 28.9 GB (28.9 GB to 28.9 GB) | 2.27 times (2.27 to 2.27), too few blocks to tell | 16.1 GB (16.1 GB to 16.1 GB) | 1.27 times (1.27 to 1.27), too few blocks to tell |
| The mend in `helix-core`, and it passes again | 12.7 GB (12.7 GB to 12.7 GB) | 28.9 GB (28.9 GB to 28.9 GB) | 2.28 times (2.28 to 2.28), too few blocks to tell | 16.1 GB (16.1 GB to 16.1 GB) | 1.27 times (1.27 to 1.27), too few blocks to tell |

5 blocks after 1 to warm up, with the seed 480669401.
The first build: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
Nothing has changed: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
A second worktree with the same source: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
The first edit there: inside a function of `helix-lsp`: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
An edit inside a function of `helix-core`: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
An edit inside some functions of `helix-view`: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
An edit inside some functions of `helix-term`: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
Another edit inside a function of `helix-core`: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
Others see it: another method in `helix-core`: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
Others see it: another field in `helix-dap-types`: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
Only the tests inside `helix-core`: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
A test that fails: `helix-core` does not do what it asks yet: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
The mend in `helix-core`, and it passes again: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.

### Where helix-usual-debug was measured

|  |  |
| --- | --- |
| cargo-test | CARGO_NET_OFFLINE=true CARGO_TERM_COLOR=never HELIX_DISABLE_AUTO_GRAMMAR_BUILD=1 RUSTUP_TOOLCHAIN=1.100.1 XDG_CONFIG_HOME={here}/config cargo test --workspace --locked<br>rustc 1.100.1 (20ddd0171 2026-11-25)<br>cargo 1.100.1 (3acc79c0c 2026-11-05)<br>oldest macOS: cannot be read |
| chispa-test | CARGO_NET_OFFLINE=true CARGO_TERM_COLOR=never CHISPA_HOME={store}/chispa CHISPA_UPDATE=off HELIX_DISABLE_AUTO_GRAMMAR_BUILD=1 RUSTUP_TOOLCHAIN=1.100.1 XDG_CONFIG_HOME={here}/config {here}/chispa test --json --workspace --locked<br>rustc 1.100.1 (20ddd0171 2026-11-25)<br>cargo 1.100.1 (3acc79c0c 2026-11-05)<br>oldest macOS: cannot be read |
| cargo-test-with-our-cache | CARGO_NET_OFFLINE=true CARGO_TERM_COLOR=never CHISPA_HOME={store}/chispa CHISPA_UPDATE=off HELIX_DISABLE_AUTO_GRAMMAR_BUILD=1 RUSTC_WRAPPER={here}/chispa RUSTUP_TOOLCHAIN=1.100.1 XDG_CONFIG_HOME={here}/config cargo test --workspace --locked<br>rustc 1.100.1 (20ddd0171 2026-11-25)<br>cargo 1.100.1 (3acc79c0c 2026-11-05)<br>oldest macOS: cannot be read |
| seed | 480669401 |
| longest wait for a build | 1800 s |
| what measuring costs | 0.0001 s more in each sample, and 7.4% of a processor while a build runs |
| cargo settings outside | none |
| chip | AMD EPYC 7763 64-Core Processor |
| cores | 4 alike |
| developer tools exemption | cannot be read |
| file cache | as the system had it: nobody empties it |
| free disk | 90.0 GB |
| harness commit | 90cd882ef34637edc0f14c9c53a1302f1aae4d8b |
| lid | none or cannot be read |
| linker | cannot be read |
| load | 0.57470703125 |
| low power mode | no |
| macos | cannot be read |
| memory | 16.8 GB |
| power | plugged in |
| priority | normal |
| processors at work when idle | 0.156 |
| sdk | cannot be read |
| spotlight | it skips the directory where everything is built |
| system | Linux 7.0.0-1024-azure x86_64 |
| thermal state | cannot be read |
| virtual machine | yes |
| xcode | cannot be read |


### Two steps together

| Samples | Setup | Blocks | Asking, editing and asking again in a new worktree |
|---|---|---|---|
| helix-usual-debug | cargo-test | 5 | 175.35 s (174.97 to 178.08 s) |
| helix-usual-debug | cargo-test-with-our-cache | 5 | 102.25 s (101.98 to 102.55 s) |
| helix-usual-debug | chispa-test | 5 | 51.68 s (51.31 to 51.74 s) |
