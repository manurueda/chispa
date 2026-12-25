#!/usr/bin/env python3
"""Experiment 0001: which Cargo artifacts can two worktrees of one commit share?

Builds one small workspace from two git worktrees and compares every .rmeta,
.rlib, proc-macro .dylib and final binary byte by byte. It also checks what
Cargo rebuilds when a warm target directory is cloned into the second worktree.
Nothing here is a timing, so a loaded machine does not affect the result.

Usage: python3 run.py <empty work dir> [toolchain ...]
Only with Rust before 1.100. Since then Cargo builds in other folders.
"""
import hashlib, json, os, re, shutil, subprocess, sys, time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

WORKERS = 3          # cases at once; each Cargo gets JOBS rustc processes
JOBS = "2"

FILES = {
    "Cargo.toml": '[workspace]\nmembers = ["leaf", "mid", "generated", "here", "app", "tool"]\nresolver = "2"\n',
    ".gitignore": "target\n",
    "leaf/Cargo.toml": '[package]\nname = "leaf"\nversion = "0.1.0"\nedition = "2021"\n',
    "leaf/src/lib.rs": (
        "pub fn add(a: u64, b: u64) -> u64 {\n    a.checked_add(b).expect(\"overflow in leaf\")\n}\n\n"
        "pub fn largest<T: PartialOrd + Copy>(xs: &[T]) -> Option<T> {\n    let mut it = xs.iter().copied();\n"
        "    let first = it.next()?;\n    Some(it.fold(first, |m, x| if x > m { x } else { m }))\n}\n\n"
        "pub fn this_file() -> &'static str {\n    file!()\n}\n"),
    # One plain registry crate, one registry proc macro, one registry crate with a build script.
    "mid/Cargo.toml": (
        '[package]\nname = "mid"\nversion = "0.1.0"\nedition = "2021"\n\n[dependencies]\n'
        'leaf = { path = "../leaf" }\nitoa = "=1.0.15"\nindoc = "=2.0.6"\nanyhow = "=1.0.98"\n'),
    "mid/src/lib.rs": (
        "pub const HELP: &str = indoc::indoc! {\"\n    usage: app\n\"};\n\n"
        "pub fn norm(x: u64, y: u64) -> anyhow::Result<u64> {\n    anyhow::ensure!(x > 0, \"x must be positive\");\n"
        "    Ok(leaf::add(x, y))\n}\n\n"
        "pub fn show(n: u64) -> String {\n    itoa::Buffer::new().format(n).to_owned()\n}\n"),
    "generated/Cargo.toml": '[package]\nname = "generated"\nversion = "0.1.0"\nedition = "2021"\n',
    "generated/build.rs": (
        "fn main() {\n    println!(\"cargo:rerun-if-changed=build.rs\");\n"
        "    let out = std::path::PathBuf::from(std::env::var_os(\"OUT_DIR\").unwrap());\n"
        "    std::fs::write(out.join(\"table.rs\"), \"pub const TABLE: [u8; 4] = [1, 2, 3, 4];\\n\").unwrap();\n}\n"),
    "generated/src/lib.rs": 'include!(concat!(env!("OUT_DIR"), "/table.rs"));\n',
    "here/Cargo.toml": '[package]\nname = "here"\nversion = "0.1.0"\nedition = "2021"\n',
    "here/src/lib.rs": 'pub const DIR: &str = env!("CARGO_MANIFEST_DIR");\n',
    "app/Cargo.toml": (
        '[package]\nname = "app"\nversion = "0.1.0"\nedition = "2021"\n\n[dependencies]\n'
        'leaf = { path = "../leaf" }\nmid = { path = "../mid" }\ngenerated = { path = "../generated" }\nhere = { path = "../here" }\n'),
    "app/src/main.rs": (
        "fn main() {\n    let n = mid::norm(2, 3).unwrap();\n"
        "    println!(\"{} {:?} {:?} {}\", mid::show(n), leaf::largest(&[1, 5, 2]), generated::TABLE, mid::HELP);\n"
        "    println!(\"file={}\", leaf::this_file());\n    println!(\"dir={}\", here::DIR);\n}\n"),
    # Same as app, without the crate that embeds its own directory.
    "tool/Cargo.toml": (
        '[package]\nname = "tool"\nversion = "0.1.0"\nedition = "2021"\n\n[dependencies]\n'
        'leaf = { path = "../leaf" }\nmid = { path = "../mid" }\ngenerated = { path = "../generated" }\n'),
    "tool/src/main.rs": (
        "fn main() {\n    println!(\"{:?} {:?} {}\", mid::norm(2, 3).unwrap(), generated::TABLE, leaf::this_file());\n}\n"),
}
WORKSPACE = {"leaf", "mid", "generated", "here", "app", "tool"}

# A cache would sit here, between Cargo and rustc. Cargo never sees the
# extra flags, so its own fingerprints and file names do not change. "Path-neutral"
# means three things: remap the worktree root, strip it from the debug map, and
# give proc-macro libraries a fixed install name (ld writes the output path).
WRAPPER = """#!/bin/sh
set -eu
real="$1"; shift
if [ "$#" -gt 3 ]; then
  kind=; prev=
  for arg in "$@"; do [ "$prev" != --crate-type ] || kind="$arg"; prev="$arg"; done
  [ -z "${EXP_REMAP:-}" ] || set -- "$@" --remap-path-prefix="$EXP_REMAP=/workspace"
  if [ -n "${EXP_LINK:-}" ]; then
    set -- "$@" -Clink-arg=-Wl,-oso_prefix,"$EXP_LINK/"
    [ "$kind" != proc-macro ] || set -- "$@" -Clink-arg=-Wl,-install_name,@rpath/proc-macro.dylib
  fi
fi
exec "$real" "$@"
"""

CONDITIONS = {
    "dev (Cargo default)": {},
    "dev, no incremental": {"CARGO_INCREMENTAL": "0"},
    "dev, no incremental, no debug info": {"CARGO_INCREMENTAL": "0", "CARGO_PROFILE_DEV_DEBUG": "0"},
    "dev, remapped root": {"_remap": "1"},
    "dev, no incremental, remapped root": {"CARGO_INCREMENTAL": "0", "_remap": "1"},
    "dev, no incremental, path-neutral": {"CARGO_INCREMENTAL": "0", "_remap": "1", "_link": "1"},
    "release": {"_release": "1"},
    "release, path-neutral": {"_release": "1", "_remap": "1", "_link": "1"},
}
# label -> (copy source mtimes from tree A, extra Cargo flags, needs nightly features)
CLONES = {
    "cloned target": (False, (), False),
    "cloned target, source mtimes copied": (True, (), False),
    "cloned target, -Zchecksum-freshness": (False, ("-Zchecksum-freshness",), True),
}


def sh(cmd, cwd, env=None):
    r = subprocess.run(cmd, cwd=cwd, env=env, text=True, capture_output=True)
    if r.returncode:
        raise RuntimeError(f"{cmd} failed in {cwd}\n{r.stdout}\n{r.stderr}")
    return r


def environment(tree, cond, toolchain, wrapper):
    env = {k: v for k, v in os.environ.items() if not k.startswith(("CARGO_", "RUSTFLAGS", "RUSTC"))}
    env.update({k: v for k, v in cond.items() if not k.startswith("_")})
    env.update(RUSTUP_TOOLCHAIN=toolchain, CARGO_TERM_COLOR="never", RUSTC_WRAPPER=str(wrapper))
    if "_remap" in cond:
        env["EXP_REMAP"] = str(tree)
    if "_link" in cond:
        env["EXP_LINK"] = str(tree)
    return env


def cargo(tree, cond, toolchain, wrapper, extra=(), nightly=False):
    env = environment(tree, cond, toolchain, wrapper)
    if nightly:
        env["RUSTC_BOOTSTRAP"] = "1"
    args = ["cargo", "build", "-v", "--offline", "--locked", "-j", JOBS, *extra]
    return sh(args + (["--release"] if "_release" in cond else []), tree, env)


def artifacts(tree, cond):
    deps = tree / "target" / ("release" if "_release" in cond else "debug") / "deps"
    keep = lambda p: p.suffix in (".rmeta", ".rlib", ".dylib") or (p.suffix == "" and p.name.startswith(("app-", "tool-")))
    return {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in sorted(deps.iterdir()) if p.is_file() and keep(p)}


def compare(a, b):
    rows = []
    for name in sorted(set(a) | set(b)):
        crate = re.sub(r"^lib", "", name).rsplit("-", 1)[0]
        state = "name differs" if name not in a or name not in b else "identical" if a[name] == b[name] else "content differs"
        rows.append({"crate": crate, "kind": Path(name).suffix.lstrip(".") or "bin", "state": state,
                     "origin": "workspace" if crate in WORKSPACE else "registry"})
    return rows


def pair(root):
    """Two real git worktrees of one commit, private to this case."""
    a, b = root / "tree-a", root / "tree-b"
    for rel, text in FILES.items():
        (a / rel).parent.mkdir(parents=True, exist_ok=True)
        (a / rel).write_text(text)
    shutil.copy(root.parent / "Cargo.lock", a / "Cargo.lock")
    git = ["git", "-c", "user.name=exp", "-c", "user.email=exp@example.invalid", "-c", "commit.gpgsign=false"]
    sh(["git", "init", "-q", "-b", "main"], a)
    sh(git + ["add", "-A"], a)
    sh(git + ["commit", "-qm", "fixture"], a)
    sh(["git", "worktree", "add", "-q", "--detach", str(b)], a)
    return a, b


def run_condition(root, toolchain, wrapper, cond):
    a, b = pair(root)
    seen = []
    for tree in (a, a, b):
        shutil.rmtree(tree / "target", ignore_errors=True)
        cargo(tree, cond, toolchain, wrapper)
        seen.append(artifacts(tree, cond))
    return {"same_tree_rebuilt": compare(seen[0], seen[1]), "other_tree": compare(seen[0], seen[2])}


def run_clone(root, toolchain, wrapper, spec):
    same_mtime, extra, nightly = spec
    a, b = pair(root)
    cargo(a, {}, toolchain, wrapper, extra, nightly)
    sh(["cp", "-c", "-R", "-p", str(a / "target"), str(b / "target")], root)
    for rel in FILES:
        st = (a / rel).stat()
        os.utime(b / rel, ns=(st.st_atime_ns, st.st_mtime_ns)) if same_mtime else os.utime(b / rel)
    log = cargo(b, {}, toolchain, wrapper, extra, nightly).stderr
    said = sh([str(b / "target/debug/app")], b).stdout
    return {"fresh": sorted(set(re.findall(r"^\s*Fresh (\S+)", log, re.M))),
            "recompiled": sorted(set(re.findall(r"^\s*Compiling (\S+)", log, re.M))),
            "reasons": sorted({f"{c}: {r}".replace(str(b), "<tree-b>") for c, r in re.findall(r"^\s*Dirty (\S+) [^:]*: (.*)$", log, re.M)}),
            "manifest_dir_in_binary": "tree B (right)" if str(b) in said else "tree A (WRONG)"}


def main():
    started = time.time()
    work = Path(sys.argv[1]).resolve()
    work.mkdir(parents=True, exist_ok=True)
    if any(work.iterdir()):
        sys.exit(f"{work} is not empty")
    toolchains = sys.argv[2:] or ["1.93.1", "1.96.0"]
    wrapper = work / "wrapper.sh"
    wrapper.write_text(WRAPPER)
    wrapper.chmod(0o755)
    seed = work / "seed"
    for rel, text in FILES.items():
        (seed / rel).parent.mkdir(parents=True, exist_ok=True)
        (seed / rel).write_text(text)
    sh(["cargo", "fetch"], seed, environment(seed, {}, toolchains[0], wrapper))
    shutil.copy(seed / "Cargo.lock", work / "Cargo.lock")

    jobs, result = [], {}
    with ThreadPoolExecutor(WORKERS) as pool:
        for t, tc in enumerate(toolchains):
            env = environment(seed, {}, tc, wrapper)
            result[tc] = {"rustc": sh(["rustc", "-vV"], seed, env).stdout.strip(), "cargo": sh(["cargo", "-V"], seed, env).stdout.strip(),
                          "conditions": {}, "clones": {}}
            for i, (name, cond) in enumerate(CONDITIONS.items()):
                jobs.append((tc, "conditions", name, pool.submit(run_condition, work / f"c{t}{i}", tc, wrapper, cond)))
            for i, (name, spec) in enumerate(CLONES.items()):
                jobs.append((tc, "clones", name, pool.submit(run_clone, work / f"k{t}{i}", tc, wrapper, spec)))
        for tc, group, name, job in jobs:
            result[tc][group][name] = job.result()
    (work / "results.json").write_text(json.dumps(result, indent=1) + "\n")
    print(f"{len(jobs)} cases in {time.time() - started:.0f} s, results in {work / 'results.json'}")


if __name__ == "__main__":
    main()
