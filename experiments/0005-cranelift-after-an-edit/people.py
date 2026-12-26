#!/usr/bin/env python3
"""Experiment 0005, with changes that people made to a large crate: how much sooner is each one ready with Cranelift?

Takes the small commits of helix that experiment 0003 took, the oldest first. What was there before each one is built
with both back ends, each one in a directory of its own. Then the commit comes and both build it, each time another one
first.

Usage: python3 people.py <empty work dir> [level of debug information ...]

Without a level there is no debug information, as in fast answers.

It needs what run.py needs.
"""
import json, shutil, sys
from pathlib import Path

import run

LIBRARY = next(it for it in run.LIBRARIES if it.package == "helix-term")
SAME = Path(__file__).resolve().parents[1] / "0003-rustc-after-an-edit" / "people.json"
DEPTH = 1000


def commits():
    return list(dict.fromkeys(it["commit"] for it in json.loads(SAME.read_text())["samples"]))


def measure(place, debug, work):
    own = {it: work / it for it in run.BACK_ENDS}
    for folder in own.values():
        folder.mkdir()
    git = lambda *words: run.run(["git", *words], cwd=place)
    for number, commit in enumerate(commits()):
        git("checkout", "-q", f"{commit}^")
        run.run(["cargo", "fetch", "-q", "--locked"], cwd=place, env=run.environment({}))
        for back_end, folder in own.items():
            # Nothing happens here if the commit before was the one that we have just built.
            run.build(place, LIBRARY, back_end, folder, debug, is_counted=False)
        git("checkout", "-q", commit)
        # Each time another one goes first.
        for back_end in run.BACK_ENDS[::-1] if number % 2 else run.BACK_ENDS:
            # The first round of run.py only warms up, and here all of them count.
            yield run.build(place, LIBRARY, back_end, own[back_end], debug) | {"round": number + 1, "commit": commit, "debug": debug}
    for folder in own.values():
        shutil.rmtree(folder)


def main():
    work = Path(sys.argv[1]).resolve()
    work.mkdir(parents=True, exist_ok=True)
    if any(work.iterdir()):
        sys.exit(f"{work} is not empty")
    place = run.fetch(LIBRARY.project, work)
    run.run(["git", "fetch", "-q", "--depth", str(DEPTH), *run.PROJECTS[LIBRARY.project]], cwd=place)
    result = {"machine": run.machine(), "builds": []}
    levels = sys.argv[2:] or ["0"]
    for debug in levels:
        for row in measure(place, debug, work):
            result["builds"].append(row)
            print(json.dumps(row), flush=True)
            text = json.dumps(result, separators=(",", ":")).replace('{"package"', '\n{"package"')
            (work / "people.json").write_text(text + "\n")
    for debug in levels:
        print(f"debug = {debug}", run.table([it for it in result["builds"] if it["debug"] == debug]), sep="\n\n")


if __name__ == "__main__":
    main()
