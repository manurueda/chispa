# 0015: How many edits leave the crates above as they were?

**Label:** counted on 25 December 2026, on a machine of GitHub with Linux. There are no times. It is a count of what [our rules](../../crates/chispa-edge/src/lib.rs) say, and nobody asked rustc about these commits.

## Why it matters

If an edit changes nothing that others see, only its crate has to be compiled. [Upstream](../../docs/architecture/front-end.md#stop-changes-at-the-crates-edge) works on a rustc that knows it, and meanwhile Chispa guesses it for provisional answers. How often that happens says how much there is to gain.

## Method

[`history.rs`](history.rs) goes through the last 400 commits of the main branch of twelve projects. For each library that a commit changes, it reads the sources before and after it and compares the digests of `chispa-edge`. It compiles nothing of the project. To run it, from the root of this repository:

```sh
bash experiments/0015-edits-that-stop-at-the-edge/run.sh FOLDER
```

It clones the projects in the folder. The commit where each one started is in [`counts.txt`](counts.txt).

## Result

Of the 3,678 times that a commit changed the sources of a library and not its `Cargo.toml`, **35% left the crates above as they were**: in 26% the library changed and nobody else did, in 4% only the position of things, and in 4% not even that.

| Project | Libraries changed | Others stay as they were |
|---|---:|---:|
| nushell | 510 | 63% |
| clap | 165 | 61% |
| ripgrep | 170 | 56% |
| helix | 216 | 51% |
| hyper | 126 | 40% |
| rust-analyzer | 601 | 30% |
| cargo | 313 | 26% |
| ruff | 381 | 25% |
| uv | 563 | 21% |
| tokio | 315 | 19% |
| axum | 203 | 19% |
| serde | 115 | 12% |

Another 481 times the `Cargo.toml` changed too, and we did not look at those.

### What macros are made with

After an edit in a library that macros use, everything above the macros can be compiled again [in vain](../../docs/rfcs/0000-shared-cache.md#one-name-in-every-worktree). **That was one of the 3,678.** With what `cargo metadata --no-deps` says at each of those commits, nine of the twelve have macros of their own, and only two of those make them with other libraries of the project: `ruff_macros` uses `ruff_python_trivia`, `ruff_source_file` and `ruff_text_size`, and `uv-macros` uses `uv-version`. [One commit](https://github.com/astral-sh/ruff/commit/a93ee3b8918fc3f2e6844574cf6f0927a916850a) changed the first of these and not the macros.

**Some projects are not like that.** We chose eight that make macros with their own libraries, and there it was 576 of 2,923 ([each one](counts.txt)), most of them in sqlx. After 408 of those, all that is above the macros uses the changed library too, and is compiled anyway. Of the other 168, 163 were in a library that is the code of the macros, so what comes out is seldom the same (**estimated**, nobody has compiled them).

## What it does not show

- **It is the least.** The rules say that others see something whenever they are not sure. With a macro between the items, such as the `cfg_rt! { ... }` of tokio, all that it receives counts.
- **A commit is not an edit.** Whoever works edits many times before a commit, and many of those edits are smaller.
- **It looks only at `src/lib.rs` and what is next to it.** Programs are not here: nobody is above them. A library in another place is not here either. A file that is there and that no module names counts as it is.
- **The conditions are those of a normal build on any system,** not those of each project.
- **It says nothing of time.** A library that nobody uses counts as much as one below everything.
