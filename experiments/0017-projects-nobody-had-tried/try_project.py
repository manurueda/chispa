#!/usr/bin/env python3
"""Tries our cache and `chispa test` on a project that nobody of us has tried, and says what differs from stock.

  try_project.py NAME                                                   one of projects.json, as it was then
  try_project.py NAME --commit HEAD                                     as it is now
  try_project.py NAME --url URL --commit HASH --library FILE -- ARGS    any other one

ARGS are those of `cargo test`. LIBRARY is the lib.rs that gets an edit, best of a crate that many others use. The words
in `tests` go after `--`: they choose tests by name. `chispa` has to be in target/release of this repository.

There are four versions of the source: a commit, the one before it, that one with a new function in LIBRARY, and with
another number in that function. A first worktree fills the cache with the first version. A second one goes through all of
them three times, always in the same path:

  cache   with our cache
  stock   with plain Cargo, incrementally, as people do
  alone   with our cache when there is nothing in it, from nothing each time (not for the third version)

Every message of the compiler and every test have to be those of `stock`. Every file has to be that of `alone`: we ask
rustc to leave out where a worktree is, so our files are never those of plain Cargo. A file is not ours to explain if a
second `alone` does not repeat it, or if plain Cargo makes another one after an edit than from nothing. A third worktree
asks `chispa test` about the same versions, and its answers have to be those of the tests of `stock`.

It writes NAME.json, NAME.jsonl (one line for each compile of the cache) and what it says into --out. It ends with 1 if
something differs, and with 2 if plain Cargo cannot build the project or there is no room.
"""
import argparse
import hashlib
import json
import os
import re
import resource
import shutil
import subprocess
import sys
import time
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
CHISPA = HERE.parent.parent / 'target/release/chispa'
RUST = '1.100.1'
WAYS = ('cache', 'stock', 'alone')
FUNCTION = '''
/// A number, to know which source this was built from.
pub fn number_of_the_source() -> u32 {
    %d
}
'''
# What Cargo and our cache write for themselves, with times in it, and what rustc remembers: nobody else reads them.
NOT_COMPARED = {'incremental', 'fingerprint', '.fingerprint', '.cargo-lock', '.cargo-build-lock', 'invoked.timestamp', 'tmp', 'chispa', '.chispa-digests-3'}
RESULT = re.compile(r'^test (.+?) \.\.\. (ok|FAILED|ignored)', re.M)
WHERE = re.compile(r'^\s+(?:Running (.+?) \(.*/([^/]+?)-[0-9a-f]+\)|Doc-tests (.+))$')


class Trouble(Exception):
    """The project itself does not do what it should with plain Cargo, or there is no room: nothing about us."""


def say(*words):
    print(f'[{time.monotonic() - START:6.0f} s]', *words, flush=True)


def git(at, *words):
    who = ['-c', 'user.name=x', '-c', 'user.email=x@example.com', '-c', 'commit.gpgsign=false', '-c', 'core.hooksPath=/dev/null']
    return subprocess.run(['git', *who, *words], cwd=at, check=True, capture_output=True, text=True).stdout.strip()


class Project:
    def __init__(self, options):
        self.name, self.base, self.out = options.name, options.base.resolve() / options.name, options.out.resolve()
        known = json.loads((HERE / 'projects.json').read_text()).get(options.name, {})
        self.url, self.library = options.url or known['url'], options.library or known['library']
        self.commit = options.commit or known['commit']
        self.args, self.tests = options.args or known.get('args', []), known.get('tests', [])
        clean = {name: value for name, value in os.environ.items()
                 if name not in ('CI', 'CARGO_INCREMENTAL', 'RUSTC_WRAPPER', 'RUSTFLAGS', 'CARGO_TARGET_DIR')}
        # With less debug information the libraries of a large project fit on the disk.
        self.env = {**clean, 'RUSTUP_TOOLCHAIN': RUST, 'CARGO_NET_OFFLINE': 'true', 'CARGO_TERM_COLOR': 'never',
                    'CARGO_PROFILE_DEV_DEBUG': options.debug, 'CARGO_PROFILE_TEST_DEBUG': options.debug, **known.get('env', {})}
        self.ours = {**self.env, 'CHISPA_CACHE_DIR': str(self.base / 'cache'), 'CHISPA_HOME': str(self.base / 'home')}
        self.result = {'project': self.name, 'url': self.url, 'commit': self.commit, 'args': self.args,
                       'tests': self.tests, 'rust': RUST, 'steps': [], 'differences': [], 'trouble': []}
        self.versions, self.seen, self.stores = {}, {}, 0

    # The worktrees

    def fetch(self):
        self.base.mkdir(parents=True)
        # The tests of rust-analyzer install them in the middle, and what is compiled then has other paths in it.
        subprocess.run(['rustup', 'component', 'add', 'rust-src', '--toolchain', RUST], check=True)
        self.out.mkdir(parents=True, exist_ok=True)
        source = self.base / 'one'
        git(self.base, 'init', '-q', 'one')
        git(source, 'fetch', '-q', '--depth', '2', self.url, self.commit)
        git(source, 'checkout', '-q', '--detach', 'FETCH_HEAD')
        self.submodules(source)
        # HEAD is what the main branch of the project has now.
        self.commit = self.result['commit'] = git(source, 'rev-parse', 'HEAD')
        self.versions = {'same': self.commit, 'parent': git(source, 'rev-parse', 'HEAD~1')}
        git(source, 'checkout', '-q', '--detach', 'HEAD~1')
        library = source / self.library
        before = library.read_text()
        for version, number in (('new function', 1717), ('new number', 4242)):
            library.write_text(before + FUNCTION % number)
            git(source, 'commit', '-q', '--no-verify', '-am', version)
            self.versions[version] = git(source, 'rev-parse', 'HEAD')
        online = {**self.env, 'CARGO_NET_OFFLINE': 'false'}
        for version in ('parent', 'same'):
            self.go(source, version)
            subprocess.run(['cargo', 'fetch', *self.manifest()], cwd=source, env=online, check=True)
        for other in ('two', 'three'):
            git(source, 'worktree', 'add', '-q', '--detach', f'../{other}', self.commit)
            self.submodules(self.base / other)
            # A project that does not commit its Cargo.lock ignores it. All have to use the same one.
            if (source / 'Cargo.lock').exists() and not (self.base / other / 'Cargo.lock').exists():
                shutil.copy2(source / 'Cargo.lock', self.base / other / 'Cargo.lock')
        self.result['versions'] = self.versions

    def submodules(self, at):
        if (at / '.gitmodules').exists():
            git(at, 'submodule', '--quiet', 'update', '--init', '--depth', '1')

    def manifest(self):
        return self.args[self.args.index('--manifest-path'):][:2] if '--manifest-path' in self.args else []

    def go(self, at, version):
        """The source as it is in a version, without what the tests have left. What Git ignores stays."""
        git(at, 'checkout', '-q', '--force', '--detach', self.versions[version])
        git(at, 'clean', '-fdq', '-e', 'target')
        self.submodules(at)

    def swap(self, way, there):
        """Puts the target directory of one of the three in its place, or away."""
        kept, target = self.base / f'target-of-{way}', self.base / 'two/target'
        if there and kept.exists():
            kept.rename(target)
        elif not there and target.exists():
            target.rename(kept)

    # Building and testing

    def run(self, what, command, at, env, minutes=60):
        free = shutil.disk_usage(self.base).free >> 30
        if free < 6:
            raise Trouble(f'only {free} GB are left before {what}')
        log = self.out / f'{self.name}-{what}.txt'.replace(' ', '-')
        before, start = resource.getrusage(resource.RUSAGE_CHILDREN), time.monotonic()
        with log.open('w') as file:
            stdout = subprocess.PIPE if '--json' in command else file
            process = subprocess.Popen(command, cwd=at, env=env, stdin=subprocess.DEVNULL, stdout=stdout, stderr=file, text=True)
            try:
                printed, _ = process.communicate(timeout=60 * minutes)
                code = process.returncode
            except subprocess.TimeoutExpired:
                process.terminate()
                printed, code = process.communicate()[0], 'too long'
        after = resource.getrusage(resource.RUSAGE_CHILDREN)
        step = {'what': what, 'code': code, 'seconds': round(time.monotonic() - start, 1),
                'cpu': round(after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime, 1), 'free_gb': free}
        self.result['steps'].append(step)
        say(f"{what}: {code}, {step['seconds']} s, {step['cpu']} s of processor, {free} GB were free")
        return code, printed if printed is not None else log.read_text(errors='replace')

    def build(self, way, version, at='two'):
        """Builds all the tests. Gives what the compiler said."""
        command = ['cargo', 'test', '--no-run', '--message-format=json', *self.args]
        code, text = self.run(f'build {way} {version} {at}', command, self.base / at, self.env_of(way))
        if code != 0 and way == 'stock':
            raise Trouble(f'plain Cargo does not build {version}: {text[-1500:]}')
        if code != 0:
            self.wrong('build', version, f'{way} does not build, and nobody has tried plain Cargo yet: {text[-3000:]}')
        return messages(text)

    def env_of(self, way):
        if way == 'stock':
            return self.env
        env = {**self.ours, 'RUSTC_WRAPPER': str(CHISPA)}
        if way == 'alone':
            self.stores += 1
            shutil.rmtree(self.base / f'nothing-{self.stores - 1}', ignore_errors=True)
            env |= {'CHISPA_CACHE_DIR': str(self.base / f'nothing-{self.stores}/cache'), 'CHISPA_HOME': str(self.base / f'nothing-{self.stores}/home')}
        return env

    def test(self, way, version, again=''):
        command = ['cargo', 'test', '--no-fail-fast', *self.args, *(['--', *self.tests] if self.tests else [])]
        code, text = self.run(f'test {way} {version}{again}', command, self.base / 'two', self.env_of(way), 90)
        # Tests may write in the source.
        self.go(self.base / 'two', version)
        return code, results(text), totals(text)

    def wrong(self, kind, version, what):
        self.result['differences'].append({'kind': kind, 'version': version, 'what': what})
        say('DIFFERENT:', kind, version, str(what)[:1500])

    # The three ways

    def go_through(self, version):
        two = self.base / 'two'
        self.go(two, version)
        looked, said, ran = {}, {}, {}
        for way in WAYS:
            if way == 'alone' and version == 'new function':
                return
            self.swap(way, True)
            row = self.rows()
            said[way] = self.build(way, version)
            if way == 'cache':
                self.count(version, row)
            looked[way] = files(two / 'target')
            if way != 'alone':
                if version != 'new function':
                    ran[way] = self.test(way, version)
                self.swap(way, False)
        self.compare_messages(version, said)
        self.compare_files(version, looked)
        shutil.rmtree(two / 'target')
        self.seen[version] = ran['stock']
        self.compare_tests(version, ran)

    def compare_messages(self, version, said):
        for text in sorted(said['cache'] | said['stock']):
            counts = {way: said[way][text] for way in said}
            if (counts['cache'] > 0) != (counts['stock'] > 0):
                self.wrong('message', version, {'text': text[:600], 'times': counts})

    def compare_files(self, version, looked):
        cache, stock, alone = (looked[way] for way in WAYS)
        # What an earlier version left in a target directory is not of this one.
        rest = other = [name for name in alone if cache.get(name) != alone[name]]
        if rest:
            again = self.build_again('alone', version)
            rest = [name for name in rest if again.get(name) == alone[name]]
        if rest:
            again = self.build_again('stock', version) if version != 'same' else self.there_and_back()
            rest = [name for name in rest if again.get(name) == stock.get(name)]
        told = {'version': version, 'files': len(alone), 'the same': len(alone) - len(other),
                'not repeated without us either': len(other) - len(rest), 'only ours': len(rest)}
        self.result.setdefault('files', []).append({**told, 'not repeated': sorted(set(other) - set(rest))})
        say('files:', told)
        # Only the first version has nothing older in its target directory.
        # The names with a number for each time, like those of autocfg, are there with another one.
        known = {re.sub('[0-9a-f]{16}', '', Path(name).name) for name in set(alone) - set(cache)}
        more = [name for name in sorted(set(cache) - set(alone))
                if version == 'same' and re.sub('[0-9a-f]{16}', '', Path(name).name) not in known]
        if more:
            self.wrong('file', version, {'kind': 'only there with the cache', 'how many': len(more), 'names': more[:60]})
        kinds = defaultdict(list)
        for name in rest:
            kinds[kind_of(name)].append(name)
        for kind, names in sorted(kinds.items()):
            shown = [self.describe(version, name) for name in sorted(names)[:12]]
            self.wrong('file', version, {'kind': kind, 'how many': len(names), 'names': sorted(names)[:60], 'some': shown})

    def build_again(self, way, version):
        """One more build from nothing in the same path. What was there comes back afterwards."""
        self.swap('first', False)
        self.build(way, f'{version} again')
        again = files(self.base / 'two/target')
        shutil.rmtree(self.base / 'two/target')
        self.swap('first', True)
        return again

    def there_and_back(self):
        """What plain Cargo makes of the first version after an edit in LIBRARY and back. For rustc a session from another
        worktree is an edit too, because the libraries of the macros are not the same files there."""
        self.swap('first', False)
        self.swap('stock', True)
        for version in ('new number', 'same'):
            self.go(self.base / 'two', version)
            self.build('stock', f'{version} on the way back')
        back = files(self.base / 'two/target')
        self.swap('stock', False)
        self.swap('first', True)
        return back

    def describe(self, version, name):
        ours, theirs = self.base / 'target-of-cache' / name, self.base / 'two/target' / name
        if not ours.exists():
            return {'name': name, 'ours': 'is not there'}
        one, other = ours.read_bytes(), theirs.read_bytes()
        at = next((n for n, (x, y) in enumerate(zip(one, other)) if x != y), min(len(one), len(other)))
        folder = self.out / 'files' / self.name
        if max(len(one), len(other)) < 3 << 20 and len(list(folder.glob('*'))) < 24:
            folder.mkdir(parents=True, exist_ok=True)
            for who, content in (('ours', one), ('alone', other)):
                (folder / f"{version}-{Path(name).name}-{who}".replace(' ', '-')).write_bytes(content)
        part = lambda content: content[max(0, at - 60):at + 60].decode('latin-1').encode('unicode_escape').decode()
        return {'name': name, 'sizes': [len(one), len(other)], 'at': at, 'ours': part(one), 'alone': part(other)}

    def compare_tests(self, version, ran):
        (code, ours, count), (stock_code, stock, stock_count) = ran['cache'], ran['stock']
        self.result.setdefault('tests_of', []).append(
            {'version': version, 'stock': dict(Counter(stock.values())), 'cache': dict(Counter(ours.values())),
             'passed, failed, ignored': [stock_count, count], 'codes': [stock_code, code]})
        other = [name for name in {**ours, **stock} if ours.get(name) != stock.get(name)]
        # What the tests write can cut a line of the harness in two. Its totals say whether a test was there.
        cut = all(len(found) + len(set(other) - set(found)) <= sum(counted) for found, counted in ((ours, count), (stock, stock_count)))
        if cut and count == stock_count and code == stock_code and not any(name in ours and name in stock for name in other):
            self.result.setdefault('cut in two', []).extend(map(str, other))
            return
        if count != stock_count and not other:
            self.wrong('test', version, {'passed, failed, ignored': {'stock': stock_count, 'cache': count}})
        # Whatever changes its mind by itself says nothing.
        again = {}
        for way in ('cache', 'stock'):
            self.swap(way, True)
            _, again[way], _ = self.test(way, version, ' again')
            self.swap(way, False)
        for name in other:
            answers = {'stock': [stock.get(name), again['stock'].get(name)], 'cache': [ours.get(name), again['cache'].get(name)]}
            if any(len(set(both)) > 1 for both in answers.values()):
                self.result.setdefault('unstable', []).append({'version': version, 'test': name, **answers})
            else:
                self.wrong('test', version, {'test': name, **answers})
        if not other and code != stock_code:
            self.wrong('exit code', version, {'stock': stock_code, 'cache': code})

    # `chispa test`

    def ask(self, version):
        three = self.base / 'three'
        self.go(three, version)
        tests = ['--', *self.tests] if self.tests else []
        command = [str(CHISPA), 'test', '--json', '--no-fail-fast', *self.args, *tests]
        code, first = self.run(f'chispa test {version}', command, three, self.ours, 120)
        _, last = self.run(f'chispa wait {version}', [str(CHISPA), 'wait', '--json'], three, self.ours, 120)
        self.go(three, version)
        stock_code, stock, (passed, broken, _) = self.seen[version]
        failed = sorted(name for (_, name), result in stock.items() if result == 'FAILED')
        ran = passed + broken
        for who, text in (('answer', first), ('confirmed', last)):
            try:
                message = json.loads(text.strip().splitlines()[-1])
            except (ValueError, IndexError):
                self.wrong('chispa test', version, f'{who}: it says nothing that can be read: {text[-800:]!r}')
                continue
            tests = message.get('tests', {})
            told = {'version': version, 'who': who, 'verdict': message.get('verdict'), 'why': message.get('why'), 'ran': tests.get('ran'),
                    'reused': tests.get('reused'), 'failed': len(tests.get('failed', [])), 'unstable': len(tests.get('unstable', [])),
                    'only_in_copy': len(tests.get('failed_only_in_copy', [])), 'errors': len(message.get('errors', [])),
                    'cargo ran': ran, 'cargo failed': len(failed), 'alarms': len(message.get('alarms', []))}
            self.result.setdefault('chispa', []).append(told)
            say(told)
            (self.out / f'{self.name}-{who}-{version}.json'.replace(' ', '-')).write_text(json.dumps(message, indent=1))
            names = sorted(it['name'] for it in tests.get('failed', []))
            if names != failed or (ran and tests.get('ran') != ran):
                self.wrong('chispa test', version, {'who': who, 'verdict': message.get('verdict'), 'ran': [ran, tests.get('ran')],
                           'fail only with Cargo': sorted(set(failed) - set(names))[:40],
                           'fail only with us': sorted(set(names) - set(failed))[:40]})
        if code != stock_code:
            self.wrong('chispa test', version, {'exit code of Cargo': stock_code, 'ours': code})

    # What was shared

    def rows(self):
        journal = self.base / 'cache/journal'
        lines = journal.read_text(errors='replace').splitlines() if journal.exists() else []
        return len(lines)

    def count(self, version, first):
        """Adds up what the cache wrote about one build: what it did and why, by processor time."""
        lines = (self.base / 'cache/journal').read_text(errors='replace').splitlines()[first:]
        rows = [json.loads(line) for line in lines if line.startswith('{')]
        with (self.out / f'{self.name}.jsonl').open('a') as file:
            for row in rows:
                file.write(json.dumps({'version': version, **row}) + '\n')
        sums = defaultdict(lambda: [0, 0])
        for row in rows:
            key = (row['outcome'], general(row.get('why')), general(row.get('unshared')))
            sums[key][0] += 1
            sums[key][1] += row['cost']
        table = [{'outcome': outcome, 'why': why, 'unshared': unshared, 'times': times, 'cpu': round(cost / 1000, 1)}
                 for (outcome, why, unshared), (times, cost) in sorted(sums.items(), key=lambda it: -it[1][1])]
        self.result.setdefault('shared', {})[version] = table
        for row in table[:14]:
            say('   ', row)

    def everything(self):
        self.fetch()
        say('versions:', self.versions)
        row = self.rows()
        self.build('cache', 'first', 'one')
        self.count('first worktree', row)
        shutil.rmtree(self.base / 'one/target')
        for version in self.versions:
            self.go_through(version)
        for way in WAYS:
            shutil.rmtree(self.base / f'target-of-{way}', ignore_errors=True)
        for version in self.seen:
            self.ask(version)


# Reading


def messages(text):
    """What the compiler said, and how many times. The numbers of the files with long types are others each time."""
    said = Counter()
    for line in text.splitlines():
        if line.startswith('{"reason":"compiler-message"'):
            message = json.loads(line)
            rendered = message['message'].get('rendered') or ''
            lines = [it for it in rendered.splitlines() if not it.endswith(' on by default')]
            said[message['target']['name'] + ': ' + re.sub(r'long-type-\d+', 'long-type', '\n'.join(lines))] += 1
    return said


def results(text):
    """How each test went, by its program and its name."""
    found, where = {}, 'nowhere'
    # A test of jj shows the cursor again, in front of what the harness writes next.
    for line in re.sub(r'\x1b\[[0-9;?]*[A-Za-z]', '', text).splitlines():
        if place := WHERE.match(line):
            where = place[3] and f'doc {place[3]}' or f'{place[1]} {place[2]}'
        elif result := RESULT.match(line):
            name, number = result[1], 2
            while (where, name) in found:
                name, number = f'{result[1]} ({number})', number + 1
            found[where, name] = result[2]
    return found


def totals(text):
    """How many tests have passed, failed and been ignored, by what each program says at its end."""
    said = re.findall(r'test result: .*?(\d+) passed; (\d+) failed; (\d+) ignored', text)
    return [sum(int(one[at]) for one in said) for at in range(3)]


def files(target):
    """The hash of each file that a build has left."""
    names = []
    for folder, folders, those in os.walk(target):
        folders[:] = [it for it in folders if it not in NOT_COMPARED]
        # Nobody reads what a build script writes to stderr, and several processes of OpenSSL's write there at once.
        those = [it for it in those if it not in NOT_COMPARED and not (it == 'stderr' and Path(folder).name == 'run')]
        names += [Path(folder, it) for it in those if not Path(folder, it).is_symlink()]

    def digest(path):
        if path.suffix == '.rlib':
            return digest_of_library(path.read_bytes())
        if path.name == 'stdout' and path.parent.name == 'run':
            # Of what a build script says Cargo reads these lines. The others can be of several processes of make at once.
            said = [line for line in path.read_bytes().splitlines() if line.startswith(b'cargo:')]
            return hashlib.blake2b(b'\n'.join(said)).hexdigest()
        with path.open('rb') as file:
            return hashlib.file_digest(file, 'blake2b').hexdigest()

    with ThreadPoolExecutor(4) as pool:
        return {str(path.relative_to(target)): it for path, it in zip(names, pool.map(digest, names))}


def digest_of_library(content):
    """The hash of what is in an archive. After a session rustc gives each object a name with a random word in it."""
    members, names, at = [], b'', 8
    while at + 60 <= len(content):
        name, size = content[at:at + 16].rstrip(), int(content[at + 48:at + 58])
        inside = content[at + 60:at + 60 + size]
        at += 60 + size + size % 2
        if name == b'//':
            names = inside
        elif name != b'/':
            if name[1:].isdigit():
                name = names[int(name[1:]):].split(b'/\n', 1)[0]
            # It only has the names of the objects.
            if name == b'lib.rmeta-link/':
                continue
            members.append((re.sub(rb'\.[0-9a-z]+\.rcgu\.o', b'.rcgu.o', name), hashlib.blake2b(inside).digest()))
    return hashlib.blake2b(repr(sorted(members)).encode()).hexdigest()


def kind_of(name):
    path = Path(name)
    if path.suffix in ('.rlib', '.rmeta', '.so', '.d', '.a', '.o', '.rs'):
        return path.suffix
    return 'build script' if path.name.startswith(('build-script', 'build_script')) else 'program' if not path.suffix else 'other'


def general(why):
    """A reason without the names in it, to add up those that are the same."""
    if not why:
        return why
    return re.sub(r'\b[0-9a-f]{16}\b', '<hash>', re.sub(r'[^\s`]*/[^\s`,]*', '<path>', why))


def options():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('name')
    for name in ('url', 'commit', 'library'):
        parser.add_argument(f'--{name}')
    parser.add_argument('--base', type=Path, default=Path.home() / 'tried', help='an empty place outside of any repository')
    parser.add_argument('--out', type=Path, default=Path('out'))
    parser.add_argument('--debug', default='line-tables-only', help='the debug information of the profile')
    parser.add_argument('args', nargs='*', help='for cargo test')
    return parser.parse_args()


def main():
    project = Project(options())
    status = 0
    try:
        project.everything()
    except (Trouble, subprocess.CalledProcessError) as trouble:
        said = getattr(trouble, 'stderr', None) or ''
        project.result['trouble'].append(f'{trouble} {said}')
        say('TROUBLE:', trouble, said)
        status = 2
    project.out.mkdir(parents=True, exist_ok=True)
    (project.out / f'{project.name}.json').write_text(json.dumps(project.result, indent=1))
    say(f"{project.name}: {len(project.result['differences'])} differences, {len(project.result['trouble'])} times something else")
    return 1 if project.result['differences'] else status


START = time.monotonic()
if __name__ == '__main__':
    sys.exit(main())
