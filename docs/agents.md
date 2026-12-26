# With coding agents

What to tell your agent so that it uses Chispa, and two hooks. For several at once, begin with [Several agents on one Mac](several-agents.md). Nobody has watched an agent use them yet, so [tell us](https://github.com/manurueda/chispa/issues/new?template=problem.yml) what yours does with them.

Put this where your agent reads its instructions:

> Run `chispa test -q --json` instead of `cargo test`. It ends with one line of JSON on standard output, and if something fails, standard error has what Cargo and the tests say of it. Read `alarms` first: they are earlier answers that were wrong. If there are `mistakes`, our cache was wrong, and no answer from before counts. Then do what `next` says. A `provisional_pass` is enough to go on working, and not to commit. Before you commit, `chispa wait --json` waits until it is confirmed. When you finish a step and have something else to do, `chispa wait --timeout 0` has it confirmed meanwhile.

Two hooks help, and nothing installs them for you:

- **The guard.** `chispa guard install` puts it before each `git commit` in that repository, in all its worktrees. It lets a commit through when stock Rust has run the tests of exactly what is staged, and they pass. If your agent has asked only about some packages, as with `-p`, [their tests are enough](several-agents.md#the-guard), and nobody has run those of the others. If nobody has asked yet, it asks about all of them then, which can take a while. If you had a `pre-commit` hook, that one runs first, so the guard sees what it changes. `git commit --no-verify` skips it, and then `chispa explain` lists that commit if stock Rust had not confirmed it. [What else gets past it](rfcs/0000-command-line.md#the-guard).
- **Answers before the question.** Have your agent run `chispa ahead` after each edit, in the worktree. When the edits stop for a moment, Chispa repeats the last question that somebody asked there, so the answer is often ready when the agent asks. **This means that your last command runs again by itself after each edit, tests included.** Do not use it if your tests do things that should not happen often. If that command is only about some packages, as with `-p`, nobody has said that their tests are enough for the new edit, so the guard has the others run too. If they are enough, your agent asks again before it commits: the answer is there, and nothing runs. In Claude Code, it goes in `.claude/settings.json`:

```json
{
  "hooks": {
    "PostToolUse": [
      { "matcher": "Edit|Write", "hooks": [{ "type": "command", "command": "chispa ahead" }] }
    ]
  }
}
```
