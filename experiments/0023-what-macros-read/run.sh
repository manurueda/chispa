#!/bin/bash
# run.sh TREE COMMIT OUT: what macros and build scripts look at that nobody was told of, on this machine.
#
# TREE is a clone of Chispa, which is only read, and COMMIT the one to use. The tables go to OUT. Everything else is in one new
# folder, which goes away at the end: the copy of the tree with the spy, the crates, what Cargo downloads and our cache.
#
# It needs Git, Perl, Python 3.9, a C compiler, the network, 8 GB of free disk, and the Rust of COMMIT, installed with rustup. It
# installs nothing. It gives up after 12 minutes, or if its folder takes more than 4 GB. Only a Mac with an Apple processor
# shows what macros and scripts do. Anywhere else the lists are empty, and they say so.
set -uo pipefail

[ $# = 3 ] || { sed -n '2,9s/^# \{0,1\}//p' "$0"; exit 2; }
MINUTES=12
GIGABYTES=4
ours=$(dirname "$0") && ours=$(cd "$ours" && pwd -P) || exit 1
tree=$(cd "$1" && pwd -P) || exit 1
mkdir -p "$3" && out=$(cd "$3" && pwd -P) || exit 1

# Nothing of the person who runs this: neither the settings of their Git, nor the repository of a hook.
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_OBJECT_DIRECTORY GIT_COMMON_DIR GIT_PREFIX CDPATH
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
commit=$(git -C "$tree" rev-parse --verify "$2^{commit}") || exit 1
rust=$(git -C "$tree" show "$commit:rust-toolchain.toml" | sed -n 's/^channel = "\(.*\)"$/\1/p')
[ -n "$rust" ] || { echo "rust-toolchain.toml does not say which Rust"; exit 1; }

case "$(uname -s) $(uname -m)" in
  "Darwin arm64") host=aarch64-apple-darwin; should_see=true ;;
  "Linux x86_64") host=x86_64-unknown-linux-gnu; should_see=false ;;
  "Linux aarch64") host=aarch64-unknown-linux-gnu; should_see=false ;;
  *) echo "nobody has tried this on $(uname -s) $(uname -m)"; exit 1 ;;
esac
# Its programs by their path. If one goes through rustup, it may install what is missing.
toolchain=${RUSTUP_HOME:-$HOME/.rustup}/toolchains/$rust-$host
[ -x "$toolchain/bin/cargo" ] || { echo "Rust $rust is not installed here, and this installs nothing"; exit 1; }
toolchain=$(cd "$toolchain" && pwd -P) || exit 1
python=$(command -v python3) || { echo "there is no python3"; exit 1; }

renice -n 19 -p $$ > /dev/null

place=$(mktemp -d "${TMPDIR:-/tmp}/chispa-0023.XXXXXX") && place=$(cd "$place" && pwd -P) || exit 1
running=
clean() {
  cd / || return
  # It ends what it has started, and then itself.
  [ -z "$running" ] || { kill -TERM "$running" 2> /dev/null; wait "$running" 2> /dev/null; }
  # What our cache leaves for later is over in a moment, and only it can be running there.
  local tries=0
  while [ $tries -lt 20 ] && pgrep -f "$place/bin/chispa" > /dev/null 2>&1; do sleep 0.5; tries=$((tries + 1)); done
  rm -rf "${place:?}" || echo "this folder is still there: $place"
}
trap clean EXIT
trap 'exit 130' INT TERM HUP

free=$(df -Pk "$place" | awk 'NR == 2 { print int($4 / 1048576) }')
[ "$free" -ge 8 ] || { echo "there are only $free GB free"; exit 1; }

mkdir "$place/tree" "$place/tmp" "$place/home" "$place/cargo" "$place/work" "$place/worktrees" || exit 1
path=$toolchain/bin:/usr/bin:/bin:/usr/sbin:/sbin
# Who starts from here gets these variables and no others. The names of those of a person would be in the lists.
alone=(env -i "PATH=$path" "HOME=$place/home" "TMPDIR=$place/tmp" "CARGO_HOME=$place/cargo" LANG=en_US.UTF-8
  GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 CARGO_BUILD_JOBS=4 CARGO_TERM_COLOR=never)
# Our cache. It keeps nothing for later once a build is over, and compiles nothing again only to compare.
cached=("CHISPA_HOME=$place/chispa" "CHISPA_SPY=$place/work/spy" CHISPA_UPDATE=off CHISPA_CHECKS=0
  CHISPA_SESSION_COST=1000000000 CHISPA_CACHE_LIMIT=3GB)

say() { echo; echo "=== $* (at $SECONDS s)"; }

# room WHAT: how much the folder takes. The copies that a Mac makes for our cache count here, and on its disk they do not.
most=0
room() {
  local now
  now=$(du -sm "$place" 2> /dev/null | awk '{ print $1 }')
  [ "$now" -le "$most" ] || most=$now
  echo "after $1: $now MB, of which"
  (cd "$place" && du -sm cargo chispa worktrees/* 2> /dev/null)
}

# limit SECONDS COMMAND...: ends the command, and all that it has started, when its time is over or our folder is too large.
limit() {
  local seconds=$1 left=$((MINUTES * 60 - SECONDS)); shift
  [ "$left" -gt 0 ] || { echo "the $MINUTES minutes are over"; return 124; }
  [ "$seconds" -lt "$left" ] || seconds=$left
  perl -e '
    use POSIX ":sys_wait_h";
    my ($seconds, $folder, $kilobytes) = splice(@ARGV, 0, 3);
    my $child = fork;
    die "it cannot start: $!\n" unless defined $child;
    if (!$child) { setpgrp(0, 0); exec @ARGV; exit 127 }
    sub stop {
      my ($why, $code) = @_;
      print STDERR "$why\n";
      kill "TERM", -$child; sleep 3; kill "KILL", -$child; waitpid $child, 0;
      exit $code;
    }
    $SIG{INT} = $SIG{TERM} = $SIG{HUP} = sub { stop("somebody stops it", 130) };
    my ($end, $look) = (time + $seconds, time + 15);
    while (waitpid($child, WNOHANG) == 0) {
      stop("$seconds seconds are over", 124) if time >= $end;
      if (time >= $look) {
        # Files come and go while it looks.
        my ($size) = split " ", `du -sk "$folder" 2> /dev/null`;
        stop("$folder takes $size kB, which is too much", 125) if $size > $kilobytes;
        $look = time + 15;
      }
      select undef, undef, undef, 0.1;
    }
    exit($? & 127 ? 128 + ($? & 127) : $? >> 8)' "$seconds" "$place" $((GIGABYTES * 1048576)) "$@" &
  # While it waits like this, whoever stops this script is heard at once.
  running=$!
  wait "$running"
  local code=$?
  running=
  return $code
}

bad=
trouble() { echo "TROUBLE: $*"; bad="$bad; $*"; }

say "Chispa ${commit:0:12} with a spy, for $host with Rust $rust"
git -C "$tree" archive "$commit" | tar -x -C "$place/tree" || exit 1
"$python" -I "$ours/spy.py" "$place/tree" || exit 1
cd "$place/tree" || exit 1
limit 420 "${alone[@]}" CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p chispa > "$place/work/chispa.txt" 2>&1 ||
  { tail -40 "$place/work/chispa.txt"; echo "Chispa does not build"; exit 1; }
chispa=$place/bin/chispa
# The rest of that takes room, and so do its downloads, of which the crates need few.
mkdir "$place/bin" && mv target/debug/chispa "$chispa" && cd "$place" && rm -rf "${place:?}/tree" "${place:?}/cargo" || exit 1
room 'Chispa'

say 'the crates, in two worktrees of one repository'
one=$place/worktrees/one two=$place/worktrees/two
"$python" -I "$ours/make.py" "$one" "$place/work/subjects.json" || exit 1
somebody=(-c user.name=somebody -c user.email=somebody@example.com -c init.defaultBranch=main)
{
  git "${somebody[@]}" init -q "$one" && git -C "$one" add -A && git -C "$one" "${somebody[@]}" commit -qm 'All of them' &&
    git -C "$one" "${somebody[@]}" tag -am 'A version' v0.1.0 && git -C "$one" worktree add -q "$two" -b two
} || exit 1
cd "$one" || exit 1
limit 180 "${alone[@]}" cargo fetch --locked --target $host > "$place/work/fetch.txt" 2>&1 ||
  { tail -40 "$place/work/fetch.txt"; echo "the downloads fail"; exit 1; }

# build NUMBER FOLDER: with plain Cargo and our cache. If a crate fails, the others go on.
build() {
  say "the folder $(basename "$2")"
  cd "$2" || return
  local started=$SECONDS from=0 journal=$place/chispa/cache/journal
  [ -f "$journal" ] && from=$(wc -c < "$journal")
  limit 300 "${alone[@]}" "${cached[@]}" "RUSTC_WRAPPER=$chispa" cargo build --locked --offline --workspace --keep-going \
    > "$place/work/build-$1.txt" 2>&1 || { tail -60 "$place/work/build-$1.txt"; trouble "the folder $1 does not build"; }
  tail -c +$((from + 1)) "$journal" > "$place/work/journal-$1"
  took=$((SECONDS - started))
  room "the folder $1"
}
took=0
build 1 "$one"; took_one=$took

say 'each macro twice in the same folder, without our cache, to see whether it goes by chance'
cd "$one" || exit 1
packages=()
for package in macro-*; do packages+=(-p "$package"); done
for time in 1 2; do
  # To touch the sources would not do: `git-version` compiles the index of Git into the crate, and that has their dates.
  limit 60 "${alone[@]}" cargo clean --locked --offline "${packages[@]}" > "$place/work/clean-$time.txt" 2>&1 ||
    trouble "Cargo does not clean before time $time"
  limit 120 "${alone[@]}" CARGO_INCREMENTAL=0 cargo build --locked --offline --workspace --keep-going \
    > "$place/work/twice-$time.txt" 2>&1 || trouble "time $time without our cache fails"
  for library in target/debug/libmacro_*.rlib; do
    name=${library##*/lib}
    echo "$(cksum < "$library" | tr ' ' '-') ${name%.rlib}"
  done > "$place/work/twice-$time"
done

# What the second one can get is in the cache, and not here.
rm -rf "${one:?}/target"
build 2 "$two"; took_two=$took

say 'the tables'
developer=$(xcode-select -p 2> /dev/null)
case $host in
  *darwin) system="macOS $(sw_vers -productVersion) ($(sw_vers -buildVersion)), $(uname -m)" ;;
  *) system="Linux, $(uname -m)" ;;
esac
"$python" -I - "$place" "$toolchain" "$path" "$developer" "$HOME" "$(hostname)" "$system" "$rust" "$commit" "$should_see" \
  "$took_one" "$took_two" "$most" <<'PYTHON' || exit 1
import datetime, json, os, sys
place, toolchain, path, developer, home, machine, system, rust, commit, should_see, one, two, megabytes = sys.argv[1:]
registries = f'{place}/cargo/registry/src'
about = {
    'place': place, 'toolchain': toolchain, 'path': path, 'developer': developer,
    'registries': os.listdir(registries) if os.path.isdir(registries) else [],
    'private': [home, place, machine, '/var/folders/'], 'should_see': should_see == 'true',
    'date': datetime.date.today().isoformat(), 'rust': f'Rust {rust}', 'system': system, 'commit': commit,
    'seconds': {'one': int(one), 'two': int(two)}, 'megabytes': int(megabytes),
}
with open(f'{place}/work/about.json', 'w') as file:
    json.dump(about, file)
PYTHON
"$python" -I "$ours/table.py" "$place/work" "$out" || trouble 'the tables are not good'

say "it ends, with $most MB in its folder at most${bad:+, and with trouble$bad}"
[ -z "$bad" ]
