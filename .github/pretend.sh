#!/bin/sh
# In the place of the C compiler, the archiver and the linker of a Mac, on a machine with Linux: it leaves the files that
# they were asked for, empty. That is enough to check and lint what is for macOS, because nothing of that is linked. The
# machines with macOS are few, so they are only for what has to run on one.
while [ $# -gt 0 ]; do
  case "$1" in
    -o) shift; : > "$1" ;;
    -o*) : > "${1#-o}" ;;
    *.a) : > "$1" ;;
    # That is how the build scripts of others ask which compiler this is.
    -E) echo clang ;;
  esac
  shift
done
