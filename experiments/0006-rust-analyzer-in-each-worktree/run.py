#!/usr/bin/env python3
"""What rust-analyzer costs in each worktree, when there are 1, 4 or 8 of them, and what our cache takes away.

    git clone https://github.com/BurntSushi/ripgrep; git -C ripgrep checkout 6670aede458f62440fc8a9aab753230902860e0e
    git -C ripgrep rm -r crates/globset/benches crates/ignore/benches
    git -C ripgrep commit -m "They need a nightly"
    rustup component add rust-src
    cargo build --release --locked -p chispa-cache
    python3 run.py target/release/chispa-rustc ripgrep > results.json

If rust-src is missing, the first rust-analyzer adds it. Then the toolchain is another one, and the first round shares
nothing.

In each round there are new worktrees. rust-analyzer starts in all of them at the same time, and then somebody saves a
change in all of them, each one another, and then once more. One worktree more was checked in a terminal before, which
is what the cache has when it starts.

Linux only: it reads /proc. It takes the client and the version of rust-analyzer from scripts/try_tools.py.
"""
import json, multiprocessing, os, random, subprocess, sys, tempfile, time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
import try_tools

ROUNDS, COUNTS = 3, (1, 4, 8)
# To be sure that nothing begins again, the client waits this long when all has ended.
WAITS = 1
CHECK = "cargo check --workspace --all-targets"
# A crate that the ones above it use, with a private function more: they stay as they are.
FILE, BEFORE = "crates/printer/src/standard.rs", "/// A writer for the prelude"
TICK = os.sysconf("SC_CLK_TCK")


def processor(process):
    """The seconds of processor of a process, and of what it has started and has ended."""
    fields = Path(f"/proc/{process}/stat").read_text().rsplit(")", 1)[1].split()
    own, others = (sum(map(int, fields[at:at + 2])) / TICK for at in (11, 13))
    return {"own_s": own, "cargo_s": others}


def family(process):
    """A process and all that it has started and is still there."""
    children = Path(f"/proc/{process}/task/{process}/children")
    others = [int(it) for task in children.parents[1].iterdir() for it in (task / "children").read_text().split()]
    return [process] + [it for child in others for it in family(child)]


def memory(process):
    """The megabytes that only they use, with their part of what they share."""
    lines = [line for it in family(process) for line in Path(f"/proc/{it}/smaps_rollup").read_text().splitlines()]
    return sum(int(it.split()[1]) for it in lines if it.startswith("Pss:")) / 1024


def edit(worktree, start):
    """What one editor costs: until it is ready, and then after something is saved."""
    start.wait()
    since = time.monotonic()
    editor = try_tools.Editor(worktree)
    try:
        process = editor.server.pid
        editor.open(FILE)
        editor.after_check(1)
        ready = {"wall_s": time.monotonic() - since - WAITS, "checks": editor.ended, **processor(process)}
        ready["memory_mb"] = memory(process)
        found, was = {"ready": ready}, processor(process)
        for name in ("saved", "saved again"):
            start.wait()
            since, checks = time.monotonic(), editor.ended
            function = name.replace(" ", "_")
            editor.save(FILE, BEFORE, f"fn {function}() -> u32 {{\n    {random.randrange(1 << 32)}\n}}\n\n{BEFORE}")
            editor.after_check(checks + 1)
            found[name] = {"wall_s": time.monotonic() - since - WAITS, "checks": editor.ended - checks}
            found[name]["memory_mb"] = memory(process)
            now = processor(process)
            found[name] |= {it: now[it] - was[it] for it in now}
            was = now
        return found
    finally:
        editor.close()


def run_editor(worktree, start, answers):
    answers.put(edit(worktree, start))


def together(worktrees):
    """Opens all of them at the same time."""
    start, answers = multiprocessing.Barrier(len(worktrees)), multiprocessing.Queue()
    editors = [multiprocessing.Process(target=run_editor, args=(it, start, answers)) for it in worktrees]
    for it in editors:
        it.start()
    found = [answers.get(timeout=900) for _ in editors]
    for it in editors:
        it.join()
    return found


def outcomes(journal):
    counts = {}
    for it in journal:
        counts[it["outcome"]] = counts.get(it["outcome"], 0) + 1
    return counts


def main():
    wrapper, repository = (Path(it).resolve() for it in sys.argv[1:3])
    folder = Path(tempfile.mkdtemp(prefix="chispa-editors-")).resolve()
    tools = folder / "tools"
    tools.mkdir()
    try_tools.fetch("rust-analyzer", tools)

    def worktree(name, cache):
        try_tools.git(repository, "worktree", "add", "--quiet", "--detach", str(folder / name))
        return try_tools.Worktree(folder / name, tools, cache, wrapper if cache else None)

    samples = []
    for block in range(ROUNDS):
        setups = [(count, with_us) for count in COUNTS for with_us in (False, True)]
        random.shuffle(setups)
        for count, with_us in setups:
            name = f"{block}-{count}-{'with' if with_us else 'without'}"
            cache = folder / f"cache-{name}" if with_us else None
            if cache:
                cache.mkdir(mode=0o700)
            before = worktree(f"{name}-terminal", cache)
            checked = before.run(CHECK)
            assert checked["how it ends"] == "0", checked["it says"]
            known = len(before.journal()) if cache else 0
            load = os.getloadavg()[0]
            found = together([worktree(f"{name}-{it}", cache) for it in range(count)])
            shared = outcomes(before.journal()[known:]) if cache else {}
            sample = {"block": block, "worktrees": count, "with_us": with_us, "load_before": load}
            samples.append(sample | {"journal": shared, "editors": found})
            print(json.dumps(samples[-1]), file=sys.stderr, flush=True)
    versions = [subprocess.run(it.split(), cwd=repository, capture_output=True, text=True).stdout.strip()
                for it in ("rustc -vV", "cargo -V", "uname -srm", "git rev-parse HEAD")]
    print(json.dumps({"versions": versions, "cores": os.cpu_count(), "samples": samples}, indent=1))


if __name__ == "__main__":
    main()
