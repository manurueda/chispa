# Identity and keys

*When may a result computed somewhere else be used here?* Everything in Chispa that saves work depends on answering that question correctly. Too strict, and nothing is ever reused. Too loose, and somebody runs code they did not write.

This page describes the rules. For whole compiler invocations, [our shared cache](sharing.md) goes by them, and other caches by most of them. For anything smaller than an invocation we have nothing, and these are the rules we would build on. [What others have tried](back-end.md#below-the-crate).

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
| **Dependencies** | Hash the `.rmeta` or `.rlib` files passed with `--extern`. Their metadata records a hash of whatever *they* were built against, so the direct ones cover the rest. From Cargo 1.103 on, whoever is linked gets both files of each library, and both count. | Code compiled against an interface that no longer exists |
| **Native libraries** | Search paths and link arguments | [A stale linked program](https://github.com/forge-ci/zccache/issues/2212) |
| **Anything a macro or build script reads by itself** | Only if it declares it, or if we watch it happen | [Old database migrations compiled into a new program](https://github.com/intent-hq/intentd/pull/3876) |

The last row is the open problem, and the reason for package WP-103. On Macs with Apple processors our cache watches what macros read, and what the build scripts of downloaded packages do. [Those that it cannot follow](sharing.md#what-build-scripts-do) run in every worktree, and only what they leave there counts. See [untrusted code](untrusted-code.md#watching-what-a-compile-reads).

**The rule for the unknown:** a compiler flag, an environment variable or a kind of input that we do not recognise makes the task unshareable. It never gets ignored. For what a build script gives to Apple's tools there is [one exception](sharing.md#variables-of-a-project): a variable whose name is in none of those that get it.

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

So our cache does it in another way. It uses only the first flag, and writes a dot in the place of the worktree. A panic shows the path that it would show without the cache, but for two kinds of source for which Cargo gives the whole path: what a build script writes, which is in `./target/debug/build`, and what `cargo vendor` leaves in the worktree. A debugger looks for the sources from the directory where it was started, so elsewhere [it has to be told](../supported.md#debuggers). For the other two rows it needs no flag. In a program or a test that goes to another worktree, it writes the names that the objects have there. The path inside a macro's library stays as it was, because nobody reads it.

Two upstream developments matter here. Cargo's `trim-paths` profile option [is stable since 1.101](https://doc.rust-lang.org/cargo/reference/profiles.html#trim-paths) and does the first row officially. And rustc throws away its whole incremental state when the working directory or the remapping flags change, so *incremental* state does not travel between worktrees by itself. There are [three ways around that](sharing.md#the-first-edit-in-a-new-worktree), and one of them is ours.

## Stopping early

If a recomputed result is equal to the old one, nothing that depends on it needs to run. With keys made of content hashes this happens by itself: the dependents' keys do not change, so they are found in the store. Cargo alone [does not do it](https://github.com/rust-lang/cargo/issues/17439).

For the crate you are editing it hardly helps, though, because in practice any edit to a crate changes its metadata, and so every dependent rebuilds. Even a comment does, because the metadata has the checksum of each source file. Since 1.100 [the hash that rustc gives a crate](https://github.com/rust-lang/rust/pull/154724) covers that too, and [somebody has asked](https://github.com/rust-lang/rust/issues/168154) for comments not to count. The real fix is a hash of the crate's *interface* that ignores private bodies. Upstream calls it [*relink, don't rebuild*](https://goals.rust-lang.org/2026/relink-dont-rebuild.html): [the draft is in review](front-end.md#stop-changes-at-the-crates-edge), and it is one of the best places for this project to help (WP-502).

Meanwhile we do something like it from outside, and only for [provisional answers](../decisions.md). `chispa-edge` reads in the source what a crate shows to others, without rustc. If an edit did not change that, the crates above go on seeing the metadata that they had, with the new code, and only the programs are linked again. If it only changed a comment or the unit tests, the library stays as it was. It can be wrong in ways that [the crate lists](../../crates/chispa-edge/src/lib.rs), so what comes out is never used to confirm anything.

**On Linux it stops much less.** There we cannot see what macros do, so nothing stops at the edge of a crate that can get at one. After an edit in `helix-core` that leaves tests failing, 24 of the 40 parts of [helix](https://github.com/helix-editor/helix) were made again, and for the libraries above it the journal gave that reason (seen on GitHub's Linux on 24 December 2026).

Macros are a case of their own, because the compiler runs them. After a comment in a crate of macros:

- **Plain Cargo with our cache** compiles the macros and everything above them. For those that use a macro the whole library counts, and since 1.100 it has the hash of the crate inside, which covers its sources. On a Mac it is another one anyway, because Apple's linker [never makes the same file twice](../rfcs/0000-shared-cache.md#one-name-in-every-worktree).
- **`chispa test`** compiles none of those, also if the comment adds lines. Only the compiler runs macros, and it does not say in which line one fails, so there the lines only count if somebody can hear of them, as with `line!` or an example in the documentation. The macros' own unit tests are a program, and that is compiled again.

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

- How often do popular crates read things nobody declares? Unknown until WP-103. What we have counted is what rustc says itself: [on Linux](../../experiments/0019-shared-work/README.md#what-breaks-the-rest) paths break most, then the sources, and then programs that have their commit inside.
- Does looking at every input on every lookup cost more than it saves on large workspaces? Not on Linux: in [eight large projects](../../experiments/0017-projects-nobody-had-tried/README.md#result) the first worktree took up to 14% more of the processor than with plain Cargo, and the second one 36 to 86% less (*indications*). Our cache goes by the inode, the size and the times of a file that it has seen before, which avoids most of the hashing. On a Mac, where it looks at more, nobody has measured it.
- Our debug information has relative paths. `lldb` and `gdb` find the sources [only from the top of the worktree](../supported.md#debuggers). Which other tools do not, such as profilers?
