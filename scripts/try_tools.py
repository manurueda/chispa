#!/usr/bin/env python3
"""Runs the tools that people use next to Cargo, without Chispa and with it, and compares what they say.

    cargo build --locked -p chispa-cache
    python3 scripts/try_tools.py target/debug/chispa-rustc [TOOL...]

Each tool does the same in three worktrees of a small workspace, one after the other: in the first one nobody knows us,
and in the other two that program takes the place of rustc. All three have to get the same, and the journal of the cache
has to say what was shared and what was left alone. How each tool calls Cargo is in docs/supported.md.

.github/workflows/tools.yml runs it once a week, on Linux. It also works on a Mac with an Apple processor. The tools
come from the pages of their releases, in the versions below, and a file with another digest is an error. rustup
installs what is missing of two versions of Rust. Everything else is in a folder of its own. It stays there, with what
each one said.

Standard library only.
"""
import gzip, hashlib, io, json, os, platform, re, signal, subprocess, sys, tarfile, tempfile, time, zipfile
from collections.abc import Callable
from pathlib import Path
from typing import NamedTuple
from urllib.request import urlopen

ROOT = Path(__file__).resolve().parent.parent

SYSTEM = platform.system()

# Moved by hand, all of them at once: where each program is, and its file for each system, with the digest of GitHub.
PROGRAMS = {
    "bacon": ("Canop/bacon/releases/download/v3.27.0", {
        "Linux": ("bacon-v3.27.0-x86_64-unknown-linux-gnu.tar.gz",
                  "8c79e6817b41c3f48307797654b430afdc5af95581b8f16de5a715f036849c7f"),
        "Darwin": ("bacon-v3.27.0-aarch64-apple-darwin.tar.gz",
                   "c9a2106073b5421ace629a1b149a342069e36146cc86aa30e5ed3dfbfa16e3f5")}),
    "cargo-llvm-cov": ("taiki-e/cargo-llvm-cov/releases/download/v0.9.4", {
        "Linux": ("cargo-llvm-cov-x86_64-unknown-linux-gnu.tar.gz",
                  "d01fe75620737e7319bedcee93cd3a44d312ed0c0702cff6d4ea3e1a1f98b482"),
        "Darwin": ("cargo-llvm-cov-aarch64-apple-darwin.tar.gz",
                   "9e913b05b0c9760dd1149be824af3f57aa2f5123d546f6a15f200bd24f48ae21")}),
    "cargo-mutants": ("sourcefrog/cargo-mutants/releases/download/v27.1.0", {
        "Linux": ("cargo-mutants-x86_64-unknown-linux-gnu.tar.gz",
                  "dfe6dc37d0342c891d2829b5a695aa57c2d0edecef7e7d0399a30cc6e206411e")}),
    "cargo-nextest": ("nextest-rs/nextest/releases/download/cargo-nextest-0.9.154", {
        "Linux": ("cargo-nextest-0.9.154-x86_64-unknown-linux-gnu.tar.gz",
                  "4168dffaa1d41dd9490c7027e4f59fe654d0a139cebcc96bf418d42c7c4b0e31"),
        "Darwin": ("cargo-nextest-0.9.154-universal-apple-darwin.tar.gz",
                   "0418664e66de28e13d9e2cf8c3e0db947b2f59c6d5133c593538aef4e23f4ca8")}),
    "maturin": ("PyO3/maturin/releases/download/v1.17.0", {
        "Linux": ("maturin-x86_64-unknown-linux-musl.tar.gz",
                  "d9337184da93e2c0e5fbcf6a21ec4e8f54050365609e3883597271fabe52ee88"),
        "Darwin": ("maturin-aarch64-apple-darwin.tar.gz",
                   "ea063dc09343cac432e343693459190342cd2e4bd8c4ddb404fa8cf3225295d9")}),
    "rust-analyzer": ("rust-lang/rust-analyzer/releases/download/2026-12-21", {
        "Linux": ("rust-analyzer-x86_64-unknown-linux-gnu.gz",
                  "bd94a6cf8f3487179a19b5d3f398670ea21054b0e27c75ca69fae6f2dbd6c84c"),
        "Darwin": ("rust-analyzer-aarch64-apple-darwin.gz",
                   "eb71f5344cb3ab3c91ebd392390388d829c82fe2629a421871cc7247534aad7d")}),
}
NIGHTLY = "nightly-2026-12-20"  # for Miri, which has no other
PHONE, WEB = "aarch64-apple-ios", "wasm32-unknown-unknown"

# `leaf` is outside of the workspace, as what Cargo downloads. `app` has a warning, a program, and code without a test.
OUTSIDE = {
    "leaf/Cargo.toml": """[package]
name = "leaf"
version = "0.1.0"
edition = "2021"

[workspace]
""",
    "leaf/src/lib.rs": """pub fn add(a: u64, b: u64) -> u64 {
    a + b
}
""",
}
FILES = {
    ".gitignore": "target\n",
    "Cargo.toml": """[workspace]
members = ["app", "mac", "table"]
resolver = "2"
""",
    "mac/Cargo.toml": """[package]
name = "mac"
version = "0.1.0"
edition = "2021"

[lib]
proc-macro = true
""",
    "mac/src/lib.rs": """use proc_macro::TokenStream;

#[proc_macro]
pub fn one(_: TokenStream) -> TokenStream {
    "1u64".parse().unwrap()
}
""",
    "table/Cargo.toml": """[package]
name = "table"
version = "0.1.0"
edition = "2021"
""",
    "table/build.rs": """fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out.join("table.rs"), "pub const TABLE: [u64; 2] = [4, 2];").unwrap();
}
""",
    "table/src/lib.rs": """include!(concat!(env!("OUT_DIR"), "/table.rs"));
""",
    "app/Cargo.toml": """[package]
name = "app"
version = "0.1.0"
edition = "2021"

[dependencies]
leaf = { path = "../../outside/leaf" }
mac = { path = "../mac" }
table = { path = "../table" }
""",
    "app/pyproject.toml": """[build-system]
requires = ["maturin"]
build-backend = "maturin"

[project]
name = "app"
version = "0.1.0"

[tool.maturin]
bindings = "bin"
""",
    "app/bacon.toml": """[exports.locations]
auto = true
path = ".bacon-locations"
line_format = "{kind} {path}:{line}:{column} {message}"
""",
    "app/src/lib.rs": """/// One more.
///
/// ```
/// assert_eq!(app::next(1), 2);
/// ```
pub fn next(x: u64) -> u64 {
    leaf::add(x, mac::one!())
}

pub fn is_small(x: u64) -> bool {
    let nobody = x;
    x < table::TABLE[0]
}

pub fn never(x: u64) -> u64 {
    if x == 0 { 1 } else { 2 }
}

#[cfg(test)]
mod tests {
    #[test]
    fn one_more() {
        assert_eq!(super::next(2), 3);
    }

    #[test]
    fn small() {
        assert!(super::is_small(3) && !super::is_small(5));
    }
}
""",
    "app/src/main.rs": """fn main() {
    println!("{} {}", app::next(2), app::never(0));
}
""",
    "app/tests/whole.rs": """#[test]
fn it_runs() {
    let app = std::process::Command::new(env!("CARGO_BIN_EXE_app")).output().unwrap();
    assert_eq!(String::from_utf8(app.stdout).unwrap().trim(), "3 1");
}
""",
}

# Ours in the target directory, and those whose name is another one each time. On a Mac the objects of a program stay
# next to it, and what comes from the store has all of them in one file.
OURS = r"\.(chispa|summaries|objects\.a|linked|link/|looked|watched|lender)"
NOT_COMPARED = re.compile(OURS + r"|/incremental/|\.prof(raw|data)" + (r"|\.o$" if SYSTEM == "Darwin" else ""))


class Worktree:
    """A worktree where a tool works, with our program in the place of rustc or without it."""

    def __init__(self, folder, tools, cache=None, wrapper=None):
        self.folder, self.tools, self.cache = folder, tools, cache
        theirs = ("CARGO", "RUST", "CHISPA", "CLIPPY", "MIRI", "GITHUB", "RUNNER")
        # On a server that says that it is one, Cargo has rustc remember nothing, and people have none of these.
        self.env = {k: v for k, v in os.environ.items() if not k.startswith(theirs) and k != "CI"}
        # cargo-mutants copies the repository there, and then `leaf` has to be where it was.
        self.env |= {"PATH": f"{tools}:{os.environ['PATH']}", "TERM": "dumb", "TMPDIR": str(folder.parent)}
        if wrapper:
            self.env |= {"RUSTC_WRAPPER": str(wrapper), "CHISPA_CACHE_DIR": str(cache), "CHISPA_CHECKS": "0"}

    def run(self, command, cwd="."):
        """What a command says until it ends, and how it ends."""
        done = subprocess.run(command.split(), cwd=self.folder / cwd, env=self.env, stdin=subprocess.DEVNULL,
                              capture_output=True, text=True, errors="replace", timeout=600)
        return {"how it ends": str(done.returncode), "it says": done.stderr, "it tells": done.stdout}

    def edit(self, name, old, new):
        file = self.folder / name
        text = file.read_text()
        assert old in text, f"{old!r} is not in {name}"
        file.write_text(text.replace(old, new))

    def log(self, tool):
        """Where a tool that does not end can say what it likes."""
        return self.folder.with_name(f"{self.folder.name}-{tool}.log")

    def journal(self):
        """What the cache has written down, in order."""
        file = self.cache / "journal"
        return [json.loads(line) for line in file.read_text().splitlines()] if file.exists() else []


# What each tool does. It gives back texts under names that say what they are.

def nextest(worktree):
    return worktree.run("cargo nextest run --workspace --no-fail-fast")


def coverage(worktree):
    said = worktree.run("cargo llvm-cov --workspace --json --output-path target/coverage.json")
    return said | {"the report": (worktree.folder / "target/coverage.json").read_text()}


def miri(worktree):
    """The standard library that it needs is not part of the comparison."""
    worktree.run(f"cargo +{NIGHTLY} miri setup")
    return worktree.run(f"cargo +{NIGHTLY} miri test -p app --lib")


def mutants(worktree):
    said = worktree.run("cargo mutants --package app --file app/src/lib.rs --jobs 2 --no-times --colors never")
    lists = ("caught", "missed", "unviable")
    return said | {it: (worktree.folder / f"mutants.out/{it}.txt").read_text() for it in lists}


def maturin(worktree):
    """Tools like this one look for the program where Cargo says that it is, and take it somewhere else."""
    said = worktree.run("maturin build --out ../target/wheels", "app")
    [wheel] = (worktree.folder / "target/wheels").glob("*.whl")
    with zipfile.ZipFile(wheel) as packed:
        names = packed.namelist()
        [program] = [it for it in names if it.endswith("scripts/app")]
        ours = worktree.folder / "target/app-from-the-wheel"
        ours.write_bytes(packed.read(program))
    ours.chmod(0o755)
    return said | {"names": "\n".join(names), "the program": worktree.run(str(ours))["it tells"]}


def others(worktree):
    """Only a Mac can link for an iPhone."""
    phone = f"cargo {'build' if SYSTEM == 'Darwin' else 'check'} --workspace --target {PHONE}"
    said = {PHONE: worktree.run(phone), WEB: worktree.run(f"cargo build -p app --target {WEB}")}
    return {f"{name} {target}": text for target, it in said.items() for name, text in it.items()}


def bacon(worktree):
    """It writes down where each warning is, when Cargo ends and each time that somebody saves."""
    found = worktree.folder / "app/.bacon-locations"
    with open(worktree.log("bacon"), "w") as log:
        process = subprocess.Popen(["bacon", "--headless", "--job", "check"], cwd=worktree.folder / "app",
                                   env=worktree.env, stdin=subprocess.DEVNULL, stdout=log, stderr=log)
    try:
        seen = {"at first": wait_for(found, "nobody")}
        worktree.edit("app/src/lib.rs", "x == 0", "x == nothing")
        return seen | {"after a mistake": wait_for(found, "nothing")}
    finally:
        process.terminate()
        process.wait()


def wait_for(file, word, seconds=120):
    """What a file says when it has a word in it and nobody is writing it any more."""
    start, before = time.monotonic(), None
    while True:
        text = file.read_text() if file.exists() else ""
        if word in text and text == before:
            return text
        assert time.monotonic() < start + seconds, f"{word!r} does not come to {file}"
        before = text
        time.sleep(0.3)


class Editor:
    """What an editor is for rust-analyzer: https://microsoft.github.io/language-server-protocol."""

    def __init__(self, worktree):
        self.worktree, self.log = worktree, open(worktree.log("rust-analyzer"), "w")
        self.server = subprocess.Popen(["rust-analyzer"], cwd=worktree.folder, env=worktree.env,
                                       stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=self.log)
        self.found, self.state, self.begun, self.ended, self.asked, self.answered = {}, {}, 0, 0, 0, set()
        can = {"experimental": {"serverStatusNotification": True}, "window": {"workDoneProgress": True}}
        self.ask("initialize", {"processId": os.getpid(), "rootUri": worktree.folder.as_uri(), "capabilities": can})
        self.send(method="initialized", params={})

    def send(self, **message):
        body = json.dumps({"jsonrpc": "2.0", **message}).encode()
        self.server.stdin.write(b"Content-Length: %d\r\n\r\n%s" % (len(body), body))
        self.server.stdin.flush()

    def ask(self, method, params):
        """Hears everything that comes before the answer too."""
        self.asked += 1
        self.send(id=self.asked, method=method, params=params)
        self.until(lambda: self.asked in self.answered, f"nobody answers {method}")

    def until(self, is_done, why, seconds=240):
        def give_up(*_):
            raise AssertionError(why)
        signal.signal(signal.SIGALRM, give_up)
        signal.alarm(seconds)
        while not is_done():
            self.hear()
        signal.alarm(0)

    def hear(self):
        length = 0
        while line := self.server.stdout.readline().strip():
            name, value = line.split(b":")
            length = int(value) if name.lower() == b"content-length" else length
        assert length, "rust-analyzer has ended"
        heard = json.loads(self.server.stdout.read(length))
        self.understand(heard.get("method"), heard.get("params"), heard.get("id"))

    def understand(self, method, params, number):
        if method is None:
            self.answered.add(number)
        elif method == "textDocument/publishDiagnostics":
            self.found[params["uri"]] = params["diagnostics"]
        elif method == "experimental/serverStatus":
            self.state = params
        elif method == "$/progress" and str(params["token"]).startswith("rust-analyzer/flycheck/"):
            self.begun += params["value"]["kind"] == "begin"
            self.ended += params["value"]["kind"] == "end"
        elif number is not None:
            # It asks for our settings, and we have none.
            settings = [None] * len(params["items"]) if method == "workspace/configuration" else None
            self.send(id=number, result=settings)

    def after_check(self, number):
        """What it has found when Cargo has run so many times, or more if it began again, and nothing runs any more."""
        while True:
            self.until(lambda: self.ended >= number and self.begun == self.ended and self.state.get("quiescent"),
                       f"check {number} does not end")
            ended = self.ended
            time.sleep(1)
            self.ask("workspace/symbol", {"query": "nobody has this name"})
            if (self.begun, self.ended) == (ended, ended):
                return self.sees()

    def sees(self):
        found = {uri: sorted(json.dumps(it, sort_keys=True) for it in its) for uri, its in self.found.items() if its}
        return json.dumps({"state": self.state, "found": found}, indent=1, sort_keys=True)

    def open(self, name):
        file = self.worktree.folder / name
        document = {"uri": file.as_uri(), "languageId": "rust", "version": 1, "text": file.read_text()}
        self.send(method="textDocument/didOpen", params={"textDocument": document})

    def save(self, name, old, new):
        """Changes something in a file that is open."""
        self.worktree.edit(name, old, new)
        file = self.worktree.folder / name
        changed = {"textDocument": {"uri": file.as_uri(), "version": 2}, "contentChanges": [{"text": file.read_text()}]}
        self.send(method="textDocument/didChange", params=changed)
        self.send(method="textDocument/didSave", params={"textDocument": {"uri": file.as_uri()}})

    def close(self):
        self.server.kill()
        self.server.wait()
        self.log.close()


def rust_analyzer(worktree):
    """Somebody opens a file, makes a mistake and saves."""
    editor, name = Editor(worktree), "app/src/lib.rs"
    try:
        editor.open(name)
        seen = {"at first": editor.after_check(1)}
        editor.save(name, "x == 0", "x == nothing")
        return seen | {"after a mistake": editor.after_check(editor.ended + 1)}
    finally:
        editor.close()


# On Linux we cannot watch macros, so we leave alone whatever may run one of the workspace.
LINUX = {"we cannot see what its macros do here"} if SYSTEM == "Linux" else set()


class Tool(NamedTuple):
    """What a tool does, and what is right for it."""
    work: Callable
    # The crates that the second worktree gets from the first one.
    shared: set = {"leaf", "table", "mac", "build_script_build"}
    # Why the cache leaves something alone, as the journal says it.
    alone: set = LINUX
    # Lines that only come with us, and that are right.
    known: set = set()


ONLY_THE_FIRST = "a program is only kept the first time, because it is large and changes with every edit"
MIRI_SAYS = "WARNING: Ignoring `RUSTC_WRAPPER` environment variable, Miri does not support wrapping."

# Those that are a program have its name.
TOOLS = {
    "bacon": Tool(bacon),
    "cargo-llvm-cov": Tool(coverage, {"leaf"}, {"unknown option -Chelp", "unknown option -Cinstrument-coverage"}),
    # Each mutant is an edit, and from the second one on we keep no programs.
    "cargo-mutants": Tool(mutants, alone=LINUX | {ONLY_THE_FIRST}),
    "cargo-nextest": Tool(nextest),
    "maturin": Tool(maturin),
    # It takes our place, so nobody asks us anything.
    "miri": Tool(miri, set(), set(), {MIRI_SAYS}),
    # Without the tools of a Mac, the debug information for an iPhone is in files of its own.
    "other-machines": Tool(others, alone=LINUX | {f"we cannot describe what links for {WEB}"}
                           | ({"its debug information goes to other files"} if LINUX else set())),
    # First it asks the compiler about itself.
    "rust-analyzer": Tool(rust_analyzer,
                          alone=LINUX | {"unknown option -O", "unknown question target-spec-json"}),
}


def fetch(name, folder):
    """Leaves a program in a folder. A file with another digest is an error, and nobody opens it."""
    place, files = PROGRAMS[name]
    file, digest = files[SYSTEM]
    with urlopen(f"https://github.com/{place}/{file}", timeout=120) as answer:
        content = answer.read()
    assert hashlib.sha256(content).hexdigest() == digest, f"{file} is not the file that we know"
    (folder / name).write_bytes(unpack(name, file, content))
    (folder / name).chmod(0o755)


def unpack(name, file, content):
    if not file.endswith(".tar.gz"):
        return gzip.decompress(content)
    with tarfile.open(fileobj=io.BytesIO(content)) as packed:
        [member] = [it for it in packed if it.isfile() and Path(it.name).name == name]
        return packed.extractfile(member).read()


def prepare(folder):
    """The repository, and what its worktrees share."""
    channel = re.search(r'^channel = "(.*)"', (ROOT / "rust-toolchain.toml").read_text(), re.M)[1]
    ours = {"rust-toolchain.toml": f"[toolchain]\nchannel = '{channel}'\nprofile = 'minimal'\n"
                                   f"components = ['llvm-tools', 'rust-src']\ntargets = {[PHONE, WEB]}\n"}
    for place, files in (("outside", OUTSIDE), ("repository", FILES | ours)):
        for name, text in files.items():
            (folder / place / name).parent.mkdir(parents=True, exist_ok=True)
            (folder / place / name).write_text(text)
    repository = folder / "repository"
    git(repository, "init", "--quiet")
    git(repository, "add", "--all")
    who = ["-c", "user.name=test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false"]
    git(repository, *who, "commit", "--quiet", "--message", "files")
    # Without a name it installs what the file asks for.
    subprocess.run(["rustup", "toolchain", "install"], cwd=repository, check=True)
    parts = ["--component", "miri", "--component", "rust-src"]
    subprocess.run(["rustup", "toolchain", "install", NIGHTLY, "--profile", "minimal", *parts], check=True)


def git(folder, *words):
    subprocess.run(["git", *words], cwd=folder, check=True)


def normal(text, worktree):
    """The lines of a text, without what is another thing each time: where the worktree is, how long something took, and
    the number that nextest gives each run. Most of these tools do several things at once, so the order says nothing:
    not that of the lines, nor which test was the first, nor which of two compiles has the duplicate of a warning."""
    text = re.sub(r"\x1b\[[0-9;]*m", "", text)
    text = text.replace(str(worktree.folder), "<here>").replace(worktree.folder.name, "<name>")
    text = re.sub(r"\(\d+/(\d+)\)", r"(<which>/\1)", text)
    text = re.sub(r"^(warning: `.*\) generated \d+ warnings?) \(.*\)$", r"\1", text, flags=re.M)
    text = re.sub(r"\b[0-9a-f]{8}-([0-9a-f]{4}-){3}[0-9a-f]{12}\b", "<run>", text)
    return sorted(re.sub(r"\b\d+(\.\d+)?(ms|µs|s)\b", "<time>", text).splitlines())


def left(worktree):
    """The names of what is in the target directory."""
    names = (str(it.relative_to(worktree.folder)) for it in (worktree.folder / "target").rglob("*") if it.is_file())
    return "\n".join(it for it in names if not NOT_COMPARED.search(it))


def try_tool(name, folder, tools, wrapper):
    """What somebody gets who has a tool work in each of the three worktrees, and what the cache writes down."""
    cache, seen, journals = folder / f"cache-{name}", [], []
    cache.mkdir(mode=0o700)
    for it in ("without", "one", "two"):
        place = folder / f"{name}-{it}"
        git(folder / "repository", "worktree", "add", "--quiet", "--detach", str(place))
        worktree = Worktree(place, tools, cache, None if it == "without" else wrapper)
        before = len(worktree.journal())
        texts = TOOLS[name].work(worktree) | {"it leaves": left(worktree)}
        worktree.log("seen").write_text("\n".join(f"== {what}\n{text}" for what, text in texts.items()))
        seen.append({what: normal(text, worktree) for what, text in texts.items()})
        journals.append(worktree.journal()[before:])
    return seen, journals


def differences(without, with_us, known):
    """The lines that only come without us, and those that only come with us."""
    for what in without:
        lost = [it for it in without[what] if it not in with_us[what]]
        new = [it for it in with_us[what] if it not in without[what] and it not in known]
        yield from (f"{what}, only without us: {it[:300]}" for it in lost)
        yield from (f"{what}, only with us: {it[:300]}" for it in new)


def problems(tool, seen, journals):
    """What is not as it should be."""
    without, one, two = seen
    for which, theirs in (("first", one), ("second", two)):
        yield from (f"the {which} worktree: {it}" for it in differences(without, theirs, tool.known))
    reused = {it["what"] for it in journals[2] if it["outcome"] in ("Reused", "Linked")}
    yield from (f"the second worktree compiles {it} again" for it in sorted(tool.shared - reused))
    alone = {it["unshared"] for journal in journals for it in journal if it["outcome"] == "Alone"}
    yield from (f"the journal says and nobody expects: {it}" for it in sorted(alone - tool.alone))
    yield from (f"the journal does not say: {it}" for it in sorted(tool.alone - alone))


def main():
    # If Git starts this, as `git rebase -x` does, its variables lead every `git` of ours to the repository it works in.
    for name in [it for it in os.environ if it.startswith("GIT_")]:
        del os.environ[name]
    wrapper, *names = sys.argv[1:] or sys.exit(__doc__)
    folder = Path(tempfile.mkdtemp(prefix="chispa-tools-")).resolve()
    tools = folder / "tools"
    tools.mkdir()
    names = names or [it for it in TOOLS if it not in PROGRAMS or SYSTEM in PROGRAMS[it][1]]
    for name in names:
        if name in PROGRAMS:
            fetch(name, tools)
    prepare(folder)
    wrong = []
    for name in names:
        try:
            found = list(problems(TOOLS[name], *try_tool(name, folder, tools, Path(wrapper).resolve())))
        except (AssertionError, OSError, ValueError, subprocess.SubprocessError) as error:
            found = [f"it does not do its work: {error!r}"]
        print(f"{name}: {'the same without us and with us' if not found else 'NOT AS IT SHOULD BE'}", flush=True)
        print("".join(f"  {it}\n" for it in found), end="", flush=True)
        wrong += found
    sys.exit(f"what each one said is in {folder}" if wrong else 0)


if __name__ == "__main__":
    main()
