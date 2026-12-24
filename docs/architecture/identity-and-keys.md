# Identity and keys

*When may a result computed somewhere else be used here?* Everything in Chispa that saves work depends on answering that question correctly. Too strict, and nothing is ever reused. Too loose, and somebody runs code they did not write.

This page describes the rules. For whole compiler invocations, [our shared cache](sharing.md) goes by them, and other caches by most of them. For anything smaller than an invocation, nobody has done it for Rust yet, and these are the rules we would build on.

## Identity is not equality

| | Question it answers | Example |
|---|---|---|
| **Identity** | Is this the same *thing* as before? | "the function `parse` in crate `config`" |
| **Fingerprint** | Has its *content* changed? | a hash of its body, its types and the flags |

Identity has to survive edits, or we cannot say what a new version replaces. The fingerprint has to change with every edit that matters, or we serve a stale result. Mixing the two is a classic mistake: a line number is a poor identity, and a file name is a poor fingerprint.

## What a compile depends on

| Input | How we find out | What goes wrong if we miss it |
|---|---|---|
| **Toolchain**: compiler, its libraries, back end, linker, SDK | Hash the contents once, remember by path, size, inode and time | Results from last week's nightly are served after an update. [It has happened.](https://github.com/kunobi-ninja/kache/issues/1406) |
| **Arguments** | The command line, in order, with paths normalised | An option we do not know changes the output silently |
| **Source files** | rustc's dep-info, *after* the compile | A changed file goes unnoticed |
| **Variables** read with `env!` | `# env-dep:` lines in the dep-info | The program contains another worktree's directory |
| **Dependencies** | Hash the `.rmeta` or `.rlib` files passed with `--extern`. Their metadata records a hash of whatever *they* were built against, so the direct ones cover the rest. | Code compiled against an interface that no longer exists |
| **Native libraries** | Search paths and link arguments | [A stale linked program](https://github.com/forge-ci/zccache/issues/2212) |
| **Anything a macro or build script reads by itself** | Only if it declares it, or if we watch it happen | [Old database migrations compiled into a new program](https://github.com/intent-hq/intentd/pull/3876) |

The last row is the open problem, and the reason for package WP-103. On Macs with Apple processors our cache watches what macros read, and what the build scripts of downloaded packages do. [Those that it cannot follow](sharing.md#what-build-scripts-do) run in every worktree, and only what they leave there counts. See [untrusted code](untrusted-code.md#watching-what-a-compile-reads).

**The rule for the unknown:** a compiler flag, an environment variable or a kind of input that we do not recognise makes the task unshareable. It never gets ignored.

## Two steps, because inputs are known late

rustc can only say which files it read once it has finished. So the lookup has two steps, the same idea as [ccache's direct mode](https://ccache.dev/manual/latest.html):

```mermaid
flowchart LR
  A["Request:<br/>toolchain, arguments,<br/>dependencies"] --> B["Lookup key"]
  B --> C{"Any records<br/>under this key?"}
  C -- no --> R["Compile"]
  C -- yes --> D["Hash the inputs<br/>each record lists"]
  D --> E{"All equal?"}
  E -- yes --> F["Reuse its outputs"]
  E -- no --> R
  R --> G["Read the dep-info,<br/>store a new record"]
```

A record looks like this. It is an illustration, not a format:

```toml
key_schema = 3
toolchain  = "sha256:9f…"           # contents, not a version string
arguments  = ["--crate-name", "leaf", "--edition=2021", "…"]

[[input]]
path  = "leaf/src/lib.rs"           # relative to the worktree
hash  = "blake3:41…"

[[absent]]                          # looked for and not found
path  = "leaf/src/parser/mod.rs"

[[variable]]
name  = "CARGO_PKG_VERSION"
value = "keyed-hash:c2…"            # never the value itself

[[output]]
name  = "libleaf.rmeta"
hash  = "blake3:77…"

[cost]
cpu_seconds    = 0.0                # used to decide what is worth keeping
peak_footprint = 0
```

Three details that are easy to get wrong:

- **Absent files are inputs too.** If the compiler looked for `parser/mod.rs`, did not find it and used `parser.rs`, then creating the first one must invalidate the result. A list of files *read* never shows this.
- **Hash what the compiler saw.** If a file changes during the compile, the hash we take afterwards belongs to a different version. Compare size, time and inode before and after, and do not store the result if they moved.
- **Variables are secrets until proven otherwise.** Store their names and a hash made with a key that is private to the store, so that nobody can guess a token by trying values.

## Path-neutral compilation

Two worktrees have different directories, and compilers like writing directories into their output. In [experiment 0001](../../experiments/0001-worktree-artifacts/README.md), only 4 of 15 artifacts matched between two worktrees of the same commit. Three flags raised it to 12, and the other three were right to differ:

| Leak | Fix |
|---|---|
| Source paths in metadata, panics and debug information | `--remap-path-prefix=<worktree>=/workspace` |
| Object file paths in the linker's debug map | `-oso_prefix <worktree>/` |
| Output path inside a procedural macro's library | A fixed `-install_name` |

It has a price: panics and debuggers now show `/workspace/leaf/src/lib.rs`. A terminal cannot open that, and `lldb` needs `settings set target.source-map /workspace <worktree>`. People would rightly turn that off.

So our cache does it in another way. It uses only the first flag, and writes a dot in the place of the worktree. A panic shows the path that it would show without the cache, and a debugger looks for the sources from the directory where it was started. For the other two rows it needs no flag. In a program or a test that goes to another worktree, it writes the names that the objects have there. The path inside a macro's library stays as it was, because nobody reads it.

Two upstream developments matter here. Cargo's `trim-paths` profile option [becomes stable in 1.101](https://doc.rust-lang.org/nightly/cargo/reference/profiles.html#trim-paths) and does the first row officially. And rustc throws away its whole incremental state when the working directory or the remapping flags change, so *incremental* state does not travel between worktrees by itself. There are [three ways around that](sharing.md#the-first-edit-in-a-new-worktree), and one of them is ours.

## Stopping early

If a recomputed result is equal to the old one, nothing that depends on it needs to run. With keys made of content hashes this happens by itself: the dependents' keys do not change, so they are found in the store. Cargo alone [does not do it](https://github.com/rust-lang/cargo/issues/17439).

For the crate you are editing it hardly helps, though, because in practice any edit to a crate changes its metadata, and so every dependent rebuilds. The real fix is a hash of the crate's *interface* that ignores private bodies. Upstream calls it [*relink, don't rebuild*](https://goals.rust-lang.org/2026/relink-dont-rebuild.html): there is a draft, it is waiting for funding, and it is one of the best places for this project to help (WP-502).

Meanwhile we do something like it from outside, and only for [provisional answers](../decisions.md). `chispa-edge` reads in the source what a crate shows to others, without rustc. If an edit did not change that, the crates above go on seeing the metadata that they had, with the new code, and only the programs are linked again. If it only changed a comment or the unit tests, the library stays as it was. It can be wrong in ways that [the crate lists](../../crates/chispa-edge/src/lib.rs), so what comes out is never used to confirm anything.

## Below the crate

Phases 3 to 5 need identity and fingerprints for things smaller than a compiler invocation.

| Unit | Identity | Fingerprint covers |
|---|---|---|
| Item (function, type, trait) | Its path in the crate, plus a counter for duplicates | Its tokens after expansion, without positions |
| Query result | Query name plus the identity of its argument | The result itself |
| Function body for code generation | The item | MIR, layouts and calling conventions it relies on, constants, flags |
| Generic instance | The item plus its concrete types | The same, for those types |
| Fragment of machine code | The instance plus the back end and its version | Its bytes and relocations |

Two rules follow:

1. **Positions live apart from content.** Adding a comment at the top of a file moves every line below it. If line numbers are part of a function's fingerprint, that comment recompiles the file. They belong in a separate table that is cheap to rewrite.
2. **What a function assumes about others is part of its fingerprint.** If it inlined a callee, or relies on the size of a struct, a change over there is a change here.

## Changing the rules

Every key starts with a schema version. Adding an input to the key raises it, and older records simply stop being found. Nothing is migrated: a cache can always be rebuilt, and a migration bug would poison it.

Any change to what a key contains needs an [RFC](../rfcs/README.md), including changes that only add things.

## Open questions

- How often do popular crates read things nobody declares? Unknown until WP-007 and WP-103.
- Does looking at every input on every lookup cost more than it saves on large workspaces? Our cache goes by the inode, the size and the times of a file that it has seen before, which avoids most of the hashing. Nobody has measured it on a large one.
- Our debug information has relative paths. Which tools do not find the sources because of that?
