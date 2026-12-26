# What a rustc keeps, and for how long

rustc is born and dies with each crate. Whoever wants to keep something between two compiles has to know what there is, who owns it and what points to it. This page is that list.

It comes from reading the code of [Rust 1.101.0](https://github.com/rust-lang/rust/tree/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25) on 24 December 2026. We ran nothing, and nobody of the compiler team has looked at it.

What it says:

- **Two compiles in one process work,** if they ask for the same. rustc [has a test](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/tests/ui-fulldeps/run-compiler-twice.rs) that compiles one program twice. With other options, the second would get [several things of the first](#for-the-whole-process).
- **What a compile finds out goes with it,** because [all of it points to the rest](#for-one-compile) by address.
- **On macOS, a process that has read the metadata [cannot be copied safely](#can-a-process-be-copied).**
- **A compile that somebody stops [leaves nothing wrong](#stopping-halfway).**

So what can live longer than a compile is what rustc writes to files. [Upstream is working on that](front-end.md#load-and-save-less), and files are also what several worktrees can share.

## From the beginning to the end

1. [`main`](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_driver_impl/src/lib.rs#L1680) takes charge of the log, of crashes and of Ctrl-C, for the whole process.
2. [`run_compiler`](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_interface/src/interface.rs#L379) starts [one thread or several](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_interface/src/util.rs#L234), with new tables for names and positions. It loads the code generator and makes the *session*: options, target, sources, messages.
3. It reads the source.
4. [`create_and_enter_global_ctxt`](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_interface/src/passes.rs#L936) opens what the last compile left on disk, and makes two empty arenas. On top of them goes the `GlobalCtxt`, with every type and every result. The rest of the front end runs inside.
5. At its end that function [saves the state](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_middle/src/ty/context.rs#L1678). Then the arenas go, and everything that points into them.
6. A [`Linker`](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_interface/src/queries.rs#L18) is what is left: the code that is still being generated, and what has to be linked. It waits for it, gives the state on disk its final name, and links.

## For the whole process

What is in a `static`. The verdict says what a process that stays would do with it. *Keep* it, *rebuild* it for each compile, or *split* it first.

| What | If the second compile asks for something else | Verdict |
|---|---|---|
| [The options of LLVM](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_codegen_llvm/src/llvm_util.rs#L30) | It gets those of the first, in silence | Split: a process for each set of options |
| [The code generator](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_interface/src/util.rs#L395) | The same | Split |
| [Cargo's tokens](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_data_structures/src/jobserver.rs#L9) | The same, and that Cargo may have ended | Split |
| [One thread or several](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_data_structures/src/sync.rs#L75) | rustc stops with an internal error | Split |
| [The libraries of macros](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_metadata/src/host_dylib.rs#L118) | They stay loaded, with whatever a macro keeps in its own variables | Split: [macros in another process](untrusted-code.md#macros) |
| The directory and the environment variables | There is one of each for all threads, and macros and `env!` read them | Split, or one compile at a time |
| What it asks once: [the size of a stack](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_interface/src/util.rs#L165), [whether Cargo started it](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_session/src/utils.rs#L111), [where it lives](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_session/src/filesearch.rs#L271), [where to report a crash](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_driver_impl/src/lib.rs#L1400) | It gets those of the first | Keep |

**One more is not in that list, and it is the dangerous one.** [Two](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_middle/src/ty/impls_ty.rs#L24) [caches](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_middle/src/ty/adt.rs#L161) remember the hash of a type, or of a list of them, by its *address*. Each thread has its own, and nobody empties them. That is safe only because every compile starts threads that end with it. On threads that stay, another type can come to be at the same address, and it would get the hash of the old one. Those hashes decide what has to be compiled again, so the result would be wrong and nobody would say so.

## For one compile

| What | Who owns it | Who points to it, and how | Verdict |
|---|---|---|---|
| [Names](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_span/src/symbol.rs#L2875) | `SessionGlobals` | Everybody, by a number that is never used again for another name | Keep |
| [Positions](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_span/src/source_map.rs#L197), one number for all the text of all the files | `SessionGlobals` and the session | Everybody. One line more moves all that comes behind it. | Split: count from the function that they are in |
| [What came out of which macro](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_span/src/hygiene.rs#L502) | `SessionGlobals` | Every token that a macro made, by a number in the order in which they ran | Rebuild |
| Options, target, messages | The session | The `GlobalCtxt` | Rebuild |
| Metadata of other crates | The `GlobalCtxt` | Numbers in the order in which they were loaded | Keep, while the file is the same |
| [Two arenas](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_interface/src/passes.rs#L1011): one for the syntax, and [one](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_middle/src/arena.rs#L16) for types, function bodies and results | The function of step 4 | Each other, by address | Rebuild. To keep one thing, each would have to be freed by itself. |
| [The tables that make a type unique](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_middle/src/ty/context.rs#L141) | The `GlobalCtxt` | Two types are equal if their address is | Rebuild, with the arenas |
| The results of every query | The `GlobalCtxt` | The arenas | Rebuild in memory. On disk some are kept already. |
| What the crate defines, and [the memory of its constants](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_middle/src/ty/context.rs#L812) | The `GlobalCtxt` | Numbers in the order in which they were made | Rebuild |
| What depends on what | The `GlobalCtxt`, and a file | Numbers | Keep, as a base and what has changed |

rustc's own types say the same. Nearly everything has the lifetime `'tcx`, which [begins in the function of step 4](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_interface/src/passes.rs#L1001), so the borrow checker lets nothing out.

### What can be asked for only once

Some results are [handed over](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_data_structures/src/steal.rs#L25) instead of lent, so that nobody has to copy them. If somebody asks for one again, rustc stops.

| For the whole crate | For each function |
|---|---|
| The syntax, [before macros](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_middle/src/queries.rs#L2699) and [after them, with its names resolved](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_middle/src/queries.rs#L197) | Its [typed tree](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_middle/src/queries.rs#L620), and its MIR when it is [built](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_middle/src/queries.rs#L648), [with its constants apart](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_middle/src/queries.rs#L676) and [checked](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_middle/src/queries.rs#L663) |

What belongs to a function can be made again from the function. What belongs to the crate cannot: a new edit reads, expands and resolves all of it. That is the part that the experiment upstream leaves as long as it was. Ohm says that it can [bring back the syntax of modules that did not change](https://github.com/astral-experiments/ohm/blob/d2b25302af10a66c0edc8bac3bfaf6282693db18/docs/optimizations.md#20-reuse-compiler-work-across-incremental-builds).

## A snapshot, and small changes on top

What it takes, by what we have read in rustc and in rust-analyzer:

1. **Names instead of addresses or turns.** In its files rustc has that: what a crate defines goes by the hash of its path.
2. **Positions that do not move** when a line is added above.
3. **To begin with what changed.** rustc asks every result whether it is still good, so an edit costs something for the whole crate, even if nothing has changed.
4. **A base that nobody touches, with the changes next to it.** Then somebody has to clean up, because it only grows.
5. **Lists of the whole crate that are corrected** instead of made again, such as which functions to generate.

An [experiment upstream](front-end.md#load-and-save-less) does the last four for part of rustc, with files. rust-analyzer does the first two in memory, and gets around the third: what was downloaded [counts as something that hardly changes](https://github.com/rust-lang/rust-analyzer/blob/ccf1f4271bd2c72c4e70e963361b5c093e00cbbf/crates/base-db/src/input.rs#L96), so nobody asks about it.

## Stopping halfway

Nothing in rustc can be asked to stop, except [the part that runs constants](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_const_eval/src/lib.rs#L69), which looks for Ctrl-C. So to stop it is to kill the process, and [that is safe](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_incremental/src/persist/fs.rs#L1):

- It writes its state in a folder that ends in `-working`, and gives it its real name when all has gone well. Nobody reads the others.
- The folder has a lock, which the system takes away when the process dies. The next compile of that crate deletes those without an owner that are more than ten seconds old.
- It never changes the state from before.
- What it was writing for Cargo may be there by halves. Cargo [forgets a compile before it begins](https://github.com/rust-lang/cargo/blob/75508e48b607ef099c71f8d8dd618afd1841688a/src/compiler/fingerprint/mod.rs#L520), so it asks for it again.

**A compile with errors [saves nothing either](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_incremental/src/persist/save.rs#L31).** The next one starts from the last that went well.

A process that stays would have to stop the work, and not the process. rust-analyzer does that: each change makes [a counter go up](https://github.com/rust-lang/rust-analyzer/blob/ccf1f4271bd2c72c4e70e963361b5c093e00cbbf/docs/book/src/contributing/architecture.md#cancellation), and whoever is computing sees it and gives up. In rustc the simple way would be to throw the whole session away.

## Can a process be copied?

The idea was this. One rustc reads the metadata of the dependencies and waits. For each compile, the system makes a copy of it with `fork`, and that costs little, because both use the same memory until one of them writes. **On macOS nobody should count on it:**

- **Apple says no.** After `fork`, ["all APIs, including global data symbols, in any framework or library should be assumed to be unsafe"](https://github.com/apple-oss-distributions/xnu/blob/ac9718fb1af618d5ce8678d0dc6e8a58f252216f/bsd/man/man2/fork.2#L129) until the copy starts another program.
- **rustc has a framework inside.** It waits for Ctrl-C with [a library](https://github.com/Detegr/rust-ctrlc/blob/c619fb2dd196228b193cb2f2762baac51f97c1d9/Cargo.toml#L21) that uses Apple's `libdispatch` and [brings Foundation](https://github.com/madsmtm/objc2/blob/b4167b582b2f75f9a1be75495c41b765344fd03c/crates/objc2/src/lib.rs#L233). The four official versions for Apple silicon that we looked at, from 1.93.1 to 1.100.1, are linked with it.
- **The copy has one thread,** the one that asked for it. rustc has several by then, and what another one had locked stays locked.
- **It ends badly.** Objective-C [stops the copy](https://github.com/apple-oss-distributions/objc4/blob/f126469408dc82bd3f327217ae678fd0e6e3b37c/runtime/objc-initialize.mm#L670) if it has to prepare a class: "Crashing instead". Python [stopped copying itself](https://github.com/python/cpython/blob/ebf955df7a89ed0c7968f79faec1de49f61ed7cb/Doc/library/multiprocessing.rst?plain=1#L173) on macOS for the same reason.

**What is left for a stock rustc is to start it early.** It can read arguments [from a file](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/compiler/rustc_driver_impl/src/args.rs#L84), with `rustc @file`, and it does that after its libraries are loaded. If the file is a pipe, it waits there until somebody writes in it. The pipe has to be its standard input, `@/dev/fd/0`, and not one with a name: if whoever started it dies, rustc finds the end and stops, and with a name it would wait for ever.

Its directory and its variables are those it was started with, so there would be one for each crate. It saves the start, and nothing of the metadata: [4 to 5 ms for each compile](../../experiments/0008-a-compiler-that-waits/) on Linux (*indication*). That is too little, so [we do not do it](../decisions.md). How much it is on a Mac is still to be measured.

## The first three changes

The first two are useful whether or not rustc ever stays alive, and others have begun with them:

1. **Leave comments out of the hash of a crate.** Today a comment makes everything above compile again. [Asked for](https://github.com/rust-lang/rust/issues/168154) on 24 December 2026. The difficulty is there too: a macro may need to know.
2. **Save less.** For some crates, 30 to 40% of the saved results are names that hardly anybody asks for again (*claimed*). [The change](https://github.com/rust-lang/rust/pull/167099) is waiting for review.
3. **Empty the two caches that go by address** when a compile ends. Nobody notices today. For [the daemon that was proposed](front-end.md#a-process-that-stays), it is the difference between right and wrong.
