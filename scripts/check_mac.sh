#!/bin/bash
# What only a Mac can say of a commit, on the Mac of whoever makes a release. scripts/release.sh --publish reads what it said.
#
#   scripts/check_mac.sh             all the parts, for the last commit here. It takes hours
#   scripts/check_mac.sh cache hunt  only these, for example because they were bad
#   scripts/check_mac.sh --missing   the parts that are not good yet for this commit, and it runs nothing
#   scripts/check_mac.sh --parts     all of them, for .github/workflows/mac.yml, so that there is one list
#   scripts/check_mac.sh --rusts     the versions of Rust that it needs, besides the one in rust-toolchain.toml
#
# Somebody is working on that Mac. So it has the lowest priority and four threads, and does one thing after another. It
# works in a folder of its own, which it deletes, and it installs nothing. The Chispa that is there, what that one keeps, the
# settings of Cargo and the versions of Rust stay as they are.
#
# What each part said stays in target/mac/COMMIT: a line in `said`, and all of it in `PART.log`.
set -u
parts="people cache command rest older hunt"
older_layout=1.96.0

fail() { echo "error: $1" >&2; exit 1; }
cd "$(dirname "$0")/.." || exit 1
commit="$(git rev-parse HEAD)" || exit 1
notes="$PWD/target/mac/$commit"

case "${1:-}" in
  --parts) echo "[\"${parts// /\", \"}\"]"; exit ;;
  --rusts) echo "$older_layout stable"; exit ;;
  --missing)
    left=
    for part in $parts; do grep -qs "^$part: good" "$notes/said" || left="$left $part"; done
    echo "${left# }"
    exit ;;
  -*) fail "there is no $1" ;;
esac
for part; do
  case " $parts " in *" $part "*) ;; *) fail "there is no part $part, only $parts" ;; esac
done
[ $# -gt 0 ] || set -- $parts

# Nothing of what somebody has in their variables changes what is tried.
for it in $(compgen -e | grep -E '^(CARGO|RUST|CHISPA|GIT_)' | grep -v '^RUSTUP_HOME$') CI; do unset "$it"; done
export RUSTUP_AUTO_INSTALL=0 CARGO_BUILD_JOBS=4 RUST_TEST_THREADS=4 CHISPA_UPDATE=off
for it in "$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)" "$older_layout" stable; do
  rustup run "$it" cargo clippy --version > /dev/null 2>&1 ||
    fail "this needs Rust $it, and installs nothing by itself: rustup toolchain install $it --profile minimal --component clippy"
done

# It is not below the home of anybody, because Cargo reads the settings of all the folders above. The place that macOS has
# for this has 49 bytes already, and the path of a socket cannot have more than 104.
# On a full disk, or in a sandbox, there is no such folder. Then this ends here. `cd ""` is no error in the bash of macOS,
# so in one line with it, `folder` would be this repository, and we delete it at the end.
folder="$(mktemp -d /tmp/check.XXXXXX)" && folder="$(cd "$folder" && pwd -P)" || fail "there is no place in /tmp to work in"
clean() {
  cd /
  # Whatever somebody changes above, nothing else than that is ended or deleted.
  case "$folder" in /tmp/check.?* | /private/tmp/check.?*) ;; *) return ;; esac
  # Whoever confirms behind goes on when the command is over. These are the programs that we have built there.
  pkill -f "^$folder/"
  # A hunt that was stopped leaves the disk that it had filled.
  mount | sed -n "s,.* on \($folder/.*\) (.*,\1,p" | while read -r disk; do hdiutil detach -quiet -force "$disk"; done
  # Some tests make folders where nobody can write.
  find "$folder" -type d ! -perm -700 -exec chmod u+rwx {} \; 2> /dev/null
  rm -rf "${folder:?}"
}
trap clean EXIT
trap 'exit 130' INT TERM HUP
renice -n 19 $$ > /dev/null

mkdir -p "$notes" "$folder/out" "$folder/tmp"
copy() { git clone -q --no-hardlinks --no-checkout "$1" "$2" && git -C "$2" checkout -q --detach "$commit"; }
copy "$PWD" "$folder/work" && cd "$folder/work" || exit 1
# So that it does not read theirs. All that Cargo downloads goes there too, and so does what the tests leave for a moment.
export CARGO_HOME="$folder/cargo" TMPDIR="$folder/tmp"

cargo() { command cargo --config .github/cargo.toml "$@"; }
tests() { cargo test --locked --no-fail-fast "$@"; }

part_cache() { CHISPA_OLDER_RUST=$older_layout tests -p chispa-cache -p chispa-link; }
part_command() { tests -p chispa -p chispa-engine; }
part_rest() {
  tests --workspace --exclude chispa --exclude chispa-engine --exclude chispa-cache --exclude chispa-link \
    --exclude chispa-referee
}
part_older() { CHISPA_OLDER_RUST=stable tests -p chispa-cache --test older; }

# Two at once, with two compilers each, and with other edits each day. The long hunts are those of the nights, on Linux.
# Then one asks the command, with the Rust that we pin: with an older one `quick` has Cargo build after each edit. Only on
# a Mac does it take what tests have said in another worktree.
part_hunt() {
  local seed ours status=0
  seed="$(date +%Y%m%d)"
  ours="$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)"
  { scripts/hunt.sh build && scripts/hunt.sh 15 "$seed"; } || status=1
  cargo build --locked -p chispa || return 1
  RUSTUP_TOOLCHAIN="$ours" python3 scripts/hunt_answers.py target/debug/chispa --minutes 15 --lanes 2 \
    --seed "${seed}0000" --folder "$folder/answers" || status=1
  return $status
}

# What people get, used as they would: built as a release, and then in new worktrees of this repository. That is a clone of
# its own. A guard that gave our tests the variables of Git had them change the settings of the repository, and then no
# other part worked there.
part_people() {
  local status=0 chispa="$folder/out/chispa" said="$folder/out/said" code it
  bad() { echo "BAD: $*"; status=1; }
  # ask CODE COMMAND...: Chispa has to end with this code.
  ask() {
    local expected=$1; shift
    "$chispa" "$@" > "$said" 2>&1; code=$?
    tail -n 8 "$said"; echo "=> $* ends with $code"
    [ "$code" = "$expected" ] || bad "$* had to end with $expected"
  }
  copy "$PWD" "$folder/theirs" && cd "$folder/theirs" || return 1
  git config user.name somebody
  git config user.email somebody@example.com
  git config commit.gpgsign false
  cp .git/config "$folder/out/config"
  cargo build --release --locked -p chispa || return 1
  cp target/release/chispa "$chispa"
  # A hook starts the `chispa` that any shell finds. That can be the one of whoever uses this Mac, or none, and then the
  # guard lets everything through.
  export CHISPA_HOME="$folder/home" CHISPA_CACHE_DIR="$folder/cache" PATH="$folder/out:$PATH"
  [ "$(command -v chispa)" = "$chispa" ] || bad "the guard would start another chispa"
  ask 0 --version
  for it in plain one two; do
    git worktree add -q --detach "$folder/$it" HEAD || return 1
    cd "$folder/$it" || return 1
    [ $it = plain ] || export RUSTC_WRAPPER="$chispa"
    SECONDS=0
    cargo test --workspace --locked --no-run || bad "$it does not compile"
    echo "=> $it took $SECONDS s"
  done
  # What came from the cache works.
  tests -p chispa-verdict -p chispa-edge -p chispa-store -p chispa-link -p chispa-image -p chispa-permits ||
    bad "tests fail with what came from the cache"
  unset RUSTC_WRAPPER

  local two=(-p chispa-verdict -p chispa-store)
  ask 0 doctor
  ask 0 test "${two[@]}"
  ask 0 wait
  grep -q CONFIRMED "$said" || bad "it is not confirmed"
  ask 0 test "${two[@]}"
  printf '\n#[test]\nfn this_one_fails() {\n    assert_eq!(1, 2);\n}\n' >> crates/chispa-store/tests/processes.rs
  ask 101 test "${two[@]}"
  grep -q this_one_fails "$said" || bad "it does not say which test fails"
  "$chispa" wait > "$said" 2>&1 && bad "a test that fails is confirmed as good"
  git checkout -q .
  ask 0 test "${two[@]}"
  "$chispa" wait --json | python3 -c 'import json, sys; json.load(sys.stdin)' || bad "wait --json"
  ask 0 guard install
  # The guard has stock Rust run all our tests, and many of them use Git. This is a linked worktree, where Git says to its
  # hooks which repository it is.
  echo "// One more line" >> crates/chispa-store/src/lib.rs
  git commit -qam "One more line" || bad "the guard does not let a good commit through"
  [ "$(git log --format=%an:%s "$commit"..HEAD)" = "somebody:One more line" ] || bad "something else was committed"
  ask 0 guard remove
  ask 0 cache
  diff "$folder/out/config" "$folder/theirs/.git/config" || bad "somebody has changed the settings of the repository"
  # They take some gigabytes.
  cd "$folder" && rm -rf "${folder:?}/theirs" "${folder:?}/plain" "${folder:?}/one" "${folder:?}/two"
  return $status
}

# A Mac has no `timeout`. This one ends all that the command has started, also if somebody stops us.
# Whoever starts this script with `&` has Ctrl-C ignored in all that it starts, and no shell can undo that. Some tests press
# it, also those that the guard has run, so here everything gets it back.
limited() {
  perl -e '
    my $seconds = shift; my $child = fork;
    if (!$child) { setpgrp(0, 0); $SIG{INT} = $SIG{QUIT} = "DEFAULT"; exec @ARGV; exit 127 }
    my $stop = sub { kill "TERM", -$child; sleep 5; kill "KILL", -$child; exit shift };
    $SIG{ALRM} = sub { print STDERR "$seconds seconds are over\n"; $stop->(124) };
    $SIG{$_} = sub { $stop->(130) } for "INT", "TERM", "HUP";
    alarm $seconds; waitpid $child, 0; exit($? & 127 ? 128 + ($? & 127) : $? >> 8)' "$@" < /dev/null
}

# run PART: in a shell of its own, so that nothing of it is left for the next one.
run() {
  local part=$1 began code log="$notes/$1.log" word=good
  began=$(date +%s)
  limited 18000 bash -c "folder=\$1 older_layout=\$2 commit=\$3; $(declare -f copy cargo tests "part_$part"); part_$part" bash \
    "$folder" "$older_layout" "$commit" > "$log" 2>&1
  code=$?
  [ $code != 130 ] || exit 130
  # What a hunt found can be repeated with its report.
  [ ! -d reports ] || cp -R reports "$notes/"
  [ $code = 0 ] || { word="bad, it ends with $code"; status=1; }
  # The new line goes in the place of the one before.
  { grep -v "^$part: " "$notes/said" 2> /dev/null
    echo "$part: $word, $(($(date +%s) - began)) s, $(grep -acE '^test .* ok$' "$log") tests pass"; } > "$notes/said.new"
  mv "$notes/said.new" "$notes/said"
  tail -n 1 "$notes/said"
  grep -aE '^test .* FAILED$|^BAD' "$log" | sort -u | head -n 20
}

status=0
# Which Mac it was. Another one could say something else.
{ uname -mrs; sw_vers; csrutil status; for it in "$older_layout" stable; do rustup run "$it" rustc -V; done; rustc -V; } \
  > "$notes/machine" 2>&1
echo "$commit, with its logs in $notes"
for part; do run "$part"; done
exit $status
