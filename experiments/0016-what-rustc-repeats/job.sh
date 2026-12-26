#!/bin/bash
# What the machine of GitHub does for experiment 0016, from the top of the repository: job.sh PART...
# Each PART is "WHAT PROJECT MINUTES [EDIT...]", as repeats.py takes them. The results go to `out`.
set -u
here=$(dirname "$(realpath "$0")")
work=$(mktemp -d) || exit 1
mkdir -p out
rustup toolchain install 1.100.1 --profile minimal > /dev/null 2>&1
cargo install -q --git https://github.com/rust-lang/measureme summarize 2>&1 | tail -3
if [[ "$*" == *bytes* ]]; then
  sudo apt-get install -qq "linux-tools-$(uname -r)" linux-tools-common libc6-dbg > /dev/null 2>&1
  sudo sysctl -q kernel.perf_event_paranoid=-1 kernel.kptr_restrict=0
  perf --version
fi
for part in "$@"; do
  # shellcheck disable=SC2086 # The part is several words.
  set -- $part
  echo "=== $part, at $SECONDS s"
  python3 "$here/repeats.py" "$work" workloads "$@" || echo "FAILED: $part"
  cp "$work"/*.jsonl.gz out/
done
echo "=== the end, at $SECONDS s"
