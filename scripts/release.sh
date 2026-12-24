#!/bin/sh
# Makes the release of the version that is in Cargo.toml, and puts it on GitHub:
#
#   scripts/release.sh             builds, signs and checks it, and nobody hears of it
#   scripts/release.sh --publish   does that and publishes it
#
#   SIGN             who signs it: a "Developer ID Application" of `security find-identity -v -p codesigning`. Everybody
#                    can read that name in the program. With `-` it is nobody, which is only for a rehearsal.
#   NOTARY_PROFILE   to have it checked by Apple, from `xcrun notarytool store-credentials`
#
# Whoever has an older release gets this one within a day. There is no way back: what is wrong in it is mended in the
# next one.
set -eu
fail() { echo "error: $1" >&2; exit 1; }

publish="${1:-}"
case "$publish" in "" | --publish) ;; *) fail "there is no $publish, only --publish" ;; esac
[ -n "${SIGN:-}" ] || fail "who signs it? SIGN says so"

cd "$(dirname "$0")/.."
version="$(cargo pkgid --locked -p chispa | sed 's/.*[#@]//')"
repository="$(sed -n 's/^repository = "\(.*\)"$/\1/p' Cargo.toml)"
machine=aarch64-apple-darwin
out="target/releases/$version"
program="$out/chispa-$machine"
mkdir -p "$out"

# What is new. On GitHub a link has to say where it starts.
awk -v title="## $version" 'index($0, "## ") == 1 { ours = index($0, title ",") == 1; next } ours' CHANGELOG.md |
  sed -E "s,\]\(([^):#]+)([)#]),](${repository}/blob/v${version}/\1\2,g" > "$out/notes.md"
[ -s "$out/notes.md" ] || fail "CHANGELOG.md does not say what is new in $version"

if [ -n "$publish" ]; then
  [ "$SIGN" != - ] || fail "nobody would get a version after one that nobody has signed"
  [ -n "${NOTARY_PROFILE:-}" ] || fail "Apple has to check it, and NOTARY_PROFILE says how"
  ! grep -q "^## $version, not released yet" CHANGELOG.md || fail "CHANGELOG.md does not say when $version came out"
  [ "$(git branch --show-current)" = main ] || fail "a release comes from main"
  [ -z "$(git status --porcelain)" ] || fail "something here is not committed"
  commit="$(git rev-parse HEAD)"
  [ "$(git ls-remote "$repository" refs/heads/main | cut -f 1)" = "$commit" ] || fail "GitHub has another main"
  checks="$(gh api "repos/${repository#https://github.com/}/commits/$commit/check-runs" --jq '[.check_runs[].conclusion] | unique | join(" ")')"
  [ "$checks" = success ] || fail "the tests on GitHub have not all passed: ${checks:-there are none}"
fi

# Otherwise everybody could read the name of whoever builds it in the paths of the sources.
RUSTFLAGS="--remap-path-prefix=$HOME=/home --remap-path-prefix=$PWD=/chispa" \
  cargo build --release --locked -p chispa --target "$machine"
cp "target/$machine/release/chispa" "$program"
codesign --force --sign "$SIGN" --identifier io.github.manurueda.chispa --options runtime --timestamp \
  --entitlements scripts/release.entitlements "$program"
codesign --verify --strict "$program"
[ "$("$program" --version)" = "chispa $version" ] || fail "it says that it is another version"
! strings -a "$program" | grep -F "$HOME" || fail "it says where your home is"

# Whoever has the last one has to take this one, or they never get another one.
if last="$(gh release view --repo "$repository" --json tagName --jq .tagName 2>/dev/null)"; then
  newest="$(printf '%s\n' "$last" "v$version" | sort -V | tail -n 1)"
  [ "$last" != "v$version" ] && [ "$newest" = "v$version" ] || fail "$version is not newer than $last"
  gh release download "$last" --repo "$repository" --pattern "chispa-$machine" --output "$out/last" --clobber
  requirement="$(codesign --display --requirements - "$out/last" 2>/dev/null | sed -n 's/^designated => //p')"
  codesign --verify --strict -R="$requirement" "$program" || fail "whoever has $last would not take it"
fi

if [ -z "$publish" ]; then
  echo "$program is ready, and nobody has heard of it. --publish does the rest."
  exit
fi
ditto -c -k "$program" "$out/for-apple.zip"
xcrun notarytool submit "$out/for-apple.zip" --keychain-profile "$NOTARY_PROFILE" --wait
codesign --verify --strict -R=notarized --check-notarization "$program" || fail "Apple does not know it"
(cd "$out" && shasum -a 256 "chispa-$machine" > "chispa-$machine.sha256")
# It is there with its files and its tag, or not at all.
gh release create "v$version" "$program" "$program.sha256" --repo "$repository" --target "$commit" \
  --title "Chispa $version" --notes-file "$out/notes.md" --latest
