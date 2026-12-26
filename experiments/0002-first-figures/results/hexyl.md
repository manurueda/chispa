### What costs more

| Step | What | With | It takes | Without | Times as much |
| --- | --- | --- | --- | --- | --- |
| The first edit there: inside a function of the library | Processor time of everything, until the machine is quiet | chispa-test | 7.42 s (7.38 s to 7.49 s) | 1.30 s (1.29 s to 1.31 s) | 5.71 times (5.62 to 5.80) |
| The first edit there: inside a function of the library | Wait until stock Rust has confirmed it | chispa-test | 2.59 s (2.53 s to 2.60 s) | 0.531 s (0.529 s to 0.532 s) | 4.87 times (4.73 to 4.92) |
| Nothing has changed | More on the disk than before the first step | chispa-test | 871 MB (871 MB to 871 MB) | 319 MB (319 MB to 319 MB) | 2.73 times (2.73 to 2.73) |
| The first build | More on the disk than before the first step | chispa-test | 871 MB (871 MB to 871 MB) | 319 MB (319 MB to 319 MB) | 2.73 times (2.73 to 2.73) |
| The mend in the library, and it passes again | More on the disk than before the first step | chispa-test | 1.51 GB (1.51 GB to 1.51 GB) | 638 MB (638 MB to 638 MB) | 2.37 times (2.37 to 2.37) |
| Another edit in the library, and it still fails | More on the disk than before the first step | chispa-test | 1.51 GB (1.51 GB to 1.51 GB) | 638 MB (638 MB to 638 MB) | 2.37 times (2.37 to 2.37) |
| A test that fails: the library does not do what it asks yet | More on the disk than before the first step | chispa-test | 1.51 GB (1.51 GB to 1.51 GB) | 638 MB (638 MB to 638 MB) | 2.37 times (2.37 to 2.37) |
| Only a file of `tests/` | More on the disk than before the first step | chispa-test | 1.51 GB (1.51 GB to 1.51 GB) | 638 MB (638 MB to 638 MB) | 2.37 times (2.37 to 2.37) |
| Others see it: a type with another name | More on the disk than before the first step | chispa-test | 1.51 GB (1.51 GB to 1.51 GB) | 638 MB (638 MB to 638 MB) | 2.37 times (2.37 to 2.37) |
| Others see it: a type that may get more cases | More on the disk than before the first step | chispa-test | 1.51 GB (1.51 GB to 1.51 GB) | 638 MB (638 MB to 638 MB) | 2.37 times (2.37 to 2.37) |
| An edit inside a function of the program | More on the disk than before the first step | chispa-test | 1.51 GB (1.51 GB to 1.51 GB) | 638 MB (638 MB to 638 MB) | 2.37 times (2.37 to 2.37) |
| An edit inside a function of the library | More on the disk than before the first step | chispa-test | 1.51 GB (1.51 GB to 1.51 GB) | 638 MB (638 MB to 638 MB) | 2.37 times (2.37 to 2.37) |
| An edit inside a table of the library | More on the disk than before the first step | chispa-test | 1.51 GB (1.51 GB to 1.51 GB) | 638 MB (638 MB to 638 MB) | 2.37 times (2.37 to 2.37) |
| The first edit there: inside a function of the library | More on the disk than before the first step | chispa-test | 1.51 GB (1.51 GB to 1.51 GB) | 638 MB (638 MB to 638 MB) | 2.37 times (2.37 to 2.37) |
| The first edit there: inside a function of the library | Wait until the answer | chispa-test | 1.26 s (1.20 s to 1.26 s) | 0.531 s (0.529 s to 0.532 s) | 2.36 times (2.24 to 2.38) |
| Only a file of `tests/` | Processor time of everything, until the machine is quiet | chispa-test | 0.825 s (0.824 s to 0.831 s) | 0.350 s (0.350 s to 0.350 s) | 2.36 times (2.35 to 2.39) |
| Only a file of `tests/` | Wait until stock Rust has confirmed it | chispa-test | 0.507 s (0.505 s to 0.509 s) | 0.222 s (0.220 s to 0.223 s) | 2.29 times (2.27 to 2.30) |
| A test that fails: the library does not do what it asks yet | Wait until stock Rust has confirmed it | chispa-test | 0.908 s (0.902 s to 0.920 s) | 0.399 s (0.398 s to 0.400 s) | 2.28 times (2.24 to 2.35) |
| A test that fails: the library does not do what it asks yet | Processor time of everything, until the machine is quiet | chispa-test | 2.33 s (2.32 s to 2.33 s) | 1.03 s (1.02 s to 1.03 s) | 2.27 times (2.24 to 2.28) |
| An edit inside a function of the program | Processor time of everything, until the machine is quiet | chispa-test | 1.48 s (1.48 s to 1.49 s) | 0.659 s (0.654 s to 0.664 s) | 2.25 times (2.22 to 2.27) |
| An edit inside a table of the library | Wait until stock Rust has confirmed it | chispa-test | 0.957 s (0.945 s to 0.973 s) | 0.427 s (0.420 s to 0.430 s) | 2.24 times (2.19 to 2.36) |
| Another edit in the library, and it still fails | Processor time of everything, until the machine is quiet | chispa-test | 2.71 s (2.70 s to 2.72 s) | 1.22 s (1.22 s to 1.24 s) | 2.22 times (2.18 to 2.23) |
| The mend in the library, and it passes again | Processor time of everything, until the machine is quiet | chispa-test | 2.67 s (2.66 s to 2.69 s) | 1.20 s (1.19 s to 1.21 s) | 2.22 times (2.20 to 2.26) |
| An edit inside a function of the program | Wait until stock Rust has confirmed it | chispa-test | 0.710 s (0.707 s to 0.712 s) | 0.321 s (0.320 s to 0.322 s) | 2.21 times (2.20 to 2.23) |
| An edit inside a table of the library | Processor time of everything, until the machine is quiet | chispa-test | 2.43 s (2.43 s to 2.44 s) | 1.11 s (1.10 s to 1.11 s) | 2.20 times (2.19 to 2.25) |
| Others see it: a type that may get more cases | Processor time of everything, until the machine is quiet | chispa-test | 3.39 s (3.36 s to 3.44 s) | 1.54 s (1.52 s to 1.54 s) | 2.20 times (2.18 to 2.26) |
| Another edit in the library, and it still fails | Wait until stock Rust has confirmed it | chispa-test | 1.09 s (1.08 s to 1.10 s) | 0.498 s (0.489 s to 0.503 s) | 2.20 times (2.16 to 2.24) |
| Two more new worktrees at once, each with an edit | More on the disk than before the first step | chispa-test | 2.80 GB (2.80 GB to 2.80 GB) | 1.28 GB (1.28 GB to 1.28 GB) | 2.19 times (2.19 to 2.19) |
| Four worktrees at once, each with another edit | More on the disk than before the first step | chispa-test | 2.80 GB (2.80 GB to 2.80 GB) | 1.28 GB (1.28 GB to 1.28 GB) | 2.19 times (2.19 to 2.19) |
| Others see it: a type with another name | Processor time of everything, until the machine is quiet | chispa-test | 3.61 s (3.58 s to 3.62 s) | 1.65 s (1.64 s to 1.68 s) | 2.18 times (2.13 to 2.20) |
| An edit inside a function of the library | Processor time of everything, until the machine is quiet | chispa-test | 2.73 s (2.72 s to 2.74 s) | 1.25 s (1.24 s to 1.26 s) | 2.18 times (2.16 to 2.21) |
| An edit inside a function of the library | Wait until stock Rust has confirmed it | chispa-test | 1.08 s (1.07 s to 1.09 s) | 0.497 s (0.475 s to 0.501 s) | 2.17 times (2.15 to 2.31) |
| The mend in the library, and it passes again | Wait until stock Rust has confirmed it | chispa-test | 1.06 s (1.05 s to 1.07 s) | 0.490 s (0.479 s to 0.492 s) | 2.16 times (2.13 to 2.26) |
| Others see it: a type that may get more cases | Wait until stock Rust has confirmed it | chispa-test | 1.36 s (1.32 s to 1.36 s) | 0.636 s (0.632 s to 0.638 s) | 2.13 times (2.06 to 2.16) |
| Four worktrees at once, each with another edit | Processor time of everything, until the machine is quiet | chispa-test | 10.6 s (10.6 s to 10.7 s) | 5.03 s (5.01 s to 5.07 s) | 2.11 times (2.09 to 2.13) |
| Others see it: a type with another name | Wait until stock Rust has confirmed it | chispa-test | 1.43 s (1.39 s to 1.44 s) | 0.678 s (0.668 s to 0.684 s) | 2.11 times (2.05 to 2.15) |
| Four worktrees at once, each with another edit | Wait until stock Rust has confirmed it | chispa-test | 2.57 s (2.30 s to 2.88 s) | 1.26 s (1.19 s to 1.36 s) | 2.05 times (1.98 to 2.08) |
| Nothing has changed | More on the disk than before the first step | cargo-test-with-our-cache | 550 MB (550 MB to 550 MB) | 319 MB (319 MB to 319 MB) | 1.72 times (1.72 to 1.72) |
| The first build | More on the disk than before the first step | cargo-test-with-our-cache | 550 MB (550 MB to 550 MB) | 319 MB (319 MB to 319 MB) | 1.72 times (1.72 to 1.72) |
| The mend in the library, and it passes again | More on the disk than before the first step | cargo-test-with-our-cache | 871 MB (871 MB to 871 MB) | 638 MB (638 MB to 638 MB) | 1.36 times (1.36 to 1.36) |
| A second worktree with the same source | More on the disk than before the first step | chispa-test | 871 MB (871 MB to 871 MB) | 639 MB (639 MB to 639 MB) | 1.36 times (1.36 to 1.36) |
| Another edit in the library, and it still fails | More on the disk than before the first step | cargo-test-with-our-cache | 871 MB (871 MB to 871 MB) | 638 MB (638 MB to 638 MB) | 1.36 times (1.36 to 1.36) |
| A test that fails: the library does not do what it asks yet | More on the disk than before the first step | cargo-test-with-our-cache | 870 MB (870 MB to 870 MB) | 638 MB (638 MB to 638 MB) | 1.36 times (1.36 to 1.36) |
| Others see it: a type with another name | More on the disk than before the first step | cargo-test-with-our-cache | 870 MB (870 MB to 870 MB) | 638 MB (638 MB to 638 MB) | 1.36 times (1.36 to 1.36) |
| Only a file of `tests/` | More on the disk than before the first step | cargo-test-with-our-cache | 870 MB (870 MB to 870 MB) | 638 MB (638 MB to 638 MB) | 1.36 times (1.36 to 1.36) |
| Others see it: a type that may get more cases | More on the disk than before the first step | cargo-test-with-our-cache | 870 MB (870 MB to 870 MB) | 638 MB (638 MB to 638 MB) | 1.36 times (1.36 to 1.36) |
| An edit inside a function of the library | More on the disk than before the first step | cargo-test-with-our-cache | 870 MB (870 MB to 870 MB) | 638 MB (638 MB to 638 MB) | 1.36 times (1.36 to 1.36) |
| An edit inside a function of the program | More on the disk than before the first step | cargo-test-with-our-cache | 870 MB (870 MB to 870 MB) | 638 MB (638 MB to 638 MB) | 1.36 times (1.36 to 1.36) |
| An edit inside a table of the library | More on the disk than before the first step | cargo-test-with-our-cache | 870 MB (870 MB to 870 MB) | 638 MB (638 MB to 638 MB) | 1.36 times (1.36 to 1.36) |
| The first edit there: inside a function of the library | More on the disk than before the first step | cargo-test-with-our-cache | 870 MB (870 MB to 870 MB) | 638 MB (638 MB to 638 MB) | 1.36 times (1.36 to 1.36) |
| A second worktree with the same source | More on the disk than before the first step | cargo-test-with-our-cache | 870 MB (870 MB to 870 MB) | 639 MB (639 MB to 639 MB) | 1.36 times (1.36 to 1.36) |
| The first build | Wait until stock Rust has confirmed it | chispa-test | 9.46 s (9.45 s to 9.48 s) | 7.56 s (7.53 s to 7.57 s) | 1.25 times (1.25 to 1.26) |
| Four worktrees at once, each with another edit | More on the disk than before the first step | cargo-test-with-our-cache | 1.52 GB (1.51 GB to 1.52 GB) | 1.28 GB (1.28 GB to 1.28 GB) | 1.19 times (1.19 to 1.19) |
| Two more new worktrees at once, each with an edit | More on the disk than before the first step | cargo-test-with-our-cache | 1.52 GB (1.51 GB to 1.52 GB) | 1.28 GB (1.28 GB to 1.28 GB) | 1.19 times (1.19 to 1.19) |
| The first build | Processor time of everything, until the machine is quiet | chispa-test | 32.9 s (32.9 s to 32.9 s) | 27.9 s (27.9 s to 28.0 s) | 1.18 times (1.17 to 1.18) |
| The first build | Wait until the answer | chispa-test | 8.17 s (8.17 s to 8.19 s) | 7.56 s (7.53 s to 7.57 s) | 1.08 times (1.08 to 1.09) |
| An edit inside a table of the library | Wait until the answer | cargo-test-with-our-cache | 0.460 s (0.456 s to 0.466 s) | 0.427 s (0.420 s to 0.430 s) | 1.08 times (1.06 to 1.12) |
| An edit inside a table of the library | Wait until stock Rust has confirmed it | cargo-test-with-our-cache | 0.460 s (0.456 s to 0.466 s) | 0.427 s (0.420 s to 0.430 s) | 1.08 times (1.06 to 1.12) |
| The first build | Wait until the answer | cargo-test-with-our-cache | 8.09 s (8.08 s to 8.10 s) | 7.56 s (7.53 s to 7.57 s) | 1.07 times (1.07 to 1.08) |
| The first build | Wait until stock Rust has confirmed it | cargo-test-with-our-cache | 8.09 s (8.08 s to 8.10 s) | 7.56 s (7.53 s to 7.57 s) | 1.07 times (1.07 to 1.08) |
| A test that fails: the library does not do what it asks yet | Wait until the answer | cargo-test-with-our-cache | 0.427 s (0.423 s to 0.433 s) | 0.399 s (0.398 s to 0.400 s) | 1.07 times (1.06 to 1.12) |
| A test that fails: the library does not do what it asks yet | Wait until stock Rust has confirmed it | cargo-test-with-our-cache | 0.427 s (0.423 s to 0.433 s) | 0.399 s (0.398 s to 0.400 s) | 1.07 times (1.06 to 1.12) |
| Only a file of `tests/` | Wait until the answer | cargo-test-with-our-cache | 0.236 s (0.234 s to 0.237 s) | 0.222 s (0.220 s to 0.223 s) | 1.06 times (1.05 to 1.07) |
| Only a file of `tests/` | Wait until stock Rust has confirmed it | cargo-test-with-our-cache | 0.236 s (0.234 s to 0.237 s) | 0.222 s (0.220 s to 0.223 s) | 1.06 times (1.05 to 1.07) |
| Another edit in the library, and it still fails | Processor time of everything, until the machine is quiet | cargo-test-with-our-cache | 1.29 s (1.28 s to 1.31 s) | 1.22 s (1.22 s to 1.24 s) | 1.06 times (1.04 to 1.07) |
| Another edit in the library, and it still fails | Wait until the answer | cargo-test-with-our-cache | 0.526 s (0.525 s to 0.532 s) | 0.498 s (0.489 s to 0.503 s) | 1.06 times (1.04 to 1.09) |
| Another edit in the library, and it still fails | Wait until stock Rust has confirmed it | cargo-test-with-our-cache | 0.526 s (0.525 s to 0.532 s) | 0.498 s (0.489 s to 0.503 s) | 1.06 times (1.04 to 1.09) |
| The mend in the library, and it passes again | Processor time of everything, until the machine is quiet | cargo-test-with-our-cache | 1.27 s (1.26 s to 1.28 s) | 1.20 s (1.19 s to 1.21 s) | 1.06 times (1.04 to 1.07) |
| A test that fails: the library does not do what it asks yet | Processor time of everything, until the machine is quiet | cargo-test-with-our-cache | 1.08 s (1.07 s to 1.09 s) | 1.03 s (1.02 s to 1.03 s) | 1.05 times (1.04 to 1.06) |
| Others see it: a type that may get more cases | Processor time of everything, until the machine is quiet | cargo-test-with-our-cache | 1.62 s (1.60 s to 1.66 s) | 1.54 s (1.52 s to 1.54 s) | 1.05 times (1.04 to 1.08) |

### hexyl-usual-debug, `hexyl@c4f91959efc0b67f6b944fb6e7212073ed091d3b`

How long do people wait for `cargo test`, and what does it take, with plain Cargo and with Chispa?

**Wait until the answer**

| Step | cargo-test | chispa-test | Against cargo-test | cargo-test-with-our-cache | Against cargo-test |
| --- | --- | --- | --- | --- | --- |
| The first build | 7.56 s (7.53 s to 7.57 s) | 8.17 s (8.17 s to 8.19 s) | **1.08 times (1.08 to 1.09)** | 8.09 s (8.08 s to 8.10 s) | **1.07 times (1.07 to 1.08)** |
| Nothing has changed | 0.0831 s (0.0829 s to 0.0842 s) | 0.0049 s (0.0048 s to 0.0049 s) | **0.06 times (0.06 to 0.06)** | 0.0827 s (0.0821 s to 0.0832 s) | 0.99 times (0.97 to 1.00), no difference shown |
| A second worktree with the same source | 7.53 s (7.51 s to 7.55 s) | 0.0208 s (0.0207 s to 0.0210 s) | **0.00 times (0.00 to 0.00)** | 1.21 s (1.20 s to 1.21 s) | **0.16 times (0.16 to 0.16)** |
| The first edit there: inside a function of the library | 0.531 s (0.529 s to 0.532 s) | 1.26 s (1.20 s to 1.26 s) | **2.36 times (2.24 to 2.38)** | 0.553 s (0.546 s to 0.558 s) | 1.04 times (1.00 to 1.06), no difference shown |
| An edit inside a table of the library | 0.427 s (0.420 s to 0.430 s) | 0.400 s (0.396 s to 0.409 s) | **0.94 times (0.92 to 0.99)** | 0.460 s (0.456 s to 0.466 s) | **1.08 times (1.06 to 1.12)** |
| An edit inside a function of the library | 0.497 s (0.475 s to 0.501 s) | 0.467 s (0.465 s to 0.469 s) | **0.94 times (0.93 to 1.00)** | 0.518 s (0.496 s to 0.524 s) | 1.04 times (0.99 to 1.11), no difference shown |
| An edit inside a function of the program | 0.321 s (0.320 s to 0.322 s) | 0.291 s (0.289 s to 0.293 s) | **0.91 times (0.90 to 0.92)** | 0.337 s (0.335 s to 0.338 s) | 1.05 times (1.04 to 1.06), no difference shown |
| Others see it: a type that may get more cases | 0.636 s (0.632 s to 0.638 s) | 0.603 s (0.600 s to 0.610 s) | **0.95 times (0.94 to 0.96)** | 0.651 s (0.609 s to 0.664 s) | 1.02 times (0.94 to 1.05), no difference shown |
| Others see it: a type with another name | 0.678 s (0.668 s to 0.684 s) | 0.644 s (0.634 s to 0.649 s) | **0.95 times (0.93 to 0.97)** | 0.703 s (0.699 s to 0.706 s) | 1.04 times (1.02 to 1.06), no difference shown |
| Only a file of `tests/` | 0.222 s (0.220 s to 0.223 s) | 0.191 s (0.190 s to 0.194 s) | **0.86 times (0.85 to 0.87)** | 0.236 s (0.234 s to 0.237 s) | **1.06 times (1.05 to 1.07)** |
| A test that fails: the library does not do what it asks yet | 0.399 s (0.398 s to 0.400 s) | 0.400 s (0.394 s to 0.404 s) | 1.00 times (0.98 to 1.03), no difference shown | 0.427 s (0.423 s to 0.433 s) | **1.07 times (1.06 to 1.12)** |
| Another edit in the library, and it still fails | 0.498 s (0.489 s to 0.503 s) | 0.482 s (0.479 s to 0.487 s) | 0.97 times (0.96 to 0.99), no difference shown | 0.526 s (0.525 s to 0.532 s) | **1.06 times (1.04 to 1.09)** |
| The mend in the library, and it passes again | 0.490 s (0.479 s to 0.492 s) | 0.456 s (0.447 s to 0.460 s) | **0.93 times (0.91 to 0.97)** | 0.509 s (0.488 s to 0.512 s) | 1.04 times (1.00 to 1.07), no difference shown |
| Two more new worktrees at once, each with an edit | 15.4 s (15.4 s to 15.5 s) | 2.34 s (2.19 s to 2.38 s) | **0.15 times (0.15 to 0.15)** | 2.26 s (2.15 s to 2.30 s) | **0.15 times (0.14 to 0.15)** |
| Four worktrees at once, each with another edit | 1.26 s (1.19 s to 1.36 s) | 1.14 s (0.952 s to 1.56 s) | **0.91 times (0.88 to 0.95)** | 1.25 s (1.05 s to 1.44 s) | 1.00 times (0.97 to 1.02), no difference shown |

**Wait until stock Rust has confirmed it**

| Step | cargo-test | chispa-test | Against cargo-test | cargo-test-with-our-cache | Against cargo-test |
| --- | --- | --- | --- | --- | --- |
| The first build | 7.56 s (7.53 s to 7.57 s) | 9.46 s (9.45 s to 9.48 s) | **1.25 times (1.25 to 1.26)** | 8.09 s (8.08 s to 8.10 s) | **1.07 times (1.07 to 1.08)** |
| Nothing has changed | 0.0831 s (0.0829 s to 0.0842 s) | 0.0105 s (0.0104 s to 0.0110 s) | **0.13 times (0.12 to 0.13)** | 0.0827 s (0.0821 s to 0.0832 s) | 0.99 times (0.97 to 1.00), no difference shown |
| A second worktree with the same source | 7.53 s (7.51 s to 7.55 s) | 0.0264 s (0.0261 s to 0.0265 s) | **0.00 times (0.00 to 0.00)** | 1.21 s (1.20 s to 1.21 s) | **0.16 times (0.16 to 0.16)** |
| The first edit there: inside a function of the library | 0.531 s (0.529 s to 0.532 s) | 2.59 s (2.53 s to 2.60 s) | **4.87 times (4.73 to 4.92)** | 0.553 s (0.546 s to 0.558 s) | 1.04 times (1.00 to 1.06), no difference shown |
| An edit inside a table of the library | 0.427 s (0.420 s to 0.430 s) | 0.957 s (0.945 s to 0.973 s) | **2.24 times (2.19 to 2.36)** | 0.460 s (0.456 s to 0.466 s) | **1.08 times (1.06 to 1.12)** |
| An edit inside a function of the library | 0.497 s (0.475 s to 0.501 s) | 1.08 s (1.07 s to 1.09 s) | **2.17 times (2.15 to 2.31)** | 0.518 s (0.496 s to 0.524 s) | 1.04 times (0.99 to 1.11), no difference shown |
| An edit inside a function of the program | 0.321 s (0.320 s to 0.322 s) | 0.710 s (0.707 s to 0.712 s) | **2.21 times (2.20 to 2.23)** | 0.337 s (0.335 s to 0.338 s) | 1.05 times (1.04 to 1.06), no difference shown |
| Others see it: a type that may get more cases | 0.636 s (0.632 s to 0.638 s) | 1.36 s (1.32 s to 1.36 s) | **2.13 times (2.06 to 2.16)** | 0.651 s (0.609 s to 0.664 s) | 1.02 times (0.94 to 1.05), no difference shown |
| Others see it: a type with another name | 0.678 s (0.668 s to 0.684 s) | 1.43 s (1.39 s to 1.44 s) | **2.11 times (2.05 to 2.15)** | 0.703 s (0.699 s to 0.706 s) | 1.04 times (1.02 to 1.06), no difference shown |
| Only a file of `tests/` | 0.222 s (0.220 s to 0.223 s) | 0.507 s (0.505 s to 0.509 s) | **2.29 times (2.27 to 2.30)** | 0.236 s (0.234 s to 0.237 s) | **1.06 times (1.05 to 1.07)** |
| A test that fails: the library does not do what it asks yet | 0.399 s (0.398 s to 0.400 s) | 0.908 s (0.902 s to 0.920 s) | **2.28 times (2.24 to 2.35)** | 0.427 s (0.423 s to 0.433 s) | **1.07 times (1.06 to 1.12)** |
| Another edit in the library, and it still fails | 0.498 s (0.489 s to 0.503 s) | 1.09 s (1.08 s to 1.10 s) | **2.20 times (2.16 to 2.24)** | 0.526 s (0.525 s to 0.532 s) | **1.06 times (1.04 to 1.09)** |
| The mend in the library, and it passes again | 0.490 s (0.479 s to 0.492 s) | 1.06 s (1.05 s to 1.07 s) | **2.16 times (2.13 to 2.26)** | 0.509 s (0.488 s to 0.512 s) | 1.04 times (1.00 to 1.07), no difference shown |
| Two more new worktrees at once, each with an edit | 15.4 s (15.4 s to 15.5 s) | 4.65 s (4.44 s to 4.75 s) | **0.30 times (0.30 to 0.31)** | 2.26 s (2.15 s to 2.30 s) | **0.15 times (0.14 to 0.15)** |
| Four worktrees at once, each with another edit | 1.26 s (1.19 s to 1.36 s) | 2.57 s (2.30 s to 2.88 s) | **2.05 times (1.98 to 2.08)** | 1.25 s (1.05 s to 1.44 s) | 1.00 times (0.97 to 1.02), no difference shown |

**Processor time of everything, until the machine is quiet**

| Step | cargo-test | chispa-test | Against cargo-test | cargo-test-with-our-cache | Against cargo-test |
| --- | --- | --- | --- | --- | --- |
| The first build | 27.9 s (27.9 s to 28.0 s) | 32.9 s (32.9 s to 32.9 s) | **1.18 times (1.17 to 1.18)** | 28.8 s (28.8 s to 28.9 s) | 1.03 times (1.03 to 1.04), no difference shown |
| Nothing has changed | 0.126 s (0.119 s to 0.134 s) | 0.0236 s (0.0235 s to 0.0239 s) | **0.19 times (0.14 to 0.20)** | 0.129 s (0.119 s to 0.130 s) | 1.02 times (0.94 to 1.11), no difference shown |
| A second worktree with the same source | 28.0 s (28.0 s to 28.1 s) | 0.0328 s (0.0325 s to 0.0428 s) | **0.00 times (0.00 to 0.00)** | 3.54 s (3.52 s to 3.56 s) | **0.13 times (0.13 to 0.13)** |
| The first edit there: inside a function of the library | 1.30 s (1.29 s to 1.31 s) | 7.42 s (7.38 s to 7.49 s) | **5.71 times (5.62 to 5.80)** | 1.36 s (1.36 s to 1.38 s) | 1.05 times (1.03 to 1.07), no difference shown |
| An edit inside a table of the library | 1.11 s (1.10 s to 1.11 s) | 2.43 s (2.43 s to 2.44 s) | **2.20 times (2.19 to 2.25)** | 1.16 s (1.15 s to 1.17 s) | 1.05 times (1.04 to 1.06), no difference shown |
| An edit inside a function of the library | 1.25 s (1.24 s to 1.26 s) | 2.73 s (2.72 s to 2.74 s) | **2.18 times (2.16 to 2.21)** | 1.29 s (1.28 s to 1.31 s) | 1.03 times (1.02 to 1.05), no difference shown |
| An edit inside a function of the program | 0.659 s (0.654 s to 0.664 s) | 1.48 s (1.48 s to 1.49 s) | **2.25 times (2.22 to 2.27)** | 0.682 s (0.682 s to 0.693 s) | 1.04 times (1.02 to 1.06), no difference shown |
| Others see it: a type that may get more cases | 1.54 s (1.52 s to 1.54 s) | 3.39 s (3.36 s to 3.44 s) | **2.20 times (2.18 to 2.26)** | 1.62 s (1.60 s to 1.66 s) | **1.05 times (1.04 to 1.08)** |
| Others see it: a type with another name | 1.65 s (1.64 s to 1.68 s) | 3.61 s (3.58 s to 3.62 s) | **2.18 times (2.13 to 2.20)** | 1.72 s (1.71 s to 1.73 s) | 1.04 times (1.01 to 1.05), no difference shown |
| Only a file of `tests/` | 0.350 s (0.350 s to 0.350 s) | 0.825 s (0.824 s to 0.831 s) | **2.36 times (2.35 to 2.39)** | 0.366 s (0.361 s to 0.371 s) | 1.04 times (1.02 to 1.06), no difference shown |
| A test that fails: the library does not do what it asks yet | 1.03 s (1.02 s to 1.03 s) | 2.33 s (2.32 s to 2.33 s) | **2.27 times (2.24 to 2.28)** | 1.08 s (1.07 s to 1.09 s) | **1.05 times (1.04 to 1.06)** |
| Another edit in the library, and it still fails | 1.22 s (1.22 s to 1.24 s) | 2.71 s (2.70 s to 2.72 s) | **2.22 times (2.18 to 2.23)** | 1.29 s (1.28 s to 1.31 s) | **1.06 times (1.04 to 1.07)** |
| The mend in the library, and it passes again | 1.20 s (1.19 s to 1.21 s) | 2.67 s (2.66 s to 2.69 s) | **2.22 times (2.20 to 2.26)** | 1.27 s (1.26 s to 1.28 s) | **1.06 times (1.04 to 1.07)** |
| Two more new worktrees at once, each with an edit | 60.6 s (60.5 s to 60.6 s) | 15.6 s (15.4 s to 15.8 s) | **0.26 times (0.25 to 0.26)** | 7.48 s (7.42 s to 7.51 s) | **0.12 times (0.12 to 0.12)** |
| Four worktrees at once, each with another edit | 5.03 s (5.01 s to 5.07 s) | 10.6 s (10.6 s to 10.7 s) | **2.11 times (2.09 to 2.13)** | 4.97 s (4.95 s to 5.01 s) | 0.99 times (0.98 to 1.00), no difference shown |

**Memory of everything at its highest**

| Step | cargo-test | chispa-test | Against cargo-test | cargo-test-with-our-cache | Against cargo-test |
| --- | --- | --- | --- | --- | --- |
| The first build | 474 MB (471 MB to 480 MB) | 471 MB (467 MB to 475 MB) | 1.00 times (0.98 to 1.00), no difference shown | 478 MB (470 MB to 504 MB) | 1.01 times (0.98 to 1.07), no difference shown |
| Nothing has changed | 22.4 MB (20.4 MB to 24.8 MB) | 111 kB (111 kB to 586 kB) | 0.01 times (0.00 to 0.03), too few blocks to tell | 11.9 MB (11.6 MB to 20.7 MB) | **0.53 times (0.49 to 0.94)** |
| A second worktree with the same source | 473 MB (469 MB to 477 MB) | 2.90 MB (2.89 MB to 2.90 MB) | **0.01 times (0.01 to 0.01)** | 171 MB (161 MB to 177 MB) | **0.36 times (0.33 to 0.38)** |
| The first edit there: inside a function of the library | 167 MB (163 MB to 172 MB) | 172 MB (162 MB to 192 MB) | 1.03 times (0.95 to 1.19), no difference shown | 157 MB (152 MB to 173 MB) | 0.94 times (0.88 to 1.06), no difference shown |
| An edit inside a table of the library | 141 MB (131 MB to 147 MB) | 129 MB (127 MB to 137 MB) | 0.91 times (0.83 to 1.02), no difference shown | 133 MB (133 MB to 141 MB) | 0.94 times (0.85 to 1.07), no difference shown |
| An edit inside a function of the library | 160 MB (147 MB to 174 MB) | 161 MB (155 MB to 167 MB) | 1.00 times (0.90 to 1.10), no difference shown | 158 MB (148 MB to 166 MB) | 0.99 times (0.85 to 1.11), no difference shown |
| An edit inside a function of the program | 113 MB (113 MB to 113 MB) | 116 MB (116 MB to 116 MB) | 1.03 times (0.96 to 1.03), no difference shown | 105 MB (103 MB to 110 MB) | **0.93 times (0.90 to 0.98)** |
| Others see it: a type that may get more cases | 177 MB (173 MB to 184 MB) | 166 MB (159 MB to 173 MB) | 0.94 times (0.87 to 1.05), no difference shown | 167 MB (160 MB to 175 MB) | **0.94 times (0.88 to 0.99)** |
| Others see it: a type with another name | 162 MB (158 MB to 177 MB) | 164 MB (163 MB to 171 MB) | 1.01 times (0.91 to 1.08), no difference shown | 164 MB (160 MB to 167 MB) | 1.01 times (0.93 to 1.05), no difference shown |
| Only a file of `tests/` | 70.6 MB (70.3 MB to 70.7 MB) | 67.3 MB (47.7 MB to 72.7 MB) | 0.95 times (0.66 to 1.03), no difference shown | 61.3 MB (49.9 MB to 71.0 MB) | 0.87 times (0.68 to 1.01), no difference shown |
| A test that fails: the library does not do what it asks yet | 142 MB (141 MB to 149 MB) | 138 MB (133 MB to 150 MB) | 0.97 times (0.91 to 1.07), no difference shown | 138 MB (135 MB to 144 MB) | 0.97 times (0.90 to 1.05), no difference shown |
| Another edit in the library, and it still fails | 158 MB (153 MB to 180 MB) | 165 MB (155 MB to 171 MB) | 1.05 times (0.91 to 1.11), no difference shown | 155 MB (150 MB to 166 MB) | 0.98 times (0.85 to 1.09), no difference shown |
| The mend in the library, and it passes again | 140 MB (136 MB to 159 MB) | 144 MB (141 MB to 165 MB) | 1.03 times (0.88 to 1.19), no difference shown | 137 MB (128 MB to 145 MB) | 0.98 times (0.84 to 1.06), no difference shown |
| Two more new worktrees at once, each with an edit | 919 MB (907 MB to 927 MB) | 200 MB (189 MB to 223 MB) | **0.22 times (0.20 to 0.25)** | 189 MB (182 MB to 203 MB) | **0.21 times (0.19 to 0.22)** |
| Four worktrees at once, each with another edit | 439 MB (418 MB to 459 MB) | 244 MB (237 MB to 267 MB) | **0.56 times (0.52 to 0.64)** | 273 MB (266 MB to 281 MB) | **0.62 times (0.58 to 0.68)** |

**More on the disk than before the first step**

| Step | cargo-test | chispa-test | Against cargo-test | cargo-test-with-our-cache | Against cargo-test |
| --- | --- | --- | --- | --- | --- |
| The first build | 319 MB (319 MB to 319 MB) | 871 MB (871 MB to 871 MB) | **2.73 times (2.73 to 2.73)** | 550 MB (550 MB to 550 MB) | **1.72 times (1.72 to 1.72)** |
| Nothing has changed | 319 MB (319 MB to 319 MB) | 871 MB (871 MB to 871 MB) | **2.73 times (2.73 to 2.73)** | 550 MB (550 MB to 550 MB) | **1.72 times (1.72 to 1.72)** |
| A second worktree with the same source | 639 MB (639 MB to 639 MB) | 871 MB (871 MB to 871 MB) | **1.36 times (1.36 to 1.36)** | 870 MB (870 MB to 870 MB) | **1.36 times (1.36 to 1.36)** |
| The first edit there: inside a function of the library | 638 MB (638 MB to 638 MB) | 1.51 GB (1.51 GB to 1.51 GB) | **2.37 times (2.37 to 2.37)** | 870 MB (870 MB to 870 MB) | **1.36 times (1.36 to 1.36)** |
| An edit inside a table of the library | 638 MB (638 MB to 638 MB) | 1.51 GB (1.51 GB to 1.51 GB) | **2.37 times (2.37 to 2.37)** | 870 MB (870 MB to 870 MB) | **1.36 times (1.36 to 1.36)** |
| An edit inside a function of the library | 638 MB (638 MB to 638 MB) | 1.51 GB (1.51 GB to 1.51 GB) | **2.37 times (2.37 to 2.37)** | 870 MB (870 MB to 870 MB) | **1.36 times (1.36 to 1.36)** |
| An edit inside a function of the program | 638 MB (638 MB to 638 MB) | 1.51 GB (1.51 GB to 1.51 GB) | **2.37 times (2.37 to 2.37)** | 870 MB (870 MB to 870 MB) | **1.36 times (1.36 to 1.36)** |
| Others see it: a type that may get more cases | 638 MB (638 MB to 638 MB) | 1.51 GB (1.51 GB to 1.51 GB) | **2.37 times (2.37 to 2.37)** | 870 MB (870 MB to 870 MB) | **1.36 times (1.36 to 1.36)** |
| Others see it: a type with another name | 638 MB (638 MB to 638 MB) | 1.51 GB (1.51 GB to 1.51 GB) | **2.37 times (2.37 to 2.37)** | 870 MB (870 MB to 870 MB) | **1.36 times (1.36 to 1.36)** |
| Only a file of `tests/` | 638 MB (638 MB to 638 MB) | 1.51 GB (1.51 GB to 1.51 GB) | **2.37 times (2.37 to 2.37)** | 870 MB (870 MB to 870 MB) | **1.36 times (1.36 to 1.36)** |
| A test that fails: the library does not do what it asks yet | 638 MB (638 MB to 638 MB) | 1.51 GB (1.51 GB to 1.51 GB) | **2.37 times (2.37 to 2.37)** | 870 MB (870 MB to 870 MB) | **1.36 times (1.36 to 1.36)** |
| Another edit in the library, and it still fails | 638 MB (638 MB to 638 MB) | 1.51 GB (1.51 GB to 1.51 GB) | **2.37 times (2.37 to 2.37)** | 871 MB (871 MB to 871 MB) | **1.36 times (1.36 to 1.36)** |
| The mend in the library, and it passes again | 638 MB (638 MB to 638 MB) | 1.51 GB (1.51 GB to 1.51 GB) | **2.37 times (2.37 to 2.37)** | 871 MB (871 MB to 871 MB) | **1.36 times (1.36 to 1.36)** |
| Two more new worktrees at once, each with an edit | 1.28 GB (1.28 GB to 1.28 GB) | 2.80 GB (2.80 GB to 2.80 GB) | **2.19 times (2.19 to 2.19)** | 1.52 GB (1.51 GB to 1.52 GB) | **1.19 times (1.19 to 1.19)** |
| Four worktrees at once, each with another edit | 1.28 GB (1.28 GB to 1.28 GB) | 2.80 GB (2.80 GB to 2.80 GB) | **2.19 times (2.19 to 2.19)** | 1.52 GB (1.51 GB to 1.52 GB) | **1.19 times (1.19 to 1.19)** |

10 blocks after 1 to warm up, with the seed 2321718770.
The first build: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
Nothing has changed: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
A second worktree with the same source: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
The first edit there: inside a function of the library: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
An edit inside a table of the library: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
An edit inside a function of the library: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
An edit inside a function of the program: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
Others see it: a type that may get more cases: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
Others see it: a type with another name: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
Only a file of `tests/`: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
A test that fails: the library does not do what it asks yet: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
Another edit in the library, and it still fails: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
The mend in the library, and it passes again: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 1 to warm up.
Two more new worktrees at once, each with an edit: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 2 to warm up.
Four worktrees at once, each with another edit: Not counted of cargo-test, chispa-test, cargo-test-with-our-cache: 4 to warm up.

### Where hexyl-usual-debug was measured

|  |  |
| --- | --- |
| cargo-test | CARGO_NET_OFFLINE=true CARGO_TERM_COLOR=never RUSTUP_TOOLCHAIN=1.100.1 cargo test --locked<br>rustc 1.100.1 (20ddd0171 2026-11-25)<br>cargo 1.100.1 (3acc79c0c 2026-11-05)<br>oldest macOS: cannot be read |
| chispa-test | CARGO_NET_OFFLINE=true CARGO_TERM_COLOR=never CHISPA_HOME={store}/chispa CHISPA_UPDATE=off RUSTUP_TOOLCHAIN=1.100.1 {here}/chispa test --json --locked<br>rustc 1.100.1 (20ddd0171 2026-11-25)<br>cargo 1.100.1 (3acc79c0c 2026-11-05)<br>oldest macOS: cannot be read |
| cargo-test-with-our-cache | CARGO_NET_OFFLINE=true CARGO_TERM_COLOR=never CHISPA_HOME={store}/chispa CHISPA_UPDATE=off RUSTC_WRAPPER={here}/chispa RUSTUP_TOOLCHAIN=1.100.1 cargo test --locked<br>rustc 1.100.1 (20ddd0171 2026-11-25)<br>cargo 1.100.1 (3acc79c0c 2026-11-05)<br>oldest macOS: cannot be read |
| seed | 2321718770 |
| longest wait for a build | 1800 s |
| what measuring costs | 0.0001 s more in each sample, and 9.2% of a processor while a build runs |
| cargo settings outside | none |
| chip | AMD EPYC 9V74 80-Core Processor |
| cores | 4 alike |
| developer tools exemption | cannot be read |
| file cache | as the system had it: nobody empties it |
| free disk | 91.1 GB |
| harness commit | 7c846ccfba5768243ac46c047b64415faf3b09d8 |
| lid | none or cannot be read |
| linker | cannot be read |
| load | 1.849609375 |
| low power mode | no |
| macos | cannot be read |
| memory | 16.8 GB |
| power | plugged in |
| priority | normal |
| processors at work when idle | 0.012 |
| sdk | cannot be read |
| spotlight | it skips the directory where everything is built |
| system | Linux 7.0.0-1024-azure x86_64 |
| thermal state | cannot be read |
| virtual machine | yes |
| xcode | cannot be read |


### Two steps together

| Samples | Setup | Blocks | Asking, editing and asking again in a new worktree |
|---|---|---|---|
| hexyl-usual-debug | chispa-test | 10 | 1.28 s (1.23 to 1.28 s) |
| hexyl-usual-debug | cargo-test-with-our-cache | 10 | 1.76 s (1.72 to 1.76 s) |
| hexyl-usual-debug | cargo-test | 10 | 8.07 s (8.04 to 8.09 s) |
