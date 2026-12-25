# How much of an edit is running the tests, and which tests take most

**Label:** an indication, measured on 25 December 2026 on one machine of GitHub with Linux (x86-64, 4 cores) and stock Rust 1.100.1, three rounds. Nothing here comes from a Mac, and nothing of ours was in use. [The run](https://github.com/manurueda/chispa/actions/runs/51693628680), and all that it wrote is in [`results`](results). [One before it](https://github.com/manurueda/chispa/actions/runs/51689905593) said the same within some points.

[`time_tests.py`](time_tests.py) takes the three [pinned workloads](../../workloads/README.md) and their edits E1 to E9. After each edit it builds all the tests with plain Cargo (`cargo test --no-run`), and then it runs `cargo test`, which only has the documentation tests left to build. Each round writes another number in the edit. The debug information is `line-tables-only`.

## Building or running

The middle one of three rounds, in seconds. The share is what running takes of both.

| Edit | hexyl: build | run | share | ripgrep: build | run | share | wasm-tools: build | run | share |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| E1 | 0.26 | 0.07 | 21% | 0.61 | 3.53 | 85% | 1.3 | 13.6 | 91% |
| E2 | 0.24 | 0.07 | 23% | 0.53 | 3.56 | 87% | 1.0 | 13.6 | 93% |
| E3 | 0.38 | 0.07 | 16% | 0.93 | 3.52 | 79% | 5.4 | 13.8 | 72% |
| E4 | 0.45 | 0.07 | 13% | 1.16 | 3.53 | 75% | 3.1 | 14.4 | 82% |
| E5 | 0.35 | 0.07 | 17% | 0.93 | 3.58 | 79% | 4.1 | 13.6 | 77% |
| E6 | 0.31 | 0.07 | 18% | 1.25 | 3.53 | 74% | 8.3 | 13.8 | 62% |
| E7 | 0.41 | 0.07 | 15% | 1.50 | 3.53 | 70% | 3.8 | 13.7 | 78% |
| E8 | 0.15 | 0.07 | 32% | 0.70 | 3.55 | 84% | 13.6 | 13.6 | 50% |
| E9 | 0.39 | 0.07 | 15% | 1.03 | 3.53 | 77% | 9.7 | 13.8 | 59% |

**In ripgrep and wasm-tools the tests take longer than the build after every edit but one.** That one is E8 of wasm-tools, where both take nearly the same. In processor time it goes the same way: from 58 to 81% in ripgrep and from 47 to 94% in wasm-tools. In hexyl everything is over in less than a second.

So what saves most there is not a faster compiler. It is not running the tests that an edit cannot reach, which is what [our rule](../../docs/architecture/sharing.md#only-the-tests-that-reach-what-has-changed) is for.

## Which tests take most

Each test alone, one after another.

| Workload | Tests | All of them | What takes most |
|---|---:|---:|---|
| hexyl | 47 | less than 0.05 s | Nothing |
| ripgrep | 1,222 | 3.5 s | **Six tests take 76%.** `big1` and `regression_2260` of `grep-searcher` take 0.56 and 0.50 s. Four that sort files take 0.40 s each: `sort_files`, `sort_accessed`, `sortr_accessed` and `f2361_sort_nested_files` |
| wasm-tools | 1,668 | 23.7 s | **One test takes 13%:** `too_many_core_types_across_modules`, 3.1 s. The rest is in many: the next 13 have 15% together |

What takes long in `cargo test` is not always one of those. These are the programs, in the middle one of the 27 runs of each workload:

- **wasm-tools:** 6.7 s of 13.2 are its program `cli`, which has more than half of the tests and starts `wasm-tools` at least once for each. `big-module` is 3.3 s, because of that one test.
- **ripgrep:** 1.3 s of 3.5 are its integration tests, and 0.6 those of `grep-searcher`.
- **Documentation tests** are 1.3 s in ripgrep and 2.9 in wasm-tools, a bit more than a third and a fifth. Cargo compiles those again each time.

Only their authors can make those tests faster. What we can do is not to start a program that says the same as before.

## What it does not show

- **What a Mac does.** Starting a program costs more there, and `cli` starts hundreds.
- **The time of each documentation test,** because Cargo runs them together.
- **Exactly what the tests of five programs of wasm-tools take** (`cli`, `components`, `interfaces`, `parse-fail` and `all`). Their harness does not say it, so each test ran in a process of its own, whose start is in the figure. In the others the harness of Rust says it, with an option that stable Rust does not promise.

## Run it

```console
python3 scripts/workloads.py fetch ~/workloads ripgrep
python3 experiments/0017-projects-nobody-had-tried/time_tests.py ripgrep ~/workloads
```
