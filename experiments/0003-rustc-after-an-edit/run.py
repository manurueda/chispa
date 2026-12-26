#!/usr/bin/env python3
"""Experiment 0003: what does rustc do with its time after a small edit?

Changes one function of a library in two public projects, has Cargo and stock Rust build the tests of its package, and
asks rustc itself where the time went (`-Zself-profile`). One thing at a time, so that nothing waits for a processor.

Usage: python3 run.py <empty work dir> [package or level of debug information ...]

It needs rustup, the network for two shallow clones and what they depend on, and a program of rustc's own team:
    cargo install --git https://github.com/rust-lang/measureme summarize
"""
import collections, json, os, platform, resource, shutil, statistics, subprocess, sys, tempfile, time
from pathlib import Path

RUST = "1.100.1"

PROJECTS = {
    "ripgrep": ("https://github.com/BurntSushi/ripgrep", "496a9db8afade4e21334133af92fabff15f7cf4e"),
    "helix": ("https://github.com/helix-editor/helix", "ffcec2edeb996a0169ca50e5d3e707cf1a1fb4b4"),
}

# The line that changes is inside a function, and nobody outside of it can see that.
Library = collections.namedtuple("Library", "package project file before after")
LIBRARIES = [
    Library("grep-cli", "ripgrep", "crates/cli/src/human.rs", "value.checked_mul(1 << 30)",
            "value.checked_mul((1 << 30) + N)"),
    Library("globset", "ripgrep", "crates/globset/src/glob.rs", "String::with_capacity(bs.len())",
            "String::with_capacity(bs.len() + N)"),
    Library("helix-core", "helix", "helix-core/src/wrap.rs", "tab_width_at(col, tab_width as u16)",
            "tab_width_at(col, (tab_width as u16).wrapping_add(N))"),
    Library("helix-term", "helix", "helix-term/src/commands.rs", "let lookaround = 1000;",
            "let lookaround = 1000 + N;"),
]

# Another number, or that and one more line above it, so that everything below it in the file moves.
EDITS = ["number", "line"]

# Without debug information, and with all of it, as Cargo asks for if nobody says anything. The level in between is only
# measured if somebody asks for it.
DEBUG = ["0", "2"]
LINES = "line-tables-only"

# The first edit after building everything warms up. The next one is without a profile, to see what that costs.
STEPS = ["warm-up", "plain", "profile", "profile", "profile"]

# What rustc calls what it does, by how the name starts. The first group that fits counts, and all the rest is the front
# end: reading, macros, names, types and borrows, and asking other crates about theirs.
PARTS = {
    # Another thread does the work, and it is in the other groups.
    "waits": ["LLVM_passes", "codegen_crate", "finish_ongoing_codegen", "join_worker_thread"],
    "profile": ["self_profile"],
    # What another code generator would do in its own way.
    "code": ["LLVM_", "codegen_module", "write_allocator_module"],
    # Which functions this crate has to have the code of, generic ones of others included, what they are called, and
    # which of them can stay as they were.
    "choosing": ["monomorphization_collector", "cgu_partitioning", "collect_and_partition_mono_items", "codegen_unit",
                 "items_of_instance", "size_estimate", "symbol_name", "assert_symbols_are_distinct", "find_cgu_reuse",
                 "upstream_monomorphizations", "exported_generic_symbols", "exported_non_generic_symbols",
                 "metadata_decode_entry_exported", "reachable_non_generics", "is_reachable_non_generic",
                 "mentioned_items"],
    # Reading what it remembers, and writing it for the next time.
    "remembering": ["incr_comp", "encode_query", "drop_dep_graph", "codegen_copy_artifacts",
                    "copy_all_cgu_workproducts"],
    "metadata": ["generate_crate_metadata", "write_crate_metadata"],
    "linking": ["link", "run_linker"],
}
FRONT = "front end"
COUNTED = [FRONT, "choosing", "code", "remembering", "metadata", "linking"]

# What takes less than this share of the whole is only in the sums.
SMALL = 0.01

# From the first thing that LLVM gets until the last one is ready. Several threads can do that.
LLVM = "LLVM_passes"


def part_of(label):
    fits = (part for part, starts in PARTS.items() if label.startswith(tuple(starts)))
    return next(fits, FRONT)


def rustc(command):
    """Cargo starts this in the place of rustc. The real one does it, and here we write down what that took."""
    crate = dict(zip(command, command[1:])).get("--crate-name", "___")
    if crate == "___":
        # Only a question.
        os.execvp(command[0], command)
    unit = crate + (" (tests)" if "--test" in command else "")
    if "/registry/src/" not in os.environ.get("CARGO_MANIFEST_DIR", ""):
        # Always the same for these, so that asking for a profile does not change anything else. An edit only has crates
        # of the project compiled again, also some that nobody asks for by name.
        os.environ["RUSTC_BOOTSTRAP"] = "1"
    said = {"unit": unit}
    if "EXP_PROFILES" in os.environ:
        said["profile"] = tempfile.mkdtemp(dir=os.environ["EXP_PROFILES"])
        command = [*command, f"-Zself-profile={said['profile']}"]
    code = subprocess.run(command).returncode
    use = resource.getrusage(resource.RUSAGE_CHILDREN)
    said |= {"cpu_ms": round((use.ru_utime + use.ru_stime) * 1000, 1),
             "incremental": any("incremental=" in it for it in command)}
    with open(os.environ["EXP_LOG"], "a") as log:
        log.write(json.dumps(said) + "\n")
    sys.exit(code)


def profile(folder):
    """The milliseconds of each thing that rustc did, without those of what it did meanwhile that has its own name."""
    [file] = folder.glob("*.mm_profdata")
    subprocess.run(["summarize", "summarize", "--json", file.with_suffix("")], check=True, stdout=subprocess.DEVNULL)
    said = json.loads(file.with_suffix(".json").read_text())["query_data"]
    file.unlink()
    times = {it["label"]: it["self_time"]["secs"] * 1000 + it["self_time"]["nanos"] / 1e6 for it in said}
    parts = collections.Counter()
    for label, took in times.items():
        parts[part_of(label)] += took
    is_large = lambda it: it[0] == LLVM or it[1] >= SMALL * sum(times.values())
    large = sorted(filter(is_large, times.items()), key=lambda it: -it[1])
    return {"parts": {part: round(took, 1) for part, took in parts.items()},
            "labels": {label: round(took, 1) for label, took in large}}


def run(command, **more):
    done = subprocess.run(command, text=True, capture_output=True, **more)
    if done.returncode:
        sys.exit(f"{command} failed\n{done.stdout[-4000:]}\n{done.stderr[-4000:]}")
    return done.stdout.strip()


def environment(more):
    """That of whoever runs this, without what changes how Cargo builds. `CI` is one: with it nothing is incremental."""
    ours = {name: value for name, value in os.environ.items()
            if name in ("CARGO_HOME", "RUSTUP_HOME") or not name.startswith(("CARGO", "RUST", "CI", "TF_BUILD"))}
    fixed = {"RUSTUP_TOOLCHAIN": RUST, "CARGO_TERM_COLOR": "never", "HELIX_DISABLE_AUTO_GRAMMAR_BUILD": "1"}
    return ours | fixed | more


def fetch(project, url, commit, work):
    place = work / project
    run(["git", "init", "-q", place])
    run(["git", "fetch", "-q", "--depth", "1", url, commit], cwd=place)
    run(["git", "checkout", "-q", "FETCH_HEAD"], cwd=place)
    run(["cargo", "fetch", "-q", "--locked"], cwd=place, env=environment({}))
    return place


def build(place, args, debug, work, profiles=None, jobs=1):
    """Builds the tests that Cargo understands by these arguments. Says how long it took, and what each rustc took."""
    log = work / "log"
    log.write_text("")
    more = {"CARGO_TARGET_DIR": f"{work}/target-{place.name}-{debug}", "CARGO_PROFILE_DEV_DEBUG": debug,
            "CARGO_BUILD_JOBS": str(jobs), "RUSTC_WRAPPER": str(Path(__file__).resolve()), "EXP_LOG": str(log)}
    more |= {"EXP_PROFILES": str(profiles)} if profiles else {}
    started = time.time()
    run(["cargo", "test", "--no-run", "--offline", "--locked", *args], cwd=place, env=environment(more))
    took = time.time() - started
    units = [json.loads(it) for it in log.read_text().splitlines()]
    assert jobs > 1 or units and all(it["incremental"] for it in units), (args, units)
    return round(took, 3), units


def profiled(place, args, debug, work):
    """The same, with where the time of each rustc went."""
    with tempfile.TemporaryDirectory(dir=work) as profiles:
        took, units = build(place, args, debug, work, profiles)
        return took, [unit | profile(Path(unit.pop("profile"))) for unit in units]


def measure(place, library, debug, work):
    """Edits a library again and again, and gives a sample for each time."""
    file, package = place / library.file, library.package
    text = file.read_text()
    assert text.count(library.before) == 1, library
    line = text.rindex("\n", 0, text.index(library.before)) + 1
    args = ["-p", package]
    build(place, args, debug, work, jobs=os.cpu_count())
    number = 0
    for kind in EDITS:
        for step in STEPS:
            number += 1
            more = "// One more line.\n" * (number if kind == "line" else 0)
            edited = text[:line] + more + text[line:]
            file.write_text(edited.replace(library.before, library.after.replace("N", str(number))))
            how = profiled if step == "profile" else build
            took, units = how(place, args, debug, work)
            yield {"package": package, "debug": debug, "edit": kind, "step": step, "wall_s": took, "units": units}
    file.write_text(text)


def machine():
    ask = lambda words: subprocess.run(words, shell=True, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                       env=environment({})).stdout.strip()
    chip = "sysctl -n machdep.cpu.brand_string" if sys.platform == "darwin" else "lscpu | sed -n 's/^Model name: *//p'"
    return {"date": time.strftime("%Y-%m-%d", time.gmtime()), "system": platform.platform(), "chip": ask(chip),
            "cores": os.cpu_count(), "load_before": os.getloadavg(), "rustc": ask("rustc -vV"),
            "cargo": ask("cargo -V"), "linker": ask("ld -v").split("\n")[0]}


def middle(builds, is_counted):
    """The middle of what each part took in these builds, all the counted compiles of one together."""
    took = lambda units, part: sum(it["parts"].get(part, 0) for it in units if is_counted(it["unit"]))
    return {part: statistics.median(took(units, part) for units in builds) for part in COUNTED}


def of_the_wait(sample):
    """The share of the wait in which LLVM was at work. It is about the most that any other one could save."""
    return sum(it["labels"].get(LLVM, 0) for it in sample["units"]) / sample["wall_s"] / 1000


def table(heads, rows):
    left = 3
    lines = [heads, ["---"] * left + ["---:"] * (len(heads) - left), *rows]
    return "\n".join(f"| {' | '.join(it)} |" for it in lines)


def tables(samples):
    """What the README says, in milliseconds: for all that is compiled after an edit of a library, with the wait for it, and
    for the library alone."""
    kinds = collections.defaultdict(list)
    for it in samples:
        kinds[it["package"], it["edit"], it["debug"]] += [it] if it["step"] == "profile" else []
    share = lambda parts, part: f"{parts[part] / sum(parts.values()):.0%}"
    libraries, everything = [], []
    for (package, change, debug), same in kinds.items():
        builds = [it["units"] for it in same]
        own, every = middle(builds, lambda unit: unit == package.replace("-", "_")), middle(builds, lambda unit: True)
        libraries.append([package, change, debug, *(f"{own[it]:.0f}" for it in COUNTED), share(own, "code")])
        everything.append([package, change, debug, f"{sum(every.values()):.0f}",
                           *(share(every, it) for it in (FRONT, "choosing", "code", "linking")),
                           f"{statistics.median(it['wall_s'] for it in same) * 1000:.0f}",
                           f"{statistics.median(map(of_the_wait, same)):.0%}"])
    first = ["Library", "Edit", "Debug"]
    shares = [FRONT.capitalize(), "Choosing", "**Code**", "Linking"]
    return "\n\n".join([
        table([*first, "Work", *shares, "Wait", "LLVM at work"], everything),
        table([*first, *(it.capitalize() for it in COUNTED), "Share of code"], libraries)])


def write(result, file):
    """A line for each sample."""
    text = json.dumps(result, separators=(",", ":"))
    file.write_text(text.replace('{"package"', '\n{"package"') + "\n")


def forget_targets(work):
    for target in work.glob("target-*"):
        shutil.rmtree(target)


def main():
    work = Path(sys.argv[1]).resolve()
    work.mkdir(parents=True, exist_ok=True)
    if any(work.iterdir()):
        sys.exit(f"{work} is not empty")
    libraries = [it for it in LIBRARIES if it.package in sys.argv[2:]] or LIBRARIES
    levels = [it for it in [*DEBUG, LINES] if it in sys.argv[2:]] or DEBUG
    places = {it: fetch(it, *PROJECTS[it], work) for it in dict.fromkeys(library.project for library in libraries)}
    result = {"machine": machine(), "samples": []}
    for debug in levels:
        for library in libraries:
            for sample in measure(places[library.project], library, debug, work):
                result["samples"].append(sample)
                print(sample["package"], sample["edit"], debug, sample["step"], sample["wall_s"], "s", flush=True)
                write(result, work / "results.json")
        forget_targets(work)
    print(tables(result["samples"]))


if __name__ == "__main__":
    if "EXP_LOG" in os.environ:
        rustc(sys.argv[1:])
    main()
