#!/bin/bash
# Only to measure: starts a test program for Cargo, and writes what it says, how it ends and which files it looks for.
name=$(basename "$1")
mkdir -p "$REPLAY_OUT"
# For whoever starts it again in the same way.
{ export -p; printf 'cd %q\nprogram=%q\n' "$PWD" "$(realpath "$1")"; } > "$REPLAY_OUT/$name.start"
# A mutant can ask for all the memory, and then the machine ends.
ulimit -v 8000000
start=$(date +%s%N)
if [ -n "$REPLAY_TRACE" ]; then
    timeout "${REPLAY_PATIENCE:-240}" strace -f -qq -y -s 0 -e trace=%file \
        -o "$REPLAY_OUT/$name.trace" "$@" > "$REPLAY_OUT/$name.said" 2>&1
else
    timeout "${REPLAY_PATIENCE:-240}" "$@" > "$REPLAY_OUT/$name.said" 2>&1
fi
code=$?
echo "$code $(( ($(date +%s%N) - start) / 1000000 )) $PWD" > "$REPLAY_OUT/$name.end"
exit $code
