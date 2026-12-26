# What hexyl says when it has each edit, so that an old program cannot pass for a new one. Runs in its source.
exec 2>&1
hexyl() { target/debug/hexyl --color=never "$@"; }

hexyl --skip=-1MiB tests/examples/ascii                    # E1
hexyl nothing                                              # E2
hexyl --plain --panels=99999 tests/examples/ascii | wc -c  # E3, E4 and E7
echo abc | hexyl --skip=-1                                 # E5
hexyl tests/examples/empty                                 # E6
hexyl --plain --uppercase tests/examples/ascii             # E11
