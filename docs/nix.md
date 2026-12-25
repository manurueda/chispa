# Nix: what it would add, and where it fits

[Nix](https://nixos.org) installs exact versions of tools and builds software from a full description of everything it needs. Many Rust projects offer it. This page answers two questions: what would it give us that Cargo and `rust-toolchain.toml` do not, and does it have a place in this plan?

We read its documentation, its issues and other projects' experience on **23 December 2026**. **We have not installed it.** The answers in *Place by place* are our judgement.

## The answer

**Not in the product, and not in the edit loop.** Nix fixes the tools *around* Rust. The wait after an edit is somewhere else, and there Nix is slower than Cargo. It can be an optional shell for contributors who already use it, if one of them keeps it working.

We do take two things from it: some ideas for [keys and caches](#ideas-worth-taking), and a warning that led to [a first step](#the-first-step-is-not-nix).

## What we use now, and what Nix would add

| | Cargo and `rust-toolchain.toml` | Nix |
|---|---|---|
| Same Rust for everybody | Yes. rustup installs the version in the file. | Yes, [reading the same file](https://github.com/oxalica/rust-overlay) |
| Same versions of the crates | Yes, `Cargo.lock` | Yes, the same `Cargo.lock` |
| Same C compiler, cmake, protoc, OpenSSL | **No.** Whatever is on each Mac. | **Yes. This is what it adds.** |
| Same environment variables | No | Yes, inside its shell |
| Linker and SDK | Apple's, the ones your users have | [Its own linker](https://github.com/pina-rs/pina/pull/451) and an [older SDK](https://github.com/usadamasa/twigpui/pull/324), unless you change it. Xcode ["can't be packaged"](https://github.com/NixOS/nixpkgs/blob/release-26.11/doc/languages-frameworks/ios.section.md). |
| After one edit | rustc reuses what it knows about the crate | The best tools rebuild [the crate from scratch](https://github.com/nix-community/crate2nix); others, the whole workspace |
| New worktree | Everything again, or the [shared cache](architecture/sharing.md) | The tools are shared. `target` is not. |
| To install | No administrator password | [Administrator](https://github.com/NixOS/nix/blob/2.36.1/doc/manual/source/installation/installing-binary.md), a volume at `/nix`, background services and [32 system users](https://github.com/NixOS/nix-installer) |
| To remove | Delete two folders | [Several steps](https://github.com/NixOS/nix/blob/2.36.1/doc/manual/source/installation/uninstall.md) as administrator |

Beyond Apple's command line tools, this project needs nothing outside Rust so far. The one row where Nix wins is about a problem we do not have.

## Why it does not help the wait

Nix builds in units that start from nothing: *"derivations do not allow [any state to be carried over between builds](https://github.com/NixOS/nixpkgs/blob/release-26.11/doc/build-helpers/special/checkpoint-build.section.md)"*. rustc's incremental state is exactly that kind of state. One project measured the same one-line change with three Nix tools, on Linux: [541, 113 and 19 seconds](https://github.com/techninja1008/nix-fetch-indexer/pull/20). We found no such figures for a Mac.

That is why people who use Nix for Rust open its shell and run `cargo` inside. crate2nix, the fastest of those three, says it plainly: ["Local dev unchanged"](https://github.com/nix-community/crate2nix). The wait stays the same.

Sharing between worktrees is a job for the shared cache, also inside Nix. Ours shares nothing there yet with the `rustc` of nixpkgs, which is [a script](supported.md#ways-to-install-rust). One team that runs agents in worktrees with a Nix shell [added kache](https://github.com/myuron/kugutsu/issues/135) to it: on Linux, a second worktree went from about 125 s to between 21 and 31.

## Place by place

| Place | Use it? | Why |
|---|---|---|
| **The product** | No | We promise [no root and no trace](decisions.md). Nix needs an administrator, a service and a volume. |
| **The edit loop** | No | It starts each unit from scratch |
| **The judge**: referee, confirmations, clean builds | No | It would judge with another linker, and results differ. In one project, [every panic ended the whole test program](https://github.com/pina-rs/pina/pull/451) until it went back to Apple's. |
| **The benchmark** | No | The same reason. Inside its Nix shell, one of Blaze's edits took [1,000 ms instead of 12](https://github.com/indexable-inc/blaze/issues/30), because of one variable that the shell sets. |
| **Continuous integration** | No | It would test a setup that our users do not have |
| **Shared cache** | No | [Ours](architecture/sharing.md) needs nothing installed. We take [ideas](#ideas-worth-taking). |
| **Contributors' machines** | Optional | Useful for those who already have it. rustup stays the documented way. |

What others did: [rustc](https://github.com/rust-lang/rust/tree/main/src/tools/nix-dev-shell), [Zed](https://github.com/zed-industries/zed/blob/main/flake.nix), [Wild](https://github.com/wild-linker/wild/blob/main/nix/nix.md) and [kache](https://github.com/kunobi-ninja/kache/blob/main/flake.nix) offer a shell and do not require it. [Typst removed its own](https://github.com/typst/typst/pull/7512) in January 2026, because "you're switching out `cargo` for `nix`" and it "requires frequent attention". [Blaze removed its own](https://github.com/indexable-inc/blaze/pull/4940) the day we wrote this.

## Ideas worth taking

Nix has thought for twenty years about when a result can be reused. These are rules for our [keys](architecture/identity-and-keys.md) and for judging caches:

1. **Everything counts as an input:** the linker, the SDK, the oldest macOS supported and the environment too.
2. **Stop when the output is the same.** If rebuilding something gives identical bytes, what depends on it does not need rebuilding.
3. **What is in use is not deleted.** Each worktree holds on to what it needs, and cleaning respects that.
4. **Check by building again and comparing.** It is what our referee does.
5. **Sign what comes from another machine,** and never modify a signed program.

## The first step is not Nix

Some people will run Chispa inside a Nix shell anyway, and they would get verdicts about a different linker without knowing. So, before anything else:

- every measurement and every verdict records the linker and its version, the SDK and the oldest macOS it builds for ([WP-003](../DELEGATION.md#wp-003-benchmark-harness), [WP-203](../DELEGATION.md#wp-203-snapshots-and-shadow-copies)). *Today measurements do. A verdict only counts where all of that is the same, but it does not say what it was;*
- `chispa doctor` says so when the linker or the SDK are not Apple's ([WP-204](../DELEGATION.md#wp-204-the-chispa-command)). *It does.*

It is useful with or without Nix, and undoing it is reverting one change.

## If somebody wants the shell

It is welcome under these rules: rustup stays the documented way; the shell brings tools and leaves the linker and the SDK alone; nothing in CI depends on it; and the person who adds it keeps it working. If it stays broken for a month, we remove it. To undo it, delete `flake.nix` and `flake.lock`.

If one day this project does need cmake or something like it, we would try [mise](https://mise.jdx.dev/dev-tools/mise-lock.html) first: exact versions with checksums, and no administrator.

## What would change our mind

- Nix without an administrator, working on a Mac with the files you are editing. [One attempt](https://github.com/jdx/jdix) is a week old.
- [Reusing results by content](https://github.com/NixOS/nix/issues/6065) working on Apple silicon, with public timings that beat Cargo's incremental builds.
- Contributors who fail again and again because of a different version of some tool.
