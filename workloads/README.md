# What Chispa is measured with

Two people can only compare their results if both build the same code and make the same edits. So these are real projects, each at one commit, and for each of them the twelve edits of [the protocol](../docs/benchmark-protocol.md#workloads), as patches. The code of the projects is not here: a script fetches it.

**What has been measured with them:** [our first figures](../docs/figures.md), [how much work worktrees share](../experiments/0019-shared-work/README.md), [what rustc does after an edit](../experiments/0003-rustc-after-an-edit/README.md#after-the-edits-of-our-workloads), [what it repeats](../experiments/0016-what-rustc-repeats/README.md), [how long the tests take](../experiments/0017-projects-nobody-had-tried/tests.md) and [what stock Rust takes](../experiments/0021-baselines/README.md), all of it on Linux. The edits [are what they say](#how-we-check-them).

## Use them

With Git, Python 3 and rustup:

```sh
python3 scripts/workloads.py fetch ~/workloads
python3 scripts/workloads.py scenario ~/workloads ripgrep > my.toml
```

`fetch` gets all the projects and what they depend on, once. Nothing after it needs the network. Git checks that you have what everybody has, because the commit is a hash of everything in it. The directory has to be outside of this repository: inside of it, Cargo would take our workspace and our settings for theirs.

`scenario` writes one half of a scenario: what a scenario of [`chispa-bench`](../crates/chispa-bench/src/scenario.rs) says about the project: where it is, its edits, and how to tell whether a build is right. Above that you write your question, the mode and the setups, as in [this example](../crates/chispa-bench/examples/ripgrep-debug-info/scenario.toml).

## The projects

| | hexyl | ripgrep | wasm-tools |
|---|---|---|---|
| Size | Small | Medium | Large |
| Commit | [`c4f9195`](https://github.com/sharkdp/hexyl/tree/c4f91959efc0b67f6b944fb6e7212073ed091d3b) | [`6670aed`](https://github.com/BurntSushi/ripgrep/tree/6670aede458f62440fc8a9aab753230902860e0e) | [`c42b6f1`](https://github.com/bytecodealliance/wasm-tools/tree/c42b6f1e79b4aa64cc5fa570d4bcaba3139a5f2c) |
| Licence | MIT or Apache-2.0 | MIT or Unlicense | MIT, Apache-2.0, or that with the LLVM exception |
| What to build | `cargo test` | `cargo test --workspace` | [Nine of its packages](#what-to-build-in-wasm-tools) |
| Features | Those by default | Those by default | Those by default |
| Lines of Rust, without the empty ones | 2,380 | 50,250 | 186,013 |
| Its own packages | 1 | 10 | 16 |
| Packages of others | 56 | 40 | 230 |
| … with a build script | 10 | 12 | 39 |
| … that are procedural macros | 2 | 1 | 16 |
| … that compile C | 0 | 1 | 3 |

`fetch` prints these figures. They count what the tests need on a Mac with an Apple processor.

### What to build in wasm-tools

The program and the libraries under it, and not the rest of the repository:

```sh
cargo test -p wasm-tools -p 'wasmparse[r]' -p 'wasmprinte[r]' -p 'wasm-encode[r]' -p 'wasm-metadat[a]' -p wast -p wat -p 'wit-parse[r]' -p 'wit-componen[t]'
```

Its `Cargo.lock` has older versions of its own libraries, which other packages use. Cargo does not know which one a plain name means, and a pattern only looks at what is in the repository.

### How we choose them

- **MIT or Apache-2.0**, alone or next to others. Each patch has some lines of the project, and this repository can be used under both.
- **A size that is not here yet.** What an edit costs depends on how much is above it: one package, about ten, or several dozens.
- **What people have:** dependencies with build scripts and procedural macros, and in some project C code.
- **A committed `Cargo.lock`**, with nothing that does not come from crates.io.
- **Nothing to install.** It builds with the stable Rust that [we pin](../rust-toolchain.toml), without a compiler for something else or a library of the system.
- **Tests that pass by themselves:** without the network, without a service that has to run before them, and on [a standard machine of GitHub](https://docs.github.com/en/actions/reference/runners/github-hosted-runners#standard-github-hosted-runners-for-public-repositories), which has 4 cores, 16 GB of memory and 14 GB of disk with Linux, and 3 cores and 7 GB of memory with macOS.
- **A program that shows each edit.** If its answer did not change, an old program could pass for a new one, and that would look like the fastest build of all.
- **Somebody works on it**, so that its code and its dependencies are like those of today.

Why some are not here, as we read it on 24 December 2026:

| Project | Why |
|---|---|
| hickory-dns | Its tests [ask the name servers of Google and Cloudflare](https://github.com/hickory-dns/hickory-dns/blob/e27d42289ee15501cab04fae0222cbf61d99b88f/crates/resolver/src/resolver.rs#L1270-L1282) |
| Zed | [GPL](https://github.com/zed-industries/zed/blob/51241d4560e98778bbf56a645655652b45993e96/crates/zed/Cargo.toml#L7), and 1,844 packages |
| Helix | [MPL-2.0](https://github.com/helix-editor/helix/blob/92ba4c070e79e8c1cfaf609dc3588dac0ef187a6/Cargo.toml#L73) |
| Tokio | Its repository [ignores `Cargo.lock`](https://github.com/tokio-rs/tokio/blob/1aa0232aa3d476e65c2de473a59912fdce2a6b83/.gitignore#L2) |
| Nushell, rust-analyzer | A check of all the edits would take longer than the hour or so that one can wait for it. We estimated that, and did not try. |

## The edits

The first lines of each patch say what it does, which part of the compiler it exercises, and which test notices it:

```
E4 of ripgrep: the public functions that read patterns take the most that they may read, and the program says it.

Exercises: propagation between crates: from grep-cli through grep to the program that calls them.
Noticed by: --test integration misc::pattern_file_with_too_many
```

They are changes that somebody would make in that project, except for the number **4242**. It is there because a cache would answer from the second time on if the edit was always the same. `chispa-bench` puts another number in its place each time, so that every build is one that nobody has made before.

E10, E11 and E12 have no number: a feature, a branch and a version are what they are. E11 is measured on the way back, when everything has been built before. Of E10 and E12, only the first time in each run costs what it costs to somebody who had never made that change. After that Cargo itself may have it.

How many crates Cargo compiles again after each edit, for the program and then for its tests:

| Edit | hexyl | ripgrep | wasm-tools |
|---|---|---|---|
| E1 | 1 and 2 | 1 and 2 | 2 and 6 |
| E2 | 1 and 2 | 1 and 2 | 1 and 2 |
| E3 | 2 and 4 | 3 and 5 | 9 and 35 |
| E4 | 2 and 4 | 3 and 5 | 5 and 19 |
| E5 | 2 and 4 | 1 and 2 | 3 and 17 |
| E6 | 2 and 4 | 4 and 7 | 17 and 47 |
| E7 | 2 and 4 | 3 and 5 | 5 and 19 |
| E8 | 0 and 1 | 1 and 2 | 17 and 47 |
| E9 | 2 and 4 | 1 and 2 | 17 and 47 |
| E10 | 4 and 4 | 2 and 4 | 17 and 47 |
| E11 | 2 and 4 | 3 and 5 | 3 and 17 |
| E12 | 9 and 6 | 14 and 19 | 22 and 81 |

Counted on Linux with Rust 1.100.1, on 24 December 2026 ([hexyl](https://github.com/manurueda/chispa/actions/runs/51636071555), [ripgrep](https://github.com/manurueda/chispa/actions/runs/51639719826), wasm-tools [until E11](https://github.com/manurueda/chispa/actions/runs/51643066306) and [E12](https://github.com/manurueda/chispa/actions/runs/51645509475)). A library, a program and the tests of each count one by one, and so does a build script. Cargo compiles again everything that is above a change, whether it can see it or not. How long that takes is another question.

In hexyl E8 only changes tests, because the program has no macros of its own.

## How we check them

```sh
python3 scripts/workloads.py check ~/workloads
```

[GitHub does this](../.github/workflows/workloads.yml) with Linux when something here changes. For every edit it checks that

- the patch applies to that commit, and every program, example and test compiles with it (not the benches: those of ripgrep need a nightly Rust);
- the test that notices it passes, and that it fails if the program has another number than the test;
- the program shows it: `answer.sh`, next to the patches, says something different without the edit, with it, and with another number;
- the source is as before when the patch has been taken away.

On 24 December 2026 all the tests of each project passed with each edit, once, on Linux, and everything compiled for a Mac with an Apple processor. No Mac has run them yet.

## Add a project

1. Say in the pull request what it has that the others lack. More projects are more to keep up, and take longer to measure.
2. Put it in [`workloads.json`](workloads.json): the full `commit`, the `args` for `cargo test`, and what it needs in `env`.
3. Write the edits, by hand and against that commit. Look for what somebody would really change there, in code that the tests run. A patch in dead code measures nothing.
4. Add `answer.sh`, the file with the licence of the project, a column to the tables above, and the name to [the workflow](../.github/workflows/workloads.yml).
5. Run `fetch` and `check`.

To move a project to a newer commit, do the same from step 2. Results of before and after cannot be compared, and `chispa-bench` puts the commit in every line that it writes.

## Add one of your own, without saying its name

The same works in `private/workloads/`, which Git ignores. Nobody but you sees it, and the script takes both lists for one.

1. **Choose a name that says nothing**, such as `one`. It goes into every result.
2. **Write `private/workloads/workloads.json`** as [ours](workloads.json). `url` can be a directory on your Mac. Then `private/workloads/one/` gets the patches that you want, with the names that they have here, and `answer.sh`.
3. **`fetch`, `check` and `scenario`** do what they do with the others, except that nobody misses an edit that you did not write.
4. **Look at the setups.** `chispa-bench` writes commands and variables into the results as they are. If a command has to name one of your packages, put it in a script next to the scenario, and start that: `["sh", "{here}/build.sh"]`.
5. **Publish ratios**, with their intervals and the number of samples, and the facts of the table above in round figures. Not the file with the samples nor its report: they have your question, your commands, the commit, and how many seconds everything took.

## Licences

The patches have lines of the projects that they change. Each project keeps its licence, which is in its directory as `LICENSE-MIT`, and each patch names the project and the commit. What is not theirs in here has [the licences of Chispa](../CONTRIBUTING.md#licence-of-your-contributions).
