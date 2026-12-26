#!/usr/bin/env python3
"""Experiment 0003, with the edits of the pinned workloads: what does rustc do with its time after each one?

Each edit is a patch. It is made in a project where everything is built, rustc says where the time went, as in run.py,
and then it is taken away again. The edits are E1 to E9. The other three are a feature, a branch and another version of
a dependency, and what they cost is in other places.

Usage: python3 pinned.py <empty work dir> <directory with workloads.json> [project ...]

It needs what run.py needs.
"""
import json, os, subprocess, sys
from pathlib import Path

import run

EDITS = [f"E{number}" for number in range(1, 10)]
DEBUG = ["0", "2"]
# The number that the patches write. Each time it is another one with as many digits.
NUMBER = 4242


def apply(patch, place, *how):
    subprocess.run(["git", "apply", *how, "-"], input=patch, cwd=place, text=True, check=True)


def measure(place, project, patches, debug, work):
    """A sample for each edit. The first one is there twice, because the first build after everything warms up."""
    everything = dict(jobs=os.cpu_count())
    run.build(place, project["args"], debug, work, **everything)
    for number, edit in enumerate(EDITS[:1] + EDITS):
        patch = (patches / f"{edit}.patch").read_text().replace(str(NUMBER), str(NUMBER + 1 + number))
        apply(patch, place)
        took, units = run.profiled(place, project["args"], debug, work)
        yield {"project": place.name, "debug": debug, "edit": edit, "step": "profile" if number else "warm-up",
               "wall_s": took, "units": units}
        apply(patch, place, "--reverse")
        run.build(place, project["args"], debug, work, **everything)


def table(samples):
    """For all that rustc did after each edit: how many times it ran, how long, and which share was what. And how long
    that takes for whoever waits, and the share of LLVM in that."""
    rows = ["| Project | Edit | Debug | rustc ran | All, ms | Code | Front end | Linking | Wait, ms | LLVM |",
            f"|{'---|' * 3}{'---:|' * 7}"]
    for it in samples:
        if it["step"] == "profile":
            parts = run.middle([it["units"]], lambda unit: True)
            whole = sum(parts.values())
            shares = [f"{parts[part] / whole:.0%}" for part in ["code", run.FRONT, "linking"]]
            cells = [it["project"], it["edit"], it["debug"], str(len(it["units"])), f"{whole:.0f}", *shares,
                     f"{it['wall_s'] * 1000:.0f}", f"{run.of_the_wait(it):.0%}"]
            rows.append(f"| {' | '.join(cells)} |")
    return "\n".join(rows)


def main():
    work, workloads = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
    work.mkdir(parents=True, exist_ok=True)
    if any(work.iterdir()):
        sys.exit(f"{work} is not empty")
    projects = json.loads((workloads / "workloads.json").read_text())
    result = {"machine": run.machine(), "samples": []}
    for name in sys.argv[3:] or projects:
        project = projects[name]
        place = run.fetch(name, project["url"], project["commit"], work)
        for debug in DEBUG:
            for sample in measure(place, project, workloads / name, debug, work):
                result["samples"].append(sample)
                print(name, sample["edit"], debug, sample["step"], sample["wall_s"], "s", flush=True)
                run.write(result, work / "pinned.json")
            run.forget_targets(work)
    print(table(result["samples"]))


if __name__ == "__main__":
    main()
