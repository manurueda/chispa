# How a release is made

Nobody has made one yet. [What nobody has tried](#what-nobody-has-tried) says which parts are only written down.

## Who does what

| | Who | What |
|---|---|---|
| 1 | A maintainer, in a pull request | Chooses [the number](versions.md#the-number), and writes it in `Cargo.toml`, in `Cargo.lock` and with a date in the [changelog](../CHANGELOG.md) |
| 2 | GitHub | Runs all the tests on that commit of `main` |
| 3 | Whoever has the certificate, on their Mac | Builds it, signs it, has Apple check it and publishes it |
| 4 | Every Chispa that is signed | Finds it [within a day of work](rfcs/0000-updates.md) |

```sh
cargo update --workspace --offline           # 1. after the new `version` in Cargo.toml, so that Cargo.lock has it too
SIGN="Developer ID Application: …" scripts/release.sh                                 # 3. nobody hears of it. Try it.
SIGN="Developer ID Application: …" NOTARY_PROFILE=chispa scripts/release.sh --publish # and now they do
```

[`release.sh`](../scripts/release.sh) does not go on if something is not right: another `main`, tests that have not passed, a changelog without that version, or a program that whoever has the last release would not take.

**The first time** there are two things more. `xcrun notarytool store-credentials chispa` keeps in the keychain what Apple asks for. And several documents say that there is no release: `README.md`, `SECURITY.md`, `CHANGELOG.md` and [the RFC of the updates](rfcs/0000-updates.md).

## If a release turns out to be wrong

**Nobody can take it away from whoever has it,** or turn off a part of it. They leave it with a higher number, and with nothing else. That is why the program [updates itself](rfcs/0000-updates.md).

1. `gh release edit v0.1.0 --latest`, with the last one that was good. From then on nobody else gets the bad one, because whoever installs or updates asks for the latest. If there was no good one, `gh release edit v0.1.0 --prerelease` with the bad one, and then there is none.
2. Release what was good again, with a higher number. `git revert` is enough, and it can wait for the real mend.
3. Leave the bad one and its tag where they are, and say in its notes that it is wrong. Somebody has it, and we may have to look at it.
4. The changelog has a part for it, [*Wrong before*](../CHANGELOG.md#how-we-write-this). If it gave wrong answers, there is [more to do](architecture/correctness.md#when-something-is-wrong).

Whoever cannot wait goes back [by hand](../README.md#going-back-to-an-older-version).

## A release for security

| When | Who | What |
|---|---|---|
| Somebody [reports it](../SECURITY.md) | A maintainer | Answers there, and finds out which versions have it. If it is so, they accept it, and then it is the draft of an advisory that nobody else can read. |
| Before anybody knows | The maintainer and whoever reported it | Mend it in the [private fork](https://docs.github.com/en/code-security/security-advisories/working-with-repository-security-advisories/collaborating-in-a-temporary-private-fork-to-resolve-a-repository-security-vulnerability) of that advisory. The same change has the new number and the changelog, so that nothing is left to write on the day. |
| | The maintainer | [Tests it](#how-to-test-it-before-its-time) |
| The day | The maintainer | Merges it. **From here on everybody can read it, and nobody has it yet.** So the release comes at once, like any other. |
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

- [`release.sh`](../scripts/release.sh). It is written, and nobody has run it yet.
- To sign with a real certificate, to have it checked by Apple, and to publish.
- To revoke a certificate, or to change teams.
- To mend something in a private fork or in a private copy.
