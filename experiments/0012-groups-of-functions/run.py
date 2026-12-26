#!/usr/bin/env python3
"""Experiment 0012: run.py [ROUNDS [MINUTES [KIND...]]]: what an edit costs with fewer groups of functions per crate (`codegen-units`).

rustc keeps one object file for each group, and after an edit it copies all those that did not change. On a Mac that took
5 to 8% of its time. Fewer groups are fewer files, but each one has more to generate again.

There are two kinds of edits. Most of those that people make are of the first one, `lines`: the file has another number of
lines, so all that is below has moved, and what can panic there is generated again, because it says its line. With the other
one, `same`, only one function changes.

It takes two public projects, or those that UNITS_PROJECTS names. All the setups build the same source, each one in a directory of
its own, and they take turns: in each round all of them build the same edit, and another one goes first. What is not set at
all is there twice, so that the difference between the two says how much the machine changes by itself.

Each edit has another amount of code than the one before. rustc chooses by size which groups it puts together, so an edit
that grows can put them together in another way and generate many of them again. An edit of one number never shows that.

After MINUTES it begins no other round, and says what it has. It leaves units.json, with every build, and units.md in the
folder `out`. They are indications and not a benchmark.
"""
import glob, itertools, json, os, resource, shutil, statistics, subprocess, sys, time

RUST = "1.100.1"
END = time.time() + 60 * float(sys.argv[2] if len(sys.argv) > 2 else 110)
KINDS = {it: {"lines": "with one more line", "same": "no line moves"}[it] for it in sys.argv[3:] or ["lines", "same"]}
# The kinds share them.
ROUNDS = (int(sys.argv[1]) if len(sys.argv) > 1 else 8) // len(KINDS)
ROOT = os.path.join(os.environ.get("RUNNER_TEMP") or sys.exit("RUNNER_TEMP has to say where: it compiles a lot"), "units")
OUT = os.path.abspath("out")

# A number that somebody writes in the profile is also for the dependencies. Without one, rustc makes 256 at most of what it
# compiles incrementally, and 16 at most of the rest. So what everybody has is not the same as writing 256.
#
# UNITS_SETUPS has other numbers, and those are only for the packages of the workspace. That is how somebody would write a
# thousand: a dependency is compiled once, and a thousand groups would only make it longer.
OTHERS = os.environ.get("UNITS_SETUPS", "").split()
SETUPS = {"not set": None} | {it: it for it in OTHERS or ["64", "16"]} | {"not set, again": None}
# With UNITS_OPTIMIZED=1, as in a project that tests with optimisations: `opt-level = 1`.
LEVEL = os.environ.get("UNITS_OPTIMIZED", "0")


# What a build hears from whoever started this. Nothing else goes in: with `CI` there, Cargo compiles nothing incrementally.
KEPT = ["PATH", "HOME", "TMPDIR", "USER", "CARGO_HOME", "RUSTUP_HOME", "RUSTUP_AUTO_INSTALL", "CARGO_BUILD_JOBS"]


def terms(n):
    """Between one and five of them, and never as many as the time before."""
    return [n + it for it in range(n % 5 + 1)]


PROJECTS = {
    "helix": ("https://github.com/helix-editor/helix", "ffcec2edeb996a0169ca50e5d3e707cf1a1fb4b4", {
        "helix, under almost all the others": (
            "helix-core/src/wrap.rs", "tab_width_at(col, tab_width as u16)",
            lambda n: "tab_width_at(col, (tab_width as u16)" + "".join(f".wrapping_add({it})" for it in terms(n)) + ")"),
        "helix, at the top": (
            "helix-term/src/commands.rs", "let lookaround = 1000;",
            lambda n: "let lookaround = 1000" + "".join(f" + {it}" for it in terms(n)) + ";"),
    }),
    "ripgrep": ("https://github.com/BurntSushi/ripgrep", "496a9db8afade4e21334133af92fabff15f7cf4e", {
        "ripgrep, in globset": (
            "crates/globset/src/glob.rs", "String::with_capacity(bs.len())",
            lambda n: "String::with_capacity(bs.len()" + "".join(f" + {it}" for it in terms(n)) + ")"),
    }),
    # Only if somebody names it. One of its crates has more than a thousand modules, and rustc makes two groups of each.
    "ruff": ("https://github.com/astral-sh/ruff", "c43b2afd786a3169a2dae50238f41932bfa81474", {
        "ruff, in one rule of the linter": (
            "crates/ruff_linter/src/rules/flake8_bugbear/rules/assert_false.rs", "if !is_const_false(test) {",
            lambda n: "if !is_const_false(test) && std::hint::black_box(1000" + "".join(f" + {it}" for it in terms(n)) + ") > 0 {"),
        "ruff, in what all rules use": (
            "crates/ruff_linter/src/noqa.rs", "String::with_capacity(contents.len())",
            lambda n: "String::with_capacity(contents.len()" + "".join(f" + {it}" for it in terms(n)) + ")"),
    }),
}
PACKAGES = {"ruff": ["-p", "ruff", "-p", "ruff_linter", "-p", "ruff_workspace"]}


def processor():
    used = resource.getrusage(resource.RUSAGE_CHILDREN)
    return used.ru_utime + used.ru_stime


def fetch(project):
    source, commit, _ = PROJECTS[project]
    folder = f"{ROOT}/{project}"
    os.makedirs(folder)
    for command in [["git", "init", "-q"], ["git", "fetch", "-q", "--depth", "1", source, commit],
                    ["git", "checkout", "-q", "FETCH_HEAD"], ["cargo", f"+{RUST}", "fetch", "-q", "--locked"]]:
        subprocess.run(command, cwd=folder, check=True)
    return folder


def object_files(target, since):
    """How many rustc keeps for the next time, how many of them it has made since then, and how many the largest crate has."""
    kept = made = largest = 0
    for crate in glob.glob(f"{target}/debug/incremental/*"):
        sessions = glob.glob(f"{crate}/s-*/")
        files = glob.glob(f"{max(sessions, key=os.path.getmtime)}*.o") if sessions else []
        kept, largest = kept + len(files), max(largest, len(files))
        made += sum(os.path.getmtime(it) >= since for it in files)
    return kept, made, largest


def size(target):
    files = [os.lstat(os.path.join(folder, it)) for folder, _, names in os.walk(target) for it in names]
    # A file with two names is there once.
    return len(files), round(sum({(it.st_dev, it.st_ino): it.st_size for it in files}.values()) / 1e6)


def build(project, folder, setup, what, n):
    target = f"{ROOT}/target-{project}-{list(SETUPS).index(setup)}"
    environment = {it: os.environ[it] for it in KEPT if it in os.environ} | {
        "CARGO_TARGET_DIR": target, "CARGO_TERM_COLOR": "never", "CARGO_PROFILE_DEV_DEBUG": "0",
        "CARGO_PROFILE_DEV_OPT_LEVEL": LEVEL, "HELIX_DISABLE_AUTO_GRAMMAR_BUILD": "1",
    } | ({"CARGO_PROFILE_DEV_CODEGEN_UNITS": SETUPS[setup]} if SETUPS[setup] else {})
    start, used = time.time(), processor()
    others = ["--config", 'profile.dev.package."*".codegen-units=16'] if OTHERS and SETUPS[setup] else []
    command = ["cargo", f"+{RUST}", "test", "--no-run", *PACKAGES.get(project, ["--workspace"]), "--offline", *others]
    done = subprocess.run(command, cwd=folder, env=environment, capture_output=True, text=True, timeout=3000)
    row = {"what": what, "setup": setup, "n": n, "processor": round(processor() - used, 3), "wait": round(time.time() - start, 3)}
    if done.returncode:
        sys.exit(f"{row}\n{done.stderr[-4000:]}")
    row |= {"programs": done.stderr.count("Executable "), "compiled": done.stderr.count("Compiling ")}
    row["kept"], row["made"], row["largest"] = object_files(target, start)
    if not row["kept"]:
        sys.exit(f"nothing was compiled incrementally in {target}, so this would say nothing")
    if what == project:
        row["files"], row["megabytes"] = size(target)
    print(json.dumps(row), flush=True)
    return row


def edit(folder, file, text, before, after, lines=0):
    """Puts something else in a place of the file, and that many lines above it."""
    start = text.rindex("\n", 0, text.index(before)) + 1
    with open(f"{folder}/{file}", "w") as out:
        out.write(text[:start] + "// One more line.\n" * lines + text[start:].replace(before, after))


def measure(project):
    if time.time() > END:
        print(f"{project}: there was no time for it")
        return []
    folder, rows, names = fetch(project), [], list(SETUPS)
    rows += [build(project, folder, setup, project, 0) for setup in names]
    for (place, (file, before, after)), kind in itertools.product(PROJECTS[project][2].items(), KINDS):
        what = f"{place}, {KINDS[kind]}"
        with open(f"{folder}/{file}") as it:
            text = it.read()
        if text.count(before) != 1:
            sys.exit(f"{file} has {text.count(before)} times: {before}")
        # The round 0 is the first edit of this kind in that file, and does not count.
        for n in range(ROUNDS + 1):
            if time.time() > END:
                print(f"{what}: only {max(n - 1, 0)} rounds, there was no time for more")
                break
            edit(folder, file, text, before, after(n + 1), n + 1 if kind == "lines" else 0)
            order = names[n % len(names):] + names[:n % len(names)]
            rows += [build(project, folder, setup, what, n) for setup in order]
        edit(folder, file, text, before, before)
    # The disk of a Mac there is small, and somebody else comes next.
    for target in glob.glob(f"{ROOT}/target-{project}-*"):
        shutil.rmtree(target)
    return rows


def report(rows):
    system = os.uname()
    lines = [f"Rust {RUST}, `debug = 0`, `opt-level = {LEVEL}`, {system.sysname} {system.release} {system.machine}, {os.cpu_count()} cores. The median, "
             "and in parentheses the lowest and the highest. *Indications.*", "", "| Edit | codegen-units | Edits | Processor | "
             "Wait | Processor, against not set | Wait, against not set | Object files made, of those kept |",
             "|---|---|---|---|---|---|---|---|"]
    counted = [it for it in rows if it["n"]]
    for what in dict.fromkeys(it["what"] for it in counted):
        first = {it["n"]: it for it in counted if it["what"] == what and it["setup"] == "not set"}
        for setup in SETUPS:
            mine = [it for it in counted if it["what"] == what and it["setup"] == setup]
            middle = lambda key: statistics.median(it[key] for it in mine)
            against = lambda key: [it[key] / first[it["n"]][key] for it in mine]
            both = ["" if setup == "not set" else "{:.2f} ({:.2f} to {:.2f})".format(statistics.median(it), min(it), max(it))
                    for it in (against("processor"), against("wait"))]
            lines.append(f"| {what} | {setup} | {len(mine)} | {middle('processor'):.2f} s | {middle('wait'):.2f} s | {both[0]} | "
                         f"{both[1]} | {middle('made'):.0f} of {middle('kept'):.0f} |")
    lines += ["", "| Everything, from nothing | codegen-units | Processor | Wait | Files | Size |", "|---|---|---|---|---|---|"]
    lines += [f"| {it['what']} | {it['setup']} | {it['processor']:.0f} s | {it['wait']:.0f} s | {it['files']} | {it['megabytes']} MB |"
              for it in rows if "files" in it]
    return "\n".join(lines) + "\n"


def main():
    os.makedirs(ROOT)
    os.makedirs(OUT, exist_ok=True)
    rows = []
    for project in os.environ.get("UNITS_PROJECTS", " ".join(PROJECTS)).split():
        rows += measure(project)
        # After each one, in case that the next does not end.
        with open(f"{OUT}/units.json", "w") as out:
            json.dump(rows, out, indent=1)
        with open(f"{OUT}/units.md", "w") as out:
            out.write(report(rows))
    print(report(rows))


main()
