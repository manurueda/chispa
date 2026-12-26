#!/bin/bash
# levels.sh: what a panic says with each amount of debug information, what it costs to go back, and what a profile for
# debuggers gets if the usual one has less.
set -eu
place="$(mktemp -d)"
cd "$place"
cargo +1.100.1 init -q --name levels .
cat > src/main.rs <<'RUST'
fn third(value: Option<u8>) -> u8 {
    value.expect("nothing there")
}

fn second() -> u8 {
    third(std::env::args().nth(5).map(|_| 1))
}

fn main() {
    println!("{}", second());
}
RUST
levels=(true '"line-tables-only"' false)
for level in "${levels[@]}"; do
  cargo +1.100.1 build -q --config "profile.dev.debug=$level"
  # The number of its thread is another one each time.
  { RUST_BACKTRACE=1 ./target/debug/levels 2>&1 || true; } | sed -E 's/\([0-9]+\) panicked/panicked/' > said
  [ -e all ] || cp said all
  echo "== debug = $level: $(cmp -s said all && echo 'the same as with all of it' || echo 'something else')"
  cat said
done
echo "== the same three again, with what Cargo asks rustc for or whether it was there"
for level in "${levels[@]}"; do
  cargo +1.100.1 build -v --config "profile.dev.debug=$level" 2>&1 | grep -E 'Fresh|Compiling|Running'
done
printf '[profile.dev]\ndebug = "line-tables-only"\n' >> Cargo.toml
echo "== the profile \`debug\`, when \`dev\` has only the lines"
cargo +1.100.1 build -v --profile debug 2>&1 | grep -E 'Fresh|Compiling|Running'
printf '[profile.debug]\ndebug = true\n' >> Cargo.toml
echo "== and when it says that it wants everything"
cargo +1.100.1 build -v --profile debug 2>&1 | grep -E 'Fresh|Compiling|Running'
