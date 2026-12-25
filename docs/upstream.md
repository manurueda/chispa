# What others are doing

Everything that we know of, in Rust and outside, that does a part of what Chispa does, or that Chispa counts on. Each row is one effort, and the rows are in the order of our own parts. What each one means for the design is where the last column leads.

**Looked at on 25 December 2026,** on the pages behind the links. We have not read what is said on Zulip. *Who* is the person or project that does the work, by the name they use on GitHub. None of them has read what we say here. If something about your work is wrong, [tell us](https://github.com/manurueda/chispa/issues/new/choose) and we will mend it.

| Effort | How far it is | Last news | Who | What it is to us |
|---|---|---|---|---|
| **Sharing** | | | | |
| [A cache in Cargo for the whole account](https://github.com/rust-lang/cargo/issues/5931), [a goal of 2026](https://github.com/rust-lang/goals/issues/626) | Designed. No code of it is in Cargo. | 11 December 2026 | ranger-ross, with epage | It takes the place of ours, if it does the same one day. [What is decided](architecture/other-caches.md#cargos-own) |
| [Equal files take their room once](https://github.com/rust-lang/cargo/issues/17453) | On nightly, with an option. Its list of open questions comes before stable. | [Merged](https://github.com/rust-lang/cargo/pull/17512) on 7 December 2026 | ranger-ross | The floor on which that cache will stand. It saves room and no compiles. |
| [Libraries without their metadata inside](https://github.com/rust-lang/cargo/pull/17533) | In Cargo for everybody, also on stable from 1.103 on. The nightly has done it since August. | Merged on 24 December 2026 | weihanglo | Our cache [knows the option](new-rust.md#1103-still-a-nightly). When a nightly says it with `-C`, run our tests with that one. |
| [Forget the target directories that nobody uses](https://github.com/rust-lang/cargo/pull/17524) | Agreed, and not merged. Deleting stays behind an option of nightly. | Agreed on 17 December 2026 | 0xPoe | What old worktrees leave on the disk. We only clean what is ours. |
| [Smaller target directories](https://github.com/rust-lang/goals/issues/830), a goal | It had no funding, and somebody else has taken it over | 24 December 2026 | folkertdev | The same |
| [Build again if the version of macOS that it is for changes](https://github.com/rust-lang/rust/issues/118204) | Open, and nobody is on it | [An attempt was closed](https://github.com/rust-lang/rust/pull/129342) in September 2026 | madsmtm asked for it | One of the things that make caches wrong. [We can offer something](roadmap.md#what-we-can-offer-now). |
| The caches of others: kache, mbx, sccache, Corgi, Mitts and more | In use | 24 December 2026 | [One by one](architecture/other-caches.md#who-is-behind-each-one) | What we [compare ours with](architecture/other-caches.md) |
| **The front end** | | | | |
| [Relink, don't rebuild](https://github.com/rust-lang/rust/issues/158844), [a goal](https://github.com/rust-lang/goals/issues/843) | [A draft](https://github.com/rust-lang/rust/pull/156940) that goes in by parts. The first is in, and [the tests](https://github.com/rust-lang/rust/pull/167264) wait. Its author is looking for funding. | 11 December 2026 | susitsm | It would do for everybody, and surely, what we [guess](architecture/identity-and-keys.md#stopping-early). [More](architecture/front-end.md#stop-changes-at-the-crates-edge) |
| [Cargo stops if a crate came out the same](https://github.com/rust-lang/cargo/issues/17439) | An idea. Nobody is on it. | 24 December 2026 | ranger-ross asked for it | Without it the row above saves nothing |
| [A comment changes the hash of a crate](https://github.com/rust-lang/rust/issues/168154) | Being discussed | 24 December 2026 | skyf0l | The same, for edits that change no code |
| [Write only what changed](https://github.com/rust-lang/rust/pull/167948) | An experiment, not to be merged. Its author prepares a goal. | 24 December 2026 | susitsm | The largest gain that anybody has shown for an edit. [More](architecture/front-end.md#load-and-save-less) |
| [A rustc that stays](https://github.com/rust-lang/compiler-team/issues/1059) | [Accepted](https://github.com/rust-lang/compiler-team/issues/1059), as an experiment on nightly. Nobody objected. | 25 December 2026 | JonathanBrouwer | We write none. [We can offer](roadmap.md#what-we-can-offer-now) what we know of its state. [More](architecture/front-end.md#a-process-that-stays) |
| [Remember what derives made](https://github.com/rust-lang/rust/issues/151364) | On nightly, with an option | [Merged](https://github.com/rust-lang/rust/pull/145354) on 16 January 2026 | Kobzol | We keep none of our own. [What it forgets](architecture/front-end.md#macros) |
| [Macros say what they read](https://github.com/rust-lang/rust/issues/99515) | On nightly | 12 August 2026 | m-ou-se began it | With it caches would not have to [watch](architecture/untrusted-code.md#watching-what-a-compile-reads) |
| [`check`, `build` and `test` share their work](https://github.com/rust-lang/goals/issues/641), a goal | Begun, in rustc | 29 October 2026 | blyxyas | Our answers do the same work twice too. [More](architecture/front-end.md) |
| [More threads](https://github.com/rust-lang/rust/issues/113349) in rustc | On nightly. Two more changes wait, [for choosing](https://github.com/rust-lang/rust/pull/166732) and [before LLVM](https://github.com/rust-lang/rust/pull/166135). | 24 December 2026 | ZuseZ4, TechnoPorg | [Little for several agents](architecture/front-end.md#more-threads), who keep the cores busy already |
| [One rust-analyzer for several clients](https://github.com/rust-lang/rust-analyzer/issues/22765) | An idea | 15 December 2026 | Veykril asked for it | Each worktree has its own next to our builds. [Our part](../DELEGATION.md#wp-506-one-brain-for-the-editor-and-the-build) |
| **The back end** | | | | |
| [A faster Cranelift](https://github.com/rust-lang/goals/issues/639), a goal | The first of three experiments did not pay off, and the second is under way | 19 October 2026 | bjorn3 | [An engine](engines.md#rustc-with-cranelift) |
| [Panics with Cranelift on a Mac](https://github.com/rust-lang/rustc_codegen_cranelift/pull/1716) | A change that nobody has answered | 7 December 2026 | faysou | Without it a test that fails [cleans up nothing](architecture/back-end.md#cranelift) |
| [TPDE in rustc](https://github.com/rust-lang/goals/issues/802), a goal | On nightly behind an option, for Linux. It has lost its sponsor. | 18 November 2026 | TechnoPorg, ZuseZ4 | Nothing for now. [More](architecture/back-end.md#tpde) |
| [TPDE on a Mac](https://github.com/tpde2/tpde/pull/55) | A first change waits. The rest is in a branch. | 10 November 2026 | jungmair | The same |
| The compilers of others: Ohm, Forge and Blaze | In use, all of them new | 14, 18 and 23 December 2026, their last releases | [One by one](architecture/README.md#what-already-exists) | The first two are [engines of ours](engines.md). Blaze [is not, for now](engines.md#blaze-and-why-chispa-does-not-ask-it). |
| **Linking and starting** | | | | |
| Wild on a Mac: [thread-local variables](https://github.com/wild-linker/wild/issues/2071), [debug information](https://github.com/wild-linker/wild/issues/2068) | The first works, but for some cases. The second is open. | 4 October 2026 | joanna-jo | [The linker that we would help](architecture/image.md#linkers) |
| [Say it when macOS holds up new programs](https://github.com/rust-lang/cargo/pull/15908) | A change that stands still | 3 October 2025 | madsmtm | `chispa doctor` looks at [the same](architecture/image.md#the-first-launch) |
| **Running tests** | | | | |
| [nextest](https://github.com/nextest-rs/nextest) | In use | 14 December 2026, its last release | Its project | We learn from how it runs and times tests |
| [What a test program says, as JSON](https://github.com/rust-lang/rust/issues/49359) | On nightly, since 2018 | 12 August 2026 | Gilnaa began it | [We read the text](rfcs/0000-engine-interface.md), because stable has nothing else |
| **Finding what is wrong** | | | | |
| [Rustlantis](https://github.com/cbeuw/rustlantis), [ABI Cafe](https://github.com/Gankra/abi-cafe) | The first is alive. The second has stood still. | 28 November 2026 and 15 June 2025, their last changes | cbeuw, Gankra | They look for wrong code in a compiler. [Our referee](architecture/correctness.md#edit-fuzzing) looks for it between edits. |

**What nobody else has,** as far as we have found: a fast answer that stock Rust [confirms behind](architecture/verdicts.md#others-have-tried). One pool of threads for all the builds of a machine nobody has, and [neither do we](architecture/sharing.md#why-one-pool-for-all-does-not-exist).

## Once a month

This says which of the pages above have changed since the day that you give it. It needs [`gh`](https://cli.github.com), asks GitHub once for each link, and writes nothing anywhere:

```sh
grep -oE 'github\.com/[^/ ]+/[^/ ]+/(issues|pull)/[0-9]+' docs/upstream.md | sort -u |
  awk -F/ '{ print "repos/" $2 "/" $3 "/issues/" $5 }' |
  xargs -n 1 gh api -q 'select(.updated_at > "2026-12-25") |
    "\(.updated_at[:10])  \(.state)  \(.html_url)  \(.title)"'
```

1. Read what it shows. Most of it will be small talk.
2. Correct the rows, and what the last column leads to, if that is not true any more. What is over loses its row.
3. The four rows without a page of their own are the caches, the compilers, nextest and the last one. Look at their releases.
4. Put the new day above and in the command, and write below what changed for us, in one line. If nothing did, say that.

This one says which links of all the documents do not answer any more, and takes a few minutes. Some sites refuse whoever is not a browser, so look at those by hand:

```sh
grep -rhoE '\]\(https?://[^) ]+' *.md docs | cut -c3- | sed 's/#.*//' | sort -u |
  while read -r it; do curl -sLo /dev/null -m 30 -w "%{http_code} $it\n" "$it"; done | grep -v '^200'
```

If a new page is not on GitHub and we lean on it, open `https://web.archive.org/save/` with its address behind. That leaves a copy there.

| Looked at | What changed for us |
|---|---|
| 25 December 2026 | The first time. From Cargo 1.103 on, libraries come without their metadata inside, and our cache knows it since that day. The first version of Cargo's own cache will leave out more than we thought. |
