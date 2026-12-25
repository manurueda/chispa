#!/bin/sh
# Makes the release of the version that is in Cargo.toml. docs/releasing.md says who does what, and in which order.
#
#   scripts/release.sh --build     builds it. Only GitHub does this, with .github/workflows/release.yml
#   scripts/release.sh             takes what GitHub built of this commit, signs and checks it, and nobody hears of it
#   scripts/release.sh --publish   does that, has Apple check it and publishes it
#
#   SIGN             who signs it: a "Developer ID Application" of `security find-identity -v -p codesigning`. Everybody
#                    can read that name in the program. With `-` it is nobody, which is only for a rehearsal.
#   NOTARY_PROFILE   to have it checked by Apple, from `xcrun notarytool store-credentials`
#
# Whoever has an older release gets this one within a day. There is no way back: what is wrong in it is mended in the
# next one.
set -eu
fail() { echo "error: $1" >&2; exit 1; }

what="${1:-}"
case "$what" in "" | --build | --publish) ;; *) fail "there is no $what, only --build and --publish" ;; esac

cd "$(dirname "$0")/.."
version="$(cargo pkgid --locked -p chispa | sed 's/.*[#@]//')"
repository="$(sed -n 's/^repository = "\(.*\)"$/\1/p' Cargo.toml)"
commit="$(git rev-parse HEAD)"
machine=aarch64-apple-darwin
name="chispa-$machine"
out="target/releases/$version"
program="$out/$name"
# The same before anybody has signed it.
built="$out/$commit/$name"
mkdir -p "$out/$commit"

# The same commit gives the same bytes on every machine that has the same Rust and the same Xcode.
if [ "$what" = --build ]; then
  # Whoever has the sources of the standard library gets their own path to them in the program, where all the others get
  # this one.
  library="$(rustc --print sysroot)/lib/rustlib/src/rust=/rustc/$(rustc -vV | sed -n 's/^commit-hash: //p')"
  log="$out/build.log"
  rm -rf "${out:?}/build"
  # Nothing of what somebody has in their variables gets into it. Their RUSTFLAGS would come instead of those that are
  # in .cargo/config.toml, and without them rustc compiles some of our code wrongly. What we add goes with those:
  # otherwise everybody could read the name of whoever builds it in the paths of the sources.
  env -i HOME="$HOME" PATH="$PATH" RUSTC_WRAPPER="" ${DEVELOPER_DIR:+"DEVELOPER_DIR=$DEVELOPER_DIR"} \
    cargo build --verbose --release --locked -p chispa --target "$machine" --target-dir "$out/build" \
    --config "build.rustflags=['--remap-path-prefix=$HOME=/home', '--remap-path-prefix=$PWD=/chispa', '--remap-path-prefix=$library']" 2> "$log" ||
    { cat "$log" >&2; fail "it does not compile"; }
  # Somebody's own configuration of Cargo can come instead of them too, and Cargo says nothing.
  ours="$(sed -n 's/^rustflags = \["\(.*\)"\]$/\1/p' .cargo/config.toml)"
  for flag in "$ours" "--remap-path-prefix=$HOME=/home" "--remap-path-prefix=$PWD=/chispa" "--remap-path-prefix=$library"; do
    grep -e "--crate-name chispa " "$log" | grep -q -F -e "$flag" || fail "rustc did not get $flag"
  done
  cp "$out/build/$machine/release/chispa" "$built"
  # The linker has signed it, and nobody else could get this signature back.
  codesign --remove-signature "$built"
  ! strings -a "$built" | grep -F -e "$HOME" -e "$PWD" -e "${library%%=*}" || fail "it says where it was built"
  xcrun vtool -show-build "$built"
  # Others wrote a part of it, and their licences ask for one thing: that their notice goes with it. Some of these are
  # only in our tests.
  {
    for ours in crates/*/src/*/LICENSE; do printf '\n=== %s\n\n' "${ours%/*}"; cat "$ours"; done
    cargo metadata --locked --format-version 1 --filter-platform "$machine" |
      jq -r '.packages[] | select(.source) | "\(.manifest_path)|\(.name) \(.version), \(.license): \(.repository)"' |
      sort -t '|' -k 2 | while IFS='|' read -r manifest theirs; do
        printf '\n=== %s\n\n' "$theirs"
        find "${manifest%/*}" -maxdepth 1 -type f \( -iname '*licen[cs]e*' -o -iname 'copy*' -o -iname 'notice*' \) \
          -exec cat {} +
      done
  } > "$out/$commit/licences.txt"
  grep -q "^=== serde " "$out/$commit/licences.txt" || fail "nobody knows whose notices go with it"
  cp "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" "$out/$commit/licences-of-rust.html"
  shasum -a 256 "$out/$commit"/*
  exit
fi

[ -n "${SIGN:-}" ] || fail "who signs it? SIGN says so"
# Whom gh asks, whatever other copies of the repository there are.
export GH_REPO="${repository#https://}"

# What is new. On GitHub a link has to say where it starts.
awk -v title="## $version" 'index($0, "## ") == 1 { ours = index($0, title ",") == 1; next } ours' CHANGELOG.md |
  sed -E "s,\]\(([^):#]+)([#)]),](${repository}/blob/v${version}/\1\2,g" > "$out/notes.md"
[ -s "$out/notes.md" ] || fail "CHANGELOG.md does not say what is new in $version"

if [ "$what" = --publish ]; then
  [ "$SIGN" != - ] || fail "nobody would get a version after one that nobody has signed"
  [ -n "${NOTARY_PROFILE:-}" ] || fail "Apple has to check it, and NOTARY_PROFILE says how"
  ! grep -q "^## $version, not released yet" CHANGELOG.md || fail "CHANGELOG.md does not say when $version came out"
  [ "$(git branch --show-current)" = main ] || fail "a release comes from main"
  [ -z "$(git status --porcelain)" ] || fail "something here is not committed"
  [ "$(git ls-remote "$repository" refs/heads/main | cut -f 1)" = "$commit" ] || fail "GitHub has another main"
  # Each night there is a hunt with other seeds. GitHub can leave one out, but those of last month do not count.
  nights="$(gh run list --workflow referee.yml --event schedule --branch main --status completed --limit 7 \
    --json conclusion,createdAt --jq 'map(select(.conclusion == "success" and
      .createdAt > (now - 10 * 86400 | todate))) | length')"
  [ "$nights" = 7 ] || fail "seven nights have to pass without a hunt that finds something, and only $nights did"
  # What only a Mac can say, it says on this one.
  missing="$(scripts/check_mac.sh --missing)"
  [ -z "$missing" ] || fail "this Mac has not said that these are good for this commit: $missing
It takes hours: scripts/check_mac.sh $missing"
  # The last run of each workflow. One that is not over yet has not passed, and neither has one that nobody started.
  # What starts by the clock is not about this commit, and the nights are counted above. `engines` tries the programs of
  # others and `weekly` the next Rust: a new one can fail there without anything of ours being wrong. Nobody has to wait
  # for a Mac of GitHub, but what one of them has found counts. A hunt says where it was.
  left="$(gh run list --commit "$commit" --limit 100 --json workflowName,displayTitle,conclusion,createdAt,event --jq '
    {rust: ""} +
    (map(select(.event != "schedule" and (.workflowName | IN("engines", "weekly") | not)) |
      .name = if .workflowName == "referee" then .displayTitle else .workflowName end |
      select((.name | IN("mac", "referee on macos-latest") | not) or (.conclusion | IN("success", "failure", "timed_out")))) |
      group_by(.name) | map(max_by(.createdAt) | {(.name): .conclusion}) | add) |
    to_entries | map(select(.value != "success").key) | join(", ")')"
  [ -z "$left" ] || fail "this has not passed on GitHub for this commit: $left"
fi

# GitHub says in public what it has built, and from which commit, but not with our signature. Whoever has the program
# can ask the same: docs/releasing.md#what-anybody-can-check.
ask_github() {
  cp "$1" "$out/bare"
  codesign --remove-signature "$out/bare"
  gh attestation verify "$out/bare" --repo "${GH_REPO#*/}" --source-digest "$commit" \
    --signer-workflow "$GH_REPO/.github/workflows/release.yml" || fail "GitHub has not built $1 from $commit"
}

if [ "$what" = --publish ] || [ ! -f "$built" ]; then
  run="$(gh run list --workflow release.yml --event workflow_dispatch --commit "$commit" --status success --limit 1 \
    --json databaseId --jq '.[].databaseId')"
  [ -n "$run" ] || fail "GitHub has not built this commit. Ask for it: gh workflow run release.yml"
  rm -rf "${out:?}/${commit:?}"
  gh run download "$run" --name "$name" --dir "$out/$commit"
  ask_github "$built"
fi
cp "$built" "$program"
# GitHub does not keep it.
chmod 755 "$program"
codesign --force --sign "$SIGN" --identifier io.github.manurueda.chispa --options runtime --timestamp \
  --entitlements scripts/release.entitlements "$program"
codesign --verify --strict "$program"
[ "$SIGN" = - ] || ask_github "$program"
[ "$("$program" --version)" = "chispa $version" ] || fail "it says that it is another version"

# Whoever has the last one has to take this one, or they never get another one. That is the last by its number, because
# one that we took back is not the latest for GitHub, and somebody has it.
releases="$(gh release list --exclude-drafts --limit 1000 --json tagName --jq '.[].tagName')"
last="$(echo "$releases" | sort -V | tail -n 1)"
newest="$(printf '%s\n' "$last" "v$version" | sort -V | tail -n 1)"
[ "$last" != "v$version" ] && [ "$newest" = "v$version" ] || fail "$version is not newer than $last"
if [ -n "$last" ] && [ "$SIGN" != - ]; then
  gh release download "$last" --pattern "$name" --output "$out/last" --clobber
  requirement="$(codesign --display --requirements - "$out/last" 2>/dev/null | sed -n 's/^designated => //p')"
  [ -n "$requirement" ] || fail "nobody has signed $last"
  codesign --verify --strict -R="$requirement" "$program" || fail "whoever has $last would not take it"
fi

if [ "$what" != --publish ]; then
  echo "$program is ready, and nobody has heard of it. --publish does the rest."
  exit
fi
ditto -c -k "$program" "$out/for-apple.zip"
xcrun notarytool submit "$out/for-apple.zip" --keychain-profile "$NOTARY_PROFILE" --wait
codesign --verify --strict -R=notarized --check-notarization "$program" || fail "Apple does not know it"
(cd "$out" && shasum -a 256 "$name" > "$name.sha256")
# It is there with its files and its tag, or not at all.
gh release create "v$version" "$program" "$program.sha256" "$out/$commit"/licences* --target "$commit" \
  --title "Chispa $version" --notes-file "$out/notes.md" --latest
