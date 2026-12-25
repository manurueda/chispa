#!/bin/bash
# Cargo starts each test program with this (CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER), so that the projects of the
# tests have an older Rust, the one of CHISPA_OLDER_RUST. The tests themselves are compiled with ours.
set -e
# These are about what `quick` knows without Cargo, and for that it needs one that is not older than 1.100.
case ${1##*/} in again-* | costs-* | layout-*) exit ;; esac
# The tests start Cargo too, and `quick` leaves a project alone if somebody else says who starts its tests.
unset CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER
RUSTUP_TOOLCHAIN=${CHISPA_OLDER_RUST:?} exec "$@"
