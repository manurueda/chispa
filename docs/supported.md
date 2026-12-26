# What is supported

**Supported** means that we count on knowing how it works. So a wrong answer with it is our mistake, and [this is what we do then](architecture/correctness.md#when-something-is-wrong).

With anything else Chispa does without what depends on that, and `chispa doctor` says so. It is never an error, and we never take for granted that a new version works like the one before. Your answers take longer, and they are as right: the last word is always of the Rust that your project uses.

The compilers of others that can answer first have [a page of their own](engines.md), with the release of each one that we have tried.

## Versions of Rust

| | From | To | Looked at on | What we count on | With any other |
|---|---|---|---|---|---|
| `rustc` | 1.78 | 1.101 | 24 December 2026 | Which options and variables change what it makes, and what Clippy reads | Every worktree [compiles everything](rfcs/0000-shared-cache.md#who-gets-what) |
| `cargo` | 1.100 | 1.101 | 24 December 2026 | Where it leaves what it builds, and when it builds it again | [`quick`](rfcs/0000-engine-interface.md#when-quick-does-without-cargo) starts it for every answer |
| `rustup` | Any | 1.29 | 24 December 2026 | Where it looks for who chose your Rust | [Every command asks it](rfcs/0000-command-line.md#which-rust-is-yours) |

**How we know.** Somebody has compared what we count on with the sources of Rust 1.78, 1.96, 1.100 and 1.101. For every change all our tests run on Linux with the last two, those of the cache also with 1.78, 1.90 and 1.93, and those of the command with projects that have 1.85. On a Mac they run [before each version](releasing.md#what-only-a-mac-can-say), all but those of the referee, with the Rust of `rust-toolchain.toml`. Those of the cache run there also with 1.96, and those for other versions with the stable one of that day. Nobody has tried the ones in between one by one. The date is that of the last look at the sources. Since then, [every week](../.github/workflows/weekly.yml) our tests run on Linux with the Rust of that day: the stable one, the beta and the nightly. [What an older one lacks](architecture/sharing.md#with-older-versions-of-rust) has a table of its own.

**Two faults of Rust itself.** Some versions compile some correct code wrongly when they optimise, and then the last word can be wrong too. `chispa doctor` says so if yours is one of them.

- **Do not use 1.94.0 to 1.96.0.** [Nothing helps there](https://github.com/rust-lang/rust/issues/158206).
- **From 1.99.0 on, leave out one step of LLVM.** The fault is in `opt-level` 2 and 3, and [it is not mended yet](https://github.com/rust-lang/rust/issues/165528), in 1.101.0 either. Until then, put this in `.cargo/config.toml`. We compile Chispa with it, and the cache knows it:

```toml
[build]
rustflags = ["-Cllvm-args=-enable-dfa-jump-thread=false"]
```

## Ways to install Rust

| | Is it supported? | What is different |
|---|---|---|
| [rustup](https://rustup.rs) | Yes | |
| `brew install rustup` | Yes | Its `rustc` and `cargo` are scripts that start rustup, and [we look through them](rfcs/0000-shared-cache.md#which-compiler-it-is). A build script that starts `rustc` runs in every worktree. |
| `brew install rust`, MacPorts, or what a distribution of Linux has | Yes, with [these versions](#versions-of-rust) | The compiler shares its libraries with others, and they can change without it. See below. |
| mise or asdf, with rustup behind them | Yes | [Every command asks](rfcs/0000-command-line.md#which-rust-is-yours) `rustc` and `cargo` who they are, because only mise and asdf know which files they go by |
| Nix | No | The `rustc` of nixpkgs is a script that can add options, so every worktree compiles everything, and `chispa doctor` says so after the first build. The one of [rust-overlay](https://github.com/oxalica/rust-overlay) and [fenix](https://github.com/nix-community/fenix) is the compiler itself, and what it makes is shared. |

**If a library changes and the compiler does not.** Homebrew and most distributions of Linux have one LLVM for everybody, and update it by itself. The shared cache and `chispa test` notice, so what they had from before does not count any more. Cargo does not, so what is in `target` stays there until you delete it, and tests run with it.

There are two more that they notice. On Linux every compiler loads the library of C from the system, also those of rustup. And MacPorts and Arch have the libraries of everybody in the folder where the compiler has its own, so there an update of any of them is like another compiler.

**How we know.** On 24 December 2026 we tried these on Linux: rustup, both ways of Homebrew, the Rust of Ubuntu, mise, nixpkgs and rust-overlay. Of MacPorts, Arch, asdf and fenix we have only read what they install. On a Mac we have only tried rustup. Anything else that puts a program of its own in front of the compiler is like nixpkgs: what it makes is right, and it is not shared.

## Tools that call Cargo

Set the variable `RUSTC_WRAPPER=chispa`, and our cache is there for all of them. Each one gets what it gets without us, and what others have compiled already it does not compile again. Their answers are never provisional: only `chispa test` gives those.

Some want the place that we have, in front of rustc. This is who gets it:

| Tool | How it calls Rust | What it gets from the cache |
|---|---|---|
| `cargo bench` and `package`, or `--target` for an iPhone or for the web | Like `cargo build` | The same as `cargo build`, but no programs for the web |
| `cargo doc` and `fix` | On your crates it runs rustdoc, or [Cargo itself](https://github.com/rust-lang/cargo/blob/3acc79c0c841844675bc53a605922dbfc441e750/src/ops/cargo_fix/mod.rs#L171), and not us | The crates that yours use |
| Clippy | It comes after us, for your crates | Everything, [where macros can be watched](rfcs/0000-shared-cache.md#who-gets-what) |
| [rust-analyzer](#rust-analyzer) | `cargo check`, each time that you save | The same as `cargo check` |
| [nextest](https://github.com/nextest-rs/nextest/blob/8b3952d96a137ae1530ffdd1e8645fcec000475b/cargo-nextest/src/dispatch/core/base.rs#L554) | `cargo test --no-run`, and then it starts each test itself | The same as `cargo test` |
| bacon, cargo-watch, cargo-hack | The commands that you give them | The same as those commands |
| [cargo-mutants](https://github.com/sourcefrog/cargo-mutants/blob/a7a932249b050727a9b38b39ec747474d2e28371/src/cargo.rs#L96) | `cargo test`, in copies of your project | The same as in another worktree |
| [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov/blob/027058d3841b48e040d8a97020bf75aaff149ea1/src/wrapper.rs#L114) | It takes our place and starts us. Your crates get options that measure. | What Cargo downloads. Your crates are compiled every time. |
| [Miri](https://github.com/rust-lang/miri/blob/223eb29a824f82979048fd1e997048079790fa6d/cargo-miri/src/phases.rs#L208) | It takes our place and does not start us. It says so: `WARNING: Ignoring RUSTC_WRAPPER`. | Nothing |
| [cargo-expand](https://github.com/dtolnay/cargo-expand/blob/d877f3802a1c9de512c673c70db6bee0203f3eb3/src/main.rs#L183) | It takes our place and starts us | The crates that yours use |
| [cargo-show-asm](https://github.com/pacak/cargo-show-asm/blob/5c0b140c004b1a90cd839745cedced6549995eea/src/main.rs#L55), [cargo-semver-checks](https://github.com/obi1kenobi/cargo-semver-checks/blob/9ea5da1160c576500f32ada6513c084c39577984/src/data_generation/generate.rs#L552) | `cargo rustc -- --emit asm`, `cargo doc` | The crates that yours use |
| [maturin](https://github.com/PyO3/maturin/blob/4c468c5e461b3d51ca55de8b0ef753373f9487b1/src/compile/mod.rs#L167), [Tauri](https://github.com/tauri-apps/tauri/blob/3da58562fd5bf671610d2d71d169665b44710498/crates/tauri-cli/src/interface/rust/desktop.rs#L53) | `cargo rustc` and `cargo build`, and they take the result from where Cargo says | The same as `cargo build` |
| [`dx` of Dioxus](https://github.com/DioxusLabs/dioxus/blob/6fb42d6b6444db1606b198111ce5cc4eb26fb058/packages/dx/src/build/request.rs#L1671) | It comes after us, for your crates | What Cargo downloads. Only `dx` knows what it does with yours. |
| [cross](https://github.com/cross-rs/cross/blob/17db83221de3a263e30ffadd82f8f87ba80fd25b/src/docker/shared.rs#L928) | Inside a container, without the variable | Nothing |

What we do not understand is compiled as if we were not there, and `chispa cache` says why.

**Use the variable, and not `rustc-wrapper` in `~/.cargo/config.toml`.** cross [takes that folder into its container](https://github.com/cross-rs/cross/blob/17db83221de3a263e30ffadd82f8f87ba80fd25b/src/docker/local.rs#L82), where Cargo would look for a `chispa` that is not there. And cargo-expand only looks at the variable.

**How we know.** We have read the code of each one, at the commits of the links, on 24 December 2026. For every change, [our tests](../crates/chispa-cache/tests/cargo/tools.rs) call Cargo as these tools do. And once a week [a script](../scripts/try_tools.py) runs nextest, cargo-llvm-cov, Miri, rust-analyzer, bacon, cargo-mutants and maturin themselves on Linux, without us and with us, and compares what they say and what they leave. The others have not been run with us, and none of them on a Mac.

### Debuggers

They show your sources if they start at the top of the worktree, also for a program that another worktree has compiled. **Anywhere else they stop at the right line and cannot show it,** because the cache writes [no path of a worktree](architecture/identity-and-keys.md#path-neutral-compilation) into a program. Then say where the sources are:

| Debugger | What to say |
|---|---|
| `lldb` | `settings set target.source-map . /path/to/the/worktree` |
| `gdb` | `directory /path/to/the/worktree`, or start it with `-d /path/to/the/worktree` |
| [CodeLLDB](https://github.com/vadimcn/codelldb/blob/62def434dc22c1d77d4837c4d99cddef7ac3338f/MANUAL.md?plain=1#L71), in VS Code | Nothing, if the folder that you have open is the worktree |

With the sources of another worktree, they show the lines of that one. We have tried `lldb` 21 and `gdb` 17 on Linux, on 25 December 2026. For CodeLLDB we have only read its manual.

### rust-analyzer

It has Cargo check all your crates when it starts, and again each time that you save: [`cargo check --workspace --all-targets`](https://github.com/rust-lang/rust-analyzer/blob/ccf1f4271bd2c72c4e70e963361b5c093e00cbbf/crates/rust-analyzer/src/flycheck.rs#L886). So with every worktree that you open in an editor there is one check more, and our cache gives it what has been checked in the others.

**In one worktree, the editor and your agent wait for each other.** Cargo lets [one at a time](https://github.com/rust-lang/cargo/blob/3acc79c0c841844675bc53a605922dbfc441e750/src/compiler/layout.rs#L262) build in a target directory. rust-analyzer can have one of its own, and then nobody waits. [Its documentation](https://github.com/rust-lang/rust-analyzer/blob/ccf1f4271bd2c72c4e70e963361b5c093e00cbbf/crates/rust-analyzer/src/config.rs#L878) warns that everything is compiled twice. With our cache on a Mac with an Apple processor, it is compiled once. Elsewhere that is so for crates [without macros](rfcs/0000-shared-cache.md#who-gets-what):

```json
{
  "rust-analyzer.cargo.targetDir": true,
  "rust-analyzer.cargo.extraEnv": { "RUSTC_WRAPPER": "chispa" }
}
```

The second line is for an editor that does not start from a terminal, and so may not have your variables. `chispa test` never waits for rust-analyzer, because it builds in a directory of its own. If you have set `build.build-dir`, [that is where Cargo waits](https://github.com/rust-lang/cargo/blob/3acc79c0c841844675bc53a605922dbfc441e750/src/compiler/layout.rs#L262), and this changes nothing.

**An agent does not have to ask rust-analyzer what is wrong.** If it runs `cargo check --workspace --all-targets` too, whoever comes second compiles nothing, and Cargo says all the errors and warnings again.

With Rust older than 1.89, rust-analyzer [takes our place](https://github.com/rust-lang/rust-analyzer/blob/ccf1f4271bd2c72c4e70e963361b5c093e00cbbf/crates/project-model/src/build_dependencies.rs#L558) to compile your macros. Then every worktree compiles them.

## Machines

| | Is it supported? | What is different |
|---|---|---|
| A Mac with an Apple processor | Yes. It is what this is for. Our tests run there [before each version](releasing.md#what-only-a-mac-can-say), on one Mac. | |
| Linux on x86-64 | Our tests run there for every change. Nobody that we know uses it. | We cannot watch what a compiler opens, and we only know [the usual linker](../crates/chispa-cache/src/linker/gnu.rs), so [less is shared](rfcs/0000-shared-cache.md#who-gets-what) |
| A Mac with an Intel processor | No. All our tests ran there once, on 24 December 2026, on machines of GitHub, [with the code of that day](https://github.com/manurueda/chispa/commit/3e6f04728e8c809ec61cb61e101217640f60e152), and 71 of them failed. One had found a wrong result. We have changed what we could since then, and tried it only on Linux: nobody has run anything with Intel again, and we have no such Mac. | Everything takes longer. See below. |
| Windows | No. It does not compile there. | |

**With an Intel processor** you have to build Chispa, because [our releases](releasing.md) are for the other one. With Cargo 1.100 or newer, programs and macros are shared, because there we know the linker. Homebrew keeps its libraries where that one looks by itself, so when you update any of them all that is linked again. And we cannot watch anything, as on Linux, so each worktree makes some things again: your crates that can use a macro, [downloaded packages that can use one and have a build script](rfcs/0000-shared-cache.md#who-gets-what), and whatever a build script leaves. The tests run again in each one too. After an edit every program is linked whole, because [the part that programs share](architecture/image.md#link-less) is only made for Apple processors.

**A Rust for Intel on an Apple processor** has most of these limits too. You have one if `rustc -vV` says `x86_64`, and it may have come with everything else from an older Mac. If you have documentation tests, `chispa test` also leaves every answer to stock Rust, because Cargo [starts the other tests by itself](rfcs/0000-engine-interface.md#when-quick-does-without-cargo). Nobody has tried it, and with the Rust for your processor you need none of this.

**macOS and Xcode** have no numbers here, because nothing in the code goes by them. Our tests run with those of whoever makes a version, and today that is macOS 27. Nobody tries the older ones. [What an answer is about](rfcs/0000-what-a-verdict-is.md#what-a-verdict-is-about) includes the system, the SDK and the linker, so after an update everything is answered again. `chispa doctor` warns if the C compiler or the SDK is not from Apple.

### On a machine that starts empty

The machines of GitHub, and others that compile for a team, are thrown away after each job. Our cache is not for them. We tried it on Linux with [a public project](../experiments/0011-caches-on-github/): with our cache brought back its tests were built in 17.7 to 25.5 s, and in 21.5 to 24.6 with what [rust-cache](https://github.com/Swatinem/rust-cache) keeps, the compiled crates of others (*indications*). A job is always in the same folder there, so Cargo can use what it finds in `target` and does not need us.

Whatever you use there, two things count more than which tool it is:

- **The main branch fills the cache, and the others only read it.** At GitHub [a branch reads its own caches and those of the main one](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching#restrictions-for-accessing-a-cache). If each one writes its own, they [throw each other out](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching#usage-limits-and-eviction-policy) as soon as there are 10 GB.
- **What people download never comes from a cache.** With [`cache-mode: none`](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#cache-mode) in its workflow, GitHub gives it none.

## When we leave an old version

An old version costs us tests, and exceptions in the code. That it is old is no reason to leave it. A reason is that we would have to guess how it works, or that keeping it takes something from everybody else.

1. One version of Chispa says it in its [changelog](../CHANGELOG.md), under *Before you install it*. The next one does it.
2. The first number of the table goes up, here and in [the code](../crates/chispa-cache/src/toolchain.rs), and [our tests](../.github/workflows/tests.yml) run with that one.
3. Whoever still has the old one goes on, without what was shared. Nobody has to change their Rust because of us.

## When there is a new one

That is every six weeks. Until somebody has looked at it, it is one that we do not know, and that somebody can be you. [These are the steps](new-rust.md), and what others have found.
