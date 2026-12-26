# Record a session

How to write down the rhythm of a day of work: what was asked, whether anything had been edited, how it ended and how long it took. No names, no paths and no code. It is off unless you turn it on, and nothing sends it anywhere.

**What it is for.** Chispa has to choose [when stock Rust confirms](architecture/verdicts.md#when-to-confirm) an answer. Too soon is wasted work, and too late you have built on something wrong. Its numbers come from a [simulation](../crates/chispa-verdict/src/policy.rs) with invented sessions, so they are guesses. A few real ones are what is missing.

## Turn it on and off

In the terminal where you or your agents work:

```sh
export CHISPA_RECORD=~/session.jsonl
```

From then on `chispa test`, `check`, `clippy`, `build`, `wait` and `guard` add a line to that file, and so does whoever confirms behind them. The first of them says so. It is the same for everything that you start from that terminal, agents too. Several terminals can use the same file: each worktree gets a number.

This stops it, and so does closing the terminal:

```sh
unset CHISPA_RECORD
```

`chispa doctor` says whether this terminal records, and where.

- The name has to be a whole path, outside of the worktree.
- With another file, another recording begins, with other numbers. To begin the same one again, delete the file.
- It only writes in a file that it has begun. If yours has something else, it stays as it is and the command says so.
- After `unset`, whoever was confirming behind still adds a line when it ends.
- If something of this fails, there is a line that says why. The answer is the same, and so is the exit code.
- It takes a few milliseconds of each question. On 24 December 2026, on GitHub's Linux with a small project (hexyl) and a debug build of ours, a question whose answer was known already took 14.3 ms with it and 11.2 ms without (*an indication*, medians of 20). Then it also read what each edit had changed, which it no longer does. Nobody has measured it on a Mac.

## What is in it

A first line with the version, and then one for each thing that happened. This one is invented:

```json
{"trace":2}
{"at":0.0,"client":0,"command":"test","source":0,"result":"passed","provisional":true,"seconds":4.2,"cpu":9.1}
{"at":31.5,"client":0,"command":"test","source":1,"result":"passed","provisional":true,"seconds":0.62,"cpu":0.9}
{"at":52.3,"client":0,"command":"confirm","source":1,"result":"passed","seconds":8.4,"cpu":30.2}
{"at":64.0,"client":0,"command":"wait","source":1,"result":"passed","seconds":0.05,"cpu":0.0}
```

| Field | What it says |
|---|---|
| `at` | When it began, in seconds since the first line. Not the date, nor the hour. |
| `client` | Which worktree. The first one that asked something is 0. |
| `command` | `test`, `check`, `clippy` or `build`: somebody asked. `wait`: somebody waited for stock Rust, also before a commit. `step`: `chispa wait --timeout 0`. `confirm`: stock Rust confirmed what was waiting, whether somebody was looking or not. |
| `source` | Which source it was about. The first one is 0, and an edit makes another one, unless there has been one like that before. If somebody stopped the question, it is not there. |
| `risky` | What has changed since stock Rust had the last word is where fast engines are [most often wrong](architecture/verdicts.md#when-to-confirm). Only an answer that is `provisional` says it. |
| `result` | `passed`, `failed`, or `superseded` if somebody stopped it or the source had changed |
| `provisional` | Stock Rust had not confirmed the answer yet |
| `seconds`, `cpu` | How long it took, and the processor time of all that it started. If a `wait` does the confirming, that is in both lines. |

What is not there is no, nothing or zero. [The format](../crates/chispa-trace/src/lib.rs) refuses any other field and any other word, so a name has no place to go. [A test](../crates/chispa/tests/recording.rs) works for a while with one word in paths, code, branches and commits, and looks for it in the recording.

**Why a number, and not the name of the source.** A name comes from what the files say. In a public project, whoever has it could look for the commit.

## Before you give it to somebody

Read it. There is a line for each question, and all of them are short.

It has no names, and it still says something about whoever made it: how fast you work, how long you stop, how many worktrees you have at once and how often your tests fail. If you say whose it is, or of which project, everybody knows that too. In a public project, somebody with patience could find the commits that fit. If you want us to have it, attach it to [an issue](https://github.com/manurueda/chispa/issues).

**What it needs to go on stays with you.** To know that a worktree is number 3, there is a folder in `recordings`, next to [the verdicts](rfcs/0000-command-line.md#where-it-keeps-things). It has a hash for each worktree and for each source. Only you can open it, nobody else needs it, and it goes away 30 days after the last line. You can delete it before: then that recording has ended.

## What it does not know

- **What plain `cargo` does,** also when Chispa steps aside and becomes plain Cargo. For the shared cache there is [`chispa cache`](slow-builds.md).
- **When you made each edit,** and how many there were between two questions. Those count as one.
- **What each edit changed.** The rules only need to know that there was one. How often others can go on without compiling after an edit, [we have counted in real commits](../experiments/0015-edits-that-stop-at-the-edge/README.md).
- How much was asked: one crate or the whole workspace.
- That two agents work in the same worktree. They are one client.
- What [`chispa ahead`](rfcs/0000-command-line.md#answers-before-the-question) builds before somebody asks.
- What was killed at once, and what confirms behind if it had started before you turned this on.
- That an answer was wrong. One can guess it: a `test` that passed, and a `confirm` of the same source that failed.

## What you can do with it

- [Clients that build and think](benchmark-protocol.md#several-clients-at-once) can wait as long as people do in it: it is the `trace` of a scenario of `chispa-bench`.
- The simulation of the policy takes it in the place of the invented ones, and says what each degree of trust would have cost: `CHISPA_TRACE=~/session.jsonl cargo test -p chispa-verdict recorded -- --nocapture`

## Why it is not the format of Ohm

Ohm [replays recorded sessions](https://github.com/astral-experiments/ohm/tree/d2b25302af10a66c0edc8bac3bfaf6282693db18/scripts/session_replays) in its benchmark. We read three of them on 24 December 2026, to use the same format if it fits (**code**). They are recipes to do the same work again: which commit of which repository, a patch for each edit, and [the whole command line](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/scripts/replay_sessions.py#L377-L439) of each question. All that we may not write down is there. And what we need is not: when each thing happened. [One step comes right after another](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/scripts/replay_sessions.py#L1275-L1302), there is one client, and nobody stops anything.

They do say how often somebody asks: those three have 3 edits each, and 14, 11 and 9 commands. And because they are of public projects, they could be [a workload](../DELEGATION.md#wp-002-workloads-and-edits-pinned) for our own benchmark.
