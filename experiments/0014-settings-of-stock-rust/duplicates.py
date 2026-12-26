#!/usr/bin/env -S python3 -I
"""duplicates.py PROJECT...: how much of a build goes to packages that are there in more than one version.

Builds the tests of a project of stock.py from nothing, and writes down what each run of rustc takes. If all of a
project and of what it depends on used the newest version that is there, the runs for the others would not be needed. So
their time is the most that somebody can save by getting rid of them. What build scripts do when they run is not counted.

RUNNER_TEMP is an empty folder to work in. It leaves `duplicates.json` in the folder `out`.
"""
import collections, json, os, resource, subprocess, sys
from pathlib import Path

LOG = "WHAT_RUSTC_TOOK"


def rustc(command):
    """Cargo starts this in the place of rustc."""
    code = subprocess.run(command).returncode
    used = resource.getrusage(resource.RUSAGE_CHILDREN)
    package = [os.environ.get(f"CARGO_PKG_{it}") for it in ("NAME", "VERSION")]
    if all(package):
        with open(os.environ[LOG], "a") as log:
            log.write(json.dumps([*package, round(used.ru_utime + used.ru_stime, 3)]) + "\n")
    sys.exit(code)


def order(version):
    """1.10.0 is newer than 1.9.0, and a version is newer than the ones before it with a name (1.0.0-beta)."""
    numbers, _, name = version.partition("+")[0].partition("-")
    return [int(it) for it in numbers.split(".")], not name, name


def build(stock, name, work):
    folder, log = stock.fetch(name, work), work / f"{name}.log"
    target = work / f"{name}-target"
    more = {"RUSTC_WRAPPER": str(Path(__file__).resolve()), LOG: str(log), "CARGO_TARGET_DIR": str(target)}
    command = ["cargo", f"+{stock.RUST}", "test", "--no-run", "--offline", "--locked", *stock.PROJECTS[name].options]
    subprocess.run(command, cwd=folder, env=stock.environment(more), check=True)
    return [json.loads(it) for it in log.read_text().splitlines()]


def summary(runs):
    versions = collections.defaultdict(set)
    for package, version, _ in runs:
        versions[package].add(version)
    several = {package: sorted(them, key=order) for package, them in versions.items() if len(them) > 1}
    older = [it for it in runs if it[1] in several.get(it[0], [])[:-1]]
    return {"packages": sum(map(len, versions.values())), "several": several,
            "runs": len(runs), "older_runs": len(older),
            "processor": round(sum(it[2] for it in runs), 1), "older_processor": round(sum(it[2] for it in older), 1)}


def main():
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import stock
    work = Path(os.environ["RUNNER_TEMP"]).resolve()
    found = {name: summary(build(stock, name, work)) for name in sys.argv[1:]}
    (stock.OUT / "duplicates.json").write_text(json.dumps(found, indent=1) + "\n")
    print("| Project | Packages | Names with several versions | Processor, s | For the older versions, s | |")
    print("|---|---:|---:|---:|---:|---:|")
    for name, it in found.items():
        print(f"| {name} | {it['packages']} | {len(it['several'])} | {it['processor']} | {it['older_processor']} "
              f"| {it['older_processor'] / it['processor']:.0%} |")


if __name__ == "__main__":
    if LOG in os.environ:
        rustc(sys.argv[1:])
    main()
