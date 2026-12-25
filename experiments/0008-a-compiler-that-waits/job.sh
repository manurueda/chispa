# What it costs to have a rustc before one needs it, and what is won. For Linux and for a Mac.
rustup toolchain install 1.100.1 --profile minimal > /dev/null 2>&1; export RUSTUP_TOOLCHAIN=1.100.1
W="$HOME/w"; T="$PWD/experiments/0008-a-compiler-that-waits"; mkdir -p "$W" out
uname -a; nproc 2> /dev/null || sysctl -n machdep.cpu.brand_string hw.ncpu; rustc -vV
rustc -O --edition 2024 -o "$W/gate" "$T/gate.rs" || exit 1
G="$W/gate"
if [ -z "$PROFILES" ]; then
timeout 240 "$G" life 2>&1 | tee out/life.txt
for count in 1 2 4 8; do timeout 120 "$G" waiting $count 2>&1; done | tee out/waiting.txt
fi
python3 "$T/make.py" "$W/small" 3 1 5; python3 "$T/make.py" "$W/large" 60 40 1000
git clone -q --depth 1 -b 25.07.1 https://github.com/helix-editor/helix "$W/helix"; rm -f "$W/helix/rust-toolchain.toml"
(cd "$W/helix" && cargo fetch --locked > /dev/null 2>&1)
# How Cargo starts the compilers of a project.
notes() { mkdir -p "$W/notes/$1"; (cd "$W/$1" && GATE_NOTES="$W/notes/$1" RUSTC_WRAPPER="$G" timeout 600 cargo test --no-run "${@:2}" 2>&1 | tail -3); }
notes small; notes large; notes helix -p helix-core; ls "$W"/notes/*
if [ -z "$PROFILES" ]; then # All but the last part.
one() { # NAME TIMES FILE TEXT NOTE...
  local units=(); for it in "${@:5}"; do units+=("$W/notes/$1/$it"); done
  echo "=== $1, an edit: $5 and $6 at the same time"; timeout 300 "$G" edit "$W/$1/$3" "$4" "$2" "${units[@]}"
  echo "=== $1, only the tests"; timeout 300 "$G" edit "$W/$1/$3" "$4" "$2" "${units[1]}"
}
{ one small 40 crates/part2/src/lib.rs 'let own = ' part2-lib part2-test
  one large 40 crates/part59/src/lib.rs 'let own = ' part59-lib part59-test
  one helix 8 helix-core/src/indent.rs 'const MAX_ATTEMPTS: usize = ' helix_core-lib helix_core-test; } 2>&1 | tee out/edit.txt
{ timeout 300 "$G" same "$W/small/crates/part2/src/lib.rs" 'let own = ' 10 "$W"/notes/small/part2-{lib,test}
  timeout 300 "$G" same "$W/large/crates/part59/src/lib.rs" 'let own = ' 10 "$W"/notes/large/part59-{lib,test}
  timeout 300 "$G" same "$W/helix/helix-core/src/indent.rs" 'const MAX_ATTEMPTS: usize = ' 2 "$W"/notes/helix/helix_core-{lib,test}
  timeout 100 "$G" gone "$W/small/crates/part2/src/lib.rs" "$W"/notes/small/part2-{lib,test}
  timeout 100 "$G" gone "$W/helix/helix-core/src/indent.rs" "$W"/notes/helix/helix_core-lib; } 2>&1 | tee out/same.txt
{ timeout 300 "$G" passes "$W/small/crates/part2/src/lib.rs" 'let own = ' 20 "$W"/notes/small/part2-{lib,test}
  timeout 300 "$G" passes "$W/large/crates/part59/src/lib.rs" 'let own = ' 20 "$W"/notes/large/part59-{lib,test}
  timeout 300 "$G" passes "$W/helix/helix-core/src/indent.rs" 'const MAX_ATTEMPTS: usize = ' 6 "$W"/notes/helix/helix_core-{lib,test}; } 2>&1 | tee out/passes.txt
fi
# Which queries, and how long to load what it remembers and to write it again.
timeout 300 cargo install -q --git https://github.com/rust-lang/measureme summarize 2>&1 | tail -3
profile() { # NAME FILE TEXT NOTE
  mkdir -p "out/profiles/$1-$4"
  GATE_EXTRA="-Zself-profile=$PWD/out/profiles/$1-$4" timeout 200 "$G" passes "$W/$1/$2" "$3" 4 "$W/notes/$1/$4" > /dev/null
  for it in "out/profiles/$1-$4"/*.mm_profdata; do summarize summarize --json "${it%.mm_profdata}" > /dev/null 2>&1; summarize summarize "$it" > "${it%.mm_profdata}.txt" 2>&1; rm -f "$it"; done
}
for it in part2-lib part2-test; do profile small crates/part2/src/lib.rs 'let own = ' $it; done
for it in part59-lib part59-test; do profile large crates/part59/src/lib.rs 'let own = ' $it; done
for it in helix_core-lib helix_core-test; do profile helix helix-core/src/indent.rs 'const MAX_ATTEMPTS: usize = ' $it; done
ls -R out/profiles | head -40; mkdir -p out/notes; cp -r "$W/notes/small" "$W/notes/large/part59-lib" "$W/notes/large/part59-test" out/notes/
true
