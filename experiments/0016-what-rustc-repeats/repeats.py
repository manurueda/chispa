#!/usr/bin/env python3
"""Experiment 0016: how much of what rustc does after an edit has it done before?

Makes each edit of a pinned workload in a project where everything is built, and asks rustc where its time goes. Just
before, it touches the same files without changing them: all that rustc does then is work that it had done already.

Usage: python3 repeats.py <work dir> <directory with workloads.json> <what> <project> <minutes> [edit ...]

  check     `cargo check --tests` with the profile of rustc, touched and edited, again and again until the time is over
  same      the same as check, and how many answers of rustc are others than before
  test      `cargo test --no-run` with the profile of rustc, only edited
  threads   how long `cargo check --tests` takes if rustc has one, two, four and eight threads, without a profile
  bytes     which functions the processor is in during `cargo test --no-run`, with perf
  bytes-check   the same during `cargo check --tests`

It leaves <work dir>/<what>-<project>.jsonl.gz. It uses run.py of ../0003-rustc-after-an-edit and
needs what that one needs, and `bytes` needs Linux with perf.
"""
import collections, concurrent.futures, gzip, hashlib, json, os, re, resource, subprocess, sys, tempfile, time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "0003-rustc-after-an-edit"))
import graph
import run

EDITS = [f"E{number}" for number in range(1, 10)]
CHECK, TEST = ["check", "--tests"], ["test", "--no-run"]
# The number that the patches write. Each time it is another one with as many digits.
NUMBER = 4242
THREADS = [1, 2, 4, 8]
# A clock and not the counters of the processor, which a virtual machine does not have.
PERF = ["perf", "record", "-q", "-e", "cpu-clock", "-F", "1999"]


def metadata(command):
    """What this rustc writes for the crates above it, or None if it is not there."""
    after = lambda name: next((it[len(name):] for it in command if it.startswith(name)), "")
    named = dict(zip(command, command[1:]))
    name = f"{named.get('--crate-name')}{after('extra-filename=')}.rmeta"
    files = [Path(named.get("--out-dir", ".")) / f"{start}{name}" for start in ("lib", "")]
    return next((hashlib.sha256(it.read_bytes()).hexdigest() for it in files if it.exists()), None)


def rustc(command):
    """Cargo starts this in the place of rustc. The real one does it, and here we write down what that took."""
    crate = dict(zip(command, command[1:])).get("--crate-name", "___")
    if crate == "___":
        # Only a question.
        os.execvp(command[0], command)
    if "/registry/" not in os.environ["CARGO_MANIFEST_DIR"]:
        # Always the same for the project's own crates, so that what we ask for does not change anything else.
        os.environ["RUSTC_BOOTSTRAP"] = "1"
    said = {"unit": crate + (" (tests)" if "--test" in command else ""), "at": os.environ["CARGO_MANIFEST_DIR"]}
    if "EXP_PROFILES" in os.environ:
        said["profile"] = tempfile.mkdtemp(dir=os.environ["EXP_PROFILES"])
        command = [*command, f"-Zself-profile={said['profile']}"]
    if "EXP_THREADS" in os.environ:
        command = [*command, f"-Zthreads={os.environ['EXP_THREADS']}"]
    before = metadata(command)
    started = time.perf_counter()
    code = subprocess.run(command).returncode
    took = time.perf_counter() - started
    use = resource.getrusage(resource.RUSAGE_CHILDREN)
    said |= {"wall_ms": round(took * 1000, 1), "cpu_ms": round((use.ru_utime + use.ru_stime) * 1000, 1),
             "same": before is not None and before == metadata(command)}
    with open(os.environ["EXP_LOG"], "a") as log:
        log.write(json.dumps(said) + "\n")
    sys.exit(code)


def profile(unit):
    """What rustc says of each thing that it did: how long by itself, how many times it ran, and of that time, how long
    it was reading an old result and hashing a new one."""
    [file] = Path(unit.pop("profile")).glob("*.mm_profdata")
    subprocess.run(["summarize", "summarize", "--json", file.with_suffix("")], check=True, stdout=subprocess.DEVNULL)
    said = json.loads(file.with_suffix(".json").read_text())["query_data"]
    file.unlink()
    ms = lambda time: round(time["secs"] * 1000 + time["nanos"] / 1e6, 3)
    labels = {it["label"]: [ms(it["self_time"]), it["invocation_count"], ms(it["incremental_load_time"]),
                            ms(it["incremental_hashing_time"])] for it in said}
    return unit | {"labels": labels}


class Project:
    def __init__(self, name, work, workloads):
        about = json.loads((workloads / "workloads.json").read_text())[name]
        self.name, self.args, self.work = name, about["args"], work
        self.patches = {edit: (workloads / name / f"{edit}.patch").read_text() for edit in EDITS}
        place = work / name
        self.place = place if place.exists() else run.fetch(name, about["url"], about["commit"], work)
        self.number = NUMBER

    def cargo(self, what, before=(), jobs=1, wrapped=True, **more):
        """Builds, and says how long Cargo took and what each rustc did. `before` is a program to start Cargo with."""
        log = self.work / "log"
        log.write_text("")
        more = {"CARGO_TARGET_DIR": f"{self.work}/target-{self.name}-{what[0]}{'' if wrapped else '-alone'}",
                "CARGO_BUILD_JOBS": str(jobs), "EXP_LOG": str(log)} | more
        if wrapped:
            more["RUSTC_WRAPPER"] = str(Path(__file__).resolve())
        started = time.perf_counter()
        run.run([*before, "cargo", *what, "--offline", "--locked", *self.args], cwd=self.place,
                env=run.environment(more))
        took = time.perf_counter() - started
        units = [json.loads(it) for it in log.read_text().splitlines()]
        for it in units:
            it["at"] = os.path.relpath(it["at"], self.place)
        return {"wall_ms": round(took * 1000, 1), "units": units}

    def everything(self, what, **more):
        """Builds what is missing, as fast as it can."""
        return self.cargo(what, jobs=os.cpu_count(), **more)

    def profiled(self, what):
        with tempfile.TemporaryDirectory(dir=self.work) as profiles:
            said = self.cargo(what, EXP_PROFILES=profiles)
            with concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool:
                return said | {"units": list(pool.map(profile, said["units"]))}

    def graphs(self, what):
        """What rustc remembers of each crate: its last session in the folder of each one."""
        kept = self.work / f"target-{self.name}-{what[0]}" / "debug" / "incremental"
        last = {}
        for file in sorted(kept.glob("*/s-*/dep-graph.bin"), key=lambda it: it.stat().st_mtime_ns):
            last[file.parent.parent.name] = file.read_bytes()
        return last

    def files(self, edit):
        """The files that an edit changes and that are there without it."""
        return re.findall(r"^--- a/(.+)$", self.patches[edit], re.M)

    def touch(self, edit):
        # Cargo compares with the time of the last build, and some file systems count in ticks of several ms.
        time.sleep(0.02)
        for file in self.files(edit):
            os.utime(self.place / file)

    def edit(self, edit):
        """Makes an edit, always with another number, and gives what takes it away."""
        time.sleep(0.02)
        self.number += 1
        patch = self.patches[edit].replace(str(NUMBER), str(self.number))
        apply = lambda *how: subprocess.run(["git", "apply", *how, "-"], input=patch, cwd=self.place, text=True,
                                            check=True)
        apply()
        return lambda: apply("--reverse")


def check(project, edit):
    project.touch(edit)
    yield {"step": "touched"} | project.profiled(CHECK)
    undo = project.edit(edit)
    yield {"step": "edited"} | project.profiled(CHECK)
    undo()
    project.everything(CHECK)
    yield {"step": "nothing"} | project.cargo(CHECK)


def same(project, edit):
    """What rustc remembers of each crate, before and after. What is new without an edit has another name each time."""
    before = project.graphs(CHECK)
    for step, change in (("touched", project.touch), ("edited", project.edit)):
        undo = change(edit)
        said = project.profiled(CHECK)
        after = project.graphs(CHECK)
        answers = collections.Counter()
        for crate, data in after.items():
            if data != before.get(crate):
                answers.update(graph.compare(graph.read(before[crate]), graph.read(data)))
        before = after
        yield {"step": step} | said | {"answers": answers}
    undo()
    project.everything(CHECK)


def test(project, edit):
    undo = project.edit(edit)
    yield {"step": "edited"} | project.profiled(TEST)
    undo()
    project.everything(TEST)


def threads(project, edit):
    """Cargo has as many jobs as there are cores, as anybody has. With one, the threads of rustc would get no turn."""
    turn = project.number // len(THREADS) % len(THREADS)
    for count in THREADS[turn:] + THREADS[:turn]:
        undo = project.edit(edit)
        yield {"step": "edited", "threads": count} | project.everything(CHECK, EXP_THREADS=str(count))
        undo()
        project.everything(CHECK)


def functions(file):
    """In which functions the processor was: samples, process, library and name."""
    fields = ["--no-children", "-F", "sample,comm,dso,sym", "-t", "\t"]
    said = subprocess.run(["perf", "report", "-i", file, "--stdio", "-q", *fields], text=True, capture_output=True)
    if said.returncode:
        sys.exit(said.stderr[-3000:])
    rows = [[cell.strip() for cell in line.split("\t")] for line in said.stdout.splitlines() if line.strip()]
    return [[int(samples), *names] for samples, *names in rows if len(names) == 3]


def bytes_(project, edit, what=TEST):
    """Without anything of ours in the place of rustc, and with as many jobs as there are cores."""
    undo = project.edit(edit)
    file = project.work / "perf.data"
    said = project.everything(what, wrapped=False, before=[*PERF, "-o", str(file), "--"])
    yield {"step": "edited", "wall_ms": said["wall_ms"], "functions": functions(file)}
    file.unlink()
    undo()
    project.everything(what, wrapped=False)


WHAT = {"check": (check, CHECK, True), "same": (same, CHECK, True), "test": (test, TEST, True),
        "threads": (threads, CHECK, True), "bytes": (bytes_, TEST, False),
        "bytes-check": (lambda project, edit: bytes_(project, edit, CHECK), CHECK, False)}


def main():
    work, workloads = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
    what, name, minutes, edits = sys.argv[3], sys.argv[4], float(sys.argv[5]), sys.argv[6:] or EDITS
    work.mkdir(parents=True, exist_ok=True)
    project = Project(name, work, workloads)
    measure, command, wrapped = WHAT[what]
    project.everything(command, wrapped=wrapped)
    end = time.time() + minutes * 60
    with gzip.open(work / f"{what}-{name}.jsonl.gz", "wt") as out:
        put = lambda line: out.write(json.dumps(line, separators=(",", ":")) + "\n")
        put({"machine": run.machine()})
        # The first edit after building everything warms up. Then whole rounds, and the last one can be cut.
        for number, edit in enumerate(edits[:1] + edits * 100):
            if time.time() > end:
                break
            for said in measure(project, edit):
                number_of_round = (number - 1) // len(edits) if number else -1
                put({"what": what, "project": name, "edit": edit, "round": number_of_round} | said)
                print(what, name, edit, number_of_round, said["step"], said["wall_ms"], len(said.get("units", [])),
                      said.get("threads", ""), flush=True)


if __name__ == "__main__":
    if "EXP_LOG" in os.environ and len(sys.argv) > 1 and os.path.basename(sys.argv[1]).startswith("rustc"):
        rustc(sys.argv[1:])
    main()
