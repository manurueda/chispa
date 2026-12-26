#!/usr/bin/env -S python3 -I
"""stock.py MINUTES PROJECT...: what some settings of stock Cargo and rustc give after an edit, alone and together.

It is for a machine of GitHub, with public projects. A round builds the same edit with every setting, in another order
each time, and each setting has a directory of its own. Those that leave the same in it as another one share it. The
difference between `nothing` and `nothing, again` says how much the machine changes by itself. Before each build we wait
until the disk has what the one before wrote, or somebody else would pay for it.

There are two edits, one after the other. One changes a number inside of a function. The other one does the same and
adds a line above, so all that comes below it in the file is somewhere else, and rustc has to write that down again. It
also has another amount of code than the one before in the same directory: rustc chooses by size which functions it puts
together, and an edit that always has the same size never shows that. The first round of each only warms up.

After MINUTES it begins nothing else, and says what it has. It leaves every build in `stock.json` and the tables in
`stock.md`, both in the folder `out`. They are indications and not a benchmark.
"""
import collections, json, os, random, shutil, statistics, subprocess, sys, time
from pathlib import Path

RUST = "1.100.1"
ROUNDS = 7
KINDS = ["a line more", "only a number"]
# The builds of each one of `MACROS` that say how long macros take. The first one does not count.
PROFILES = 4

# What somebody writes in a manifest or in a configuration, word for word.
LINES = 'profile.dev.debug="line-tables-only"'
NONE_BELOW = 'profile.dev.package."*".debug=false'
MACROS_1 = "profile.dev.build-override.opt-level=1"

# `like` is another one that leaves the same in the target directory, so both can use it.
Setup = collections.namedtuple("Setup", "config like variables options", defaults=((), None, {}, ()))
SETUPS = {
    "nothing": Setup(),
    "nothing, again": Setup(like="nothing"),
    # For the memory of rustc itself. The variable has another name on each system, and large pages are only on Linux.
    "large pages": Setup(like="nothing", variables={"MALLOC_CONF": "thp:always,metadata_thp:always"}),
    "no memory given back": Setup(like="nothing",
                                  variables={"_RJEM_MALLOC_CONF": "dirty_decay_ms:-1,muzzy_decay_ms:-1"}),
    "addresses kept": Setup(like="nothing", variables={"_RJEM_MALLOC_CONF": "retain:true"}),
    "four arenas": Setup(like="nothing", variables={"_RJEM_MALLOC_CONF": "narenas:4"}),
    "macros at 1": Setup([MACROS_1]),
    "macros at 3": Setup(["profile.dev.build-override.opt-level=3"]),
    "lines": Setup([LINES]),
    "none": Setup(["profile.dev.debug=false"]),
    "lines, and none below": Setup([LINES, NONE_BELOW]),
    "all, in files apart": Setup(['profile.dev.split-debuginfo="unpacked"']),
    # Apple's linker looks for functions that are equal and keeps one. Xcode tells it not to in its own debug builds.
    "equal functions kept": Setup(['build.rustflags=["-Clink-arg=-Wl,-no_deduplicate"]']),
    "together": Setup([LINES, NONE_BELOW, MACROS_1]),
    "another build directory": Setup(['build.build-dir="APART"']),
    "fewer features": Setup(options=["--no-default-features"]),
}
MACROS = ["nothing", "macros at 1", "macros at 3"]

Project = collections.namedtuple("Project", "url commit options file before after setups")
PROJECTS = {
    # A program with a structure for each of its hundred settings, that serde fills.
    "starship": Project(
        "https://github.com/starship/starship", "1a977e66e96ecce82675f39c381523976bbbf6aa", ["--workspace"],
        "src/utils/mod.rs", "String::with_capacity(result_capacity)", "String::with_capacity(result_capacity + {})",
        ["nothing", "nothing, again", "macros at 1", "lines", "none", "lines, and none below", "together",
         "fewer features"]),
    # A library that is almost only types for serde. All its tests and examples are a hundred programs, so only its own.
    "octocrab": Project(
        "https://github.com/XAMPPRocky/octocrab", "0256fe92d386f28795a074ab401dbaaa731199f9", ["--lib"],
        "src/lib.rs", "self.valid_token_with_buffer(SignedDuration::from_secs(30))",
        "self.valid_token_with_buffer(SignedDuration::from_secs(30 + {}))",
        ["nothing", "nothing, again", "macros at 1", "macros at 3"]),
    # Nine crates and no macros of others.
    "ripgrep": Project(
        "https://github.com/BurntSushi/ripgrep", "496a9db8afade4e21334133af92fabff15f7cf4e", ["--workspace"],
        "crates/globset/src/glob.rs", "String::with_capacity(bs.len())", "String::with_capacity(bs.len() + {})",
        ["nothing", "nothing, again", "large pages", "lines", "none", "lines, and none below", "all, in files apart",
         "another build directory"]),
    # Fourteen crates, and the edit is under almost all of them.
    "helix": Project(
        "https://github.com/helix-editor/helix", "ffcec2edeb996a0169ca50e5d3e707cf1a1fb4b4", ["--workspace"],
        "helix-core/src/wrap.rs", "tab_width_at(col, tab_width as u16)",
        "tab_width_at(col, (tab_width as u16).wrapping_add((0u32 + {}) as u16))",
        ["nothing", "nothing, again", "large pages", "lines", "none", "lines, and none below", "together"]),
}

# A Mac is slower and somebody else waits for it, so less is asked of it.
if sys.platform == "darwin":
    KINDS = KINDS[:1]
    for name, setups in {
        "ripgrep": ["nothing", "nothing, again", "lines", "none", "lines, and none below", "equal functions kept",
                    "no memory given back", "addresses kept", "four arenas"],
        "octocrab": ["nothing", "nothing, again", "macros at 1"],
        "helix": ["nothing", "nothing, again", "lines", "none", "lines, and none below", "together"],
    }.items():
        PROJECTS[name] = PROJECTS[name]._replace(setups=setups)

OUT = Path("out").resolve()
KEPT = ["PATH", "HOME", "TMPDIR", "USER", "RUSTUP_HOME", "CARGO_HOME", "CARGO_BUILD_JOBS"]


def environment(more):
    """Little of ours goes in. With `CI` there, Cargo compiles nothing incrementally."""
    fixed = {"CARGO_TERM_COLOR": "never", "HELIX_DISABLE_AUTO_GRAMMAR_BUILD": "1"}
    return {it: os.environ[it] for it in KEPT if it in os.environ} | fixed | more


def ask(command, folder=None):
    done = subprocess.run(command, cwd=folder, env=environment({}), text=True, capture_output=True)
    if done.returncode:
        raise RuntimeError(f"{command} failed\n{done.stderr[-3000:]}")
    return done.stdout


def fetch(name, work):
    """The project as it was at that commit, with all that it needs."""
    project, folder = PROJECTS[name], work / name
    ask(["git", "init", "-q", str(folder)])
    ask(["git", "fetch", "-q", "--depth", "1", project.url, project.commit], folder)
    ask(["git", "checkout", "-q", "FETCH_HEAD"], folder)
    if not (folder / "Cargo.lock").exists():
        ask(["cargo", f"+{RUST}", "generate-lockfile"], folder)
    shutil.copy(folder / "Cargo.lock", OUT / f"{name}-Cargo.lock")
    host = next(it.split()[1] for it in ask(["rustc", f"+{RUST}", "-vV"]).splitlines() if it.startswith("host: "))
    ask(["cargo", f"+{RUST}", "fetch", "-q", "--locked", "--target", host], folder)
    return folder


def configured(setup, target):
    """What Cargo gets for a setting, before the name of its command."""
    return [word for it in setup.config for word in ("--config", it.replace("APART", f"{target}-apart"))]


def run(command, folder, more):
    """Runs it, and says what it wrote, how long somebody waited, and what it took with all that it started."""
    os.sync()
    with open(folder.parent / "said", "w+") as said:
        start = time.monotonic()
        child = subprocess.Popen(command, cwd=folder, env=environment(more), stdin=subprocess.DEVNULL, stdout=said,
                                 stderr=said)
        _, status, used = os.wait4(child.pid, 0)
        wait = time.monotonic() - start
        child.returncode = os.waitstatus_to_exitcode(status)
        said.seek(0)
        text = said.read()
    if child.returncode:
        raise RuntimeError(f"{command} ended with {child.returncode}\n{text[-3000:]}")
    # The memory is that of the largest one of all of them. macOS says it in bytes.
    memory = used.ru_maxrss / (1e6 if sys.platform == "darwin" else 1e3)
    processor = used.ru_utime + used.ru_stime
    return text, {"wait": round(wait, 3), "processor": round(processor, 3), "largest": round(memory)}


def size(target):
    """What it takes on the disk, in MB. A file with two names is there once."""
    places = [target, Path(f"{target}-apart")]
    files = [os.lstat(os.path.join(at, it)) for place in places for at, _, names in os.walk(place) for it in names]
    return round(sum({(it.st_dev, it.st_ino): it.st_size for it in files}.values()) / 1e6)


class Bench:
    """A project, and what each setting has built of it."""

    def __init__(self, name, work, end):
        self.name, self.project, self.work, self.end = name, PROJECTS[name], work, end
        self.folder = fetch(name, work)
        self.source = self.folder / self.project.file
        self.text = self.source.read_text()
        if self.text.count(self.project.before) != 1:
            raise RuntimeError(f"{self.source} has {self.text.count(self.project.before)} times: {self.project.before}")
        self.above = self.text.rfind("\n", 0, self.text.index(self.project.before)) + 1
        self.rows, self.profiles, self.broken = [], [], []
        # How many edits there have been, and how many lines more there are for each directory. The size goes by the
        # lines and not by the round: two settings with one directory would take turns with a hard and an easy edit.
        self.edits, self.lines = 0, collections.Counter()

    def is_over(self):
        return time.monotonic() > self.end

    def target(self, setup):
        home = SETUPS[setup].like or setup
        return self.work / f"{self.name}-{self.project.setups.index(home)}"

    def edit(self, setup, kind):
        """Another edit than all those before."""
        self.edits += 1
        self.lines[self.target(setup)] += kind == KINDS[0]
        lines = "// One more line.\n" * self.lines[self.target(setup)]
        many = 1 + self.lines[self.target(setup)] % 5
        numbers = " + ".join(str(1000 * self.edits + it) for it in range(many))
        text = self.text[:self.above] + lines + self.text[self.above:]
        self.source.write_text(text.replace(self.project.before, self.project.after.format(numbers)))

    def build(self, setup, step, more={}):
        how, target = SETUPS[setup], self.target(setup)
        command = ["cargo", f"+{RUST}", *configured(how, target), "test", "--no-run", "--offline"]
        text, took = run([*command, "--locked", *self.project.options, *how.options], self.folder,
                         {"CARGO_TARGET_DIR": str(target)} | how.variables | more)
        counts = {"compiled": text.count("   Compiling "), "programs": text.count("  Executable ")}
        row = {"project": self.name, "setup": setup, "step": step} | took | counts
        if step != "first" and not row["compiled"]:
            raise RuntimeError(f"nothing was compiled: {row}\n{text[-3000:]}")
        print(json.dumps(row), flush=True)
        return row

    def begin(self):
        """Builds everything once for each directory. What does not build is left out of the rest."""
        for setup in [it for it in self.project.setups if not SETUPS[it].like]:
            if self.is_over():
                self.broken.append(setup)
                continue
            try:
                row = self.build(setup, "first")
                self.rows.append(row | {"disk": size(self.target(setup))})
            except RuntimeError as error:
                print(f"{self.name} does not build with `{setup}`: {error}", flush=True)
                self.broken.append(setup)

    def setups(self):
        return [it for it in self.project.setups if it not in self.broken and SETUPS[it].like not in self.broken]

    def rounds(self):
        for number, kind in ((number, kind) for number in range(ROUNDS + 1) for kind in KINDS):
            if self.is_over():
                print(f"{self.name}: no time for `{kind}` in round {number}", flush=True)
                break
            order = self.setups()
            random.Random(f"{number} {kind}").shuffle(order)
            for setup in order:
                self.edit(setup, kind)
                self.rows.append(self.build(setup, kind) | {"round": number})

    def ask_rustc(self):
        """Where the time of each rustc of ours goes, with macros compiled in different ways."""
        for setup in [it for it in MACROS if it in self.setups()]:
            for number in range(PROFILES):
                if self.is_over():
                    return
                self.edit(setup, KINDS[0])
                folder = self.work / "profiles" / f"{self.name}-{self.edits}"
                us = str(Path(__file__).resolve())
                self.build(setup, "profile", {"RUSTC_WRAPPER": us, "PROFILE_IN": str(folder)})
                if number:
                    self.profiles += [it | {"project": self.name, "setup": setup} for it in read(folder)]

    def leave(self):
        for target in self.work.glob(f"{self.name}-*"):
            shutil.rmtree(target)


def rustc(command):
    """Cargo starts this in the place of rustc. The real one does it, and says where its time went if it is for us."""
    value = lambda name: next((after for it, after in zip(command, command[1:]) if it == name), "")
    if value("--crate-name") not in ("", "___") and "CARGO_PRIMARY_PACKAGE" in os.environ:
        source = next((it for it in command if it.endswith(".rs")), "").replace("/", " ")
        unit = f"{value('--crate-name')}, {source}{', its tests' if '--test' in command else ''}"
        os.environ["RUSTC_BOOTSTRAP"] = "1"
        command = [*command, f"-Zself-profile={os.environ['PROFILE_IN']}/{unit}"]
    os.execvp(command[0], command)


def read(folder):
    """What each rustc took in all its threads, in ms, and what it took in macros that are programs."""
    for file in sorted(folder.glob("*/*.mm_profdata")):
        command = ["summarize", "summarize", "--json", file.with_suffix("")]
        subprocess.run(command, check=True, stdout=subprocess.DEVNULL)
        rows = json.loads(file.with_suffix(".json").read_text())["query_data"]
        took = {it["label"]: it["self_time"]["secs"] * 1e3 + it["self_time"]["nanos"] / 1e6 for it in rows}
        calls = {it["label"]: it["invocation_count"] for it in rows}
        macros = {it: round(ms, 2) for it, ms in took.items() if "proc_macro" in it or it == "expand_crate"}
        yield {"unit": file.parent.name, "all": round(sum(took.values()), 1), "macros": macros,
               "calls": calls.get("expand_proc_macro", 0)}


def spread(values, form):
    return f"{form(statistics.median(values))} ({form(min(values))} to {form(max(values))})"


def after_an_edit(rows, kind):
    counted = [it for it in rows if it["step"] == kind and it["round"]]
    of = lambda setup: {it["round"]: it for it in counted if it["setup"] == setup}
    first = of("nothing")
    yield ["Settings", "Edits", "Wait, s", "Processor, s", "Wait, against nothing", "Processor, against nothing",
           "Largest process, MB"]
    for setup in [it for it in SETUPS if any(row["setup"] == it for row in counted)]:
        mine = of(setup)
        values = lambda key: [it[key] for it in mine.values()]
        against = lambda key: [it[key] / first[number][key] for number, it in mine.items() if number in first]
        columns = [*map(values, ["wait", "processor"]), *map(against, ["wait", "processor"])]
        yield [setup, len(mine), *(spread(it, "{:.2f}".format) for it in columns),
               f"{statistics.median(values('largest')):.0f}"]


def from_nothing(rows):
    yield ["Settings", "Wait, s", "Processor, s", "Crates", "Programs", "On disk, MB"]
    for it in rows:
        if it["step"] == "first":
            times = [f"{it[key]:.0f}" for key in ("wait", "processor")]
            yield [it["setup"], *times, it["compiled"], it["programs"], it["disk"]]


def in_macros(profiles):
    yield ["What rustc compiles", "Settings", "Calls of macros", "In macros, ms", "Of all, ms"]
    kinds = collections.defaultdict(list)
    for it in profiles:
        kinds[it["unit"], it["setup"]].append(it)
    for (unit, setup), all in sorted(kinds.items(), key=lambda it: (it[0][0], MACROS.index(it[0][1]))):
        inside = [sum(ms for name, ms in it["macros"].items() if name != "expand_crate") for it in all]
        times = [spread(it, "{:.0f}".format) for it in (inside, [it["all"] for it in all])]
        yield [unit, setup, all[0]["calls"], *times]


def table(rows):
    head, *rest = [f"| {' | '.join(map(str, it))} |" for it in rows]
    return "\n".join([head, "|" + "---|" * (head.count("|") - 1), *rest])


def report(benches):
    system = os.uname()
    said = [f"Rust {RUST}, {system.sysname} {system.release} {system.machine}, {os.cpu_count()} cores. The median, and "
            "in parentheses the lowest and the highest. *Indications.*"]
    for it in benches:
        said += [f"## {it.name}"]
        for kind in KINDS:
            said += [f"After an edit, {kind}:", table(after_an_edit(it.rows, kind))]
        said += ["Everything, from nothing, once:", table(from_nothing(it.rows)),
                 f"Inside of rustc after an edit, {KINDS[0]}:", table(in_macros(it.profiles))]
    return "\n\n".join(said) + "\n"


def save(benches):
    rows = [it for bench in benches for it in [*bench.rows, *({"step": "profile"} | it for it in bench.profiles)]]
    (OUT / "stock.json").write_text("".join(json.dumps(it) + "\n" for it in rows))
    (OUT / "stock.md").write_text(report(benches))


def main():
    end, work = time.monotonic() + 60 * float(sys.argv[1]), Path(os.environ["RUNNER_TEMP"], "stock")
    work.mkdir(parents=True)
    OUT.mkdir(exist_ok=True)
    benches, failed = [], 0
    for name in sys.argv[2:]:
        try:
            bench = Bench(name, work, end)
            benches.append(bench)
            for step in (bench.begin, bench.rounds, bench.ask_rustc):
                step()
                save(benches)
        except (RuntimeError, OSError, subprocess.SubprocessError) as error:
            print(f"{name}: {error}", flush=True)
            failed += 1
        if benches:
            save(benches)
            benches[-1].leave()
    print(report(benches))
    sys.exit(min(failed, 1))


if __name__ == "__main__":
    if "PROFILE_IN" in os.environ:
        rustc(sys.argv[1:])
    main()
