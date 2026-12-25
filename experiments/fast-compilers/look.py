#!/usr/bin/env python3
"""look.py crates|edits|room|words|refused [ENGINE...]: what the fast compilers of others do, next to stock Rust.

It asks those that are installed, so another version is another run: `sh scripts/engine.sh ohm newest` installs one.
Without names it asks all that it finds: ohm, cranelift and forge. The README next to it says what each part looks
at, and what that does not say. Standard library only, for Linux.

  crates  twenty popular crates, at a commit each: do they build, do their tests say the same, are three wrong programs
          refused, what is compiled again when nothing has changed, and what `chispa` answers with that engine
  edits   the edits of workloads/, with chispa-bench: how long until there is an answer, and until stock confirms it
  room    memory and disk from nothing and after an edit, with one worktree and with four at once
  words   a small project: how each one ends and what it prints when all is well and when something is not
  refused the programs that rustc's own tests expect to be refused, some thousands: which of them each engine accepts

  --out DIRECTORY     where the answers go, `results` next to this file if it is not there
  --work DIRECTORY    where to build. It needs some 20 GB
  --only NAMES        only these crates or workloads, such as `itoa,tokio`
  --blocks NUMBER     how many times each edit, with `edits`
  --names E1,E4       only these edits
  --direct            with `edits`: each engine by itself too, without `chispa`

What differs goes in the files, and here only what is being done: what an engine gets wrong and how long it takes is for
its authors first, and anybody can read the log of a public project."""
import argparse
import json
import os
import re
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPOSITORY = HERE.parent.parent
HOME = Path.home()
# Cargo compiles nothing incrementally where the first one is, and nobody has it at home. The others would change what
# every engine does.
NOT_AT_HOME = ('CI', 'TF_BUILD', 'CARGO_INCREMENTAL', 'CARGO_BUILD_INCREMENTAL', 'RUSTFLAGS', 'RUSTC_WRAPPER')
# What docs/tuned-stock.md says for the crates of a project. Not `split-debuginfo` too: on Linux our cache shares no build then.
TUNED = {'CARGO_PROFILE_DEV_DEBUG': 'line-tables-only'}
# Programs that no Rust accepts. What follows is put after the last line of the library of the crate.
WRONG = {
    'a type': 'const _: u8 = "none";',
    'a move': 'pub struct Look; pub fn look_moved(it: Look) -> (Look, Look) { (it, it) }',
    'a number': 'pub const LOOK_NUMBER: u8 = 256;',
}


def nightly():
    """The newest nightly that has Cranelift, which is the one that our adapter takes."""
    found = [it.name for it in (HOME / '.rustup/toolchains').glob('nightly*')
             if 'rustc-codegen-cranelift' in (it / 'lib/rustlib/components').read_text()]
    return max(found, default=None)


def engines():
    """Those that are here: how each is asked by itself, and the same without what it adds, to know if that is why."""
    apart = {'RUSTUP_TOOLCHAIN': nightly() or '', 'CARGO_UNSTABLE_PANIC_ABORT_TESTS': 'true', 'CARGO_PROFILE_DEV_PANIC': 'abort'}
    cranelift = {**apart, 'CARGO_UNSTABLE_CODEGEN_BACKEND': 'true', 'CARGO_PROFILE_DEV_CODEGEN_BACKEND': 'cranelift'}
    ohm = {'RUSTUP_TOOLCHAIN': 'ohm'}
    found = {
        'stock': {'cargo': ['cargo'], 'env': {}},
        'ohm': {'cargo': ['cargo'], 'env': ohm, 'plain': (['cargo', '-Zohm-defaults=no'], ohm)},
        'cranelift': {'cargo': ['cargo'], 'env': cranelift, 'plain': (['cargo'], apart)},
        'forge': {'cargo': [str(HOME / '.forge/bin/forge')], 'env': {}},
    }
    here = {'stock': True, 'ohm': (HOME / '.rustup/toolchains/ohm').exists(), 'cranelift': nightly() is not None,
            'forge': (HOME / '.forge/bin/forge').exists()}
    return {name: it for name, it in found.items() if here[name]}


def action(engine):
    """What our adapter asks it."""
    return 'check' if engine == 'forge' else 'test'


def run(command, at, env=None, limit=1800):
    """How it ends, how long it takes, and all that it says, in the order in which it says it."""
    start = time.monotonic()
    child = subprocess.Popen([str(it) for it in command], cwd=at, env={**os.environ, **(env or {})}, text=True, errors='replace',
                             stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True)
    try:
        said, code = child.communicate(timeout=limit)[0], None
    except subprocess.TimeoutExpired:
        os.killpg(child.pid, signal.SIGKILL)
        said, code = child.communicate()[0], 'too long'
    return {'exit': code or child.returncode, 'seconds': round(time.monotonic() - start, 3), 'said': said}


def copy(source, at):
    """A project with its submodules, which `git clone` would leave out, and without what somebody has built."""
    shutil.copytree(source, at, symlinks=True, ignore=shutil.ignore_patterns('target'))


def note(options, text):
    """Writes down what somebody has to read, and that nobody else has seen yet."""
    with (options.out / 'found.txt').open('a') as file:
        file.write(text + '\n')


def must(*command, **options):
    """Runs something that has to go well."""
    return subprocess.run([str(it) for it in command], check=True, text=True, capture_output=True, **options).stdout.strip()


# Reading what they say

RUNNING = re.compile(r'^\s+Running (?:unittests )?(\S+) \(|^\s+Doc-tests (\S+)|^running /.*/([^/\s]+)$')
TEST = re.compile(r'^test (.+?)(?: - should panic)? \.\.\. (ok|FAILED|ignored)')


def tests(said):
    """Each test with its program, and how it went. A test of the documentation has the number of its line in its name, and
    one Rust counts from another line than the next, so here it has the place that it takes among those of its item. What
    `trybuild` prints about its files looks like more tests, and is not."""
    program, found, lines = '', {}, {}
    for line in said.splitlines():
        if start := RUNNING.match(line):
            program = next(it for it in start.groups() if it)
        elif test := TEST.match(line):
            if documented := re.fullmatch(r'(.+) \(line (\d+)\)(.*)', test[1]):
                lines.setdefault((program, documented[1] + documented[3]), []).append((int(documented[2]), test[2]))
            elif not test[1].endswith('.rs'):
                found[f'{program} {test[1]}'] = test[2]
    for (program, item), seen in lines.items():
        found |= {f'{program} {item} ({number})': how for number, (_, how) in enumerate(sorted(seen), 1)}
    return found


def errors(said):
    """The errors of a compiler, without what Cargo says after them."""
    found = re.findall(r'^error(\[E\d+\])?: (.+)$', said, re.M)
    after = ('could not compile', 'test failed', 'aborting due to', 'doctest failed', 'target failed', 'build failed')
    return [f'{code}{" " if code else ""}{text}'[:200] for code, text in found if not re.search('|'.join(after), text)]


def built(said):
    """Whether there was something to run."""
    return 'could not compile' not in said and 'failed to run custom build command' not in said and bool(tests(said))


# The twenty crates

def bring(name, crate, work):
    """The source with a Cargo.lock, the same for everybody, and all that it depends on."""
    at = work / 'sources' / name
    if not at.exists():
        at.mkdir(parents=True)
        must('git', 'init', '-q', at)
        must('git', '-C', at, 'fetch', '-q', '--depth', '1', crate['url'], crate['commit'])
        must('git', '-C', at, 'checkout', '-q', 'FETCH_HEAD')
        if not (at / 'Cargo.lock').exists():
            must('cargo', 'generate-lockfile', cwd=at)
        must('cargo', 'fetch', '--locked', cwd=at)
    return at


def library(name, at):
    """The first file of the library of the crate."""
    packages = json.loads(must('cargo', 'metadata', '--no-deps', '--format-version', '1', cwd=at))['packages']
    package = next(it for it in packages if it['name'] == name)
    return Path(next(it['src_path'] for it in package['targets'] if 'lib' in it['kind'])).relative_to(at.resolve())


class Crate:
    """One crate and what everybody says about it."""

    def __init__(self, name, crate, options):
        self.name, self.args, self.options = name, crate['args'], options
        self.source = bring(name, crate, options.work)
        self.library = library(name, self.source)
        self.package = self.library.parent.parent
        self.report = {'crate': name, 'tag': crate['tag'], 'commit': crate['commit'], 'engines': {}}

    def copy(self, engine):
        """A copy for each engine, in a directory with the same name: some tests look at where they are."""
        at = self.options.work / 'copies' / engine / self.name
        shutil.rmtree(at, ignore_errors=True)
        copy(self.source, at)
        return at

    def keep(self, engine, what, answer):
        """All that was said goes in a file, and what counts in the report."""
        to = self.options.out / 'said' / self.name
        to.mkdir(parents=True, exist_ok=True)
        (to / f'{engine}-{what}.txt').write_text(answer['said'])
        return answer

    def ask(self, engine, it, what, *words, plain=False, at=None):
        program, env = it['plain'] if plain else (it['cargo'], it['env'])
        return self.keep(engine, what, run([*program, *words], at, env))

    def stock(self, it):
        """The reference. Twice, so that a test that sometimes fails is not taken for a difference."""
        at = self.copy('stock')
        rounds = [self.ask('stock', it, f'test-{number}', 'test', '--no-fail-fast', *self.args, at=at) for number in (1, 2)]
        seen = [tests(each['said']) for each in rounds]
        self.sure = {test: how for test, how in seen[0].items() if seen[1].get(test) == how}
        self.report['stock'] = {
            'builds': built(rounds[0]['said']), 'exits': [each['exit'] for each in rounds], 'seconds': [each['seconds'] for each in rounds],
            'tests': Counter(self.sure.values()), 'unstable': sorted(set(seen[0]) ^ set(self.sure)),
            'failing': [test for test, how in self.sure.items() if how == 'FAILED'][:50], 'errors': errors(rounds[0]['said'])[:5],
            'again': self.again('stock', it, at), 'wrong': self.wrong('stock', it, at)}
        shutil.rmtree(at)

    def again(self, engine, it, at):
        """What is compiled once more although nothing has changed."""
        answer = self.ask(engine, it, 'again', 'test', '--no-run', '--message-format=json', *self.args, at=at)
        made = [json.loads(line) for line in answer['said'].splitlines() if line.startswith('{"reason":"compiler-artifact"')]
        return [f"{one['target']['name']} of {one['package_id'].rsplit('/', 1)[-1]}" for one in made if not one['fresh']]

    def wrong(self, engine, it, at):
        """Whether it refuses what is wrong, and where it says that it is."""
        source, found = at / self.library, {}
        before = source.read_text()
        number = before.count('\n') + 2
        for what, line in WRONG.items():
            source.write_text(f'{before}\n{line}\n')
            answer = self.check(engine, it, f'wrong-{what.replace(" ", "-")}', at)
            said = answer['said']
            found[what] = {'exit': answer['exit'], 'refused': answer['exit'] != 0, 'errors': errors(said)[:3],
                           'in its place': f'src/{self.library.name}:{number}' in said}
        source.write_text(before)
        # Cargo compares the dates of files, and this one is what it was.
        os.utime(source)
        return found

    def check(self, engine, it, what, at):
        flags = ['--no-host-macros'] if engine == 'forge' else []
        env = {**it['env'], 'FORGE_CARGO': 'cargo', 'FORGE_RUSTC': 'rustc'} if engine == 'forge' else it['env']
        return self.keep(engine, what, run([*it['cargo'], 'check', *flags, *self.args], at, env))

    def engine(self, engine, it):
        """What an engine says by itself, and what differs from stock."""
        at = self.copy(engine)
        answer = self.ask(engine, it, 'test-1', 'test', '--no-fail-fast', *self.args, at=at)
        seen = tests(answer['said'])
        report = {'exit': answer['exit'], 'seconds': answer['seconds'], 'builds': built(answer['said']), 'tests': Counter(seen.values()),
                   'errors': errors(answer['said'])[:8]}
        report['differs'] = self.differences(engine, it, seen, report, at)
        report['again'] = self.again(engine, it, at)
        report['wrong'] = self.wrong(engine, it, at)
        shutil.rmtree(at)
        self.report['engines'][engine] = report

    def differences(self, engine, it, seen, report, at):
        """The tests that go one way with stock, twice, and another way here. Whoever differs is asked once more, and
        without what the engine adds if it can do without: then it is known whether that is why."""
        if not report['builds']:
            return {}
        differ = {test: [how, seen.get(test, 'not run')] for test, how in self.sure.items() if seen.get(test, 'not run') != how}
        if not differ:
            return {}
        rounds = {'once more': self.ask(engine, it, 'test-2', 'test', '--no-fail-fast', *self.args, at=at)}
        if 'plain' in it:
            plain = self.copy(f'{engine}-plain')
            rounds['without what it adds'] = self.ask(engine, it, 'test-plain', 'test', '--no-fail-fast', *self.args, plain=True, at=plain)
            shutil.rmtree(plain)
        for what, answer in rounds.items():
            found = tests(answer['said'])
            for test in differ:
                differ[test].append(f"{what}: {found.get(test, 'not run')}")
        return dict(list(differ.items())[:300])

    def through_us(self, engine):
        """What `chispa` says with this engine, and what stock says after it. Each one has its own home, or it would hear
        what stock said about the one before."""
        at = self.copy(f'chispa-{engine}')
        env = {'CHISPA_HOME': str(self.options.work / f'home-{engine}'), 'CHISPA_UPDATE': 'off'}
        found = {}
        for what, line in {'as it is': '', 'a type': WRONG['a type']}.items():
            with (at / self.library).open('a') as file:
                file.write(f'\n{line}\n' if line else '')
            for step, words in (('first', [action(engine), *self.args, '--engine', engine]), ('then', ['wait'])):
                answer = self.keep(f'chispa-{engine}', f'{what} {step}'.replace(' ', '-'), run(['chispa', *words, '--json'], at, env))
                line_ = next((one for one in answer['said'].splitlines() if one.startswith('{') and '"verdict"' in one), '{}')
                verdict = json.loads(line_)
                asked = re.search(r'Asking stock Rust.*', answer['said'])
                found[f'{what}, {step}'] = {'exit': answer['exit'], 'seconds': answer['seconds'], 'verdict': verdict.get('verdict'),
                                            'engine': (verdict.get('engine') or {}).get('name'),
                                            'why': verdict.get('why') or (asked and asked[0][:400])}
        shutil.rmtree(at)
        self.report['engines'].setdefault(engine, {})['through chispa'] = found


def kinds(engine, report, stock):
    """What differs, in the four kinds of WP-011."""
    found = []
    if stock['builds'] and not report['builds']:
        coded = any(it.startswith('[E') for it in report['errors'])
        found.append(('too strict' if coded else 'not supported', f"it does not build: {report['errors'][:2]}"))
    if report['builds'] and not stock['builds']:
        found.append(('too permissive', 'it builds, and with stock it does not'))
    for what, one in report['wrong'].items():
        if stock['wrong'][what]['refused'] and not one['refused']:
            found.append(('too permissive', f'it accepts {what} that is wrong'))
    groups = Counter()
    for test, (ours, theirs, *more) in report['differs'].items():
        groups[f"{ours} with stock, {theirs} here" + ''.join(f', {it}' for it in more)] += 1
    found += [('other behaviour', f'{count} tests: {what}') for what, count in groups.items()]
    return found


def crates(options, here):
    chosen = json.loads((HERE / 'crates.json').read_text())
    for name, crate in chosen.items():
        if options.only and name not in options.only:
            continue
        print(f'== {name} {crate["tag"]}', flush=True)
        try:
            it = Crate(name, crate, options)
            it.stock(here['stock'])
            stock = it.report['stock']
            note(options, f"== {name} {crate['tag']}\n   stock: builds {stock['builds']}, {dict(stock['tests'])}, again {stock['again']}, "
                          f"unstable {stock['unstable'][:3]}, fails {stock['failing'][:3]}, {stock['errors'][:2]}")
            for engine in options.engines:
                it.engine(engine, here[engine])
                it.through_us(engine)
                report = it.report['engines'][engine]
                report['kinds'] = kinds(engine, report, stock)
                lines = [f"{engine}: builds {report['builds']}, {dict(report['tests'])}, again {report.get('again', 'not known')}"]
                lines += [f'   {kind}: {what}' for kind, what in report['kinds']]
                lines += [f"   chispa, {what}: {one['verdict']} of {one['engine']} {one['why'] or ''}"
                          for what, one in report['through chispa'].items()]
                note(options, '\n'.join(f'   {line}' for line in lines))
            to = options.out / 'crates'
            to.mkdir(parents=True, exist_ok=True)
            (to / f'{name}.json').write_text(json.dumps(it.report, indent=1))
        except (subprocess.CalledProcessError, OSError, StopIteration, KeyError) as error:
            print(f'   it cannot be looked at: {error!r} {getattr(error, "stderr", "")}', flush=True)
            note(options, f'== {name}: it cannot be looked at: {error!r}')
        shutil.rmtree(options.work / 'copies', ignore_errors=True)


# The edits

def setups(options, workload, args, here):
    """Every way of asking that makes sense, by name: the command, its variables, and who confirms it."""
    cargo = [*args, '--locked', '--offline']
    # With a process for each test, some of `ignore` in ripgrep find the same directory. One after another they pass.
    one = {'RUST_TEST_THREADS': '1'} if workload == 'ripgrep' else {}
    ours = {**TUNED, 'CHISPA_HOME': '{store}/chispa', 'CHISPA_UPDATE': 'off'}
    confirm = ['chispa', 'wait']
    found = {'test': {'stock': (['cargo', 'test', *cargo], TUNED, None),
                      'quick': (['chispa', 'test', *cargo, '--engine', 'quick'], ours, confirm)},
             # Without another engine, and with our cache.
             'check': {'stock': (['cargo', 'check', *cargo], TUNED, None), 'chispa': (['chispa', 'check', *cargo], ours, confirm)}}
    for name in options.engines:
        it, what = here[name], action(name)
        extra = one if name == 'cranelift' else {}
        found[what][f'chispa-{name}'] = (['chispa', what, *cargo, '--engine', name], {**ours, **extra}, confirm)
        if options.direct:
            found['test'][name] = ([*it['cargo'], 'test', *cargo], {**TUNED, **it['env'], **extra}, None)
    return found


def usable(options, workload, source, name, command, env):
    """Whether this way of asking works at all with the project as it is, because the harness stops if one does not. And who
    answers: if an engine cannot, `chispa` asks stock, and then the times are not those of the engine."""
    at = options.work / 'probe'
    shutil.rmtree(at, ignore_errors=True)
    copy(source, at / 'source')
    env = {key: value.replace('{store}', str(at / 'store')) for key, value in env.items()}
    is_ours = command[0] == 'chispa'
    words = command + (['--json'] if is_ours else [])
    answer = run(words, at / 'source', env)
    said = answer['said'].splitlines()
    why = [it[:300] for it in said if 'Asking stock Rust' in it]
    if answer['exit']:
        why += errors(answer['said'])[:2] + [test for test, how in tests(answer['said']).items() if how == 'FAILED'][:5]
        (options.out / f'fails-{workload}-{name}.txt').write_text(answer['said'])
    note(options, f'{workload}, {command[1]}, {name}: ends with {answer["exit"]} {why}')
    if is_ours:
        run(['chispa', 'wait'], at / 'source', env)
    shutil.rmtree(at, ignore_errors=True)
    return answer['exit'] == 0


def edits(options, here):
    sources = options.work / 'workloads'
    scripts = [sys.executable, '-I', REPOSITORY / 'scripts/workloads.py']
    projects = json.loads((REPOSITORY / 'workloads/workloads.json').read_text())
    for workload in options.only or ['hexyl', 'ripgrep']:
        must(*scripts, 'fetch', sources, workload)
        # Whether each answer is right is what `confirm` says, and the tests of the edits: an old program does not pass them.
        about = must(*scripts, 'scenario', sources, workload).split('\n[correct]')[0]
        blocks = about.split('\n[[edit]]\n')
        chosen = [it for it in blocks[1:] if re.search(r'^name = "(E\d+)"', it)[1] in options.names]
        about = '\n[[edit]]\n'.join([blocks[0], *chosen])
        for what, found in setups(options, workload, projects[workload]['args'], here).items():
            found = {name: it for name, it in found.items() if usable(options, workload, sources / workload, name, *it[:2])}
            if 'stock' not in found:
                continue
            lines = ['question = "How long does an answer of each engine take after an edit, and until stock confirms it?"',
                     'decision = "when each engine is worth using"',
                     'would_change_it = "none takes less than 95% of the time of tuned stock Rust"',
                     f'mode = "incremental"\nblocks = {options.blocks}\nwarmup = 1\nbaseline = "stock"\ntimeout_seconds = 600\n', about]
            for name, (command, env, confirm) in found.items():
                lines += [f'\n[[setup]]\nname = "{name}"\ncommand = {json.dumps([str(it) for it in command])}']
                # When an edit is taken back, it knows the answer and builds nothing, and the next one would pay for both.
                build = ['sh', '-c', f"{shlex.join([*map(str, command), '--again'])} && {shlex.join(confirm)}"] if confirm else []
                lines += [f'build = {json.dumps(build)}', f'confirm = {json.dumps(confirm)}'] if confirm else []
                lines += ['[setup.env]', *(f'{key} = {json.dumps(value)}' for key, value in env.items())]
            place = options.out / 'edits'
            place.mkdir(parents=True, exist_ok=True)
            scenario = place / f'{workload}-{what}.toml'
            scenario.write_text('\n'.join(lines) + '\n')
            answer = run(['chispa-bench', 'run', scenario, '--noisy', '--out', scenario.with_suffix('.jsonl')], place, limit=18000)
            scenario.with_suffix('.txt').write_text(answer['said'])
            print(f'== {workload}, {what}: it ends with {answer["exit"]}')
            summary(options, scenario.with_suffix('.jsonl'))


def summary(options, file):
    """The answers that did not end well."""
    if not file.exists():
        return
    found = Counter()
    for line in file.read_text().splitlines()[1:]:
        it = json.loads(line)
        if not it['warmup']:
            found[it['setup'], it['edit'], it['exit'], it['confirmed_exit']] += 1
    for (setup, edit, code, confirmed), count in sorted(found.items(), key=str):
        if code != 0 or confirmed not in (0, None):
            note(options, f'{file.stem}, {setup}, {edit}: {count} times it ends with {code}, and stock with {confirmed}')


# Memory and disk

class Memory:
    """The most memory that the whole machine had in use at one moment, without what the system only remembers of files."""

    def __enter__(self):
        self.before, self.most, self.ended = self.now(), 0, threading.Event()
        self.thread = threading.Thread(target=self.look)
        self.thread.start()
        return self

    @staticmethod
    def now():
        lines = dict(line.split(':') for line in Path('/proc/meminfo').read_text().splitlines())
        return sum(int(lines[it].split()[0]) * 1024 for it in ('AnonPages', 'Shmem'))

    def look(self):
        while not self.ended.wait(0.02):
            self.most = max(self.most, self.now() - self.before)

    def __exit__(self, *_):
        self.ended.set()
        self.thread.join()


def disk():
    """The bytes that are in use where everybody builds and keeps things."""
    os.sync()
    it = os.statvfs(HOME)
    return (it.f_blocks - it.f_bfree) * it.f_frsize


def room(options, here):
    """Everybody at once from nothing, and then everybody after an edit."""
    sources, rows = options.work / 'workloads', []
    scripts = [sys.executable, '-I', REPOSITORY / 'scripts/workloads.py']
    projects = json.loads((REPOSITORY / 'workloads/workloads.json').read_text())
    for workload in options.only or ['hexyl', 'ripgrep']:
        must(*scripts, 'fetch', sources, workload)
        patch = REPOSITORY / f'workloads/{workload}/E1.patch'
        for what, found in setups(options, workload, projects[workload]['args'], here).items():
            for name, (command, env, confirm) in found.items():
                for count in (1, 4):
                    base = options.work / 'room'
                    shutil.rmtree(base, ignore_errors=True)
                    places = [base / f'worktree-{number}' for number in range(count)]
                    for place in places:
                        copy(sources / workload, place)
                    fill = {'{store}': str(base / 'store')}
                    env_ = {key: value.replace('{store}', fill['{store}']) for key, value in env.items()}
                    # What Forge keeps for everybody begins with nothing too.
                    env_['FORGE_STORE'] = str(base / 'forge')
                    row = {'workload': workload, 'action': what, 'setup': name, 'worktrees': count}
                    empty = disk()
                    for step in ('from nothing', 'after an edit'):
                        if step == 'after an edit':
                            for place in places:
                                must('git', '-C', place, 'apply', patch)
                        with Memory() as memory:
                            threads = [threading.Thread(target=answer_in, args=(row, step, command, it, env_, confirm))
                                       for it in places]
                            for it in threads:
                                it.start()
                            for it in threads:
                                it.join()
                        row[f'memory, {step}'] = memory.most
                        row[f'disk, {step}'] = disk() - empty
                    rows.append(row)
                    print(f'== {workload}, {what}, {name}, {count}', flush=True)
                    (options.out / 'room.json').write_text(json.dumps(rows, indent=1))
    shutil.rmtree(options.work / 'room', ignore_errors=True)


def answer_in(row, step, command, place, env, confirm):
    answer = run(command, place, env)
    row.setdefault('exits', []).append(answer['exit'])
    row.setdefault(f'seconds, {step}', []).append(answer['seconds'])
    if confirm:
        row['exits'].append(run(confirm, place, env)['exit'])


# What they accept and print

SMALL = {
    'Cargo.toml': '[package]\nname = "small"\nversion = "0.1.0"\nedition = "2024"\n\n[features]\nmore = []\n',
    'src/lib.rs': '/// ```\n/// assert_eq!(small::one(), 1);\n/// ```\npub fn one() -> u8 {\n    1\n}\n\n'
                  '#[test]\nfn it_is_one() {\n    assert_eq!(one(), 1);\n}\n',
}
LINES = {
    'as it is': '',
    'a warning': 'fn nobody_calls_it() {}',
    'a type': WRONG['a type'],
    'a test that fails': '#[test]\nfn it_fails() {\n    panic!("on purpose");\n}',
    'a test that ends the program': '#[test]\nfn it_aborts() {\n    std::process::abort();\n}',
}
ASKED = [[], ['-p', 'small'], ['--features', 'more'], ['--lib'], ['--message-format=json'], ['--locked'], ['--target-dir', 'other'],
         ['--no-such-option'], ['-p', 'nobody']]


def words(options, here):
    """How it ends, on which side it speaks, and its first words."""
    found = []
    for engine in ['stock', *options.engines]:
        it = here[engine]
        questions = [(what, line, []) for what, line in LINES.items()] + [('as it is', '', args) for args in ASKED[1:]]
        for verb in ('check', 'build', 'test'):
            for what, line, args in questions:
                at = options.work / 'small'
                shutil.rmtree(at, ignore_errors=True)
                (at / 'src').mkdir(parents=True)
                for name, text in SMALL.items():
                    (at / name).write_text(text)
                with (at / 'src/lib.rs').open('a') as file:
                    file.write(f'\n{line}\n')
                must('cargo', 'generate-lockfile', '--offline', cwd=at)
                done = subprocess.run([*it['cargo'], verb, *args], cwd=at, env={**os.environ, **it['env']}, text=True, errors='replace',
                                      stdin=subprocess.DEVNULL, capture_output=True, timeout=600)
                found.append({'engine': engine, 'verb': verb, 'source': what, 'args': args, 'exit': done.returncode,
                              'stdout': done.stdout[:3000], 'stderr': done.stderr[:3000]})
                said = (done.stderr + done.stdout).splitlines()
                first = next((one for one in said if one.startswith(('error', 'warning', 'forge'))), '')
                note(options, f"{engine} | {verb} {' '.join(args)} | {what} | {done.returncode} | out {len(done.stdout.splitlines())} "
                              f"lines, err {len(done.stderr.splitlines())} | {first[:120]}")
        print(f'== {engine}', flush=True)
    (options.out / 'words.json').write_text(json.dumps(found, indent=1))


# What rustc's own tests expect to be refused

# What a test may ask for and still be asked like this, with Cargo and in a file of its own.
HARMLESS = ('edition', 'check-fail', 'build-fail', 'run-rustfix', 'rustfix-only-machine-applicable', 'error-pattern',
            'dont-require-annotations', 'normalize-', 'reference')


def wrong_programs(options):
    """Those that rustc's tests expect to be refused: by its name, the file and the edition that it is written in. Not
    those that need a nightly, other files, or words for rustc."""
    release = must('rustc', '--version').split()[1]
    at = options.work / f'rust-{release}'
    if not at.exists():
        must('git', 'clone', '-q', '--depth', '1', '--filter=blob:none', '--sparse', '--branch', release,
             'https://github.com/rust-lang/rust', at)
        must('git', '-C', at, 'sparse-checkout', 'set', 'tests/ui')
    found = {}
    for file in sorted((at / 'tests/ui').rglob('*.rs')):
        text = file.read_text(errors='replace')
        asks = re.findall(r'^\s*//@ *(.+)', text, re.M)
        is_one = '//~' in text and 'fn main' in text and all(it.startswith(HARMLESS) for it in asks)
        if is_one and not re.search(r'#!\[(feature|crate_name|crate_type)\b', text):
            year = re.search(r'^\s*//@ *edition\D*(\d{4})', text, re.M)
            name = 'it_' + re.sub(r'\W', '_', str(file.relative_to(at / 'tests/ui').with_suffix('')))
            found[name] = file, year[1] if year else '2015'
    return found


def lay_out(programs, at):
    """A workspace with all of them, 500 in each package at most."""
    for number, (name, (file, year)) in enumerate(programs.items()):
        package = f'from-{year}-{number // 500}'
        sources = at / package / 'src/bin'
        if not sources.exists():
            sources.mkdir(parents=True)
            (at / package / 'Cargo.toml').write_text(f'[package]\nname = "{package}"\nversion = "0.1.0"\nedition = "{year}"\n')
        shutil.copy(file, sources / f'{name}.rs')
    (at / 'Cargo.toml').write_text('[workspace]\nmembers = ["from-*"]\nresolver = "2"\n')
    must('cargo', 'generate-lockfile', '--offline', cwd=at)
    return at


def verdicts(cargo, verb, env, at):
    """What it says of each program: the codes of its errors, `accepted`, or `crashed` if it ends without a reason."""
    with tempfile.TemporaryDirectory(dir=at.parent) as target:
        env = {**os.environ, **env, 'CARGO_TARGET_DIR': target, 'CARGO_INCREMENTAL': '0', 'CARGO_PROFILE_DEV_DEBUG': '0'}
        command = [*cargo, verb, '--workspace', '--keep-going', '--offline', '--message-format=json']
        done = subprocess.run(command, cwd=at, env=env, text=True, errors='replace', stdin=subprocess.DEVNULL,
                              capture_output=True, timeout=5000)
    said = {it.stem: [] for it in at.glob('*/src/bin/*.rs')}
    for line in done.stdout.splitlines():
        if not line.startswith('{'):
            continue
        it = json.loads(line)
        name, message = it.get('target', {}).get('name'), it.get('message') or {}
        if it['reason'] == 'compiler-artifact' and name in said:
            said[name] = ['accepted']
        elif 'internal compiler error' in message.get('level', ''):
            said[name] = ['crashed']
        elif message.get('level') == 'error' and 'aborting due to' not in message['message']:
            said[name].append((message.get('code') or {}).get('code') or message['message'][:80])
    if not any(said.values()):
        raise RuntimeError(f'{verb} ends with {done.returncode} and says nothing: {done.stderr[-2000:]}')
    return {name: sorted(set(it)) or ['crashed'] for name, it in said.items()}


def is_refused(codes):
    """Whether it is, and not because another file is not next to it."""
    return not {'E0583', 'accepted', 'crashed'} & set(codes) and not any("couldn't read" in it for it in codes)


def refused(options, here):
    """What each engine says of what stock Rust refuses. If it adds something, also what it says without that."""
    programs, stock, found = wrong_programs(options), {}, {}
    with tempfile.TemporaryDirectory(dir=options.work) as work:
        everything = lay_out(programs, Path(work) / 'everything')
        for engine in options.engines:
            it, verb = here[engine], 'check' if action(engine) == 'check' else 'build'
            if verb not in stock:
                said = verdicts(['cargo'], verb, {}, everything)
                stock[verb] = {name: codes for name, codes in said.items() if is_refused(codes)}
            print(f'== {engine}: {len(stock[verb])} programs of {len(programs)}', flush=True)
            at = lay_out({name: programs[name] for name in stock[verb]}, Path(work) / engine)
            said = verdicts(it['cargo'], verb, it['env'], at)
            plain = verdicts(it['plain'][0], verb, it['plain'][1], at) if 'plain' in it else {}
            odd = {name: codes for name, codes in said.items() if codes in (['accepted'], ['crashed'])}
            note(options, f'{engine} | {verb} | {len(said)} programs that stock Rust refuses | {len(odd)} not refused')
            for name, codes in odd.items():
                alone = f'; without what it adds: {" ".join(plain[name])}' if plain else ''
                note(options, f'{engine} | {name} | {codes[0]}, and stock Rust says {" ".join(stock[verb][name])}{alone}')
            found[engine] = {'stock': stock[verb], 'said': said, 'plain': plain}
    (options.out / 'refused.json').write_text(json.dumps(found, indent=1))


def versions(here):
    """Which ones they are."""
    asked = {name: ['rustc', '-vV'] for name in here}
    if shutil.which('chispa'):
        asked['chispa'] = ['chispa', '--version']
    if 'forge' in here:
        asked['forge'] = [*here['forge']['cargo'], '--forge-version']
    return {name: run(command, HERE, here.get(name, {}).get('env'))['said'].strip() for name, command in asked.items()}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parts = {'crates': crates, 'edits': edits, 'room': room, 'words': words, 'refused': refused}
    names = lambda text: text.split(',')
    parser.add_argument('what', choices=parts)
    parser.add_argument('engines', nargs='*')
    parser.add_argument('--out', type=Path, default=HERE / 'results')
    parser.add_argument('--work', type=Path, default=Path('/var/tmp/fast-compilers'))
    parser.add_argument('--only', type=names)
    parser.add_argument('--names', type=names, default=[f'E{number}' for number in range(1, 10)])
    parser.add_argument('--blocks', type=int, default=5)
    parser.add_argument('--direct', action='store_true')
    options = parser.parse_args()
    # If Git starts this, as `git rebase -x` does, its variables lead every `git` of ours to the repository it works in.
    for name in [*NOT_AT_HOME, *(it for it in os.environ if it.startswith('GIT_'))]:
        os.environ.pop(name, None)
    os.environ.update(CARGO_TERM_COLOR='never', GIT_CONFIG_GLOBAL=os.devnull)
    here = engines()
    if missing := [it for it in options.engines if it not in here]:
        parser.error(f"not installed: {', '.join(missing)}")
    options.engines = options.engines or [it for it in here if it != 'stock']
    options.out, options.work = options.out.resolve(), options.work.resolve()
    options.out.mkdir(parents=True, exist_ok=True)
    options.work.mkdir(parents=True, exist_ok=True)
    if options.what != 'refused' and None in (shutil.which('chispa'), shutil.which('chispa-bench')):
        must('cargo', 'build', '--release', '--locked', '-p', 'chispa', '-p', 'chispa-bench', cwd=REPOSITORY)
        os.environ['PATH'] = f"{REPOSITORY / 'target/release'}:{os.environ['PATH']}"
    said = versions(here)
    (options.out / 'versions.json').write_text(json.dumps(said, indent=1))
    print('\n'.join(f'{name}: {" / ".join(text.splitlines()[:2])}' for name, text in said.items()), flush=True)
    parts[options.what](options, here)


if __name__ == '__main__':
    main()
