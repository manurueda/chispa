#!/usr/bin/env python3
"""Somebody kills only Cargo while rustc compiles, builds other sources in the same directory, and then the first rustc
goes on. What does the program say afterwards? It has to say 3.

    rustup component add llvm-tools
    python3 run.py CHISPA [CHISPA-FROM-BEFORE]

The programs are `target/release/chispa-rustc`, of now and of a version before the mend. Linux only: it reads /proc.
It takes the version of cargo-llvm-cov from scripts/try_tools.py.
"""
import collections, os, pathlib, shutil, subprocess, sys, tempfile, time
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2] / "scripts"))
import try_tools

US, *BEFORE = (str(pathlib.Path(it).resolve()) for it in sys.argv[1:])
TOP = pathlib.Path(tempfile.mkdtemp(prefix="abandoned-")).resolve()
try_tools.fetch("cargo-llvm-cov", TOP)
WAITS = TOP / "waits"
WAITS.write_text('#!/bin/sh\n"$@"\nexit $?\n')
WAITS.chmod(0o755)
HAS_US = TOP / "has-us"
HAS_US.write_text('#!/bin/sh\n"$US" "$@"\nexit $?\n')
HAS_US.chmod(0o755)
COVERAGE = f'eval "$({TOP}/cargo-llvm-cov llvm-cov show-env --sh)" && '
CASES = {"plain Cargo": ("", {}), "a program that waits": ("", {"RUSTC_WRAPPER": str(WAITS)}),
         "cargo-llvm-cov": (COVERAGE, {}), "we": ("", {"RUSTC_WRAPPER": US}),
         "a program that waits and we": ("", {"RUSTC_WRAPPER": str(HAS_US), "US": US}),
         "cargo-llvm-cov and we": (COVERAGE, {"RUSTC_WRAPPER": US})}
for it in BEFORE:
    CASES["a program that waits and we without the mend"] = ("", {"RUSTC_WRAPPER": str(HAS_US), "US": it})
    CASES["cargo-llvm-cov and we without the mend"] = (COVERAGE, {"RUSTC_WRAPPER": it})
MACROS = '''use proc_macro::TokenStream;
#[proc_macro]
pub fn one(_: TokenStream) -> TokenStream { "1u64".parse().unwrap() }
#[proc_macro]
pub fn forty(place: TokenStream) -> TokenStream {
    let place = place.to_string().replace('"', "");
    std::fs::write(format!("{place}/held"), "").unwrap();
    while !std::path::Path::new(&place).join("go").exists() {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    "40u64".parse().unwrap()
}
'''


def package(name, more=""):
    return f"[package]\nname = '{name}'\nversion = '0.1.0'\nedition = '2021'\n{more}"


def is_compiling(place):
    for it in pathlib.Path("/proc").glob("[0-9]*"):
        try:
            words = (it / "cmdline").read_bytes().split(b"\0")
            if b"mid" in words and b"--crate-name" in words and str(place) == os.readlink(it / "cwd"):
                return True
        except OSError:
            pass
    return False


def until(is_so, what):
    end = time.monotonic() + 60
    while not is_so():
        assert time.monotonic() < end, what
        time.sleep(0.05)


def once(before, more):
    place = pathlib.Path(tempfile.mkdtemp(dir=TOP)).resolve()
    source = place / "mid/src/lib.rs"
    files = {"Cargo.toml": "[workspace]\nmembers = ['mac', 'mid', 'tool']\nresolver = '2'\n",
             "mac/Cargo.toml": package("mac", "[lib]\nproc-macro = true\n"), "mac/src/lib.rs": MACROS,
             "mid/Cargo.toml": package("mid", "[dependencies]\nmac = { path = '../mac' }\n"),
             "tool/Cargo.toml": package("tool", "[dependencies]\nmid = { path = '../mid' }\n"),
             "tool/src/main.rs": 'fn main() { println!("{}", mid::next(2)); }\n'}
    first, other = (f"pub fn next(x: u64) -> u64 {{ x + mac::{it} }}\n" for it in ("one!()", f'forty!("{place}")'))
    for name, text in (files | {"mid/src/lib.rs": first}).items():
        (place / name).parent.mkdir(parents=True, exist_ok=True)
        (place / name).write_text(text)
    (place / "cache").mkdir(mode=0o700)
    env = {k: v for k, v in os.environ.items() if not k.startswith(("CARGO_", "RUSTC", "CHISPA")) and k != "CI"}
    env |= more | {"CHISPA_CACHE_DIR": str(place / "cache"), "CHISPA_CHECKS": "0"}
    env |= {"CARGO_TARGET_DIR": str(place / "target")}
    env.setdefault("CARGO_HOME", str(pathlib.Path.home() / ".cargo"))
    line = ["bash", "-c", before + "exec cargo build -q"]

    def build():
        done = subprocess.run(line, cwd=place, env=env, capture_output=True, text=True)
        assert done.returncode == 0, done.stderr

    def says():
        return subprocess.run([place / "target/debug/tool"], capture_output=True, text=True).stdout.strip()

    build()
    assert says() == "3"
    source.write_text(other)
    cargo = subprocess.Popen(line, cwd=place, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    until((place / "held").exists, "nobody compiles")
    cargo.kill()
    cargo.wait()
    cargo.stdout.close()
    cargo.stderr.close()
    source.write_text(first)
    build()
    assert says() == "3"
    went_on = is_compiling(place)
    gone = time.time()
    (place / "go").touch()
    until(lambda: not is_compiling(place), "the first one does not end")
    time.sleep(0.3)
    left = {it.name for it in (place / "target").rglob("libmid*") if it.stat().st_mtime > gone}
    build()
    first_one = "the first compiler was still there" if went_on else "nobody was there"
    return f"{first_one}, it wrote {sorted(left)}, and then it says {says()}"


for name, (before, more) in CASES.items():
    counts = collections.Counter()
    for _ in range(5):
        try:
            counts[once(before, more)] += 1
        except Exception as error:
            counts[f"it does not work: {error!r}"[:600]] += 1
    print(name, dict(counts), flush=True)
