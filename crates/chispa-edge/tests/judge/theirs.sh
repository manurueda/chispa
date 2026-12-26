#!/usr/bin/env bash
# theirs.sh FOLDER: makes the rustc of https://github.com/rust-lang/rust/pull/156940, for theirs.rs. The folder must not
# exist. It took 9 minutes on a machine of GitHub with Linux. Then it is FOLDER/build/host/stage1/bin/rustc.
set -euo pipefail
folder=$1
commit=4bd023d42f6c69d4a48ba7f03df79a3852a8bb44
git init -q "$folder"
cd "$folder"
git fetch -q --filter=blob:none --shallow-since=2026-10-15 https://github.com/rust-lang/rust "$commit"
git remote add origin https://github.com/rust-lang/rust
git config remote.origin.promisor true
git config remote.origin.partialclonefilter blob:none
git checkout -q FETCH_HEAD
cat > bootstrap.toml <<'END'
change-id = "ignore"
[llvm]
download-ci-llvm = true
[build]
docs = false
extended = false
[rust]
channel = "nightly"
incremental = false
debug = false
END
# Bootstrap thinks that a machine of GitHub is one of its own.
env -u GITHUB_ACTIONS -u CI python3 x.py build --stage 1 library
