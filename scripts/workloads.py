#!/usr/bin/env python3
"""Fetches the public projects that Chispa is measured with, and checks the edits. Standard library only.

  fetch DIRECTORY [NAME...]     the sources and their dependencies, once: nothing after it needs the network
  check DIRECTORY [NAME...]     whether every edit still applies, builds, is noticed, and goes away again
  scenario DIRECTORY NAME       what a scenario of chispa-bench says about a project and its edits

DIRECTORY gets one directory for each project. It has to be outside of this repository, because inside of it Cargo
would take our workspace and our settings for theirs. workloads/README.md says which projects and edits there are.
"""
import json, os, re, subprocess, sys, time
from contextlib import contextmanager
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RUST = re.search(r'^channel = "(.+)"$', (ROOT / "rust-toolchain.toml").read_text(), re.M).group(1)
EDITS = [f"E{number}" for number in range(1, 13)]
# The number that the edits write. chispa-bench puts another one there each time (`vary`), and so do we once.
NUMBER, ANOTHER = "4242", "1717"
MAC = "aarch64-apple-darwin"
# Cargo takes the versions that the project has, and never asks the network.
QUIET = ["--locked", "--offline"]


class Problem(Exception):
    """Something is not as workloads/README.md says that it is."""


def attempt(words, at, given=None):
    """Whether a program goes well, and what it says. Git runs as if nobody had configured it, and Cargo leaves what it
    builds where chispa-bench has it, which is where each answer.sh looks."""
    clean = {name: value for name, value in os.environ.items() if name != "CI" and not name.startswith("GIT_")}
    clean.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull, CARGO_TARGET_DIR="target")
    both = {"stdout": subprocess.PIPE, "stderr": subprocess.STDOUT, "text": True}
    done = subprocess.run(words, cwd=at, env=clean, input=given, **both)
    return done.returncode == 0, done.stdout


def run(words, at, given=None):
    """What a program says. If it does not go well, that is a problem."""
    went_well, said = attempt(words, at, given)
    if not went_well:
        raise Problem(f"`{' '.join(words)}` fails:\n{said[-4000:]}")
    return said


def cargo(project, *words):
    """The words that start stock Cargo for a project, with the Rust that Chispa itself is built with."""
    variables = [f"{name}={value}" for name, value in project["env"].items()]
    return (["env", *variables] if variables else []) + ["cargo", f"+{RUST}", *words]


def listed(directory):
    """The projects of a list, each with the place of its edits. There may be no list."""
    file = directory / "workloads.json"
    projects = json.loads(file.read_text()) if file.exists() else {}
    return {name: {**project, "edits": directory / name} for name, project in projects.items()}


# Those that everybody has, and somebody's own, in a directory that Git ignores.
PROJECTS = {**listed(ROOT / "workloads"), **listed(ROOT / "private/workloads")}


def patches(project):
    """Where the patch of each edit is. Nobody has to write all twelve."""
    every = {edit: project["edits"] / f"{edit}.patch" for edit in EDITS}
    return {edit: patch for edit, patch in every.items() if patch.exists()}


def says(text, what):
    """A line of those that a patch has before the change."""
    line = re.search(rf"^{what}: (.+)$", text.partition("\ndiff --git ")[0], re.M)
    return line and line.group(1)


def files(text):
    """The files that a patch changes."""
    return re.findall(r"^\+\+\+ b/(.+)$", text, re.M)


@contextmanager
def applied(text, at):
    """The source has an edit for a while."""
    run(["git", "apply", "--index", "-"], at, text)
    try:
        yield
    finally:
        run(["git", "reset", "--quiet", "--hard"], at)


# Fetching


def fetch(name, project, at):
    at.mkdir(parents=True, exist_ok=True)
    run(["git", "init", "--quiet"], at)
    has_something, commit = attempt(["git", "rev-parse", "--quiet", "--verify", "HEAD"], at)
    if has_something and commit.strip() != project["commit"]:
        raise Problem(f"{at} has another commit, and it could be somebody's work. Choose another directory")
    if not has_something:
        run(["git", "fetch", "--quiet", "--depth", "1", project["url"], project["commit"]], at)
        run(["git", "checkout", "--quiet", "--detach", project["commit"]], at)
    # The commit also says which ones these are. Tests can read them, and what is there already is not fetched again.
    run(["git", "submodule", "--quiet", "update", "--init", "--depth", "1"], at)
    fetch_dependencies(project, at)
    print(f"{name}: {facts(project, at)}")


def fetch_dependencies(project, at):
    """Those of the project, and those that it has with an edit."""
    run(cargo(project, "fetch", "--locked"), at)
    for patch in patches(project).values():
        text = patch.read_text()
        if any(file.endswith(("Cargo.toml", "Cargo.lock")) for file in files(text)):
            with applied(text, at):
                run(cargo(project, "fetch", "--locked"), at)


def facts(project, at):
    """What the table in workloads/README.md says about the packages that the tests need on a Mac."""
    packages, uses = needed(project, at)
    others = [package for package in packages if package["source"]]
    kinds = [{kind for target in package["targets"] for kind in target["kind"]} for package in others]
    return (
        f"{lines(at):,} lines, {len(packages) - len(others)} packages and {len(others)} of others: "
        f"{sum('custom-build' in it for it in kinds)} with a build script, {sum('proc-macro' in it for it in kinds)} "
        f"procedural macros, {sum(compiles_c(uses[package['id']]) for package in others)} that compile C"
    )


def needed(project, at):
    """The packages, as `cargo metadata` describes them, and what each one uses. Only `cargo tree` knows which ones the
    arguments choose. It writes a directory after those of the project, which others can share name and version with."""
    tree = run(cargo(project, "tree", *project["args"], f"--target={MAC}", "--prefix=none", *QUIET), at)
    names = {(*line.split()[:2], "(/" in line) for line in tree.splitlines() if line}
    said = run(cargo(project, "metadata", "--format-version=1", f"--filter-platform={MAC}", *QUIET), at)
    known = json.loads(next(line for line in said.splitlines() if line.startswith("{")))
    uses = {node["id"]: {it["name"] for it in node["deps"]} for node in known["resolve"]["nodes"]}
    same = lambda package: (package["name"], f"v{package['version']}", not package["source"]) in names
    return [package for package in known["packages"] if same(package)], uses


def compiles_c(uses):
    """Whether a package uses what a build script calls a compiler of C with."""
    return not uses.isdisjoint({"cc", "cmake"})


def lines(at):
    """Lines of Rust that are not empty."""
    names = run(["git", "ls-files", "*.rs"], at).splitlines()
    return sum(bool(line.strip()) for name in names for line in (at / name).read_text(errors="replace").splitlines())


# Checking


def check(name, project, at):
    """Says what is wrong with each edit, and how many of them have something."""
    if run(["git", "status", "--porcelain"], at):
        raise Problem(f"{at} has changes, and checking would undo them")
    before, wrong = answer(project, at), 0
    for edit, patch in patches(project).items():
        started = time.monotonic()
        try:
            check_edit(project, at, patch.read_text(), before)
            result = "is right"
        except Problem as problem:
            wrong += 1
            result = f"IS WRONG: {problem}"
        print(f"{name} {edit} {result} ({time.monotonic() - started:.0f} s)", flush=True)
    return wrong


def check_edit(project, at, text, before):
    if not says(text, "Exercises"):
        raise Problem("it does not say what it exercises")
    if NUMBER in text and any(NUMBER in (at / file).read_text() for file in files(text) if (at / file).exists()):
        raise Problem(f"{NUMBER} was there before, so chispa-bench cannot vary it")
    # Benches are often written for the Rust of every night, so not all targets are for us.
    with applied(text, at):
        run(cargo(project, "check", *project["args"], "--bins", "--examples", "--tests", *QUIET), at)
    if says(text, "Noticed by"):
        check_noticed(project, at, text, before)


def check_noticed(project, at, text, before):
    """With the edit its test passes. If the program has another number than the test it fails, so it does look. And
    the program answers something else each time, so that chispa-bench can tell an old one from a new one. If it does
    not, the patch says why."""
    versions = [(text, True)] + ([(in_the_program(text), False)] if NUMBER in text else [])
    answers = {before}
    for version, passes in versions:
        with applied(version, at):
            if passes != test_passes(project, says(text, "Noticed by"), at):
                raise Problem("its test fails" if passes else "its test does not notice what the program does")
            answers.add(answer(project, at))
    shown = len(answers) == 1 + len(versions)
    if shown == bool(says(text, "Not in answer.sh")):
        raise Problem("answer.sh shows it, and it says that not" if shown else "answer.sh does not show it")


def in_the_program(text):
    """The patch with another number where it writes the first one. The test that expects it is further down."""
    return re.sub(rf"^(\+(?!\+\+).*?){NUMBER}", rf"\g<1>{ANOTHER}", text, count=1, flags=re.M)


def test_passes(project, test, at):
    """Runs one test. If it does not build, or is not one, that is a problem of its own."""
    _, said = attempt(cargo(project, "test", *QUIET, *test.split()), at)
    results = re.findall(r"^test result: .+ (\d+) passed; (\d+) failed;", said, re.M)
    passed, failed = (sum(int(result[which]) for result in results) for which in (0, 1))
    if passed + failed != 1:
        raise Problem(f"`{test}` runs {passed + failed} tests:\n{said[-4000:]}")
    return passed == 1


def answer(project, at):
    """What the program says when it is asked what `correct` of chispa-bench asks. It may also fail. Of a library nobody
    asks anything."""
    run(cargo(project, "build", *QUIET), at)
    script = project["edits"] / "answer.sh"
    return attempt(["sh", str(script)], at) if script.exists() else None


# Measuring


def scenario(name, project, at):
    """What depends on the project. The question, the mode and the setups are for the person who has the question."""
    # A list of texts, and a text, are the same in TOML as in JSON.
    print(f'[workload]\nname = "{name}"\ndirectory = {json.dumps(str(at))}\ncommit = "{project["commit"]}"')
    for edit, patch in patches(project).items():
        number = f'vary = "{NUMBER}"' if NUMBER in patch.read_text() else "# It has no number."
        print(f'\n[[edit]]\nname = "{edit}"\npatch = {json.dumps(str(patch))}')
        print("back = true" if edit == "E11" else number)
    script = project["edits"] / "answer.sh"
    if script.exists():
        print(f"\n[correct]\nclean = {json.dumps(cargo(project, 'build', *QUIET))}")
        print(f"answer = {json.dumps(['sh', str(script)])}")


def main(words):
    verbs = {"fetch": fetch, "check": check, "scenario": scenario}
    if len(words) < 2 or words[0] not in verbs or set(words[2:]) - set(PROJECTS):
        print(__doc__, f"\nNAME is one of {', '.join(PROJECTS)}.", file=sys.stderr)
        return 2
    directory = Path(words[1]).resolve()
    if directory == ROOT or ROOT in directory.parents:
        print(f"{directory} is inside of this repository", file=sys.stderr)
        return 2
    wrong = 0
    for name in words[2:] or PROJECTS:
        try:
            if words[0] != "fetch" and not (directory / name).exists():
                raise Problem(f"it is not in {directory} yet. `fetch` goes first")
            wrong += verbs[words[0]](name, PROJECTS[name], directory / name) or 0
        except Problem as problem:
            wrong += 1
            print(f"{name}: {problem}", file=sys.stderr)
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
