# Three small real programs

`macos-11` and `macos-12` are `everything.c`, linked by Apple's `ld` for each version. `macos-12-lld` is the same object file as `macos-12`, linked by LLVM's linker. They hold one example of everything the checker looks at. Tests read them, break them one byte range at a time and fuzz them, on any system: only a Mac could build them.

They have no paths of the computer they were built on. To build them again, in an empty directory with a copy of `everything.c`:

```sh
SDK_FLAGS="-arch arm64 -O1 -g -fexceptions -fdebug-compilation-dir=/src"
cc $SDK_FLAGS -mmacosx-version-min=11.0 -c everything.c -o everything.o
cc -arch arm64 -mmacosx-version-min=11.0 everything.o -o macos-11 "-Wl,-oso_prefix,$PWD/"
cc $SDK_FLAGS -mmacosx-version-min=12.0 -femit-compact-unwind-non-canonical -c everything.c -o everything.o
export ZERO_AR_DATE=1 SDK="$(xcrun --show-sdk-path)" SDK_VERSION="$(xcrun --show-sdk-version)"
cc -arch arm64 -mmacosx-version-min=12.0 everything.o -o macos-12 "-Wl,-oso_prefix,$PWD/"
LLD="$(rustc --print sysroot)/lib/rustlib/aarch64-apple-darwin/bin/gcc-ld/ld64.lld"
"$LLD" -arch arm64 -platform_version macos 12.0 "$SDK_VERSION" -syslibroot "$SDK" -lSystem "$PWD/everything.o" \
    -oso_prefix "$PWD/" -o macos-12-lld
```

What differs, on purpose:

| | `macos-11` | `macos-12` | `macos-12-lld` |
|---|---|---|---|
| Pointers to adjust | Lists of opcodes, lazy ones apart | One chain per page | The same lists |
| Addresses in the code | Two instructions, as compiled | The same | One and a `nop` if it is near |
| Unwinding of `guarded` | In DWARF | Compact | Compact |
| Time of the object file | The real one | 0, as in reproducible builds | 0 |

They were built with Apple clang 21.0.0, `ld` 27037.1 and the LLD 23.1.5 that comes with Rust 1.100.1, for the SDK of macOS 27.0.
