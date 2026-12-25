"""What of ours does not work with a version of Rust, as if somebody had already said that we know it.

Runs the tests of what counts on how Rust works inside, and writes a list of those that fail, in Markdown. They need the
Clippy of that version too. If it is newer than the ones that we know, our numbers go up first, because otherwise the cache
and `quick` would do without all that there is to try. In the end they are as they were.

Usage: python3 -I scripts/try_rust.py 1.102.0-beta.2|beta|nightly [WHERE THE WHOLE OUTPUT GOES]
"""
import os, re, signal, subprocess, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PACKAGES = ["chispa", "chispa-cache", "chispa-edge", "chispa-engine", "chispa-link"]
NUMBERS = {"crates/chispa-cache/src/toolchain.rs": "NEWEST", "crates/chispa-engine/src/quick/reason.rs": "NEWEST_CARGO"}
# These compare our numbers with the documents, which nobody has changed.
ABOUT_NUMBERS = [
    "the_documents_have_the_versions_that_the_code_goes_by",
    "the_tests_run_with_the_oldest_and_with_the_newest",
    "the_dates_are_those_of_what_somebody_found",
]
# A test that never ends must not take the list with it. The machine has an hour.
MINUTES = 45


def rustc(version):
    return subprocess.run(["rustc", f"+{version}", "-V"], capture_output=True, text=True, check=True).stdout.strip()


def raised(text, name, minor):
    """The source with our number for the newest version, if that is older."""
    number = re.compile(rf"(?m)^(pub const {name}: u32 = )(\d+);")
    assert number.search(text), f"there is no {name}"
    return number.sub(lambda it: f"{it[1]}{max(int(it[2]), minor)};", text)


def write(texts):
    for path, text in texts.items():
        path.write_text(text)


def run(version, log, skip):
    """Runs the tests, and says how that ended. Nothing if it did not."""
    command = ["cargo", "--config", ".github/cargo.toml", "--config", "term.color='never'", "test", "--locked"]
    command += ["--no-fail-fast", *(f"--package={it}" for it in PACKAGES), "--", *(f"--skip={it}" for it in skip)]
    with open(log, "w") as out:
        tests = subprocess.Popen(command, cwd=ROOT, env={**os.environ, "RUSTUP_TOOLCHAIN": version}, stdout=out,
                                 stderr=subprocess.STDOUT, start_new_session=True)
        try:
            return tests.wait(MINUTES * 60)
        except subprocess.TimeoutExpired:
            os.killpg(tests.pid, signal.SIGKILL)
            return None


def summary(said, code):
    """The list, from what Cargo and the tests have said."""
    program, failed, passed, waiting = None, [], 0, []
    for line in said.splitlines():
        if it := re.match(r"\s+(?:Running (?:unittests )?(.*?)|(Doc-tests .*))(?: \((.*)\))?$", line):
            # When a test fails, there is also what Cargo said to it about a small project of its own.
            is_ours = it[2] or re.search(r"/(build|deps)/chispa", it[3] or "")
            file = re.sub(r"-\w+$", "", Path(it[3] or "").name)
            program = f"{file} {it[1] or it[2]}".strip() if is_ours else None
            waiting = []
        elif program is None:
            continue
        elif it := re.match(r"test (.+?)(?: - should panic)? \.\.\. (ok|FAILED)", line):
            passed += it[2] == "ok"
            failed += [f"{program}: `{it[1]}`"] if it[2] == "FAILED" else []
            waiting = [name for name in waiting if name != it[1]]
        elif it := re.match(r"test (.+) has been running for over", line):
            waiting.append(it[1])
    yield f"{passed} tests pass and {len(failed)} fail."
    yield from [""] * bool(failed) + [f"- {it}" for it in failed]
    if code is None:
        yield f"\nIt did not end in {MINUTES} minutes. It was in {program}: {', '.join(waiting) or 'nobody knows where'}."
    elif code and not failed:
        yield "\nThey do not all compile, or one of them died:\n\n```"
        yield from [it for it in said.splitlines() if re.match(r"error|.*signal: ", it)][:40]
        yield "```"


def main():
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__)
    version = sys.argv[1]
    log = Path(sys.argv[2]).absolute() if len(sys.argv) == 3 else ROOT / "target/try_rust.log"
    who = rustc(version)
    minor = int(re.match(r"rustc 1\.(\d+)", who)[1])
    before = {ROOT / it: (ROOT / it).read_text() for it in NUMBERS}
    after = {path: raised(text, name, minor) for (path, text), name in zip(before.items(), NUMBERS.values())}
    is_new = before != after
    log.parent.mkdir(parents=True, exist_ok=True)
    try:
        write(after)
        code = run(version, log, ABOUT_NUMBERS if is_new else [])
    finally:
        write(before)
    print(f"## {who}\n")
    print("Nobody has said yet that we know it.\n" if is_new else "We know it.\n")
    print(*summary(log.read_text(errors="replace"), code), sep="\n")
    sys.exit(code != 0)


if __name__ == "__main__":
    main()
