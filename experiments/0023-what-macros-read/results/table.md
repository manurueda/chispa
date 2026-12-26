Made on 2026-12-26 with Rust 1.100.1 on macOS 27.0 (26A428), arm64, from commit c9fe17c21885.

## Does the spy see it?

`macro-control-everything` does one thing of each kind, and the spy saw all of them.
`macro-control-nothing` does nothing. What it looked at is taken away from all the others: nothing.

Compiled twice in the same folder, these came out another way: `macro_const_random`, `macro_control_everything`, of 50.

## Macros

| Crate | How it is used | What it looked at and nobody was told of | Class | Does the second folder get it from the first one? |
|---|---|---|---|---|
| `control-nothing` | a macro of ours that does nothing | nothing | pure | yes |
| `control-everything` | a macro of ours that does one thing of each kind | **a file:** `<worktree>/macro-control-everything/words.txt`; **the list of a folder:** `<worktree>/macro-control-everything/words`; **a file that is not there:** `<worktree>/macro-control-everything/not-there.txt`; **a variable:** `CONTROL_VARIABLE`; **a program:** `/usr/bin/true`; the date; **the network:** `connects to 127.0.0.1:1, which is not one of its own servers`; **chance:** `it comes out another way each time` | reads files, reads variables, asks the network, runs programs, asks for the date, by chance | no: a macro connects to 127.0.0.1:1, which is not one of its own servers |
| `include_str` | `include_str!`, which rustc does itself | nothing | reads files | yes |
| `serde` | `Serialize` and `Deserialize` | nothing | pure | yes |
| `serde_repr` | `Serialize_repr` and `Deserialize_repr` | nothing | pure | yes |
| `serde_with` | `serde_as` and `skip_serializing_none` | nothing | pure | yes |
| `schemars` | `JsonSchema` | nothing | pure | yes |
| `clap` | `Parser`, with the version and the description of the package | nothing | pure | yes |
| `thiserror` | `Error` | nothing | pure | yes |
| `derive_more` | `Add`, `Display` and `From` | nothing | pure | yes |
| `strum` | `Display`, `EnumString` and `EnumIter` | **a variable:** `STRUM_DEBUG` | reads variables | yes |
| `num_enum` | `IntoPrimitive` and `TryFromPrimitive` | **a file:** `<worktree>/Cargo.toml`, `<worktree>/macro-num_enum/Cargo.toml`; **a file that is not there:** `/Cargo.toml`, `<above>/Cargo.toml`, `<place>/Cargo.toml`, `<place>/worktrees/Cargo.toml`; **a program:** `<toolchain>/bin/cargo locate-project --workspace --message-format=plain --manifest-path=<worktree>/macro-num_enum/Cargo.toml` | reads files, runs programs | yes |
| `borsh` | `BorshSerialize` and `BorshDeserialize` | **a file:** `<worktree>/Cargo.toml`, `<worktree>/macro-borsh/Cargo.toml`; **a file that is not there:** `/Cargo.toml`, `<above>/Cargo.toml`, `<place>/Cargo.toml`, `<place>/worktrees/Cargo.toml`; **a program:** `<toolchain>/bin/cargo locate-project --workspace --message-format=plain --manifest-path=<worktree>/macro-borsh/Cargo.toml` | reads files, runs programs | yes |
| `prost` | `Message` | nothing | pure | yes |
| `diesel` | `table!`, `Queryable` and `Selectable` | nothing | pure | yes |
| `diesel_migrations` | `embed_migrations!`, for the folder `migrations` | **the list of a folder:** `<worktree>/macro-diesel_migrations/migrations`, `<worktree>/macro-diesel_migrations/migrations/2026-01-01-000000_create_posts`; **a file that is not there:** `<worktree>/macro-diesel_migrations/migrations/2026-01-01-000000_create_posts/metadata.toml`, `<worktree>/macro-diesel_migrations/src/migrations` | reads files | yes |
| `refinery` | `embed_migrations!`, for the folder `migrations` | **the list of a folder:** `<worktree>/macro-refinery/migrations` | reads files | yes |
| `sqlx` | `query!` without a database, with its folder `.sqlx` | **a file:** `<worktree>/.env`, `<worktree>/macro-sqlx/.sqlx/query-09a8741851588995bd8ec91fbfbdd6dd6028ae9ff6ba4a598ab626deac14f51a.json`; **a file that is not there:** `<worktree>/macro-sqlx/.env`, `<worktree>/macro-sqlx/sqlx.toml`; **a variable:** `DATABASE_URL`, `SQLX_OFFLINE`, `SQLX_OFFLINE_DIR`; **a program:** `<toolchain>/bin/cargo metadata --format-version=1 --no-deps`; the date | reads files, reads variables, runs programs, asks for the date | no: a macro runs <toolchain>/bin/cargo, which nobody can look into |
| `tokio` | `main` and `select!` | nothing | pure | yes |
| `tracing` | `instrument` | nothing | pure | yes |
| `async-trait` | `async_trait` | nothing | pure | yes |
| `futures` | `join!` and `select!` | nothing | pure | yes |
| `pin-project` | `pin_project` | nothing | pure | yes |
| `wasm-bindgen` | `wasm_bindgen`, compiled for this machine | **a variable:** `WASM_BINDGEN_USE_JS_SYS` | reads variables | yes |
| `wit-bindgen` | `generate!`, for the folder `wit` | **the list of a folder:** `<worktree>/macro-wit-bindgen/wit`; **a file that is not there:** `<worktree>/macro-wit-bindgen/wit/deps`; **a variable:** `WIT_BINDGEN_DEBUG` | reads files, reads variables | yes |
| `askama` | `Template`, for a file of the folder `templates` | **a file that is not there:** `<worktree>/macro-askama/askama.toml` | reads files | yes |
| `maud` | `html!` | nothing | pure | yes |
| `rust-embed` | `Embed` for a folder, with `debug-embed`, which does what a release does | **the list of a folder:** `<worktree>/macro-rust-embed/examples/public`, `<worktree>/macro-rust-embed/examples/public/js`; **a variable:** `SOURCE_DATE_EPOCH` | reads files, reads variables | no: it had only been compiled from other files or libraries |
| `include_dir` | `include_dir!` | **the list of a folder:** `<worktree>/macro-include_dir/assets`, `<worktree>/macro-include_dir/assets/more` | reads files | yes |
| `rust-i18n` | `i18n!`, for the folder `locales` | **a file:** `<worktree>/macro-rust-i18n/Cargo.toml`, `<worktree>/macro-rust-i18n/locales/en.yml`, `<worktree>/macro-rust-i18n/locales/es.yml`; **the list of a folder:** `<worktree>/macro-rust-i18n/locales`; **whether it is there:** `<worktree>/macro-rust-i18n/locales`; **a variable:** `RUST_I18N_DEBUG`; **the machine:** `its processors` | reads files, reads variables, asks about the machine | no: a macro asks the machine for its processors |
| `fluent-templates` | `static_loader!`, for the folder `locales` | **a file:** `<worktree>/.git`, `<worktree>/.git/info/exclude`, `<worktree>/.git/worktrees/two/commondir`, `<worktree>/.gitignore`; **the list of a folder:** `<worktree>/macro-fluent-templates/locales`, `<worktree>/macro-fluent-templates/locales/en-US`, `<worktree>/macro-fluent-templates/locales/es`; **whether it is there:** `<worktree>/.git`, `<worktree>/.git/worktrees`, `<worktree>/.git/worktrees/two`; **a file that is not there:** `/.git`, `/.git/info/exclude`, `/.gitignore`, `/.ignore`, `/.jj`, `<above>/.git` and 30 more; **a variable:** `GIT_CONFIG_GLOBAL`, `GIT_CONFIG_SYSTEM`, `HOME`, `RUST_MIN_STACK`, `XDG_CONFIG_HOME`; **the machine:** `its processors`; where it is | reads files, reads variables, asks about the machine | no: a macro asks the machine for its processors |
| `dotenvy_macro` | `dotenv!`, for a variable of the file `.env` | **a file:** `<worktree>/.env`; **a variable:** `GREETING`; where it is | reads files, reads variables | yes |
| `git-version` | `git_version!` | **a variable:** `PATH`; **a program:** `/usr/bin/git -C <worktree>/macro-git-version describe --always --dirty=-modified`, `/usr/bin/git -C <worktree>/macro-git-version rev-parse --git-dir` | reads files, reads variables, runs programs | no: a macro runs /usr/bin/git, which nobody can look into |
| `pest_derive` | `Parser`, for a file with a grammar | **a file that is not there:** `<worktree>/macro-pest_derive/csv.pest`; where it is | reads files | yes |
| `graphql_client` | `GraphQLQuery`, for a schema and a query | **a file:** `<worktree>/macro-graphql_client/schema.graphql` | reads files | yes |
| `phf` | `phf_map!` | nothing | pure | yes |
| `time` | `date!` and `format_description!` | nothing | pure | yes |
| `const-random` | `const_random!` | **chance:** `it comes out another way each time` | by chance | yes |
| `rstest` | `rstest` with `#[files]` | **a file:** `<worktree>/Cargo.toml`, `<worktree>/macro-rstest/Cargo.toml`; **the list of a folder:** `<worktree>/macro-rstest/cases`; **whether it is there:** `<worktree>/macro-rstest/cases`, `<worktree>/macro-rstest/cases/one.txt`, `<worktree>/macro-rstest/cases/two.txt`; **a file that is not there:** `/Cargo.toml`, `<above>/Cargo.toml`, `<place>/Cargo.toml`, `<place>/worktrees/Cargo.toml`; **a variable:** `RSTEST_TIMEOUT`; **a program:** `<toolchain>/bin/cargo locate-project --workspace --message-format=plain --manifest-path=<worktree>/macro-rstest/Cargo.toml` | reads files, reads variables, runs programs | yes |
| `mockall` | `automock` | **a variable:** `MOCKALL_DEBUG` | reads variables | yes |
| `enum_dispatch` | `enum_dispatch` | nothing | pure | yes |
| `derive_builder` | `Builder` | nothing | pure | yes |
| `bon` | `builder` | nothing | pure | yes |
| `typetag` | `serde` for a trait | nothing | pure | yes |
| `zerocopy` | `FromBytes`, `IntoBytes`, `Immutable` and `KnownLayout` | nothing | pure | yes |
| `arbitrary` | `Arbitrary` | nothing | pure | yes |
| `const_format` | `formatcp!` | nothing | pure | yes |
| `indoc` | `indoc!` | nothing | pure | yes |
| `logos` | `Logos` | nothing | pure | yes |
| `multiversion` | `multiversion` | nothing | pure | yes |

## Build scripts

*Its own files* are those of its package that it read and did not name although it named others. Cargo never looks at them in a download, because nobody changes one.

| Package | What it looked at and nobody was told of | Its own files | Class | Does the second folder get it from the first one? |
|---|---|---:|---|---|
| `getrandom 0.4.4` | nothing | 0 | pure, as far as we see | yes |
| `thiserror 2.0.24` | **a variable:** `RUSTC_STAGE`, `RUSTC_WORKSPACE_WRAPPER`, `RUSTC_WRAPPER`; **a program:** `<place>/bin/chispa` | 0 | reads variables, runs programs | yes |
| `cpufeatures 0.3.2` | nothing | 0 | pure, as far as we see | yes |
| `libc 0.2.192` | **a variable:** `LIBC_CI`, `RUSTC_WRAPPER`, `RUST_LIBC_UNSTABLE_GNU_FILE_OFFSET_BITS`, `RUST_LIBC_UNSTABLE_GNU_TIME_BITS`, `RUST_LIBC_UNSTABLE_MUSL_V1_2_3`; **a program:** `<place>/bin/chispa` | 0 | reads variables, runs programs | yes |
| `quote 1.0.47` | nothing | 0 | pure, as far as we see | yes |
| `proc-macro2 1.0.107` | **a variable:** `RUSTC_STAGE`, `RUSTC_WORKSPACE_WRAPPER`, `RUSTC_WRAPPER`; **a program:** `<place>/bin/chispa` | 0 | reads variables, runs programs | yes |
| `serde_json 1.0.157` | nothing | 0 | pure, as far as we see | yes |
| `serde 1.0.230` | nothing | 0 | pure, as far as we see | yes |
| `serde_core 1.0.230` | nothing | 0 | pure, as far as we see | yes |
| `rustix 1.1.7` | **a variable:** `RUSTC_WRAPPER`; **a program:** `<place>/bin/chispa` | 0 | reads variables, runs programs | yes |
| `zmij 1.0.23` | nothing | 0 | pure, as far as we see | yes |
| `zerocopy 0.8.66` | nothing | 0 | pure, as far as we see | yes |
| `num-traits 0.2.19` | **a variable:** `RUSTC_WORKSPACE_WRAPPER`, `RUSTC_WRAPPER`; **a program:** `<place>/bin/chispa` | 0 | reads variables, runs programs | yes |
| `anyhow 1.0.105` | **a variable:** `RUSTC_STAGE`, `RUSTC_WORKSPACE_WRAPPER`, `RUSTC_WRAPPER`; **a program:** `<place>/bin/chispa` | 0 | reads variables, runs programs | yes |
| `rustversion 1.0.23` | **a variable:** `RUSTC_WRAPPER`; **a program:** `<place>/bin/chispa` | 0 | reads variables, runs programs | yes |
| `rustls 0.23.49` | nothing | 0 | pure, as far as we see | yes |
| `crossbeam-utils 0.8.23` | nothing | 0 | pure, as far as we see | yes |
| `icu_properties_data 2.4.0` | nothing | 0 | reads variables | yes |
| `icu_normalizer_data 2.4.0` | nothing | 0 | reads variables | yes |
| `crc32fast 1.5.6` | nothing | 0 | pure, as far as we see | yes |
| `httparse 1.10.1` | nothing | 0 | pure, as far as we see | yes |
| `nix 0.32.0` | nothing | 0 | pure, as far as we see | yes |
| `ring 0.17.14` | **a file:** `55 headers of Xcode`; **a variable:** `RUST_MIN_STACK`, `all of them, which the crate `cc` copies`; **a program:** `ar`, `cc`, `xcrun` | 26 | reads files, reads variables, runs programs | yes |
| `walkdir 3.1.1` | nothing | 0 | pure, as far as we see | yes |
| `crossbeam-epoch 0.9.21` | nothing | 0 | pure, as far as we see | yes |
| `portable-atomic 1.15.0` | **a variable:** `RUSTC_BOOTSTRAP`, `RUSTC_WRAPPER`; **a program:** `<place>/bin/chispa` | 0 | reads variables, runs programs | yes |
| `ahash 0.8.17` | nothing | 0 | pure, as far as we see | yes |
| `crossbeam-deque 0.8.8` | nothing | 0 | pure, as far as we see | yes |
| `libm 0.2.16` | **a variable:** `ENSURE_NO_PANIC`; **and something that we cannot follow:** `looks at all the variables` | 0 | reads variables, not all seen | no: it looks at all the variables |
| `wasm-bindgen 0.2.131` | nothing | 0 | pure, as far as we see | yes |
| `wasm-bindgen-shared 0.2.131` | **a program:** `git` | 0 | runs programs | yes |
| `rayon-core 1.13.0` | nothing | 0 | pure, as far as we see | yes |
| `encoding_rs 0.8.44` | nothing | 0 | pure, as far as we see | yes |
| `quinn-udp 0.6.3` | nothing | 0 | pure, as far as we see | yes |
| `quinn 0.11.12` | nothing | 0 | pure, as far as we see | yes |
| `prettyplease 0.3.0` | nothing | 0 | pure, as far as we see | yes |
| `ref-cast 1.0.27` | nothing | 0 | pure, as far as we see | yes |
| `wit-bindgen 0.64.1` | nothing | 0 | pure, as far as we see | yes |
| `zstd-safe 8.5.0` | nothing | 0 | pure, as far as we see | yes |
| `aws-lc-sys 0.48.0` | **a file:** `622 headers of Xcode`; **a variable:** `RUST_MIN_STACK`, `TARGET_CFLAGS`, `TARGET_CPPFLAGS`, `all of them, which the crate `cc` copies`; **a program:** `ar`, `cc`, `pkg-config`, `pkgconf`, `xcrun` | 7 | reads files, reads variables, runs programs | yes |
| `libsqlite3-sys 0.40.0` | **a file:** `283 headers of Xcode`; **a variable:** `all of them, which the crate `cc` copies`; **a program:** `ar`, `cc`, `xcrun` | 1 | reads files, reads variables, runs programs | yes |

Others that ran because something above needs them:

| Package | What it looked at and nobody was told of | Its own files | Class | Does the second folder get it from the first one? |
|---|---|---:|---|---|
| `aws-lc-rs 1.20.0` | **and something that we cannot follow:** `looks at all the variables` | 0 | reads variables, not all seen | no: it looks at all the variables |
| `borsh 1.9.0` | nothing | 0 | pure, as far as we see | yes |
| `crunchy 0.2.4` | nothing | 0 | pure, as far as we see | yes |
| `diesel 2.4.1` | nothing | 0 | pure, as far as we see | yes |
| `diesel_derives 2.4.1` | nothing | 0 | pure, as far as we see | yes |
| `erased-serde 0.4.12` | nothing | 0 | pure, as far as we see | yes |
| `mime_guess 2.0.5` | nothing | 0 | pure, as far as we see | yes |
| `mockall 0.15.0` | nothing | 0 | pure, as far as we see | yes |
| `mockall_derive 0.15.0` | nothing | 0 | pure, as far as we see | yes |
| `object 0.39.1` | nothing | 0 | pure, as far as we see | yes |
| `parking_lot_core 0.9.12` | nothing | 0 | pure, as far as we see | yes |
| `pest_stack_guard 1.0.1` | nothing | 0 | pure, as far as we see | yes |
| `proc-macro-hack 0.5.20+deprecated` | nothing | 0 | pure, as far as we see | yes |
| `proc-macro2-diagnostics 0.11.0` | nothing | 0 | pure, as far as we see | yes |
| `psm 0.1.32` | **a file:** `1 headers of Xcode`; **a variable:** `all of them, which the crate `cc` copies`; **a program:** `ar`, `cc`, `xcrun` | 2 | reads files, reads variables, runs programs | yes |
| `quinn-udp 0.5.16` | nothing | 0 | pure, as far as we see | yes |
| `rstest_macros 0.29.1` | **a variable:** `RUSTC_WRAPPER`; **a program:** `<place>/bin/chispa` | 0 | reads variables, runs programs | yes |
| `rust-i18n 4.2.4` | nothing | 15 | pure, as far as we see | yes |
| `stacker 0.1.25` | **a variable:** `CC_ENABLE_DEBUG_OUTPUT` | 0 | reads variables | yes |
| `syn 1.0.109` | nothing | 0 | pure, as far as we see | yes |
| `thiserror 1.0.69` | **a variable:** `RUSTC_STAGE`, `RUSTC_WORKSPACE_WRAPPER`, `RUSTC_WRAPPER`; **a program:** `<place>/bin/chispa` | 0 | reads variables, runs programs | yes |
| `tiny-keccak 2.0.2` | nothing | 0 | pure, as far as we see | yes |
| `typeid 1.0.3` | nothing | 0 | pure, as far as we see | yes |
| `typetag 0.2.23` | nothing | 0 | pure, as far as we see | yes |
| `wit-bindgen-rust 0.64.1` | nothing | 0 | pure, as far as we see | yes |
| `zstd-sys 2.2.1+zstd.1.6.0` | **a file:** `119 headers of Xcode`; **a variable:** `RUST_MIN_STACK`, `all of them, which the crate `cc` copies`; **a program:** `ar`, `cc`, `xcrun` | 54 | reads files, reads variables, runs programs | yes |

## Other crates that use macros

331 of those below ours were seen, and in 1 a macro looked at something that nobody was told of.

| Crate | What |
|---|---|
| `wasm-bindgen 0.2.131` | **a variable:** `WASM_BINDGEN_USE_JS_SYS` |

## What the second folder had to do again

694 compiles and scripts, which are 213.7 s of processor. 9 had to be done again, and they took 1.3 s.

| Seconds | How many | Why | Which |
|---:|---:|---|---|
| 0.5 | 2 | a macro asks the machine for its processors | macro_fluent_templates, macro_rust_i18n |
| 0.3 | 1 | a macro runs <toolchain>/bin/cargo, which nobody can look into | macro_sqlx |
| 0.2 | 1 | it has its own directory inside | mime_guess |
| 0.2 | 1 | it had only been compiled from other files or libraries | macro_rust_embed |
| 0.1 | 1 | a macro runs /usr/bin/git, which nobody can look into | macro_git_version |
| 0.0 | 1 | a macro connects to 127.0.0.1:1, which is not one of its own servers | macro_control_everything |
| 0.0 | 2 | it looks at all the variables | script of aws-lc-rs, script of libm |

## Counts

- 50 crates with a macro, and 50 of them seen.
- 41 chosen build scripts, and 41 of them seen. 26 more ran and were seen.
- The first folder took 96 s and the second one 10 s, once each.
