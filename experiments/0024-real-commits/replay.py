#!/usr/bin/env python3
"""Goes through real commits of public projects, and then through small edits that break something, and each time asks `chispa
test`. Then stock Rust confirms it, with every program built and linked as Cargo does. Was the first answer right?

  replay.py CHISPA WORK OUT [--projects NAME...] [--commits 20] [--edits 20] [--minutes 30] [--room 10] [--seed 1]
  replay.py table OUT

CHISPA is the program to try. WORK is a folder that is not there yet, outside of any project. Everything goes there: the
sources, what Cargo downloads and what Chispa keeps, and nobody deletes it at the end. OUT gets NAME.jsonl for each project,
with a line for each step. MINUTES are for each project: after them no other step begins, and neither does one with less
free disk than ROOM, in gigabytes. It needs Rust 1.100.1, and installs nothing.

An edit takes a line of the code by chance, not of the tests, and changes a comparison, a number or a word in it. With many
of them a test fails, some do not compile, and some change nothing that a test looks at. Each one goes back before the next.
Such a test may never end or ask for all the memory, so whatever does that is stopped.
"""
import argparse
import contextlib
import json
import os
import random
import re
import shutil
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

RUST = '1.100.1'
# Where each project is, its last commit here, what to ask, and where the code is that gets the edits.
PROJECTS = {
    'hexyl': ('sharkdp/hexyl', 'c4f91959efc0b67f6b944fb6e7212073ed091d3b', [], ['src']),
    'ripgrep': ('BurntSushi/ripgrep', '02baf1e5bf47526aa9b12a2ee241fdce152ca183', ['--workspace'], ['crates']),
    'bat': ('sharkdp/bat', 'ec108a9b5ce322f4c8a943f2e57eaac3a0cd4ef0', [], ['src']),
    'tokio': ('tokio-rs/tokio', '1aa0232aa3d476e65c2de473a59912fdce2a6b83', ['-p', 'tokio', '--features', 'full', '--lib'],
              ['tokio/src']),
    'chrono': ('chronotope/chrono', 'e7742ad343abc486d11655b2b8e1a6520e6e82ec', [], ['src']),
    'fd': ('sharkdp/fd', 'd5e53849ce96ee1dd8a9a8daa50942bc820d7811', [], ['src']),
    'just': ('casey/just', 'd3ddfb5f461a56d4ff12682e00365f039e536ca8', [], ['src']),
}
# What an edit changes, and into what. A closure and a list of traits have the same signs in another place.
SWAPS = [(re.compile(old), new) for old, new in (
    (' == ', ' != '), (' != ', ' == '), (r' < (?=[\w(])', ' >= '), (r' > (?=[\w(])', ' <= '), (' && ', ' || '),
    (r'(?<=[\w)\]]) \|\| (?=[\w(!])', ' && '), (r'(?<=[\w)\]]) \+ (?=[a-z0-9(])', ' - '), (r'(?<=[\w)\]]) - (?=[a-z0-9(])', ' + '),
    (r'\btrue\b', 'false'), (r'\bfalse\b', 'true'), (r'\.is_some\(\)', '.is_none()'), (r'\.is_none\(\)', '.is_some()'),
    (r'\.is_ok\(\)', '.is_err()'), (r'\.min\(', '.max('), (r'\.any\(', '.all('), (r'(?<![.\w])0\b(?!\.)', '1'), (r'(?<![.\w])1\b(?!\.)', '2'))]
NOT_CODE = {'tests', 'benches', 'examples', 'build.rs', 'test.rs', 'tests.rs'}
# How long an answer may take, in seconds, and how much memory a program of a project may have, in kilobytes.
PATIENCE, MEMORY = 10 * 60, 3 << 20
# What stock Rust says in the end, if it can say something.
STOCK = ('confirmed_pass', 'confirmed_fail', 'contradicted')


class Project:
    def __init__(self, name, options):
        self.name, self.options = name, options
        self.url, self.last, self.args, self.code = PROJECTS[name]
        self.source, self.out = options.work / name, options.out / f'{name}.jsonl'
        self.end = time.time() + 60 * options.minutes
        kept = ('PATH', 'HOME', 'USER', 'LANG', 'RUSTUP_HOME', 'CARGO_BUILD_JOBS', 'RUST_TEST_THREADS')
        own = {'CARGO_HOME': 'cargo', 'TMPDIR': 'tmp', 'CHISPA_HOME': 'home', 'CHISPA_CACHE_DIR': 'cache'}
        self.environment = {it: os.environ[it] for it in kept if it in os.environ} | {
            'RUSTUP_TOOLCHAIN': RUST, 'RUSTUP_AUTO_INSTALL': '0', 'CHISPA_UPDATE': 'off', 'CARGO_TERM_COLOR': 'never',
            'GIT_CONFIG_GLOBAL': os.devnull, 'GIT_CONFIG_SYSTEM': os.devnull,
            **{it: str(options.work / at) for it, at in own.items()}}

    def run(self, *words):
        """Something that has to go well. What it says."""
        done = subprocess.run(words, cwd=self.source, env=self.environment, capture_output=True, text=True, errors='replace')
        if done.returncode:
            sys.exit(f"{' '.join(words)} ends with {done.returncode}:\n{done.stderr[-3000:]}")
        return done.stdout

    def replay(self):
        self.source.mkdir()
        self.run('git', 'init', '-q')
        # Not all of them touch what Cargo reads, and only the main line counts.
        self.run('git', 'fetch', '-q', '--depth', str(8 * self.options.commits + 1), f'https://github.com/{self.url}', self.last)
        found = self.run('git', 'log', '--first-parent', '--format=%H %s', f'-{self.options.commits}', self.last,
                         '--', '*.rs', '*.toml', '*.lock')
        for line in reversed(found.splitlines()):
            commit, subject = line.split(' ', 1)
            if self.goes_on():
                self.run('git', 'checkout', '-q', '-f', commit)
                self.step('commit', f'{commit[:10]} {subject}')
        dice = random.Random(self.options.seed)
        for number in range(self.options.edits):
            if self.goes_on():
                file, title = self.edit(dice)
                self.step('edit', title)
                self.run('git', 'checkout', '-q', '--', file)

    def goes_on(self):
        return time.time() < self.end and shutil.disk_usage(self.source).free > self.options.room * 10**9

    def edit(self, dice):
        """Changes one line of the code. Gives the file, and what is another now."""
        files = self.run('git', 'ls-files', '-z', *self.code).split('\0')
        files = [it for it in files if it.endswith('.rs') and not NOT_CODE.intersection(it.split('/'))]
        while True:
            file = dice.choice(files)
            lines = (self.source / file).read_text().splitlines(keepends=True)
            tests = next((at for at, line in enumerate(lines) if line.startswith('#[cfg(test)]')), len(lines))
            is_code = lambda line: not line.lstrip().startswith(('//', '#', 'use '))
            places = [(at, swap) for at, line in enumerate(lines[:tests]) if is_code(line) for swap in SWAPS if swap[0].search(line)]
            if places:
                at, (old, new) = dice.choice(places)
                lines[at] = old.sub(new, lines[at], count=1)
                (self.source / file).write_text(''.join(lines))
                return file, f'{file}:{at + 1}: {lines[at].strip()}'

    def step(self, kind, title):
        begin = time.time()
        first = self.ask('test', '--json', *self.args)
        # Only on a Mac are programs linked in two parts, and then each one has a folder next to it.
        folders = list((self.source / 'target/chispa').rglob('*.link')) if sys.platform == 'darwin' else []
        in_two = sum(it.is_dir() and any(file.stat().st_mtime >= begin for file in it.iterdir()) for it in folders)
        last = self.ask('wait', '--json')
        row = {'kind': kind, 'title': title, 'linked in two parts': in_two, 'first': first, 'last': last,
               'is wrong': is_wrong(first, last)}
        with open(self.out, 'a') as file:
            file.write(json.dumps(row) + '\n')
        print(f"{time.strftime('%H:%M:%S')} {self.name} {kind} {title[:90]}\n    {short(first)} | {short(last)} |",
              f'{in_two} in two parts', '<== WRONG' if row['is wrong'] else '', flush=True)

    def ask(self, *words):
        """What Chispa says, and how long it takes."""
        begin = time.monotonic()
        process = subprocess.Popen([self.options.chispa, *words], cwd=self.source, env=self.environment, stdin=subprocess.DEVNULL,
                                   stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, start_new_session=True)
        try:
            said, _ = process.communicate(timeout=PATIENCE)
        except subprocess.TimeoutExpired:
            os.killpg(process.pid, signal.SIGKILL)
            process.wait()
            return {'code': None, 'verdict': f'nothing after {PATIENCE} s'}
        seconds = round(time.monotonic() - begin, 2)
        try:
            message = json.loads(said.strip().splitlines()[-1])
        except (ValueError, IndexError):
            return {'code': process.returncode, 'verdict': f'nothing that can be read: {said[-500:]!r}', 'seconds': seconds}
        tests, names = message.get('tests', {}), lambda them: sorted(f"{it['program']} {it['name']}" for it in them)
        return {'code': process.returncode, 'verdict': message.get('verdict', message.get('error')), 'seconds': seconds,
                'ran': tests.get('ran'), 'reused': tests.get('reused'), 'errors': len(message.get('errors', [])),
                **{it: names(tests.get(it, [])) for it in ('failed', 'unstable', 'failed_only_in_copy')},
                'why': message.get('why'), 'alarms': len(message.get('alarms', []))}


def is_compared(first, last):
    """One of our engines has answered, and stock Rust too."""
    return str(first['verdict']).startswith('provisional') and last['verdict'] in STOCK


def is_wrong(first, last):
    """Stock says something else than the first answer, or the same about other tests."""
    return is_compared(first, last) and (last['verdict'] == 'contradicted' or first['failed'] != last['failed']
                                         or (first['errors'] > 0) != (last['errors'] > 0))


def short(answer):
    ran, known, failed = answer.get('ran'), answer.get('reused'), len(answer.get('failed', []))
    return f"{answer['verdict']}, {ran} tests, {known} from before, {failed} fail, {answer.get('seconds')} s"


def watch(folder):
    """Ends each program from this folder that asks for too much memory, for as long as this script runs."""
    while True:
        said = subprocess.run(['ps', '-axo', 'pid=,rss=,command='], capture_output=True, text=True, errors='replace').stdout
        for pid, kilobytes, command in (line.split(None, 2) for line in said.splitlines() if len(line.split(None, 2)) == 3):
            if int(kilobytes) > MEMORY and command.startswith(f'{folder}/'):
                print(f'    this one asks for {int(kilobytes) >> 20} GB of memory, and ends: {command[:200]}', flush=True)
                with contextlib.suppress(ProcessLookupError):
                    os.kill(int(pid), signal.SIGKILL)
        time.sleep(.3)


def table(out):
    print('| Project | Steps | Of them, a test fails | Do not compile | Tests, in all of them | Known from before '
          '| Programs linked in two parts | Not compared | **Wrong first answers** |\n|---|' + 8 * '---:|')
    for file in sorted(out.glob('*.jsonl')):
        rows = [json.loads(line) for line in file.read_text().splitlines()]
        for kind, what in (('commit', 'commits'), ('edit', 'edits')):
            some = [row for row in rows if row['kind'] == kind]
            asked = sum(row['first'].get('ran') or 0 for row in some)
            known = sum(row['first'].get('reused') or 0 for row in some)
            compared = [row for row in some if is_compared(row['first'], row['last'])]
            cells = [len(some), sum(bool(row['last'].get('failed')) for row in some),
                     sum((row['last'].get('errors') or 0) > 0 for row in some),
                     f'{asked:,}', f'{100 * known / asked:.0f}%' if asked else '', sum(row['linked in two parts'] for row in some),
                     len(some) - len(compared), f"**{sum(row['is wrong'] for row in some)}**"]
            print(f"| {file.stem}, {what} | {' | '.join(map(str, cells))} |")


def main():
    if sys.argv[1:2] == ['table']:
        return table(Path(sys.argv[2]))
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ('chispa', 'work', 'out'):
        parser.add_argument(name, type=lambda it: Path(it).resolve())
    parser.add_argument('--projects', nargs='+', default=list(PROJECTS), choices=list(PROJECTS))
    for name, usual in (('commits', 20), ('edits', 20), ('minutes', 30), ('room', 10), ('seed', 1)):
        parser.add_argument(f'--{name}', type=int, default=usual)
    options = parser.parse_args()
    for it in ('cargo', 'tmp', 'home', 'cache'):
        (options.work / it).mkdir(parents=True)
    options.out.mkdir(parents=True, exist_ok=True)
    threading.Thread(target=watch, args=(options.work,), daemon=True).start()
    for name in options.projects:
        Project(name, options).replay()
    table(options.out)


main()
