# What wasm-tools says when it has each edit, so that an old program cannot pass for a new one. Runs in its source.
exec 2>&1
wasm() { target/debug/wasm-tools "$@"; }

wasm parse --generate-dwarf x                                                               # E1
printf '(module (func))' | wasm objdump                                                     # E2
printf '\177ELF\377' | wasm parse                                                           # E3
{ echo '(component'; yes '(core module)' | head -n 10000; echo ')'; } | wasm metadata show  # E4
printf '(module (@custom "build_id" "1234"))' | wasm print                                  # E5
printf '\0asm\1\0\0\0\1\5\1\140\0\0\0' | wasm validate                                      # E6
printf '(module)' | wasm metadata show --json | cut -c 1-40                                 # E7
printf '(module (@custom "x" "1234"))' | wasm print --no-custom                             # E11
