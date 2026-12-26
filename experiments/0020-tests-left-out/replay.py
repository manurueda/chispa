"""Only to measure: how many tests each edit of a project leaves out, and whether one of them would have failed.

replay.py commits FOLDER COUNT LAST [arguments of cargo test]     the last COUNT commits up to LAST that touch Rust
replay.py mutants FOLDER MUTANTS SEED COUNT [arguments of cargo test]     MUTANTS is what `cargo mutants --list --json --diff` says

With REPLAY_OTHER, such as aarch64-apple-darwin, it also compiles each step for that machine. Nobody can run that here,
but what each test reaches is in the object files. So what fails here has to be among what would run there.

At each step it compiles, with the tool in the place of the linker, runs all the tests, and says which groups of tests had
passed before with the same key and with the files that their program had looked for as they are now. Those would have been
left out. If one of them fails, that is a miss, and there must be none. Then it runs the others by themselves, as `quick`
would, and says if one of those ends in another way than with all the others.

What `quick` leaves out without this is there too, as `before`: the tests of a program that is the same file as before.

FOLDER is a copy of the project only for this: it goes from commit to commit there. It does not begin if there is something
in it that nobody has committed, because that would be lost.
"""
import hashlib, json, os, random, re, shutil, subprocess, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
HOME = os.path.expanduser("~")
# What strace says of a call with a path: its name, the folder from where the path goes, the path and what comes after.
CALL = re.compile(r'^\d+ +(\w+)\((?:(?:AT_FDCWD|\d+)<([^>]*)>, )?"((?:[^"\\]|\\.)*)"(.*)$', re.M)
# Those that make something, and what is made by them is not something that a program finds.
MAKES = re.compile(r"mkdir|mknod")
# A mutant can make a test never end, or ask for all the memory. `run.sh` has the same limits.
PATIENCE = int(os.environ.get("REPLAY_PATIENCE", 240))
OTHER = os.environ.get("REPLAY_OTHER")


class Project:
    def __init__(self, folder, args):
        self.folder, self.args = os.path.abspath(folder), args
        if changed := self.git("status", "--porcelain", "--untracked-files=no"):
            sys.exit(f"There are changes in {self.folder} that nobody has committed, and they would be lost:\n{changed}")
        self.out = f"{HOME}/replay/{os.path.basename(self.folder)}"
        self.target = f"{HOME}/t/{os.path.basename(self.folder)}"
        # Program -> for each time that it ran: what it had looked for, the keys that passed, and itself if all passed.
        self.past = {}
        self.totals = dict.fromkeys(("steps", "tests", "ran", "skipped", "before", "missed", "failed", "otherwise"), 0)
        self.milliseconds = {"all of them": 0, "only the others": 0}
        # Program -> how each of its tests ended in this step, those of which it says nothing, and those that would have
        # been left out.
        self.ended = {}
        self.other = Other(self) if OTHER else None

    def environment(self):
        runner = {f"CARGO_TARGET_{it}_UNKNOWN_LINUX_GNU_RUNNER": f"{HERE}/run.sh" for it in ("AARCH64", "X86_64")}
        return os.environ | runner | {"REACH_OUT": f"{self.out}/facts", "REPLAY_OUT": f"{self.out}/said",
                                      "CARGO_TARGET_DIR": self.target, "CARGO_TERM_COLOR": "never"}

    def cargo(self, *words, **variables):
        return subprocess.run(["cargo", "test", *self.args, *words], cwd=self.folder, env=self.environment() | variables,
                              capture_output=True, text=True)

    def step(self, title):
        """Builds and runs everything as it is now. Says what would have been left out."""
        shutil.rmtree(f"{self.out}/said", ignore_errors=True)
        begin = time.time()
        built = self.cargo("--no-run")
        if built.returncode:
            print(f"{title}: does not compile: " + " ".join(it for it in built.stderr.split("\n") if it.startswith("error"))[:200])
            return False
        middle = time.time()
        self.cargo("--no-fail-fast")
        line = self.compare()
        print(f"{title}: {line}, built in {middle - begin:.0f} s, ran in {time.time() - middle:.0f} s", flush=True)
        if self.other:
            print(f"   {OTHER}: {self.other.step(self.ended)}", flush=True)
        return True

    def compare(self):
        said = f"{self.out}/said"
        counts, self.ended = dict.fromkeys(self.totals, 0) | {"steps": 1}, {}
        ends = sorted(it for it in os.listdir(said) if it.endswith(".end")) if os.path.isdir(said) else []
        for end in ends:
            self.compare_one(end[:-4], counts)
        for name, count in counts.items():
            self.totals[name] += count
        return ", ".join(f"{name} {count}" for name, count in counts.items() if name != "steps")

    def compare_one(self, program, counts):
        with open(f"{self.out}/said/{program}.end") as file:
            code, took, start = file.read().strip().split(" ", 2)
        with open(f"{self.out}/said/{program}.said", errors="replace") as file:
            results = ends(file.read())
        ran = {name: it for name, it in results.items() if not it.startswith("ignored")}
        counts["tests"] += len(ran)
        failed = {name for name, it in ran.items() if not it.startswith("ok")}
        counts["failed"] += len(failed)
        groups = self.groups(program)
        if groups is None:
            counts["ran"] += len(ran)
            return
        looked, itself = self.looked(program, start), content(self.program(program), False)
        good = [it for it in self.past.get(program, []) if all(content(*key) == was for key, was in it[0].items())]
        known = set().union(*(keys for _, keys, _ in good))
        left_out = {name for group in groups if group["key"] in known for name in group["tests"]}
        skipped = left_out & set(ran)
        if itself in (it for _, _, it in good):
            counts["before"] += len(ran)
        counts["skipped"] += len(skipped)
        counts["ran"] += len(ran) - len(skipped)
        missed = failed & skipped
        # One that ended before its time says nothing of the tests that had not run.
        silent = {name for group in groups for name in group["tests"]} - set(results)
        for name in sorted(missed):
            print(f"   MISSED {program} {name}: {ran[name]}")
        if silent:
            # The one that did not let the others go on can be among those left out, so they run by themselves.
            quiet = sorted(silent & left_out)
            found = self.run_only(program, quiet) if quiet else {}
            stuck = [name for name in quiet if not found.get(name, "").startswith(("ok", "ignored"))]
            print(f"   {program} ended with {code} and says nothing of {len(silent)} tests, {len(quiet)} of them left out")
            for name in stuck:
                print(f"   MISSED {program} {name}: {found.get(name)}")
            counts["missed"] += len(stuck)
        self.ended[program] = results, silent, left_out
        counts["missed"] += len(missed)
        self.run_others(program, [name for group in groups if group["key"] not in known for name in group["tests"]], results, counts, int(took))
        if not silent and (failed or code == "0"):
            passed = {group["key"] for group in groups if not failed & set(group["tests"])}
            self.past.setdefault(program, []).append((looked, passed, None if failed else itself))

    def run_others(self, program, names, results, counts, took):
        """Runs only the tests that have to, and compares how they end with how they ended with all the others."""
        self.milliseconds["all of them"] += took
        if not names or len(names) == len(results):
            self.milliseconds["only the others"] += took if names else 0
            return
        begin = time.time()
        found = self.run_only(program, names)
        self.milliseconds["only the others"] += int(1000 * (time.time() - begin))
        other = [name for name in names if name in results and found.get(name) != results[name]]
        for name in other[:5]:
            print(f"   OTHERWISE {program} {name}: {results[name]} with all, {found.get(name)} without the known ones")
        counts["otherwise"] += len(other)

    def run_only(self, program, names):
        """How some tests end by themselves."""
        script = f'. "$1"; shift; ulimit -v 8000000; exec timeout {PATIENCE} "$program" "$@"'
        start = ["env", "-i", "bash", "-c", script, "bash", f"{self.out}/said/{program}.start", "--exact", *names]
        return ends(subprocess.run(start, capture_output=True, text=True, errors="replace").stdout)

    def groups(self, program):
        try:
            with open(f"{self.out}/facts/{program}.groups") as file:
                return json.load(file)
        except OSError:
            return None

    def looked(self, program, start):
        """What a program has looked for in the project, with what is there. That stands for what `chispa-witness` sees.
        The rest of the machine does not change here."""
        try:
            with open(f"{self.out}/said/{program}.trace", errors="replace") as file:
                calls = CALL.findall(file.read())
        except OSError:
            return {}
        looked, made = set(), set()
        for name, base, path, rest in calls:
            path = os.path.normpath(os.path.join(base or start, path))
            if (MAKES.match(name) or "O_CREAT" in rest) and not rest.rstrip().endswith(")"):
                made.add(path)
            elif name != "getcwd" and not any(path == it or path.startswith(it + "/") for it in made):
                looked.add((path, "O_DIRECTORY" in rest))
        ours = (self.folder + "/", self.target + "/")
        own = os.path.realpath(self.program(program))
        return {it: content(*it) for it in looked if it[0].startswith(ours) and os.path.realpath(it[0]) != own}

    def program(self, name):
        """Where a test program is, by what its start says."""
        with open(f"{self.out}/said/{name}.start") as file:
            return file.read().rstrip().rsplit("program=", 1)[1]

    def git(self, *words):
        return subprocess.run(["git", *words], cwd=self.folder, capture_output=True, text=True, check=True).stdout.strip()

    def summary(self):
        print("ALL: " + ", ".join(f"{name} {count}" for name, count in self.totals.items()))
        print("milliseconds in tests: " + ", ".join(f"{name} {count}" for name, count in self.milliseconds.items()))
        if self.totals["tests"]:
            print(f"skipped {100 * self.totals['skipped'] / self.totals['tests']:.1f} % of all, "
                  f"{100 * self.totals['before'] / self.totals['tests']:.1f} % in programs that are the same as before")
        if self.other:
            print(f"ALL {OTHER}: " + ", ".join(f"{name} {count}" for name, count in self.other.totals.items()))


class Other:
    """The same programs for another machine."""

    def __init__(self, project):
        self.project, self.out = project, f"{project.out}/other"
        # Program -> the keys that passed, as far as one can say so here.
        self.past = {}
        self.totals = dict.fromkeys(("tests", "failed", "skipped", "missed", "skipped only here", "skipped only there", "unknown"), 0)

    def step(self, ended):
        built = self.project.cargo("--no-run", "--target", OTHER, REACH_OUT=self.out, SDKROOT=HOME)
        if built.returncode:
            return "does not compile: " + " ".join(it for it in built.stderr.split("\n") if it.startswith("error"))[:300]
        counts, programs = dict.fromkeys(self.totals, 0), self.programs()
        for program, (results, silent, left_out) in ended.items():
            self.compare(program, results, silent, left_out, self.like(program, results, programs), counts)
        for name, count in counts.items():
            self.totals[name] += count
        return ", ".join(f"{name} {count}" for name, count in counts.items())

    def compare(self, program, results, silent, left_out, groups, counts):
        known = self.past.get(program, set())
        skipped = {name for group in groups if group["key"] in known for name in group["tests"]}
        if quiet := sorted(skipped & silent):
            # One of them can be the one that did not let the others go on.
            alone = self.project.run_only(program, quiet)
            results = results | {name: alone.get(name, "it does not end well") for name in quiet}
        ran = {name for name, it in results.items() if not it.startswith("ignored")}
        there = {name for group in groups for name in group["tests"]}
        failed = {name for name in ran & there if not results[name].startswith("ok")}
        skipped &= ran
        counts["tests"] += len(ran & there)
        counts["unknown"] += len(ran - there)
        counts["failed"] += len(failed)
        counts["skipped"] += len(skipped)
        counts["missed"] += len(failed & skipped)
        for name in sorted(failed & skipped):
            print(f"   MISSED {OTHER} {program} {name}: {results[name]}")
        here, only = (left_out - skipped) & ran & there, skipped - left_out
        counts["skipped only here"] += len(here)
        counts["skipped only there"] += len(only)
        if only:
            print(f"   skipped only there: {program} " + " ".join(sorted(only)[:6]))
        if not silent:
            # One that has ended in another way here can only have failed because of what it reaches.
            passed = {group["key"] for group in groups if not failed & set(group["tests"])}
            self.past.setdefault(program, set()).update(passed)

    def programs(self):
        """The groups of each program, or why nobody can tell."""
        found = {}
        for file in sorted(os.listdir(self.out)) if os.path.isdir(self.out) else []:
            name, end = os.path.splitext(file)
            with open(f"{self.out}/{file}") as text:
                if end == ".groups":
                    found[name] = json.load(text)
                elif end == ".txt" and not os.path.exists(f"{self.out}/{name}.groups"):
                    found[name] = text.read().strip()
        return found

    def like(self, program, results, programs):
        """The program there that has the tests of this one. The number in its name is another one."""
        alike = [it for name, it in programs.items() if name.rsplit("-", 1)[0] == program.rsplit("-", 1)[0]]
        known = [it for it in alike if isinstance(it, list)]
        if not known:
            print(f"   nobody can tell about {program}: {alike[:1]}")
            return []
        return max(known, key=lambda groups: len({test for it in groups for test in it["tests"]} & set(results)))


def ends(said):
    """How each test ended, by what the harness prints."""
    return dict(re.findall(r"^test (\S+)(?: - should panic)? \.\.\. (.*)$", said, re.M))


def content(path, names):
    """What is in a file, or that a folder is there, with the names in it if somebody has read those."""
    try:
        if os.path.isdir(path):
            return " ".join(sorted(os.listdir(path))) if names else "a folder"
        with open(path, "rb") as file:
            return hashlib.blake2b(file.read()).hexdigest()
    except OSError:
        return None


def commits(folder, count, last, *args):
    project = Project(folder, args)
    log = project.git("log", "--first-parent", "--format=%h", f"-{count}", last, "--", "*.rs").split("\n")
    until = time.time() + float(os.environ.get("REPLAY_SECONDS", 600))
    for commit in reversed(log):
        if time.time() > until:
            print("no more time")
            break
        project.git("checkout", "-q", "-f", commit)
        project.step(commit + " " + project.git("log", "-1", "--format=%s")[:50])
    project.summary()


def mutants(folder, mutants, seed, count, *args):
    with open(mutants) as file:
        all_mutants = json.load(file)
    project = Project(folder, args)
    if not project.step("as it is"):
        return
    first, usual = {program: list(it) for program, it in project.past.items()}, project.totals["failed"]
    project.totals = dict.fromkeys(project.totals, 0)
    first_there = {program: set(it) for program, it in project.other.past.items()} if project.other else {}
    caught = tried = 0
    until = time.time() + float(os.environ.get("REPLAY_SECONDS", 600))
    for mutant in random.Random(int(seed)).sample(all_mutants, min(int(count), len(all_mutants))):
        if time.time() > until:
            print("no more time")
            break
        done = subprocess.run(["git", "apply"], cwd=project.folder, input=patch(mutant), capture_output=True, text=True)
        if done.returncode:
            print(f"{mutant['name'][:100]}: does not apply: {done.stderr.strip()[:200]}")
            continue
        before = project.totals["failed"]
        tried += project.step(mutant["name"][:120])
        # Some fail without any mutant too.
        caught += project.totals["failed"] - before > usual
        # What passed with a mutant has to be forgotten, so that each one is compared with how it was.
        project.past = {program: list(it) for program, it in first.items()}
        if project.other:
            project.other.past = {program: set(it) for program, it in first_there.items()}
        project.git("checkout", "-q", "-f", ".")
    print(f"{tried} mutants compiled, and some test failed with {caught} of them")
    project.summary()
    if not caught:
        sys.exit("no test failed that had not failed before, so this says nothing")


def patch(mutant):
    """The diff of a mutant. Its first two lines are for people, and each version of cargo-mutants writes them in another way."""
    changes = mutant["diff"][mutant["diff"].index("\n@@ "):]
    return f"--- a/{mutant['file']}\n+++ b/{mutant['file']}{changes}"


if __name__ == "__main__":
    {"commits": commits, "mutants": mutants}[sys.argv[1]](*sys.argv[2:])
