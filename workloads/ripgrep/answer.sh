# What ripgrep says when it has each edit, so that an old program cannot pass for a new one. Runs in its source.
exec 2>&1
rg() { target/debug/rg "$@"; }

rg --colour x                                                       # E1
rg --version                                                        # E2 and E10
yes a | head -n 20000 | tr -d '\n' | rg --max-columns 1 --column a  # E3
yes a | head -n 20000 | rg --count --file - Cargo.toml              # E4
rg --generate complete-bash | grep -A 1 -e '--max-columns)'         # E5
rg --trace fn build.rs 2>&1 | grep 'line searcher'                  # E6
rg --json fn build.rs | tail -n 1 | grep -o '"schema":[0-9]*'       # E7
rg x nothing                                                        # E8
rg --max-filesize 1T --files COPYING                                # E11
