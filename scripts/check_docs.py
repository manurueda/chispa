#!/usr/bin/env python3
"""Keeps the plan and the documentation consistent. Standard library only.

Checks that
  - every relative link and heading anchor in the Markdown files exists;
  - a link such as [`Asker::ask`](ask.rs) leads to the file that has it;
  - every package (WP-000) is described once in DELEGATION.md and has its tasks
    in CHECKLIST.md, under the same title;
  - every task number is unique and belongs to the package it is listed under;
  - a task marked *Dropped* is ticked, so that nobody takes it. It is counted
    apart from the ones that are done;
  - packages depend only on packages that exist, with no cycles;
  - every WP-000 mentioned anywhere exists;
  - there are no comments in the commands that somebody may copy;
  - no script goes to a folder whose name can be empty, because it would stay
    where it is, and what it does there it would do to somebody's work;
  - the presentation links only to files and slides that exist;
  - the lists that new_rust.py compares with a new Rust are where it says.

Usage: python3 scripts/check_docs.py [--list-ready]
"""
import re, sys
from pathlib import Path
from urllib.parse import unquote

import new_rust

ROOT = Path(__file__).resolve().parent.parent
BLOB = "https://github.com/manurueda/chispa/blob/main/"
problems = []


def say(path, line, text):
    problems.append(f"{path.relative_to(ROOT)}:{line}: {text}")


def without_code(text):
    """Blank out fenced and inline code, keeping line numbers."""
    blank = lambda m: re.sub(r"[^\n]", " ", m.group(0))
    text = re.sub(r"^(```|~~~).*?^\1[^\n]*$", blank, text, flags=re.M | re.S)
    return re.sub(r"`[^`\n]*`", blank, text)


def slug(heading):
    """The anchor GitHub gives a heading."""
    heading = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", heading.strip())
    heading = re.sub(r"[`*]", "", heading).lower()
    return re.sub(r"[^\w\- ]", "", heading).replace(" ", "-")


def anchors(path, cache={}):
    if path not in cache:
        seen, found = {}, set()
        fenced = re.sub(r"^(```|~~~).*?^\1[^\n]*$", "", path.read_text(), flags=re.M | re.S)
        for m in re.finditer(r"^#{1,6} +(.+?) *#*$", fenced, re.M):
            s = slug(m.group(1))
            n = seen.get(s, 0)
            seen[s] = n + 1
            found.add(s if n == 0 else f"{s}-{n}")
        cache[path] = found
    return cache[path]


def check_links(path):
    text = without_code(path.read_text())
    for m in re.finditer(r"\]\(\s*<?([^)\s>]+)", text):
        target, line = m.group(1), text.count("\n", 0, m.start()) + 1
        if target.startswith(BLOB):
            target = "/" + target[len(BLOB):]
        elif re.match(r"[a-z][a-z0-9+.-]*:", target):
            continue
        name, _, anchor = target.partition("#")
        dest = path if not name else ROOT / unquote(name[1:]) if name.startswith("/") else path.parent / unquote(name)
        if not dest.exists():
            say(path, line, f"broken link: {m.group(1)}")
        elif anchor and dest.suffix == ".md" and unquote(anchor) not in anchors(dest.resolve()):
            say(path, line, f"no such heading: {m.group(1)}")


def check_names(path):
    """The last name is something in that file, and so is the one before it if it is a type."""
    text = path.read_text()
    for m in re.finditer(r"\[`([A-Za-z_]\w*(?:::\w+)*)::(\w+)`\]\(([^)#\s]+\.rs)\)", text):
        where, name, file = m.group(1).split("::")[-1], m.group(2), path.parent / unquote(m.group(3))
        code = file.read_text() if file.is_file() else ""
        has_it = re.search(rf"\b(?:fn|struct|enum|trait|const|static|type|mod) {name}\b", code)
        # Without the file, the link has been reported already.
        if code and not (has_it and (where[0].islower() or re.search(rf"\b{where}\b", code))):
            say(path, text.count("\n", 0, m.start()) + 1, f"{where}::{name} is not in {m.group(3)}")


def check_commands(path):
    """The zsh of a new Mac takes a comment for more arguments, and an apostrophe in it for the start of a text."""
    text = path.read_text()
    for block in re.finditer(r"^( *)```sh\n(?! *#!)(.*?)^\1```", text, re.M | re.S):
        for m in re.finditer(r"(^|\s)#", block.group(2)):
            say(path, text.count("\n", 0, block.start(2) + m.end()) + 1, "a comment that somebody would paste with the command")


def check_folders(path):
    """In `cd "$(mktemp -d)"` nobody hears that `mktemp` has failed, and `cd ""` is no error."""
    for line, text in enumerate(path.read_text().splitlines(), 1):
        if re.search(r'\bcd +"?\$\((?:[^()]|\([^()]*\))*\)(?!/)', text):
            say(path, line, "a folder whose name can be empty: ask for it in a line before, and stop if there is none")


def packages(path):
    """number -> (title, line, body) for every '### WP-000 Title' section."""
    text, out = path.read_text(), {}
    heads = list(re.finditer(r"^### WP-(\d{3}) (.+)$", text, re.M))
    for i, m in enumerate(heads):
        line = text.count("\n", 0, m.start()) + 1
        end = min([h.start() for h in heads[i + 1:i + 2]] + [m.end() + x.start() for x in re.finditer(r"^##? ", text[m.end():], re.M)][:2] or [len(text)])
        if m.group(1) in out:
            say(path, line, f"WP-{m.group(1)} appears twice")
        out[m.group(1)] = (m.group(2).strip(), line, text[m.end():end])
    return out


def check_plan():
    plan, tasks = ROOT / "DELEGATION.md", ROOT / "CHECKLIST.md"
    briefs, lists = packages(plan), packages(tasks)
    for n in sorted(set(briefs) ^ set(lists)):
        where, missing = (plan, tasks) if n in briefs else (tasks, plan)
        say(where, (briefs.get(n) or lists.get(n))[1], f"WP-{n} is missing from {missing.name}")
    deps, done = {}, {}
    for n, (title, line, body) in briefs.items():
        if n in lists and lists[n][0] != title:
            say(plan, line, f"WP-{n} is called '{lists[n][0]}' in CHECKLIST.md")
        m = re.search(r"\*\*Depends on:?\*\* *([^|\n]+)", body)
        if not m:
            say(plan, line, f"WP-{n} does not say what it depends on")
        deps[n] = re.findall(r"WP-(\d{3})", m.group(1)) if m else []
        for d in deps[n]:
            if d not in briefs:
                say(plan, line, f"WP-{n} depends on WP-{d}, which does not exist")
    seen = {}
    for n, (title, line, body) in lists.items():
        boxes = re.findall(r"^ *- \[([ xX])\] \*\*(\d{3})\.(\d+)\*\*(.*)", body, re.M)
        loose = [l for l in re.findall(r"^ *- \[[ xX]\] .*$", body, re.M) if not re.match(r" *- \[[ xX]\] \*\*\d{3}\.\d+\*\*", l)]
        for l in loose:
            say(tasks, line, f"task without a number under WP-{n}: {l.strip()[:60]}")
        if not boxes:
            say(tasks, line, f"WP-{n} has no tasks")
        for mark, owner, k, text in boxes:
            if owner != n:
                say(tasks, line, f"task {owner}.{k} is listed under WP-{n}")
            if (owner, k) in seen:
                say(tasks, line, f"task {owner}.{k} appears twice")
            is_dropped = "*Dropped: " in text
            if is_dropped and mark == " ":
                say(tasks, line, f"task {owner}.{k} is dropped and not ticked")
            seen[(owner, k)] = "dropped" if is_dropped else "open" if mark == " " else "done"
        done[n] = bool(boxes) and all(b[0] != " " for b in boxes)
    state = {}

    def visit(n, trail):
        if state.get(n) == 1:
            say(plan, briefs[n][1], "dependency cycle: " + " -> ".join(f"WP-{x}" for x in trail[trail.index(n):] + [n]))
        elif n in briefs and n not in state:
            state[n] = 1
            for d in deps[n]:
                visit(d, trail + [n])
            state[n] = 2

    for n in briefs:
        visit(n, [])
    ready = [n for n in sorted(briefs) if not done.get(n) and all(done.get(d) for d in deps[n])]
    return briefs, seen, ready


def check_presentation(path):
    html = path.read_text()
    ids = set(re.findall(r'\bid="([^"]+)"', html))
    for m in re.finditer(r'href="([^"]+)"', html):
        href, line = m.group(1), html.count("\n", 0, m.start()) + 1
        if href.startswith("#") and len(href) > 1 and href[1:] not in ids:
            say(path, line, f"no such slide: {href}")
        elif href.startswith(BLOB):
            name, _, anchor = href[len(BLOB):].partition("#")
            dest = ROOT / unquote(name)
            if not dest.exists():
                say(path, line, f"broken link: {href}")
            elif anchor and dest.suffix == ".md" and anchor not in anchors(dest.resolve()):
                say(path, line, f"no such heading: {href}")


def check_lists():
    for watch in new_rust.WATCHES:
        list(new_rust.ours(watch))
    problems.extend(f"scripts/new_rust.py: {it}" for it in new_rust.wrong)


def ours(pattern):
    return [p for p in sorted(ROOT.rglob(pattern)) if not {"target", "node_modules", "private"} & set(p.relative_to(ROOT).parts)]


def main():
    docs = ours("*.md")
    for p in docs:
        check_links(p)
        check_names(p)
        check_commands(p)
    for p in ours("*.sh"):
        check_folders(p)
    briefs, tasks, ready = check_plan()
    for p in docs + [ROOT / "docs/index.html"]:
        for m in re.finditer(r"WP-(\d{3})\b", p.read_text()):
            if m.group(1) not in briefs and m.group(1) != "000":
                say(p, p.read_text().count("\n", 0, m.start()) + 1, f"WP-{m.group(1)} does not exist")
    check_presentation(ROOT / "docs/index.html")
    check_lists()
    for line in problems:
        print(line)
    count = list(tasks.values()).count
    print(f"{len(docs)} documents, {len(briefs)} packages, {len(tasks)} tasks ({count('done')} done, {count('dropped')} dropped), {len(problems)} problems")
    if "--list-ready" in sys.argv:
        print("Ready to start: " + ", ".join(f"WP-{n}" for n in ready))
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
