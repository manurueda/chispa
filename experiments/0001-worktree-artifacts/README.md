# 0001: Which Cargo artifacts can two worktrees of one commit share?

**Label:** measured, on 23 December 2026. It compares bytes, not times, so a busy machine does not affect it.

## Why it matters

Sharing compiled artifacts between Git worktrees only works if the same source, compiled in two directories, gives something both can use. If the directory leaks into the output, a cache never hits for the code people actually edit around.

## Method

[`run.py`](run.py) creates a workspace of six small crates, with one plain registry crate, one registry procedural macro and one registry crate with a build script. It makes a real `git worktree` of the same commit, builds both, and compares every `.rmeta`, `.rlib`, procedural-macro `.dylib` and final binary by SHA-256. As a control, it also rebuilds the first tree from nothing and compares it with itself.

Two of the crates are there to be difficult: `generated` includes a file written by its build script, and `here` embeds `env!("CARGO_MANIFEST_DIR")`.

Run with rustc 1.93.1 and 1.96.0 on `aarch64-apple-darwin`, macOS 27.0, `ld` 27037.1. Both toolchains gave the same result in every row.

## Result: 15 artifacts per build

| Configuration | Same tree, rebuilt | Other worktree |
|---|---:|---:|
| `dev`, Cargo's defaults | 9 identical | 4 identical |
| `dev`, incremental off | 15 | 4 |
| `dev`, incremental off, no debug info | 15 | 5 |
| `release` | 15 | 5 |
| `dev`, worktree root remapped | 9 | 7 |
| `dev`, incremental off, root remapped | 15 | 10 |
| `dev`, incremental off, **path-neutral** | 15 | **12** |
| `release`, **path-neutral** | 15 | **12** |

*Path-neutral* means three flags added by a `RUSTC_WRAPPER`, so Cargo never sees them:

1. `--remap-path-prefix=<worktree>=/workspace`;
2. `-Clink-arg=-Wl,-oso_prefix,<worktree>/`, which strips the worktree from the linker's debug map;
3. for procedural macros, a fixed `-install_name`. Without it `ld` writes the absolute output path into the library, which changes its UUID and its signature.

The three artifacts that still differ are the library and metadata of `here`, which embeds its own directory, and the program that links it. They *should* differ.

File names never differed, so the hash Cargo puts in them does not depend on where the worktree is.

### Cloning a warm target directory into the new worktree

| How | Reused | Rebuilt | Directory reported by the program |
|---|---|---|---|
| Copy-on-write clone | 3 registry crates | All 6 workspace crates, because their files look newer | Correct |
| Same, with source timestamps copied | Everything | Nothing | **Wrong: the other worktree** |
| Same, with `-Zchecksum-freshness` | 3 registry crates and 3 workspace crates | 3 | **Wrong: the other worktree** |

## What we conclude

- Sharing needs path-neutral compilation. Every [shared cache](../../docs/architecture/sharing.md#the-other-tools) does it in its own way, ours too; this shows what they have to solve.
- Hashing outputs as they come would share registry crates and nothing else.
- Three flags are enough on this fixture, and they can be added without changing Cargo.
- A crate that reads `CARGO_MANIFEST_DIR` cannot be shared, and rustc says so: its dep-info file contains `# env-dep:CARGO_MANIFEST_DIR=…`. The key has to include it.
- Copying a target directory between worktrees is not a safe shortcut. In two of three variants it produced a program with the wrong path in it, without any warning.
- Incremental builds cannot be compared by hash. In an extra check on one library, two incremental builds of the same tree produced object files with identical contents and different names.

## What it does not show

- Nothing about time.
- It is a small fixture. Crates with native code, assembly, `cdylib` outputs or unusual build scripts may leak paths in other ways; package WP-007 repeats this on real projects.
- Remapped paths change what a debugger and a panic message print. That trade-off is discussed in [identity and keys](../../docs/architecture/identity-and-keys.md).

## Run it

```console
python3 run.py /path/to/an/empty/folder 1.93.1 1.96.0
```

It needs a Mac, and the network once, to fetch three small crates. It builds the small workspace 30 times per toolchain. Since Rust 1.100 Cargo leaves what it builds [in other folders](../../docs/architecture/sharing.md#with-older-versions-of-rust), and the script does not look there.
