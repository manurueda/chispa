# How a release is made

Nobody has made one yet. [What nobody has tried](#what-nobody-has-tried) says which parts are only written down.

## Who does what

| | Who | What |
|---|---|---|
| 1 | A maintainer, in a pull request | Chooses [the number](versions.md#the-number), and writes it in `Cargo.toml`, in `Cargo.lock` and with a date in the [changelog](../CHANGELOG.md) |
| 2 | GitHub | Runs all the tests on that commit of `main`, on Linux and by itself |
| 3 | Whoever has the certificate, on their Mac | Asks it [what only a Mac can say](#what-only-a-mac-can-say) of that commit |
| 4 | GitHub, when a maintainer asks | [Builds the program](../.github/workflows/release.yml) from that commit, tries it, and says in public that it was built there. It has no secret of ours. |
| 5 | Whoever has the certificate, on their Mac | Takes that program, signs it, has Apple check it and publishes it. What is built on that Mac is only for step 3, and nobody gets it. |
| 6 | Every Chispa that is signed | Finds it [within a day of work](rfcs/0000-updates.md) |

```sh
cargo update --workspace
scripts/check_mac.sh
gh workflow run release.yml
SIGN="Developer ID Application: …" scripts/release.sh
SIGN="Developer ID Application: …" NOTARY_PROFILE=chispa scripts/release.sh --publish
```

The first one writes in `Cargo.lock` the new `version` of `Cargo.toml`. The next two are for when that is in `main`. The first of them takes hours, and the other one can run meanwhile. After the one that signs nobody has heard of anything, so try the program that it leaves in `target/releases`. The last one is for everybody.

[`release.sh`](../scripts/release.sh) does not go on if something is not right: a program that GitHub has not built from that commit, a changelog without that version, or a program that whoever has the last release would not take. With `--publish` it also looks for another `main`, tests that have not passed on that commit, a part that this Mac has not called good, and a hunt that has found something. What GitHub starts by the clock on that commit does not count as one of its tests, and neither do those with the engines of others or with a Rust that is not out yet. The nights of the hunt count by themselves. The release also has the notices of whoever wrote a part of the program, because their licences ask for that.

**The program is still built on a Mac of GitHub,** once for each version, and that is no check. GitHub vouches for [where it comes from](#what-anybody-can-check), and it could not do that for what somebody built at home. It can take long until a machine comes.

**The hunt has to find nothing,** neither on a Mac with that commit nor in the last seven nights. Each night there is one on Linux with other seeds, and another one of [what the command answers](architecture/correctness.md#edit-fuzzing). The four mistakes [whose time we have measured](../crates/chispa-referee/README.md#what-it-finds-and-how-fast) came out in the first seed with the right place for them, and each night has a seed for each place. Seven nights are for those that hide better. The number is a guess. If something cannot wait that long, as a hole in security or the way back from a bad release, whoever decides that writes a smaller one in `release.sh`, in a commit that everybody can read.

**The first time** there are four things more. The seven nights begin when the hunt is in `main`. `xcrun notarytool store-credentials chispa` keeps in the keychain what Apple asks for. Several documents say that there is no release: `README.md`, `SECURITY.md`, `CHANGELOG.md`, [the older versions](versions.md) and [the RFC of the updates](rfcs/0000-updates.md). And the authors of mbx [should hear it from us before](rfcs/0000-shared-cache.md#open-questions) that we have adapted a piece of theirs.

**For Homebrew** there is [a formula](../packaging/homebrew/chispa.rb), and nobody has put it anywhere. It needs a repository called `homebrew-chispa`, with that file in `Formula`. Then `brew install manurueda/chispa/chispa` installs it, and whoever has it from there updates it from there. With each release somebody has to change two lines: the address, and the hash that is in the `.sha256` next to the program.

## What only a Mac can say

[`check_mac.sh`](../scripts/check_mac.sh) asks it, for the last commit of the folder where it is. `release.sh --publish` reads what it said, and does not go on if a part is missing or bad.

| Part | What it does |
|---|---|
| `people` | Builds the program as a release and uses it as people do: in new worktrees, with the cache, with a test that fails and with the guard |
| `cache`, `command`, `rest` | The tests of all the crates but the referee, and those of the cache once more with Rust 1.96 |
| `older` | The tests for other versions of Rust, with the stable one of that day |
| `hunt` | Two short hunts of [the referee](../crates/chispa-referee/README.md), one of them with incremental builds, and one of [what the command answers](architecture/correctness.md#edit-fuzzing) |

**It is made for a Mac where somebody is working.** It has the lowest priority and four threads, and does one part after another. It works in a temporary folder and deletes it. It does not touch the Chispa that is there, what that one keeps, the settings of Cargo or the versions of Rust. If one is missing, it says which, and does not install it. It downloads the packages of others again, because it does not use the ones that are there.

What it said stays in `target/mac`, in a folder for each commit: `said` has a line for each part, and each part has its log. To do a part again, write its name: `scripts/check_mac.sh hunt`.

**It is one Mac.** Nobody tries other versions of macOS, or a Mac with an Intel processor, or one without System Integrity Protection. [Why we do it like this](decisions.md): D36. Nobody runs these on a Mac before a version either: the tests of the referee itself, and those that take minutes or mount disk images (`cargo test -- --ignored`).

Whoever has no Mac can ask one of GitHub for the same parts, with `gh workflow run mac.yml --ref BRANCH`. Nobody has to wait for it, but if it finds something in the commit of a release, `release.sh` stops.

## What anybody can check

GitHub signs what it has built and from which commit, and it stays in a public log. So whoever has a Chispa that we have signed can ask whether it comes from the code that is here, and not from something else on the Mac of somebody:

```sh
cp ~/.cargo/bin/chispa /tmp/chispa && codesign --remove-signature /tmp/chispa && gh attestation verify /tmp/chispa --repo manurueda/chispa --source-ref refs/heads/main
```

It is about a copy without our signature, because GitHub has never seen that one. `release.sh` asks the same before it publishes anything. With `--format json`, the answer has the commit. It needs [`gh`](https://cli.github.com), with an account.

## If a release turns out to be wrong

**Nobody can take it away from whoever has it,** or turn off a part of it. They leave it with a higher number, and with nothing else. That is why the program [updates itself](rfcs/0000-updates.md).

1. `gh release edit v0.1.0 --latest`, with the last one that was good. From then on nobody else gets the bad one, because whoever installs or updates asks for the latest. If there was no good one, `gh release edit v0.1.0 --prerelease` with the bad one, and then there is none.
2. Release what was good again, with a higher number. `git revert` is enough, and it can wait for the real mend.
3. Leave the bad one and its tag where they are, and say in its notes that it is wrong. Somebody has it, and we may have to look at it.
4. The changelog has a part for it, [*Wrong before*](../CHANGELOG.md#how-we-write-this). If it gave wrong answers, there is [more to do](architecture/correctness.md#when-something-is-wrong).

Whoever cannot wait goes back [by hand](versions.md#going-back-to-an-older-version).

## A release for security

| When | Who | What |
|---|---|---|
| Somebody [reports it](../SECURITY.md) | A maintainer | Answers there, and finds out which versions have it. If it is so, they accept it, and then it is the draft of an advisory that nobody else can read. |
| Before anybody knows | The maintainer and whoever reported it | Mend it in the [private fork](https://docs.github.com/en/code-security/security-advisories/working-with-repository-security-advisories/collaborating-in-a-temporary-private-fork-to-resolve-a-repository-security-vulnerability) of that advisory. The same change has the new number and the changelog, so that nothing is left to write on the day. |
| | The maintainer | [Tests it](#how-to-test-it-before-its-time) |
| The day | The maintainer | Merges it. **From here on everybody can read it, and nobody has it yet.** So the release comes at once, like any other: as soon as everything has passed there again, which takes hours. |
| When it is published | The maintainer | Publishes the advisory. It is the only thing that can reach those who have built Chispa themselves, or who have turned the updates off. |
| A week later | The maintainer | Adds the test that shows how it was done |

**The changelog says it in *Wrong before*, on the same day and not earlier:** what somebody could do and what they needed, since which version, how to know whether it has happened, and what to delete or change. It does not say how it is done. That comes with the test, when whoever works with Chispa has had some days to get the new one. The week is a guess.

### How to test it before its time

GitHub runs nothing in that private fork: its page says that no checks and no other program can see it. And whatever runs in our repository can be read by everybody, with its logs. So there are two ways:

- **On a Mac of ours,** with the [commands](../CONTRIBUTING.md#code) that every change has to pass.
- **In a private copy,** where our workflows do the same as here. It is a repository apart and not a fork, and [its minutes count](https://docs.github.com/en/billing/concepts/product-billing/github-actions). Delete it afterwards, because the nightly hunt would go on there.

  ```sh
  gh repo create chispa-mend --private
  git push https://github.com/YOU/chispa-mend HEAD:main
  ```

## If the signature is lost

macOS writes into each program what the next one has to be like. That names our team at Apple, and not the certificate. So it depends on what is lost:

- **Only the key,** and nobody else has it. Make another certificate with the same team. Nobody notices.
- **Somebody else has the key.** What they sign is ours for every Chispa, if they also get it onto our page. [Ask Apple](https://developer.apple.com/support/certificates/) to revoke the certificate, at `product-security@apple.com`, and change what opens our account at GitHub. Then make another certificate and a new release. From then on nobody can install what was signed with the old one, ours included. We do not know whether those that are installed still start, so the advisory says how to install the new one by hand.
- **The team,** because the account is gone or belongs to somebody else now. No Chispa takes what comes afterwards, and none can say so. Everybody has to install it by hand. If you know it before, make one last release with the old team whose requirement also names the new one.

## What nobody has tried

On 24 December 2026 we rehearsed two versions on one Linux machine with an Arm processor ([the run](https://github.com/manurueda/chispa/actions/runs/51634476305)). Somebody new installed the first one as the [README](../README.md#try-it) says, used it, got the second one while nobody asked, went back and removed it. One commit gave the same bytes in two folders. GitHub, Apple and `codesign` were stand-ins. So this is left:

- [The workflow](../.github/workflows/release.yml). It can start for the first time once it is in `main`, and from then on in a branch too, with `--ref BRANCH`.
- To sign with a real certificate, to have it checked by Apple, and to publish. [`release.sh`](../scripts/release.sh) has only spoken to stand-ins for GitHub and Apple.
- [`check_mac.sh`](../scripts/check_mac.sh) whole, on a Mac.
- To install a release on a Mac, from GitHub or with Homebrew, and to remove it.
- Whether two Macs give the same bytes.
- To revoke a certificate, or to change teams.
- To mend something in a private fork or in a private copy.
