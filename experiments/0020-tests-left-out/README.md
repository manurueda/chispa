# 0020: Would a test that we leave out have failed?

**Label:** an [indication](../../CONTRIBUTING.md#rules-for-claims-and-numbers), on 24 December 2026, on machines of GitHub with Linux and stock Rust. What each step said is not kept here, only what it adds up to. Nothing comes from a Mac, and `quick` itself took no part.

**Why it matters:** after an edit, `quick` only runs [the tests that can reach it](../../docs/architecture/sharing.md#only-the-tests-that-reach-what-has-changed) ([D38](../../docs/decisions.md)). If that rule misses one, somebody reads *passed* over a test that fails, until stock Rust confirms. One miss that no rule mends would end it.

## Method

[`replay.py`](replay.py) goes from commit to commit of a project, or breaks one function after another with [cargo-mutants](https://mutants.rs). [Our tool](../../crates/chispa-reach/examples/measure.rs) takes the place of the linker and notes what each test can reach. Then all the tests run, and `strace` says what they looked for outside. A test would have been left out if all of that is as it was when it passed. **If one of those fails, that is a miss.** At last the others run by themselves, and each has to end as it did with all of them.

## Result

| | Steps | Tests began to fail in | Tests | Left out | Because the program was the same file | **Missed** |
|---|---:|---:|---:|---:|---:|---:|
| ripgrep, commits up to `02baf1e` | 17 | 0 | 21,314 | 57% | 50% | **0** |
| tokio `--lib`, up to `1aa0232a` | 30 | 0 | 5,430 | 76% | 23% | **0** |
| helix-core, up to `ffcec2ede` | 25 | 0 | 4,937 | 49% | 0% | **0** |
| bat, up to `ec108a9b` | 5 | 0 | 2,782 | 1% | 0% | **0** |
| ripgrep, mutants | 22 | 16 | 29,343 | 64% | 59% | **0** |
| helix-core, mutants | 31 | 21 | 6,110 | 49% | 0% | **0** |
| tokio `--lib`, mutants, three times | 81 | 13 | 14,158 | 84% | 64% | **0** |
| chrono `--lib`, mutants | 61 | 42 | 17,527 | 83% | 20% | **0** |
| regex-syntax `--lib`, mutants | 13 | 11 | 1,937 | 39% | 0% | **0** |
| The libraries of ripgrep, mutants | 48 | 30 | 40,361 | 80% | 77% | **0** |

`quick` reads the files of a Mac. 180 of the mutants were also compiled for one, and only read. Of the tests that failed, 1,121 are in those programs too, and none would have been left out.

## What it does not show

- That it holds on a Mac, where [`chispa-witness`](../../crates/chispa-witness/src/lib.rs) takes the place of `strace`. Nor how much time it saves, nor why bat gets so little.
- Much, with the commits: no test began to fail in any. And a program that is the same file says nothing about the rule. Nor what happens with what [the rule does not see](../../docs/architecture/sharing.md#only-the-tests-that-reach-what-has-changed), such as addresses: no mutant was made for that.

## Run it, on Linux with `strace` and `cargo-mutants`

```console
. experiments/0020-tests-left-out/tool.sh
REPLAY_TRACE=1 python3 experiments/0020-tests-left-out/replay.py commits ~/ripgrep 40 02baf1e --workspace
(cd ~/ripgrep && cargo mutants --list --json --diff --workspace) > mutants.json
REPLAY_TRACE=1 python3 experiments/0020-tests-left-out/replay.py mutants ~/ripgrep mutants.json 7 200 --workspace
```
