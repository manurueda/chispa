# What people ask all the time

| What has just happened | programs started | of them rustc | files opened | looked at | changed | KB read | KB written |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| nothing has changed | 4 | 0 | 81 | 1316 | 12 | 52 | 0 |
| a body in a crate that nobody uses | 16 | 2 | 469 | 6402 | 182 | 920 | 237 |
| a body in the crate that all use | 52 | 11 | 998 | 14087 | 452 | 1458 | 370 |
| a body in a new worktree | 65 | 2 | 1717 | 21932 | 903 | 87484 | 72362 |

[A test](costs.rs) counts this again on the Linux of GitHub, in a project with ten crates that it makes up. The numbers were counted there on 25 December 2026. Of files, only what our own program does is here. How it is counted is in [the benchmark protocol](../../../docs/benchmark-protocol.md#counting-instead-of-timing).

What we know of these numbers:

- `cc` and `ld` get two questions each in a whole build, 4 of the 52 programs after a body that all use. When we asked again for each program that is linked, they were 88.
- Many of the files that are looked at are libraries of the system, so on another Linux there are more or fewer. What Rust has to build for a Mac does not count, because it is not on every machine.
- Nearly all the KB in a new worktree are the programs that come from the cache. Each of them is checked while it is copied, so it is read once. On a Mac the copy is a clone.
