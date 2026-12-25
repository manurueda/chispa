#!/usr/bin/env python3
"""together.py --chispa PROGRAM --work DIRECTORY --out DIRECTORY [--projects hexyl,ripgrep] [--rounds 3]

Several new worktrees that build the same at the same moment, from nothing: how long each one takes, what more than one
of them compiles, and what they wait for. Best on a machine that does nothing else.

Each round begins with an empty cache. `alone` is one worktree, `together` four that start at once, and `later` one more
when all of them have ended and nothing of theirs runs any more. A line for each goes to `together.jsonl`, and a file
for each round has the journal of our cache and what Cargo says with `--timings`.
"""
import argparse
import json
import os
import re
import resource
import shutil
import subprocess
import sys
import threading
import time
from collections import Counter
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parent.parent.parent
RUST = re.search(r'^channel = "(.+)"$', (REPOSITORY / 'rust-toolchain.toml').read_text(), re.M).group(1)
PROJECTS = json.loads((REPOSITORY / 'workloads/workloads.json').read_text())
NOT_AT_HOME = ('CI', 'TF_BUILD', 'CARGO_INCREMENTAL', 'CARGO_BUILD_INCREMENTAL', 'RUSTFLAGS', 'RUSTC_WRAPPER')
ACTIONS = {'check': ['check', '--all-targets'], 'test': ['test', '--no-run']}
WAYS = (('alone', 'a'), ('together', 'bcde'), ('later', 'f'))


def busy():
    """Seconds of processor so far: on Linux of the whole machine, and elsewhere of what we started and has ended."""
    if not sys.platform.startswith('linux'):
        used = resource.getrusage(resource.RUSAGE_CHILDREN)
        return used.ru_utime + used.ru_stime
    it = [int(number) for number in open('/proc/stat').readline().split()[1:]]
    return (sum(it) - it[3] - it[4]) / os.sysconf('SC_CLK_TCK')


def wait_for_silence(base):
    """What goes on behind has to end before the next one starts. All of it names a file of the round."""
    everybody, quiet = ['ps', '-axww', '-o', 'command='], 0
    while quiet < 5:
        running = subprocess.run(everybody, capture_output=True, text=True, errors='replace').stdout
        quiet = 0 if str(base) in running else quiet + 1
        time.sleep(0.2)


def units(worktree):
    """What Cargo says of each unit."""
    files = sorted((worktree / 'target/cargo-timings').glob('cargo-timing-*.html'))
    text = files[-1].read_text() if files else ''
    found = re.search(r'const UNIT_DATA = (\[.*?\]);\n', text, re.S)
    return json.loads(found.group(1)) if found else None


def build(command, worktree, env, found):
    started = time.time()
    done = subprocess.run(command, cwd=worktree, env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True)
    found[worktree.name] = {'started': started, 'seconds': time.time() - started, 'exit': done.returncode,
                            'units': units(worktree), 'said': done.stderr[-2000:] if done.returncode else ''}


def at_once(command, worktrees, env):
    """All of them at the same moment. How long each one took, and the processors until the last one ended."""
    found, before = {}, busy()
    threads = [threading.Thread(target=build, args=(command, it, env, found)) for it in worktrees]
    for it in threads:
        it.start()
    for it in threads:
        it.join()
    return {'cpu': busy() - before, 'worktrees': found}


def journal(home):
    file = home / 'cache/journal'
    return [json.loads(it) for it in file.read_text().splitlines()] if file.exists() else []


def one_round(base, project, action, setup, repository, chispa):
    shutil.rmtree(base, ignore_errors=True)
    subprocess.run(['git', 'worktree', 'prune'], cwd=repository, check=True)
    command = ['cargo', *ACTIONS[action], *PROJECTS[project]['args'], '--locked', '--offline', '--timings']
    found = {}
    for what, names in WAYS:
        if what == 'later' and setup == 'cargo':
            continue
        home = base / ('home-alone' if what == 'alone' else 'home')
        env = {**os.environ, 'RUSTUP_TOOLCHAIN': RUST, 'CARGO_TERM_COLOR': 'never', **PROJECTS[project]['env']}
        if setup != 'cargo':
            env |= {'RUSTC_WRAPPER': str(chispa), 'CHISPA_HOME': str(home), 'CHISPA_UPDATE': 'off', 'CHISPA_CHECKS': '0'}
        worktrees, commit = [base / it for it in names], PROJECTS[project]['commit']
        for it in worktrees:
            subprocess.run(['git', 'worktree', 'add', '-q', '--detach', it, commit], cwd=repository, check=True)
        known = len(journal(home))
        found[what] = at_once(command, worktrees, env)
        wait_for_silence(base)
        found[what]['journal'] = journal(home)[known:]
    return found


def in_short(found):
    """The seconds of each worktree, the processors of all, and with our cache how the compiles went: how many, and what
    they cost. The waits are the sum of all the compiles, and many of them wait at the same time."""
    worktrees, entries = found['worktrees'].values(), found['journal']
    short = {'seconds': sorted(round(it['seconds'], 1) for it in worktrees), 'cpu': round(found['cpu'], 1)}
    if any(it['exit'] for it in worktrees):
        short['exit'] = sorted(it['exit'] for it in worktrees)
    if entries:
        count, cost = Counter(it['outcome'] for it in entries), Counter()
        for it in entries:
            cost[it['outcome']] += it['cost'] / 1000
        short['outcomes'] = {it: [count[it], round(cost[it], 1)] for it in sorted(count)}
        waited = lambda why: round(sum(it['waited'][why] for it in entries) / 1000, 1)
        short['waited'] = {why: waited(why) for why in ('for_a_turn', 'for_the_same')}
    return short


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    names = lambda text: text.split(',')
    parser.add_argument('--projects', type=names, default=['hexyl', 'ripgrep'])
    parser.add_argument('--actions', type=names, default=list(ACTIONS))
    parser.add_argument('--setups', type=names, default=['cargo', 'cache'])
    parser.add_argument('--rounds', type=int, default=3)
    parser.add_argument('--chispa', type=Path, required=True)
    parser.add_argument('--work', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    options = parser.parse_args()
    for name in [*NOT_AT_HOME, *(it for it in os.environ if it.startswith('GIT_'))]:
        os.environ.pop(name, None)
    work, out, chispa = options.work.resolve(), options.out.resolve(), options.chispa.resolve()
    out.mkdir(parents=True, exist_ok=True)
    fetch = [sys.executable, '-I', REPOSITORY / 'scripts/workloads.py', 'fetch', work / 'sources', *options.projects]
    subprocess.run(fetch, check=True)
    for number in range(options.rounds):
        for project in options.projects:
            for action in options.actions:
                for setup in options.setups:
                    found = one_round(work / 'round', project, action, setup, work / 'sources' / project, chispa)
                    (out / f'{project}-{action}-{setup}-{number}.json').write_text(json.dumps(found))
                    asked = {'project': project, 'action': action, 'setup': setup, 'round': number}
                    lines = [json.dumps({**asked, 'what': what, **in_short(it)}) for what, it in found.items()]
                    with open(out / 'together.jsonl', 'a') as file:
                        file.write('\n'.join(lines) + '\n')
                    print(*lines, sep='\n', flush=True)
    shutil.rmtree(work / 'round', ignore_errors=True)


if __name__ == '__main__':
    main()
