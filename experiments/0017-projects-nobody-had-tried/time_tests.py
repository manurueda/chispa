#!/usr/bin/env python3
"""How much of an edit is building the tests, and how much is running them, in the pinned workloads. And which tests take most.

  time_tests.py NAME DIRECTORY [--rounds 3]

DIRECTORY is where scripts/workloads.py has fetched NAME. For each edit E1 to E9, with plain Cargo and incrementally: the edit,
`cargo test --no-run`, and then `cargo test`, which has nothing left to build but the documentation tests. Each round
writes another number in the edit. At the end each test program runs once more by itself, one test after another.
"""
import argparse
import json
import os
import re
import resource
import statistics
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
sys.path.insert(0, str(ROOT / 'scripts'))
import workloads  # noqa: E402

EDITS = [f'E{number}' for number in range(1, 10)]
START = re.compile(r'^\s+(?:Running (.+?) \(.*/([^/]+?)-[0-9a-f]+\)|Doc-tests (.+))$')
TOOK = re.compile(r'^test (.+?) \.\.\. (?:ok|FAILED) <([0-9.]+)s>', re.M)
ENV = {name: value for name, value in os.environ.items() if name not in ('CI', 'CARGO_INCREMENTAL', 'RUSTC_WRAPPER')}


def timed(command, at):
    """Runs something that has to go well. Gives its seconds, its seconds of processor, and each line with its moment."""
    before, start = resource.getrusage(resource.RUSAGE_CHILDREN), time.monotonic()
    process = subprocess.Popen(command, cwd=at, env=ENV, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    lines = [(time.monotonic() - start, line.rstrip('\n')) for line in process.stdout]
    code, wall = process.wait(), time.monotonic() - start
    after = resource.getrusage(resource.RUSAGE_CHILDREN)
    if code != 0:
        sys.exit(f'{command} ends with {code}:\n' + '\n'.join(line for _, line in lines[-60:]))
    return wall, after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime, lines


def programs(lines, end):
    """How long each test program took, in the order of Cargo."""
    starts = [(at, f'doc {it[3]}' if it[3] else f'{it[2]} ({it[1]})') for at, line in lines if (it := START.match(line))]
    ends = [at for at, _ in starts[1:]] + [end]
    return {name: round(until - at, 2) for (at, name), until in zip(starts, ends)}


def each_test(project, at):
    """How long each test takes with nobody else running. Only the harness of Rust can say it."""
    listed = subprocess.run(workloads.cargo(project, 'test', '--no-run', '--message-format=json', *project['args'], *workloads.QUIET),
                            cwd=at, env=ENV, capture_output=True, text=True, check=True).stdout
    tests, silent = [], []
    for line in listed.splitlines():
        message = json.loads(line) if line.startswith('{') else {}
        if message.get('reason') != 'compiler-artifact' or not message.get('executable') or not message['profile']['test']:
            continue
        name, folder = message['target']['name'], Path(message['manifest_path']).parent
        command = [message['executable'], '--test-threads=1', '-Zunstable-options', '--report-time']
        done = subprocess.run(command, cwd=folder, env={**ENV, 'RUSTC_BOOTSTRAP': '1', 'CARGO_MANIFEST_DIR': str(folder)},
                              stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors='replace')
        found = [(float(took), name, test) for test, took in TOOK.findall(done.stdout)]
        tests += found
        if not found and 'running 0 tests' not in done.stdout:
            silent.append(name)
            tests += one_by_one(name, message['executable'], folder)
    return sorted(tests, reverse=True), silent


def one_by_one(name, program, folder):
    """The same for a harness that does not say it: each test in a process of its own, which counts too."""
    env, found = {**ENV, 'CARGO_MANIFEST_DIR': str(folder)}, []
    listed = subprocess.run([program, '--list'], cwd=folder, env=env, capture_output=True, text=True).stdout
    for test in (line.removesuffix(': test') for line in listed.splitlines() if line.endswith(': test')):
        start = time.monotonic()
        subprocess.run([program, '--exact', test], cwd=folder, env=env, stdin=subprocess.DEVNULL, capture_output=True)
        found.append((round(time.monotonic() - start, 3), name, test))
    return found


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('name')
    parser.add_argument('directory', type=Path)
    parser.add_argument('--rounds', type=int, default=3)
    parser.add_argument('--out', type=Path, default=Path('out'))
    options = parser.parse_args()
    project, at = workloads.PROJECTS[options.name], options.directory.resolve() / options.name
    args, patches = [*project['args'], *workloads.QUIET], workloads.patches(project)
    build, test = workloads.cargo(project, 'test', '--no-run', *args), workloads.cargo(project, 'test', *args)
    result = {'project': options.name, 'commit': project['commit'], 'rust': workloads.RUST, 'rounds': [], 'cores': os.cpu_count()}
    timed(build, at), timed(test, at)
    for number in range(options.rounds):
        for edit in EDITS:
            with workloads.applied(patches[edit].read_text().replace(workloads.NUMBER, str(4243 + number)), at):
                built, built_cpu, _ = timed(build, at)
                ran, ran_cpu, lines = timed(test, at)
            row = {'edit': edit, 'round': number, 'build': round(built, 2), 'build cpu': round(built_cpu, 2), 'run': round(ran, 2),
                   'run cpu': round(ran_cpu, 2), 'programs': programs(lines, ran)}
            result['rounds'].append(row)
            print(json.dumps({key: value for key, value in row.items() if key != 'programs'}), flush=True)
            timed(build, at)
    tests, silent = each_test(project, at)
    total = sum(took for took, _, _ in tests)
    result.update(tests=len(tests), alone=round(total, 2), slowest=tests[:40], **{'programs that do not say': silent})
    middle = lambda rows, what: statistics.median(row[what] for row in rows)
    for edit in EDITS:
        rows = [row for row in result['rounds'] if row['edit'] == edit]
        shares = [round(100 * middle(rows, run) / (middle(rows, run) + middle(rows, made))) for run, made in (('run', 'build'), ('run cpu', 'build cpu'))]
        print(edit, 'running is', shares[0], '% of the wait and', shares[1], '% of the processor')
    last = result['rounds'][-1]['programs']
    print('programs:', sorted(last.items(), key=lambda it: -it[1])[:15])
    options.out.mkdir(exist_ok=True)
    (options.out / f'times-{options.name}.json').write_text(json.dumps(result, indent=1))
    print(len(tests), 'tests take', round(total, 1), 's one after another; they do not say:', silent)
    so_far = 0
    for took, program, name in tests[:20]:
        so_far += took
        print(f'{took:8.3f} s  {100 * so_far / (total or 1):4.0f} %  {program} {name}')


if __name__ == '__main__':
    main()
