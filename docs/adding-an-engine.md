# Adding an engine

An engine is anything that can say whether some Rust works. If yours is a program, Chispa can use it without changing Chispa: put an executable called `chispa-engine-NAME` in your `PATH`, and ask with `chispa test --engine NAME`.

Its answers are always *provisional*. Only stock Rust [confirms](architecture/verdicts.md#rules), so a new engine can be useful from the first day without being trusted.

## What it is asked

```text
chispa-engine-NAME describe
chispa-engine-NAME test --root DIR [--target-dir DIR] [--again] -- ARGS
```

`check`, `clippy` and `build` work like `test`. It starts in the directory where the person is, which is inside `--root`, the Git worktree. `ARGS` are for Cargo, as the person typed them. Build in `--target-dir`, which is a directory only for your engine in that worktree. Without it, build where the project says. With `--again`, run every test, also those whose result you know.

If others are at work on the same machine, `CARGO_BUILD_JOBS` and `RUST_TEST_THREADS` say how many things to do at once. Cargo and Rust's test programs already go by them, so if you start those there is nothing to do.

## What it answers

One line of JSON for each thing, on standard output. What people should read goes to standard error.

| Line | When |
|---|---|
| `{"describe": {"engine": "example", "version": "1.2.0", "checks_borrows": true, "runs_tests": true, "targets": ["aarch64-apple-darwin"]}}` | First, always. `describe` prints only this, and has 10 seconds for it. `engine` is the NAME of the program: with another one, nobody could ask it again. |
| `{"error": {"code": "E0308", "at": "crates/parser/src/lib.rs:40", "message": "mismatched types"}}` | The program does not compile. `at` is relative to `--root`. |
| `{"test": {"program": "crates/parser/src/lib.rs", "name": "tests::empty", "result": "passed", "cached": false}}` | Each test. `result` can also be `failed` or `ignored`. `program` is the source file of the test program, or `doc-tests NAME`. Without a `name`, it is about the whole program. `cached` says that it did not run now. |
| `{"unanswered": {"reason": "inline assembly", "at": "crates/simd/src/lib.rs:40"}}` | It cannot tell. |
| `{"done": {"result": "passed", "tests": 214, "cpu_seconds": 1.5, "exit_code": 0}}` | Last, always. `tests` is how many it has named. `exit_code` is what Cargo would end with, if you know. `warnings`, which may be missing, is how many things the compiler warned about. So may `note`, a sentence without a full stop for `chispa explain`, if this one took more work than others. |

The whole answer becomes *cannot tell* if any line says `unanswered`, is not understood or comes after `done`, if `done` is missing or contradicts the rest, and if a signal ends the program. When in doubt, say `unanswered`: it costs a wait, and a wrong answer costs trust.

## The rules

`chispa engines try NAME` puts an engine through all of them, each on a small project of its own. The list is in [`kit.rs`](../crates/chispa-engine/src/kit.rs). The ones that are easiest to break:

- **It can be stopped at any moment.** Chispa kills its whole process group, so do not start anything in another group.
- **It never changes the source**, and that includes `Cargo.lock`.
- **It builds where it is told.** In the directory of the project it could take for its own what stock Rust has built, or leave there something that stock Rust takes for its own.
- **It does not blame the program for what it lacks.** What your engine cannot compile yet, or what its version of Rust does not know, is `unanswered` and not an `error`. [How ours do it](engines.md#which-rust-answers).
- **It names tests as Cargo does.** Two programs can have a test with the same name, so the program is part of it.
- **It answers about the files that are on disk now**, not about the ones it saw before.
- **Its tests get the `TMPDIR` that it gets.** Each worktree has its own, so that the tests of two at once do not take their files from each other. The directory is there already.

## A small one

It knows when a check passes, and leaves everything else to others. It keeps every rule:

```sh
#!/bin/sh
echo '{"describe":{"engine":"example","version":"1","checks_borrows":true,"runs_tests":false,"targets":[]}}'
action=$1 && shift
[ "$action" = describe ] && exit
while [ "$1" != -- ]; do
    [ "$1" = --target-dir ] && export CARGO_TARGET_DIR="$2"
    shift
done
shift
if [ "$action" = check ] && cargo check "$@" >&2; then
    echo '{"done":{"result":"passed","tests":0,"cpu_seconds":0}}'
else
    echo '{"unanswered":{"reason":"this example only knows when a check passes"}}'
fi
```

An engine that behaves like Cargo, with its options and its output, does not need a program: it is [a few lines](../crates/chispa-engine/src/cargo/mod.rs) inside Chispa, like [Ohm, Forge and Cranelift](engines.md).
