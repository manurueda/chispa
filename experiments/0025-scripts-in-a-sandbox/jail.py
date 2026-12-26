#!/usr/bin/python3 -I
"""jail.py WORK: which popular build scripts still work if they may only read what is theirs? Only for a Mac.

In WORK, a new folder, it builds the packages with a build script of experiment 0023, and runs each script four times:
twice as Cargo does, once in a sandbox that refuses all that is not theirs, and once in one that ends whoever asks for
it. What comes out goes to `results`, or to $JAIL_OUT. It needs the Rust of this repository, the network and 3 GB.

Cargo starts it too, in the place of rustc. After a build script has been compiled, a small program takes its place and
starts `jail.py --script PROGRAM`. One line of JSON for each goes to $JAIL_LOG.
"""
import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
import sys
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve()
ROOT = HERE.parent.parent.parent
# What comes with macOS. What people install by themselves is not here, nor anything of theirs.
SYSTEM = ['/bin', '/dev', '/Library', '/private/etc', '/private/var/db', '/private/var/select', '/sbin', '/System',
          '/usr/bin', '/usr/lib', '/usr/libexec', '/usr/sbin', '/usr/share']
# Where Apple's `cc` writes down, for whoever comes next, which of the compilers of Xcode it has to start.
NOTES_OF_XCODE = '(regex #"^/private/var/folders/[^/]+/[^/]+/T/xcrun_db")'
# Without these a script gets out: escape.py says how. The three services say who you are, what your groups are and
# where temporary files go. Clang asks for the second one before it writes a file.
# The last two rules only keep the variables of other programs from a script if both are there.
DOORS = '\n'.join([
    '(deny mach-lookup)',
    '(allow mach-lookup (global-name "com.apple.bsd.dirhelper"))',
    '(allow mach-lookup (global-name "com.apple.system.opendirectoryd.libinfo"))',
    '(allow mach-lookup (global-name "com.apple.system.opendirectoryd.membership"))',
    '(deny signal)', '(allow signal (target same-sandbox))',
    '(deny process-info*)', '(allow process-info* (target same-sandbox))',
    '(deny sysctl-read (sysctl-name-prefix "kern.procargs"))',
])
DECLARES = re.compile(r'^cargo::?rerun-if-changed=(.+)$', re.M)
FREE, AGAIN, REFUSED, ENDED = 'as always', 'again', 'refused', 'ended'
# A script of ours that says whether the sandbox can be believed.
CONTROL = '''//! Does four things that are none of its business, and says which of them it could do.
fn main() {
    let could = [
        std::fs::read("../Cargo.toml").is_ok(),
        std::fs::read_dir("..").is_ok(),
        std::fs::write("../written", "").is_ok(),
        std::net::TcpStream::connect("index.crates.io:443").is_ok(),
    ];
    println!("cargo::metadata=could={could:?}");
}
'''


def profile(readable, writable, ends):
    """No network, and no reads or writes but there. Whether a file exists, and how large it is, anybody can ask."""
    ending = ' (with send-signal SIGKILL)' if ends else ''
    # Its strings are written like those of JSON.
    below = lambda paths: ' '.join(f'(subpath {json.dumps(str(it))})' for it in paths)
    return '\n'.join([
        '(version 1)', '(allow default)',
        f'(deny network*{ending})',
        f'(deny file-read-data (subpath "/"){ending})',
        f'(allow file-read-data (literal "/") {NOTES_OF_XCODE} {below([*readable, *writable])})',
        f'(deny file-write* (subpath "/"){ending})',
        f'(allow file-write* {NOTES_OF_XCODE} {below([*writable, "/dev"])})',
        DOORS,
    ])


def compile(rustc, args):
    status = subprocess.run([rustc, *args], close_fds=False).returncode
    options = dict(zip(args, args[1:]))
    if status == 0 and options.get('--crate-name', '').startswith('build_script_') and '--out-dir' in options:
        stem = options['--crate-name'] + next((it[len('extra-filename='):] for it in args
                                               if it.startswith('extra-filename=')), '')
        stand_in(Path(options['--out-dir']) / stem)
    return status


def stand_in(program):
    if program.exists():
        real = program.with_name(program.name + '.real')
        program.rename(real)
        words = ['/usr/bin/python3', '-I', str(HERE), '--script', str(real)]
        program.write_text(f'#!/usr/bin/python3 -I\nimport os\nos.execv({words[0]!r}, {words!r})\n')
        program.chmod(0o755)


def script(program):
    """Runs it in the four ways, always in the same folder, and leaves there what the first one did."""
    out, package = Path(os.environ['OUT_DIR']), os.environ['CARGO_MANIFEST_DIR']
    kept, temporary = out.with_name('kept'), out.with_name('temporary')
    env = {**os.environ, 'TMPDIR': str(temporary)}
    # Some scripts ask it whether something compiles.
    del env['RUSTC_WRAPPER']
    given = [it for name, it in env.items() if name.startswith('DEP_') and it.startswith('/')]
    readable = [*SYSTEM, *os.environ['JAIL_TOOLS'].split(':'), package, str(Path(program).parent), *given]
    first, runs = None, {}
    for how in (FREE, AGAIN, REFUSED, ENDED):
        for folder in (out, temporary):
            shutil.rmtree(folder, ignore_errors=True)
            folder.mkdir()
        jail = [] if how in (FREE, AGAIN) else ['/usr/bin/sandbox-exec', '-p',
                                               profile(readable, [out, temporary], how == ENDED)]
        done = subprocess.run([*jail, program], env=env, capture_output=True)
        runs[how] = {'status': done.returncode, 'said': digest(done.stdout), 'files': contents(out),
                     'error': '' if done.returncode == 0 else done.stderr.decode(errors='replace')[-600:]}
        if first is None:
            first = done
            readable += [os.path.join(package, it) for it in DECLARES.findall(done.stdout.decode(errors='replace'))]
            out.rename(kept)
    shutil.rmtree(out)
    kept.rename(out)
    line = {'package': os.environ['CARGO_PKG_NAME'], 'version': os.environ['CARGO_PKG_VERSION'], 'runs': runs}
    with open(os.environ['JAIL_LOG'], 'a') as file:
        file.write(json.dumps(line, sort_keys=True) + '\n')
    sys.stdout.buffer.write(first.stdout)
    sys.stderr.buffer.write(first.stderr)
    return first.returncode


def believed(rows):
    """Whether all that our own script tries has been refused, and only then."""
    could = {how: digest(f'cargo::metadata=could={[it] * 4}\n'.lower().encode())
             for how, it in ((FREE, True), (AGAIN, True), (REFUSED, False))}
    mine = [row['runs'] for row in rows if row['package'] == 'script-control']
    return len(mine) == 1 and all(mine[0][how]['said'] == it for how, it in could.items()) and mine[0][ENDED]['status']


def digest(data):
    return hashlib.sha256(data).hexdigest()[:16]


def contents(folder):
    return {str(it.relative_to(folder)): digest(it.read_bytes()) for it in sorted(folder.rglob('*')) if it.is_file()}


def verdict(runs, how):
    """What became of a script, next to what it does as always. What is another thing each time counts for nobody."""
    if runs[how]['status']:
        return 'fails'
    changed = differ(runs, how) - (set() if how == AGAIN else differ(runs, AGAIN))
    return 'something else' if changed else 'the same'


def differ(runs, how):
    """The files that are not as those of the first time, and whether it says something else to Cargo."""
    one, two = ({**runs[it]['files'], 'what it says': runs[it]['said']} for it in (FREE, how))
    return {it for it in {**one, **two} if one.get(it) != two.get(it)}


def table(rows):
    """Each package once. One whose script runs with several sets of features has the worst that they did."""
    worst, found = ['the same', 'something else', 'fails'], {}
    for row in rows:
        mine = found.setdefault(f"{row['package']} {row['version']}", dict.fromkeys((AGAIN, REFUSED, ENDED), worst[0]))
        for how in mine:
            mine[how] = max(mine[how], verdict(row['runs'], how), key=worst.index)
    lines = ['| Package | Twice as always | What is not its own is refused | Whoever asks for it is ended |',
             '|---|---|---|---|']
    for name, mine in sorted(found.items()):
        lines.append(f'| `{name}` | {mine[AGAIN]} | {mine[REFUSED]} | {mine[ENDED]} |')
    count = Counter((mine[AGAIN], mine[REFUSED], mine[ENDED]) for mine in found.values())
    sums = [f'- {times}: {", ".join(them)}' for them, times in count.most_common()]
    return '\n'.join([f'{len(found)} packages. Twice as always, refused, ended:', '', *sums, '', *lines]) + '\n'


def surroundings(work):
    """The variables of whoever builds. There is nothing of a person in them, and of what they installed only cmake."""
    rust = re.search(r'^channel = "(.+)"$', (ROOT / 'rust-toolchain.toml').read_text(), re.M).group(1)
    rustup = Path(os.environ.get('RUSTUP_HOME') or Path.home() / '.rustup').resolve()
    toolchain = rustup / 'toolchains' / f'{rust}-{platform.machine().replace("arm64", "aarch64")}-apple-darwin'
    developer = subprocess.run(['xcode-select', '-p'], check=True, capture_output=True, text=True).stdout.strip()
    cmake = Path(shutil.which('cmake') or sys.exit('it needs cmake')).resolve()
    (work / 'bin').mkdir()
    (work / 'bin/cmake').symlink_to(cmake)
    return {
        'PATH': f'{toolchain}/bin:/usr/bin:/bin:/usr/sbin:/sbin:{work}/bin', 'HOME': str(work / 'home'),
        'LANG': 'en_US.UTF-8', 'CARGO_HOME': str(work / 'cargo'), 'CARGO_TERM_COLOR': 'never',
        'JAIL_LOG': str(work / 'scripts.jsonl'),
        'JAIL_TOOLS': ':'.join(map(str, [toolchain, developer.partition('/Contents/')[0], cmake.parent.parent])),
    }


def popular(tree):
    """The packages of experiment 0023, and ours."""
    subprocess.run([sys.executable, '-I', ROOT / 'experiments/0023-what-macros-read/make.py', tree], check=True)
    control = tree / 'script-control'
    (control / 'src').mkdir(parents=True)
    (control / 'src/lib.rs').write_text('')
    (control / 'build.rs').write_text(CONTROL)
    (control / 'Cargo.toml').write_text('[package]\nname = "script-control"\nversion = "0.0.0"\nedition = "2024"\n')


def difficult(tree):
    """Those that compile C with cmake, make, Perl or by themselves, of experiment 0019."""
    shutil.copytree(ROOT / 'experiments/0019-shared-work/native', tree)


def main(work):
    work = Path(work).resolve()
    work.mkdir(parents=True)
    env, out = surroundings(work), Path(os.environ.get('JAIL_OUT') or HERE.parent / 'results')
    out.mkdir(parents=True, exist_ok=True)
    for write, which in ((popular, 'script-*'), (difficult, '*')):
        tree, log = work / write.__name__, Path(env['JAIL_LOG'])
        write(tree)
        # Not with `--locked`: ours is not in that file.
        subprocess.run(['cargo', 'fetch'], cwd=tree, env=env, check=True)
        subprocess.run(['cargo', 'build', '--locked', '--offline', '-p', which, '-j', '2'], cwd=tree, check=True,
                       env={**env, 'RUSTC_WRAPPER': str(HERE)})
        rows = [json.loads(line) for line in log.read_text().splitlines()]
        log.rename(work / f'{write.__name__}.jsonl')
        if write is popular and not believed(rows):
            sys.exit('our own script does not say what it should, so nobody can believe the rest')
        said = table([row for row in rows if row['package'] != 'script-control'])
        (out / f'{write.__name__}.md').write_text(said)
        print(said, flush=True)


if __name__ == '__main__':
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    if sys.argv[1] == '--script':
        sys.exit(script(sys.argv[2]))
    if Path(sys.argv[1]).name == 'rustc':
        sys.exit(compile(sys.argv[1], sys.argv[2:]))
    main(sys.argv[1])
