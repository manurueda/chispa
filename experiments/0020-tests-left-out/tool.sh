# Only to measure: `. tool.sh` compiles the tool and puts it in the place of the linker.
export CARGO_TERM_COLOR=never
CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
    cargo build --locked --release -q -p chispa-reach --example measure
mkdir -p "$HOME/bin"
cp target/release/examples/measure "$HOME/bin/measure"
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=$HOME/bin/measure
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=$HOME/bin/measure
# What is for a Mac is noted and not linked: the tool finds this `cc`, which leaves an empty file.
mkdir -p "$HOME/empty"
cp .github/pretend.sh "$HOME/empty/cc"
printf '#!/bin/sh\nPATH="$HOME/empty:$PATH" exec "$HOME/bin/measure" "$@"\n' > "$HOME/bin/measure-only"
chmod +x "$HOME/empty/cc" "$HOME/bin/measure-only"
export CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER=$HOME/bin/measure-only
