#!/usr/bin/env python3
"""Experiment 0005: how much sooner is an edit ready with a back end that generates faster?

Adds a line to a function of a library in two public projects, again and again. Each time Cargo builds the tests of its
package twice, with the same nightly Rust and another back end: LLVM and Cranelift. What the project depends on, build
scripts and macros come from LLVM in both. So the difference is in the edited package, which is what Chispa compiles too.

Usage: python3 run.py <empty work dir> [rounds [minutes]]

After those minutes it begins no other round, and says what it has. It needs this nightly with the component
rustc-codegen-cranelift-preview, and the network for two shallow clones and what they depend on.
"""
import collections, json, os, platform, resource, statistics, subprocess, sys, time
from pathlib import Path

RUST = "nightly-2026-12-23"
BACK_ENDS = ["llvm", "cranelift"]

PROJECTS = {
    "ripgrep": ("https://github.com/BurntSushi/ripgrep", "496a9db8afade4e21334133af92fabff15f7cf4e"),
    "helix": ("https://github.com/helix-editor/helix", "ffcec2edeb996a0169ca50e5d3e707cf1a1fb4b4"),
}

# The edits of experiment 0003: this line gets another number, and the file one more line above it.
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

# The dependencies are the same for both, so they are compiled once.
CONFIG = """[unstable]
codegen-backend = true
[profile.dev]
codegen-backend = "{}"
[profile.dev.package."*"]
codegen-backend = "llvm"
[profile.dev.build-override]
codegen-backend = "llvm"
"""


class Failed(Exception):
    pass


def run(command, **more):
    done = subprocess.run(command, text=True, capture_output=True, **more)
    if done.returncode:
        raise Failed(f"{command} failed\n{done.stdout[-1000:]}\n{done.stderr[-3000:]}")
    return done


def environment(more):
    """That of whoever runs this, without what changes how Cargo builds. `CI` is one: with it nothing is incremental."""
    ours = {name: value for name, value in os.environ.items()
            if name in ("CARGO_HOME", "RUSTUP_HOME") or not name.startswith(("CARGO", "RUST", "CI", "TF_BUILD"))}
    # Nightly has two threads for the front end and stable Rust has one. Without debug information, as in fast answers.
    fixed = {"RUSTUP_TOOLCHAIN": RUST, "RUSTFLAGS": "-Zthreads=1", "CARGO_PROFILE_DEV_DEBUG": "0",
             "CARGO_TERM_COLOR": "never", "HELIX_DISABLE_AUTO_GRAMMAR_BUILD": "1"}
    return ours | fixed | more


def fetch(project, work):
    url, commit = PROJECTS[project]
    place = work / project
    run(["git", "init", "-q", place])
    run(["git", "fetch", "-q", "--depth", "1", url, commit], cwd=place)
    run(["git", "checkout", "-q", "FETCH_HEAD"], cwd=place)
    run(["cargo", "fetch", "-q", "--locked"], cwd=place, env=environment({}))
    return place


def processor():
    used = resource.getrusage(resource.RUSAGE_CHILDREN)
    return used.ru_utime + used.ru_stime


def build(place, library, back_end, work, debug="0", is_counted=True):
    """Builds the tests of a package, and says how long it took. If that counts, there has to be something to compile."""
    config = work / f"{back_end}.toml"
    config.write_text(CONFIG.format(back_end))
    started, used = time.time(), processor()
    said = run(["cargo", "test", "--no-run", "--offline", "--locked", "-v", "-p", library.package, "--config", config],
               cwd=place, env=environment({"CARGO_TARGET_DIR": f"{work}/target-{library.project}",
                                           "CARGO_PROFILE_DEV_DEBUG": debug})).stderr
    row = {"package": library.package, "back_end": back_end, "wait": round(time.time() - started, 3),
           "processor": round(processor() - used, 3), "compiled": said.count("Running `")}
    is_right = ("codegen-backend=cranelift" in said) == (back_end == "cranelift") and "-C incremental=" in said
    if is_counted and not is_right:
        raise Failed(f"this is not what was asked for: {row}\n{said[-3000:]}")
    return row


def measure(place, library, rounds, end, work):
    """Edits a library again and again, and gives what each build took. The first edit only warms up."""
    file = place / library.file
    text = file.read_text()
    if text.count(library.before) != 1:
        raise Failed(f"{library.file} has {text.count(library.before)} times: {library.before}")
    line = text.rindex("\n", 0, text.index(library.before)) + 1
    for back_end in BACK_ENDS:
        yield build(place, library, back_end, work) | {"round": "from nothing"}
    for number in range(rounds + 1):
        if time.time() > end:
            print(f"{library.package}: no time for more than {max(number - 1, 0)} rounds")
            break
        more = text[line:].replace(library.before, library.after.replace("N", str(number + 1)))
        file.write_text(text[:line] + "// One more line.\n" * (number + 1) + more)
        # Each time another one goes first.
        for back_end in BACK_ENDS[::-1] if number % 2 else BACK_ENDS:
            yield build(place, library, back_end, work) | {"round": number}
    file.write_text(text)


def machine():
    ask = lambda words: subprocess.run(words, shell=True, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                       env=environment({})).stdout.strip()
    chip = "sysctl -n machdep.cpu.brand_string" if sys.platform == "darwin" else "lscpu | sed -n 's/^Model name: *//p'"
    return {"date": time.strftime("%Y-%m-%d", time.gmtime()), "system": platform.platform(), "chip": ask(chip),
            "cores": os.cpu_count(), "load_before": os.getloadavg(), "rustc": ask("rustc -vV"),
            "cargo": ask("cargo -V"), "linker": ask("ld -v").split("\n")[0]}


def table(builds):
    """The middle of all the edits that count, and how each round went against LLVM: the middle, the lowest, the highest."""
    rows = ["| Library | Edits | Wait, LLVM | Cranelift | | Processor, LLVM | Cranelift | |", f"|{'---|' * 8}"]
    counted = [it for it in builds if it["round"] not in ("from nothing", 0)]
    for package in dict.fromkeys(it["package"] for it in counted):
        ours = {name: {it["round"]: it for it in counted if (it["package"], it["back_end"]) == (package, name)}
                for name in BACK_ENDS}
        # A round that was cut short has only one of them.
        rounds = [it for it in ours["llvm"] if it in ours["cranelift"]]
        cells = [package, str(len(rounds))]
        for what in ("wait", "processor"):
            both = [[ours[name][it][what] for it in rounds] for name in BACK_ENDS]
            less = [fast / slow - 1 for slow, fast in zip(*both)]
            cells += [f"{statistics.median(it):.2f} s" for it in both]
            cells.append(f"{statistics.median(less):+.0%} ({min(less):+.0%} to {max(less):+.0%})")
        rows.append(f"| {' | '.join(cells)} |")
    return "\n".join(rows)


def main():
    work, *more = sys.argv[1:]
    work, (rounds, minutes) = Path(work).resolve(), (*map(int, more), *[5, 60][len(more):])
    end = time.time() + 60 * minutes
    work.mkdir(parents=True, exist_ok=True)
    if any(work.iterdir()):
        sys.exit(f"{work} is not empty")
    result, places, failed = {"machine": machine(), "builds": []}, {}, False
    for library in LIBRARIES:
        try:
            place = places.get(library.project) or places.setdefault(library.project, fetch(library.project, work))
            for row in measure(place, library, rounds, end, work):
                result["builds"].append(row)
                print(json.dumps(row), flush=True)
                # A line for each one.
                text = json.dumps(result, separators=(",", ":")).replace('{"package"', '\n{"package"')
                (work / "results.json").write_text(text + "\n")
        except Failed as why:
            # That is an answer too, and the others go on.
            print(f"{library.package}: {why}", flush=True)
            failed = True
    print(table(result["builds"]))
    sys.exit(failed)


if __name__ == "__main__":
    main()
