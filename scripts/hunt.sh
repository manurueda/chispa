#!/bin/bash
# Looks for wrong answers of our cache and of `chispa test`, as GitHub does every night (.github/workflows/referee.yml).
#
#   scripts/hunt.sh 40 20261224          for 40 minutes, with this seed and the next ones
#   scripts/hunt.sh repeat 51616732716   repeats here what that run on GitHub found
#   scripts/hunt.sh compare 40 20261224  compares `chispa test` with `cargo test`: compare_answers.py
#   scripts/hunt.sh build                only compiles what hunts
#
# NEWEST_RUST=1.101.0 in front of any of them builds the projects of the referee with that Rust, which has to be there.
#
# There are two hunts at once: one builds as people do, which is incrementally, and the other one as CI. What they say is
# in the folder `reports`, and so are the steps that repeat what is wrong.
set -euo pipefail
cd "$(dirname "$0")/.."
wrapper="$PWD/target/release/chispa-rustc"
referee="$PWD/target/release/chispa-referee"

# The projects of the referee say which Rust they are for with our rust-toolchain.toml, which is compiled into it. No
# variable changes that, because it gives nothing of what is around it to what it starts. So with NEWEST_RUST the file has
# that version while we compile, and the compiler goes on being ours.
build() {
  local ours status=0
  ours="$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)"
  if [ -n "${NEWEST_RUST:-}" ]; then sed -i.ours "s/^channel = .*/channel = \"$NEWEST_RUST\"/" rust-toolchain.toml; fi
  RUSTUP_TOOLCHAIN="$ours" cargo build --release --locked -p chispa -p chispa-cache -p chispa-referee || status=$?
  put_back
  return "$status"
}

put_back() {
  [ -f rust-toolchain.toml.ours ] || return 0
  mv rust-toolchain.toml.ours rust-toolchain.toml
  # Without this it would look older than what was compiled with the other one.
  touch rust-toolchain.toml
}
# Also if somebody presses Ctrl-C while it compiles.
trap put_back EXIT

# Compiles what somebody has changed since the last time, or the programs of before would hunt and say that nothing
# differs. On GitHub another machine has compiled them for all the others.
renew() {
  local it
  if [ -z "${GITHUB_ACTIONS:-}" ]; then build; return; fi
  for it in "$@"; do if [ ! -x "$it" ]; then build; return; fi; done
}

repeat() {
  local from="reports/$1" failed=0
  [ -d "$from" ] || gh run download "$1" --dir "$from"
  if [ -z "$(find "$from" -name '*.json')" ]; then echo "There is nothing to repeat in $from." >&2; return 1; fi
  build
  twin
  while IFS= read -r report; do
    echo "== $report"
    # The other toolchain was in another computer.
    sed "s|\"other_rust\": \".*\"|\"other_rust\": \"$PWD/target/twin\"|" "$report" > target/report.json
    "$referee" replay target/report.json --wrapper "$wrapper" || failed=1
  done < <(find "$from" -name '*.json')
  return "$failed"
}

# The differences that it does not count are in crates/chispa-referee/README.md.
system() {
  cat <<END
{
  "name": "cache",
  "env": { "RUSTC_WRAPPER": "$wrapper", "CARGO_INCREMENTAL": "$1", "CHISPA_SESSION_COST": "0" },
  "known": ["bytes libmacros", "bytes /app", "bytes /tool", "bytes libwords", "bytes /fetched/ build_script_build"]
}
END
}

# Another toolchain that says the same version, as two copies of one do. The compiler writes where the sources of the
# standard library are, and only one of the two has them.
twin() {
  local here sources=target/twin/lib/rustlib/src
  # Of the Rust that the projects of the referee are for.
  here="$(rustc ${NEWEST_RUST:+"+$NEWEST_RUST"} --print sysroot)"
  rm -rf target/twin
  mkdir -p target
  if [ "$(uname)" = Darwin ]; then
    # It takes no room, and nothing of the other one changes.
    cp -Rc "$here" target/twin
  else
    cp -Rl "$here" target/twin 2> /dev/null || { rm -rf target/twin; cp -R "$here" target/twin; }
  fi
  if [ -e "$sources" ]; then
    rm -rf "${sources:?}"
  else
    mkdir -p "$sources/rust/library/std/src"
    : > "$sources/rust/library/std/src/lib.rs"
  fi
}

hunt() {
  local name="$1" incremental="$2" seed="$3" without=""
  # Only macOS lets us fill a disk of our own without being root.
  [ "$(uname)" = Darwin ] || sudo --non-interactive true 2> /dev/null || without=full-disk
  system "$incremental" > "target/$name-cache.json"
  # In the place of this shell, so that whoever stops this one stops the referee.
  exec "$referee" run --system "target/$name-cache.json" --without "$without" --seed "$seed" --minutes "$minutes" \
    --other-rust "$PWD/target/twin" --out "reports/$name.json" > "reports/$name.txt" 2> "reports/$name.log"
}

# What a person reads first, on GitHub or here.
tell() {
  local name="$1" status="$2" said="it could not judge"
  [ "$status" != 0 ] || said="nothing differs"
  [ "$status" != 1 ] || said="something is wrong"
  echo "## $name: $said"
  echo '```'
  tail -n 60 "reports/$name.txt"
  [ "$status" -le 1 ] || tail -n 20 "reports/$name.log"
  echo '```'
  if [ "$status" = 1 ] && [ -n "${GITHUB_RUN_ID:-}" ]; then echo "To repeat it: \`${NEWEST_RUST:+NEWEST_RUST=$NEWEST_RUST }scripts/hunt.sh repeat $GITHUB_RUN_ID\`"; fi
}

# Its own last lines say what was wrong and how to repeat it.
compare() {
  local ours
  ours="$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)"
  renew target/release/chispa
  mkdir -p reports
  echo "## \`chispa test\` next to \`cargo test\`" >> "${GITHUB_STEP_SUMMARY:-/dev/null}"
  python3 scripts/compare_answers.py "$2" --minutes "$1" --rust "${NEWEST_RUST:-$ours}" |
    tee reports/compare.txt | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
}

case "$1" in
  compare) compare "$2" "$3"; exit ;;
  build) build; exit ;;
  repeat) repeat "$2"; exit ;;
esac

minutes="$1"
seed="$2"
mkdir -p reports target
twin
renew "$wrapper" "$referee"
hunt incremental 1 "$seed" & first=$!
# No hunt gets to so many seeds, so each one has its own.
hunt usual 0 "$((seed + 500))" & second=$!
# bash has what it leaves behind ignore Ctrl-C. So we ask both to stop, and wait until they have put away what they made.
# Whoever presses it again does not wait.
stop() {
  trap - INT TERM HUP
  kill "$first" "$second" 2> /dev/null || true
  wait
  exit 130
}
trap stop INT TERM HUP
failed=0
for it in "incremental $first" "usual $second"; do
  status=0
  wait "${it#* }" || status=$?
  [ "$status" = 0 ] || failed=1
  tell "${it% *}" "$status" | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
done
exit "$failed"
