#!/usr/bin/env python3
"""Experiment 0003, with changes that people made to a large crate: how long is LLVM at work after each one?

Takes the last small commits of helix that change `helix-term`, its largest crate, and goes from the oldest one to the
newest. What was there before each one is built, then the commit comes, and rustc says where the time went, as in run.py.
A commit that changes what helix depends on does not count, because that builds much more than somebody's edit.

Usage: python3 people.py <empty work dir> [level of debug information ...]

It needs what run.py needs.
"""
import json, os, statistics, sys
from pathlib import Path

import run

CRATE = "helix-term"
COMMITS = 20
# How far back we look for them, and the most lines that one of them adds and takes away.
DEPTH = 1000
LINES = 40


def git(place, *words):
    return run.run(["git", *words], cwd=place)


def small(place):
    """The commits that fit, the oldest first, with how many lines each one adds and takes away."""
    found = []
    # The oldest one that is here has nobody before it.
    for commit in git(place, "log", "--no-merges", "--format=%H", f"-{DEPTH // 2}", "--", f"{CRATE}/src").splitlines():
        files = [it.split("\t") for it in git(place, "show", "--numstat", "--format=", commit).splitlines()]
        if all(name.endswith(".rs") for _, _, name in files):
            added, gone = (sum(int(it[side]) for it in files) for side in (0, 1))
            found += [(commit, added, gone)] if added + gone <= LINES else []
        if len(found) == COMMITS:
            break
    return found[::-1]


def measure(place, debug, work):
    for commit, added, gone in small(place):
        git(place, "checkout", "-q", f"{commit}^")
        run.run(["cargo", "fetch", "-q", "--locked"], cwd=place, env=run.environment({}))
        run.build(place, ["-p", CRATE], debug, work, jobs=os.cpu_count())
        git(place, "checkout", "-q", commit)
        took, units = run.profiled(place, ["-p", CRATE], debug, work)
        yield {"commit": commit, "added": added, "gone": gone, "debug": debug, "wall_s": took, "units": units}


def table(samples):
    """The same as after the edits of the workloads, and what they say together."""
    rows = []
    for it in samples:
        parts = run.middle([it["units"]], lambda unit: True)
        whole = sum(parts.values())
        shares = [f"{parts[part] / whole:.0%}" for part in ["code", run.FRONT, "linking"]]
        rows.append([f"`{it['commit'][:10]}`", f"+{it['added']} -{it['gone']}", it["debug"], str(len(it["units"])),
                     f"{whole:.0f}", *shares, f"{it['wall_s'] * 1000:.0f}", f"{run.of_the_wait(it):.0%}"])
    heads = ["Commit", "Lines", "Debug", "rustc ran", "All, ms", "Code", "Front end", "Linking", "Wait, ms", "LLVM"]
    return "\n".join([run.table(heads, rows), "", *together(samples)])


def together(samples):
    for debug in dict.fromkeys(it["debug"] for it in samples):
        same = [it for it in samples if it["debug"] == debug]
        shares = [run.of_the_wait(it) for it in same]
        all_of_them = sum(run.of_the_wait(it) * it["wall_s"] for it in same) / sum(it["wall_s"] for it in same)
        yield (f"debug = {debug}, {len(same)} commits: LLVM is at work in {min(shares):.0%} to {max(shares):.0%} of the wait, "
               f"the middle one {statistics.median(shares):.0%}, and in {all_of_them:.0%} of all of it")


def main():
    work = Path(sys.argv[1]).resolve()
    work.mkdir(parents=True, exist_ok=True)
    if any(work.iterdir()):
        sys.exit(f"{work} is not empty")
    url, commit = run.PROJECTS["helix"]
    place = run.fetch("helix", url, commit, work)
    git(place, "fetch", "-q", "--depth", str(DEPTH), url, commit)
    result = {"machine": run.machine(), "samples": []}
    for debug in sys.argv[2:] or run.DEBUG:
        for sample in measure(place, debug, work):
            result["samples"].append(sample)
            print(sample["commit"][:10], debug, sample["wall_s"], "s", f"{run.of_the_wait(sample):.0%}", flush=True)
            (work / "people.json").write_text(json.dumps(result, separators=(",", ":")).replace('{"commit"', '\n{"commit"'))
        git(place, "checkout", "-q", commit)
        run.forget_targets(work)
    print(table(result["samples"]))


if __name__ == "__main__":
    main()
