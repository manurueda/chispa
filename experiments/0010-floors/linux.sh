#!/bin/bash
# Measures the floors on Linux: `experiments/0010-floors/linux.sh OUT [OPTIONS OF floors measure]`, from the top of the
# repository. It wants sudo, for a small disk with XFS in a file: ext4 cannot clone.
set -euo pipefail
unset CI
out=$1
shift
command -v mkfs.xfs > /dev/null || sudo apt-get install -y -q xfsprogs > /dev/null
place=$(mktemp -d)
truncate -s 2G "$place/disk"
mkfs.xfs -q "$place/disk"
mkdir "$place/clones"
sudo mount -o loop "$place/disk" "$place/clones"
trap 'sudo umount "$place/clones" && rm -r "${place:?}"' EXIT
sudo chown "$(id -u)" "$place/clones"
cargo build --release --locked -p floors
# The machine has just compiled, and it still writes that to its disk.
sync
sleep 60
target/release/floors measure --out "$out" --clones "$place/clones" "$@"
target/release/floors table "$out"
