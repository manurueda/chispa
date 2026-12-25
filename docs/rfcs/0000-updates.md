# RFC 0000: A program that keeps itself up to date

- **Status:** draft
- **Author:** Manu Rueda, with Claude
- **Opened:** 2026-12-24
- **Work packages:** WP-905

## The problem

Chispa can be wrong, and [what it knows by heart](0000-command-line.md#with-a-rust-that-we-do-not-know) about Rust ends with a version. So whoever has an old one gets answers that we know to be wrong, or slow ones after every new Rust. An agent does not read our page, and a person forgets.

A program that replaces itself is also the best way into somebody's Mac. Whoever can give it a file can run anything there. So the question is not how to fetch a newer one, but whom to believe.

## The proposal

| Who | What happens |
|---|---|
| Has a program that its author signed | Whoever confirms behind looks for a newer one, once a day, when there is nothing else to do. If there is one, it takes the place of this one, and the next `chispa test`, `check`, `clippy` or `build` says so once. |
| Has built it with Cargo | Nobody asks anything. `chispa update` says whether there is a newer one. |
| Has it from Homebrew, mise or Nix | The same. Whatever installed it brings the next one too. We know it by the folder, which has the version in its name. |
| Has it in a folder where they cannot write | The same, and `sudo chispa update` installs it. |
| Has it only as [the shared cache](../architecture/sharing.md), with `RUSTC_WRAPPER` | Nobody looks, because nobody confirms. `chispa update` does. |

`chispa update` does it at once and says what there was. It ends with 0 if the newest version is here, with 1 if there is a newer one that is not for us to install, and with 2 if nobody could tell. With `--json` it answers with `version`, `newest`, `installed`, `page` and `why`.

`CHISPA_UPDATE=off` turns the daily look off, and so does `CI`, which servers that build for everybody set. The command still works.

### How it goes

[`chispa-update`](../../crates/chispa-update/src/lib.rs) does this, and it knows nothing of Chispa but its name:

1. It asks for `releases/latest` of [the repository](https://github.com/manurueda/chispa) with the `curl` of macOS. GitHub answers with the address of the latest release, and the version is in it.
2. If it is newer, it gets the file `chispa-aarch64-apple-darwin` of that release, into the folder of the program. It goes only where GitHub keeps its files, however often it is sent somewhere else.
3. `codesign` says whether the author of the program that is here has signed the new one. macOS writes into each signed program [what its next version has to be like](https://developer.apple.com/documentation/technotes/tn3127-inside-code-signing-requirements), and that is the question. So there is no key and no name in our code.
4. Only then does it run, once, to say its version. It has to be the one that we wanted.
5. It takes the place of the old one at once, so there is always a whole program there.

What GitHub gets to know is your address, and that `chispa` asks. The request says nothing of you, your Mac or your projects.

## How it fails

The program stays as it was. Whoever looks behind writes the reason in its log and tries again the next day, and you notice nothing. `chispa update` says it, and ends with 2:

| What happens | What it says |
|---|---|
| There is no network, or GitHub does not answer | `GitHub does not answer: curl: (6) …` |
| GitHub answers something that we cannot read | `GitHub does not say which version is the latest. It leads to …` |
| The file comes by halves, or the disk is full | `version 0.2.0 cannot be fetched into /Users/you/.cargo/bin/chispa.new: curl: (18) …`. What came is deleted. |
| Two look for it at once | `somebody is looking for a newer version right now`. The first one goes on. |
| **Somebody takes over our page, or your network** | `version 0.2.0 is not by the author of this one: …`. They cannot sign, so nothing of theirs runs. An old version of ours, which we did sign, says its own number and is refused. |

And there are three things that nobody says:

| What happens | What you notice |
|---|---|
| **Somebody has the key of the author** | They can run anything on the Mac of everybody who has this. There is nothing in the program against that. [What the author can do](../releasing.md#if-the-signature-is-lost). |
| A build is going on | What had started goes on as it was, and what starts now is the new one. Each reads what the other has written [or leaves it alone](../../crates/chispa/tests/versions.rs). An answer that fails for that is asked again, and no engine is to blame. |
| The new version is worse | It started once on this Mac before it was installed, and nothing else is known. You can put an older one there [by hand](../versions.md#going-back-to-an-older-version), with `CHISPA_UPDATE=off` until there is a better one. |

## What we considered instead

- **To do nothing.** `cargo install` works, and each person decides when. It is what there is for whoever builds it. But a wrong answer that we have mended goes on being given wherever nobody has heard of it.
- **Only to say that there is a newer one.** It asks GitHub just the same. The reader is an agent in most cases, and it would have to decide whether to run something from the network.
- **Homebrew and nothing else.** It should be there, and it does this well. It does not look every day by itself.
- **A key of our own**, as [Sparkle](https://sparkle-project.org/documentation/) and [minisign](https://jedisct1.github.io/minisign/) have. One more secret to keep, when a program for macOS needs a signature of Apple's anyway. On Linux there is none, and there this will be the way.
- **To trust the hash on the page of the release.** Whoever can change the file can change that too.
- **A library for the network.** It would be most of what we compile, to ask twice a day at most. `curl` and `codesign` come with macOS, and they follow its certificates and its proxies.
- **One folder for each version, and a link to the newest one.** Then what has started would go on with its own version to the end. It needs an installer that owns a folder, and it saves only that one answer is asked again.

## Evidence

The way of asking GitHub, the versions and the question to `codesign` are from [Dardo](https://github.com/manurueda/dardo), another program by the same author, which updates itself like this. What we took has [its notice](../../crates/chispa-update/src/dardo/README.md).

The tests sign small programs with names of their own and play GitHub. They do not have a certificate of Apple's, so nobody has tried the whole way with a real release. That is for [the first two](../../CHECKLIST.md#wp-905-releases-and-versions). [A rehearsal](../releasing.md#what-nobody-has-tried) went all of it on Linux, with a stand-in for `codesign`.

## Migration and exit

There is no release yet, so nobody has a signed program. The first release starts this, and it needs a certificate, a version number and somebody who presses the button. If the page moves, GitHub leads from the old address to the new one, and we follow that.

To take it out again, one release without it is enough.

## Open questions

- Whether a day is right. A guess.
- Whether a new version should wait some days, so that not everybody gets a bad one at once.
- What to do on Linux, where nobody signs programs.
- What to do if there is ever a program for Intel. Both would have the same author and the same version, so whoever changes our page could give one in the place of the other. A Mac with an Apple processor runs both, and would ask for the wrong one from then on. Before that release, a Chispa has to look at which kind it gets.
