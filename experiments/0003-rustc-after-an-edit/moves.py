#!/usr/bin/env python3
"""Experiment 0003, what goes with it: how many changes move the lines below them?

Reads the last commits of four public projects that change a file of Rust that was there before. A piece of a change
moves what is below it in the file if it has more lines than those that were there, or fewer. Comments and tests count
as everything else, and nobody looks whether there is code below.

Usage: python3 moves.py <empty work dir>

It needs Git, and the network for the history of those projects. It compiles nothing.
"""
import json, re, subprocess, sys
from pathlib import Path

# How many commits of each one, or all if it has fewer.
COMMITS = 500

# The pinned workloads, and the other project of this experiment.
PROJECTS = {
    "hexyl": ("https://github.com/sharkdp/hexyl", "c4f91959efc0b67f6b944fb6e7212073ed091d3b"),
    "ripgrep": ("https://github.com/BurntSushi/ripgrep", "6670aede458f62440fc8a9aab753230902860e0e"),
    "wasm-tools": ("https://github.com/bytecodealliance/wasm-tools", "c42b6f1e79b4aa64cc5fa570d4bcaba3139a5f2c"),
    "helix": ("https://github.com/helix-editor/helix", "ffcec2edeb996a0169ca50e5d3e707cf1a1fb4b4"),
}

# Every line of what a file has inside begins with something else, so nothing there looks like one of these.
COMMIT, FILE = "commit", "diff --git "
PIECE = re.compile(r"@@ -\d+(?:,(\d+))? \+\d+(?:,(\d+))? @@")


def git(place, *words):
    return subprocess.run(["git", "-C", str(place), *words], check=True, stdout=subprocess.PIPE, text=True,
                          errors="replace").stdout


def commits(patch):
    """For each commit, for each file that it changes, whether each piece of the change moves what is below."""
    found = []
    for line in patch.splitlines():
        if line == COMMIT:
            found.append([])
        elif line.startswith(FILE):
            found[-1].append([])
        elif piece := PIECE.match(line):
            before, after = (int(it or 1) for it in piece.groups())
            found[-1][-1].append(before != after)
    return [files for files in found if any(files)]


def history(work, url, commit):
    place = work / "history"
    subprocess.run(["git", "init", "-q", "--bare", str(place)], check=True)
    git(place, "fetch", "-q", url, commit)
    # Without lines around, each piece is only what changed. A file that got another name is not one that was there.
    patch = git(place, "log", "FETCH_HEAD", f"-{COMMITS}", "--no-merges", "--diff-filter=M",
                f"--format=tformat:{COMMIT}", "--no-color", "--no-ext-diff", "-p", "--unified=0", "--", "*.rs")
    subprocess.run(["rm", "-rf", str(place)], check=True)
    return commits(patch)


def count(them):
    """How many there are, and how many of them move something."""
    them = list(them)
    return {"all": len(them), "move": sum(them)}


def main():
    work = Path(sys.argv[1]).resolve()
    work.mkdir(parents=True, exist_ok=True)
    if any(work.iterdir()):
        sys.exit(f"{work} is not empty")
    result = {}
    for name, (url, commit) in PROJECTS.items():
        found = history(work, url, commit)
        result[name] = {
            "pieces": count(piece for files in found for pieces in files for piece in pieces),
            "files": count(any(pieces) for files in found for pieces in files),
            "commits": count(any(map(any, files)) for files in found),
        }
    (work / "moves.json").write_text(json.dumps(result, indent=1) + "\n")
    print("| Project | Pieces | … that move lines | Files of a commit | … | Commits | … |")
    print(f"|---|{'---:|' * 6}")
    for name, counts in result.items():
        cells = [cell for it in counts.values() for cell in (f"{it['all']:,}", f"{it['move'] / it['all']:.0%}")]
        print(f"| {name} | {' | '.join(cells)} |")


if __name__ == "__main__":
    main()
