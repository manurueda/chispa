# Programs in the format of macOS

`mod.rs`, `signature.rs` and their tests are adapted from `crates/mbx/src/debug_map.rs` and
`debug_map_tests.rs` of [mr boxington](https://github.com/jdx/mr-boxington), commit
`a8439100f448145616223f619be8df06a85cd282`, under the MIT license in [LICENSE](LICENSE).

**Why copied.** It is the part of a shared cache that is hardest to get right: moving a linked program to
another directory without linking it again. It took them several attempts, and it is not a library.

**What we changed.**

- They link with relative names and make them absolute in every copy, the first one too. We let the linker
  do what Cargo asked for, and change the names only in a copy that goes to another directory, so whoever
  compiles pays nothing and gets the program that plain Cargo would give them.
- We write in place, on a file that we have just put there and nobody has run.
- A program that we cannot sign as the linker did is not shared. They run `codesign`.
- SHA-256 comes from the system, and errors are `io::Error`.
- `parts` is ours: it tells the content of a program from the paths that the linker leaves in it. And so are `bound.rs`,
  which says what a program takes from the system, and the other name that a dynamic library gets.
