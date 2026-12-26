#!/usr/bin/env bash
# run.sh FOLDER [COMMITS]: what the last commits of twelve public projects left as it was. From the root of this repository.
set -uo pipefail
folder=$1 commits=${2:-400}
mkdir -p "$folder" crates/chispa-edge/examples
cp experiments/0015-edits-that-stop-at-the-edge/history.rs crates/chispa-edge/examples/history.rs
cargo build --release --locked -p chispa-edge --example history || exit 1
rm crates/chispa-edge/examples/history.rs
tool=$(ls -t target/release/examples/history target/release/build/chispa-edge/*/out/history 2> /dev/null | head -1)
for project in tokio-rs/tokio helix-editor/helix BurntSushi/ripgrep rust-lang/rust-analyzer rust-lang/cargo astral-sh/ruff \
    astral-sh/uv nushell/nushell tokio-rs/axum hyperium/hyper serde-rs/serde clap-rs/clap; do
    name=${project#*/}
    [ -d "$folder/$name" ] ||
        git clone -q --single-branch --shallow-since=2024-06-01 "https://github.com/$project" "$folder/$name" || continue
    echo "$project $(git -C "$folder/$name" rev-parse HEAD)"
    "$tool" "$folder/$name" "$commits" > "$folder/$name.txt"
    grep COUNT "$folder/$name.txt" || echo "NOT ALL OF IT: $project, $(grep -c CRATE "$folder/$name.txt")"
done
