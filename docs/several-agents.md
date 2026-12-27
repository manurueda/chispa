# Several agents on one Mac

From nothing to several coding agents at work on one project, each in its own Git worktree, without compiling the same thing in each. Each step can stand alone, so stop where you have enough. If you have one agent and one worktree, [the lines for it](agents.md) are all that you need.

A job has typed every box of this page on Linux, one after another, on 25 December 2026, in a workspace with three tiny crates. It has also tried each row of the guard's table, but not `chispa clean --yes`, `chispa review`, the limits or an editor. Nobody has done that on a Mac yet, or watched a day of work with it. If a step does not work for you, [tell us](https://github.com/manurueda/chispa/issues/new?template=problem.yml).

## 1. Install it

[As the README says](../README.md#try-it). Then, in your project:

```sh
chispa doctor
```

It changes nothing. Mend what it calls a problem before you go on. The project has to be in a Git repository, and Git has to ignore its `target`.

## 2. One cache for every Cargo

`chispa test` uses [the shared cache](architecture/sharing.md#how-ours-works) by itself. Plain `cargo`, your editor and [other tools](supported.md#tools-that-call-cargo) use it if this variable is there:

```sh
echo 'export RUSTC_WRAPPER="${RUSTC_WRAPPER-chispa}"' >> ~/.zshenv
```

- **In `.zshenv` and not in `.zshrc`,** because zsh reads the second one only for a terminal where somebody types. An agent often starts its commands in another way. With another shell, look for the file that it always reads.
- **An agent that was already running does not have it.** Start it again, and have it run `chispa doctor`. That has to say `The shared cache of Chispa is on for every Cargo.`
- **If another program starts your agents,** it may give them only some variables, and not this one. Then say it in a file: `rustc-wrapper = "/the/path/to/chispa"` under `[build]`, in a `.cargo/config.toml` above all the worktrees. If that program sets `CI`, put `incremental = true` there too, or Cargo [compiles nothing incrementally](tuned-stock.md#what-gave-us-nothing).
- **For one command without the cache,** type `RUSTC_WRAPPER= cargo build`. The line above leaves that as it is, also in the scripts that it starts.
- **What was in a target directory before the cache came** [is not shared](architecture/sharing.md#what-ours-does-not-share), nor what is compiled on top of it. One `cargo clean` in each worktree that you had puts that right.
- **If your agent works in a sandbox,** it has to let Chispa write in [its two directories](architecture/README.md#where-things-live). If it does not, `chispa test` says so and is plain Cargo.

## 3. A worktree for each agent

```sh
git worktree add -b parser ../parser
cd ../parser
chispa test
```

**Leave the target directory of each one where Cargo puts it,** in the worktree. Do not set `CARGO_TARGET_DIR` for all of them, and do not copy a `target` that is warm. [Both go wrong](architecture/sharing.md#sharing-a-target-directory-is-not-the-way): one worktree can run the code of another. The cache is what makes the first build of a new one short, and [the first edit there](architecture/sharing.md#the-first-edit-in-a-new-worktree) can still take longer than you expect.

- **Git does not bring what it ignores,** such as a `.env`. If your tests need it, copy it before the first question.
- **Tests of two worktrees can still meet.** Each worktree has [a temporary directory of its own](rfcs/0000-command-line.md#what-tests-share). A network port, a database or a file somewhere else is the same for all. Have the tests take a free port, or give each worktree another one in a variable.
- **Two agents in one worktree** wait for each other, and each edit of one makes the answers of the other old.
- **For a branch that is not yours,** type [`chispa review`](architecture/untrusted-code.md#worktrees-under-review) there before anything else.

## 4. What each agent has to know

Put [the lines for your agent](agents.md) where it reads its instructions. Add this one to them:

> Ask the last time without choosing tests: `chispa test` at the top of the worktree. An answer about some of them is not enough for a commit.

### The guard

```sh
chispa guard install
```

Once for each repository, and it is there in all its worktrees. It lets a commit through when stock Rust has run [every test of the packages](rfcs/0000-what-a-verdict-is.md#what-a-commit-may-rely-on) that somebody asked about, with exactly the files that are staged.

| What somebody asked | Is it enough for a commit? |
|---|---|
| `chispa test`, `chispa test --workspace` | Yes |
| `chispa test -p leaf` | Yes, and then nobody has run the tests of the others |
| That, and then an edit that only [the `ahead` hook](agents.md) has tried | No, until the agent asks again. The answer is there. |
| `chispa test parser`, or with `--lib`, `--test`, `--all-targets` or `-- --skip` | No. It leaves some out. |
| `chispa check`, `clippy` or `build` | No |
| Nothing | No |

After a *no* the guard does not refuse. It asks stock Rust for `--workspace` there and then, and the agent waits for that. If its commands have a time limit, have it type `chispa wait` before the commit.

- **All that is changed has to be staged,** new files too. What is tested is what is on the disk. If something is left out, that is another source and the guard asks again.
- **If Git leaves files out of a worktree,** as with `git sparse-checkout`, nothing that an agent asks there is enough. A commit has those files too, so the guard asks stock Rust about all of them before each one.
- **If there is no `Cargo.toml` at the top of the repository,** the guard refuses until somebody has typed `chispa test` where the project is, with exactly what is staged.
- **`git commit --no-verify` goes past it.** `chispa explain` lists those commits, so look there now and then. [More about it](rfcs/0000-command-line.md#the-guard).

### Answers before the question

With several agents, think twice about [the `ahead` hook](agents.md). After each edit it repeats the last question of that worktree, and [test programs take no turns](architecture/sharing.md#why-tests-do-not-ask). Nobody has measured it with several at once. Begin without it.

## 5. Whose turn it is

You have nothing to set. Every compiler that goes through Chispa [asks for its turn](architecture/sharing.md#threads), whatever its worktree, and what confirms behind goes last. Without the variable of step 2, those of plain `cargo` do not ask.

What is not Rust does not ask either. Put this before anything heavy that an agent starts, such as a simulator, a container or a build in another language:

```sh
chispa reserve -- make assets
```

Two of those run at once, each one with half of the cores. The next one waits, and says for whom. It also waits for the memory that this command took the last time, and it ends as the command does. Tell your agents which commands need it.

- It is not for `cargo` or `chispa`, which ask by themselves.
- It is not for what never ends, such as a watcher or a server. That would keep its half for as long as it runs.
- Some programs count the cores by themselves. Tell them how many they have, here on a Mac with 16: `node --test --test-concurrency=8`, `pytest -n 8`, `GOMAXPROCS=8 go build`, `docker run --cpus 8`.

## 6. The disk

```sh
chispa cache
chispa clean
```

The first one says how much there is and what it was good for. The second one lists the target directories that nobody has used for a week, or whose worktree is gone. It deletes nothing until you type `chispa clean --yes`.

- **What is ours has [two limits](rfcs/0000-command-line.md#how-much-room-it-takes),** one for the cache and one for what we build. `CHISPA_CACHE_LIMIT` and `CHISPA_BUILDS_LIMIT` change them. Put them next to the variable of step 2, so that all your agents have the same.
- **What Cargo leaves has none.** With several worktrees it is the largest part, and Chispa [never deletes it by itself](rfcs/0000-command-line.md#what-cargo-leaves).
- **When an agent has finished,** take its worktree away. Its `target` goes with it, and what we keep about it goes [by itself](architecture/README.md#what-goes-away-by-itself):

```sh
git worktree remove ../parser
```

## 7. An editor next to them

In a worktree where an agent works, rust-analyzer and its `cargo` wait for each other. [Two lines in its settings](supported.md#rust-analyzer) prevent it. `chispa test` never waits for it.

## 8. When something looks wrong

| What you see | What to do |
|---|---|
| `CONTRADICTED`, or `alarms` in the JSON | An answer from before was wrong. Read what stock Rust says, and mend that first. The engine is not asked again in that repository until you say so. |
| `THE CACHE WAS WRONG`, or `mistakes` in the JSON | [Nothing from before counts](rfcs/0000-command-line.md#if-the-cache-was-wrong), and that package is not shared any more. Send us the report. |
| You do not believe an answer | `cargo clean`, and then `CHISPA_CACHE=off cargo test` with the same options. Without the first one, Cargo uses what the cache has already put in the target directory. If it says something else, [tell us](https://github.com/manurueda/chispa/issues/new?template=problem.yml): that matters more to us than anything. |
| A debugger stops at a line and does not show it | Start it at the top of the worktree, or [say where that is](supported.md#debuggers) |
| An agent says that nobody has asked, and it has | It asked with other variables or another compiler. `chispa status` [names what is not the same](rfcs/0000-command-line.md#what-it-prints). |
| Tests ran that you did not expect, or Cargo had to build | `chispa explain` |
| It stays provisional | `chispa explain` says when stock Rust goes, or why it could not. `chispa wait` does it now. |
| Everything is compiled in each worktree | `chispa doctor`, and then `chispa cache`, which says why |
| It is slow | [A build that takes too long](slow-builds.md) |
| Plain Cargo runs | The first line says why. [These are the reasons](rfcs/0000-command-line.md#when-it-steps-aside). |

`chispa cache clear` empties the cache and is always safe. It is seldom the answer: everything new is compiled again, what is in a target directory stays there, and what was wrong may come back.

## 9. Take it out

[As the README says](../README.md#removing-it). Take the variables out of `~/.zshenv` **before** the program goes: with `RUSTC_WRAPPER=chispa` and without `chispa`, every Cargo stops.
