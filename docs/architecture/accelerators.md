# GPU and Neural Engine

An M3 Max has 16 processor cores, 40 graphics cores and a Neural Engine. Could the last two compile Rust? We looked for evidence, and the short answer is no, with one narrow exception that is not worth much.

This page keeps the reasons and a rule, so that the question can be answered with arithmetic the next time it comes up.

## What the evidence says

| Project | Result | Why it does not carry over |
|---|---|---|
| [Pareas](https://theses.liacs.nl/pdf/2020-2021-VoetterRobin.pdf), a compiler that runs on a GPU | 27 times faster than 64 threads on 20.6 MB of source | A toy language. 4.6 s to start the GPU are not counted. Against 5 KB on one thread, 1.4 times. |
| [Co-dfns](https://scholarworks.iu.edu/dspace/items/3ab772c9-92c9-4f59-bd95-40aff99e8c7a), an APL compiler | GPU wins above 131,000 nodes, 6 times faster at 16.7 million | The same flat design on *one processor core* beat a traditional compiler by 9.4 times |
| [Hashing with Metal](https://github.com/diegocabello/blake3-bench) | 75 GB/s against 21 on ten cores | With a GPU that was already awake, on 64 MB |
| [MLGO](https://arxiv.org/abs/2101.04808), learned decisions in LLVM | Programs up to 7% smaller | The model runs on the *processor*, inside the compiler |

We found no GPU compiler that handles traits, generics or borrow checking, and no public way to program the Neural Engine: Apple offers it for running machine-learning models only.

## Why compilers do not fit

- **The work is small.** The median source of 25 popular crates is [0.31 MB](https://johal.in/crates-io-crate-tarball-anatomy). One core reads that in about 0.3 ms with vector instructions. Asking the GPU anything takes [0.08 to 0.25 ms](https://github.com/vx-lang/Vx/issues/3626) before it starts. With nothing to do at all it was [0.03 to 0.08](../../experiments/0010-floors/README.md#what-the-mac-adds) on an M3 Max (*indication*).
- **The GPU is asleep.** After two idle seconds, an M4 Max took [17.8 ms](https://github.com/servil-software-factory/BLAKE3/pull/170) for a job that the processor did in 1.4. Builds come in bursts.
- **Memory is shared, not faster.** On an M4 Pro both reach [about 250 GB/s](https://db.in.tum.de/~beischl/papers/Evaluating_Apple_Silicon_for_Data_Processing.pdf).
- **The hard parts are not parallel.** Type inference and trait selection follow pointers and decide what to do next from what they just found.
- **The easy parts are cheap.** Splitting source into words takes [under 1%](../../experiments/0016-what-rustc-repeats/#what-reads-or-hashes-many-bytes) of `cargo check` after an edit, in three projects on Linux (*indication*). Making it free would give at most 1.01 times.

## The rule

Move a stage to an accelerator only if **all five** hold:

1. **Shape:** flat data, no step that depends on the previous one, and an output whose size is known in advance.
2. **Opponent:** it beats vector instructions on every idle core, not one core with ordinary code.
3. **Size:** the data is larger than *T* / (1/*R*<sub>cpu</sub> − 1/*R*<sub>gpu</sub>), where *T* is the round trip and *R* the speed of each, copies included.
4. **Share:** the stage is a large enough part of the wait for 1 / (1 − *s*) to matter.
5. **Way back:** the same result can be computed on the processor, bit by bit.

Applied to a build:

| Stage | Verdict | Fails on |
|---|---|---|
| Reading source | No | Size, share |
| Macros, names, types, borrows | No | Shape |
| Code generation | No | Shape: one large function holds everything back |
| Hashing files | Almost never | Size: it pays from 8 MB or more in one piece |
| Linking | No | Shape, and nobody has shown it |
| Deciding what to build first | Not on the Neural Engine | Size: a tiny model answers faster on the processor |

## What is worth doing

1. **Vector instructions and flat data on the processor,** if a profile shows a real share without them. [Ours does not](../../experiments/0016-what-rustc-repeats/#what-reads-or-hashes-many-bytes), on Linux, so [WP-602](../../DELEGATION.md#wp-602-flat-data-and-vector-instructions) is over.
2. **Small predictions** of the memory for each compile, to fill the machine without choking it. [What the last ones took is enough](sharing.md#threads), so there is no model to run anywhere.

We do not measure our own values for the rule. The table above comes out the same with any of them.

## What would change our mind

- A public way to run general programs on the Neural Engine.
- A source reader on the GPU that beats vector instructions on files of normal size.
- Hashing becoming a visible part of a build, with pieces of tens of megabytes.
