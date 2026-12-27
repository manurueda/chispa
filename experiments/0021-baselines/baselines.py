#!/usr/bin/env python3
"""What stock Rust takes in a pinned workload, in what no other experiment has: from nothing, with nothing to do, with
`--release`, and after the edits E10 to E12. And the memory of its largest rustc and its largest link, and what a build
from nothing waits for.

  baselines.py NAME DIRECTORY [--rounds 5] [--out out]
  baselines.py NAME DIRECTORY --worktree     from nothing, there and in a new worktree
  baselines.py tables FILE...

DIRECTORY is where scripts/workloads.py has fetched NAME. Nothing of Chispa is in use. It empties the `target` of the
project there, and nothing else.
"""
import argparse
import ctypes
import json
import os
import re
import resource
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
sys.path.insert(0, str(ROOT / 'scripts'))
import workloads  # noqa: E402

LEFT_OUT = ('CI', 'CARGO_INCREMENTAL', 'RUSTC_WRAPPER')
ENV = {**{name: value for name, value in os.environ.items() if name not in LEFT_OUT}, 'CARGO_TARGET_DIR': 'target'}
MIB = 1 << (20 if sys.platform == 'darwin' else 10)  # A Mac gives the memory in bytes, and Linux in KiB.


def timed(command, at, env=ENV):
    """Runs something that has to go well. Gives its seconds and its seconds of processor."""
    before, start = resource.getrusage(resource.RUSAGE_CHILDREN), time.monotonic()
    done = subprocess.run(command, cwd=at, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT, text=True, errors='replace')
    wall, after = time.monotonic() - start, resource.getrusage(resource.RUSAGE_CHILDREN)
    if done.returncode != 0:
        sys.exit(f'{command} ends with {done.returncode}:\n{done.stdout[-6000:]}')
    return round(wall, 3), round(after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime, 3)


# The memory. This same file goes in front of rustc and of the linker, in a build that nobody times.


def watch(kind, command, notes):
    """Runs a compiler or a linker, and writes down the most memory that it had at once."""
    # Cargo shares its jobs over open files, and whatever comes after us needs them too.
    if kind == 'cc':
        process = subprocess.Popen(command, close_fds=False)
        _, status, used = os.wait4(process.pid, 0)
        most, code = used.ru_maxrss, os.waitstatus_to_exitcode(status)
    else:
        # What the system says at the end counts the linker that rustc has started, so we ask while it runs.
        process, most = subprocess.Popen(command, close_fds=False), 0
        while process.poll() is None:
            most = max(most, so_far(process.pid))
            time.sleep(0.005)
        code = process.returncode
    given = [Path(word).name for word in command]
    names = [after for word, after in zip(given, given[1:]) if word == ('--crate-name' if kind == 'rustc' else '-o')]
    name = names[0] if names else 'a question'
    is_test = kind == 'rustc' and '--test' in command
    # One small line at once: whoever else writes at the same moment does not get into it.
    with open(notes, 'a') as file:
        file.write(json.dumps({'kind': kind, 'name': f'{name} (tests)' if is_test else name, 'mib': most // MIB}) + '\n')
    return code


def so_far(pid):
    """The most memory that a process has had by itself until now, or 0 if it is gone."""
    if sys.platform == 'darwin':
        # `struct rusage_info_v4` in sys/resource.h. `ri_lifetime_max_phys_footprint` comes after 16 bytes and 28 numbers.
        said = (ctypes.c_uint64 * 64)()
        return 0 if ctypes.CDLL(None).proc_pid_rusage(pid, 4, said) else said[30]
    try:
        found = re.search(r'^VmHWM:\s+(\d+)', Path(f'/proc/{pid}/status').read_text(), re.M)
    except OSError:
        found = None
    return int(found[1]) if found else 0


def memory(build, at, target):
    """The three largest compilers and the three largest links of a build from nothing."""
    with tempfile.TemporaryDirectory() as directory:
        place, notes = Path(directory), Path(directory) / 'notes'
        # rustc goes by the name of the linker to know how to talk to it, so ours is called `cc` too.
        # No shell: that of Ubuntu forgets variables such as CARGO_BIN_EXE_wasm-tools, for its hyphen.
        for kind, last in (('rustc', []), ('cc', ['cc'])):
            script = place / kind
            start = [sys.executable, str(Path(__file__).resolve()), 'watch', kind, str(notes), *last]
            script.write_text(f'#!{sys.executable}\nimport os, sys\nos.execv({sys.executable!r}, {start!r} + sys.argv[1:])\n')
            script.chmod(0o755)
        linker = f"CARGO_TARGET_{target.upper().replace('-', '_')}_LINKER"
        shutil.rmtree(at / 'target', ignore_errors=True)
        timed(build, at, {**ENV, 'RUSTC_WRAPPER': str(place / 'rustc'), linker: str(place / 'cc')})
        seen = [json.loads(line) for line in notes.read_text().splitlines()]
    largest = lambda kind: sorted((it for it in seen if it['kind'] == kind), key=lambda it: -it['mib'])[:3]
    return {'rustc': largest('rustc'), 'link': largest('cc')}


# What a build from nothing waits for


def path(units):
    """The compile that ended last, whatever let it start, and so on until the first one. Cargo writes down for each one
    which it was. Between that moment and its start, it was ready and waited for a processor."""
    freed = {}
    for unit in units:
        front = next((times['end'] for name, times in unit.get('sections') or [] if name.lower() == 'frontend'), None)
        freed.update({it: (unit, unit['duration']) for it in unit['unblocked_units']})
        freed.update({it: (unit, unit['duration'] if front is None else front) for it in unit['unblocked_rmeta_units']})
    by_number, steps = {unit['i']: unit for unit in units}, []
    unit, until = max(units, key=lambda it: it['start'] + it['duration']), None
    while unit:
        before, took = freed.get(unit['i'], (None, 0))
        ready = before['start'] + took if before else 0
        steps.append({'name': unit['name'] + unit['target'], 'waited': round(max(unit['start'] - ready, 0), 2),
                      'took': round(unit['duration'] if until is None else until, 2)})
        unit, until = before and by_number[before['i']], took
    return steps[::-1]


def from_nothing(build, at):
    shutil.rmtree(at / 'target', ignore_errors=True)
    wall, cpu = timed([*build, '--timings'], at)
    page = (at / 'target/cargo-timings/cargo-timing.html').read_text()
    units = json.loads(re.search(r'const UNIT_DATA = (\[.*?\n\]);', page, re.S)[1])
    steps = path(units)
    chain, waited = sum(it['took'] for it in steps), sum(it['waited'] for it in steps)
    return {'wall': wall, 'cpu': cpu, 'units': len(units), 'path': steps, 'path took': round(chain, 2), 'path waited': round(waited, 2)}


def measure(options):
    project, at = workloads.PROJECTS[options.name], options.directory.resolve() / options.name
    args, patches = [*project['args'], *workloads.QUIET], workloads.patches(project)
    build, test = workloads.cargo(project, 'test', '--no-run', *args), workloads.cargo(project, 'test', *args)
    release = workloads.cargo(project, 'build', '--release', *args)
    version = subprocess.run(['rustc', f'+{workloads.RUST}', '-vV'], capture_output=True, text=True, check=True).stdout
    most, rows = memory(build, at, re.search('^host: (.+)$', version, re.M)[1]), []
    print(json.dumps(most), flush=True)

    def note(what, number, wall, cpu, **more):
        row = {'what': what, 'round': number, 'wall': wall, 'cpu': cpu, **more}
        rows.append(row)
        print(json.dumps({key: value for key, value in row.items() if key != 'path'}), flush=True)

    # Round 0 warms up and does not count.
    for number in range(options.rounds + 1):
        note('From nothing', number, **from_nothing(build, at))
        note('Nothing to do', number, *timed(build, at))
        note('Running the tests', number, *timed(test, at))
        for edit in ('E10', 'E11', 'E12'):
            with workloads.applied(patches[edit].read_text().replace(workloads.NUMBER, str(4243 + number)), at):
                note(edit, number, *timed(build, at))
            note(f'{edit}, and back', number, *timed(build, at))
        note('From nothing, --release', number, **from_nothing(release, at))
    result = {'project': options.name, 'commit': project['commit'], 'rustc': version, 'cores': os.cpu_count(), 'memory': most,
              'rows': rows}
    options.out.mkdir(parents=True, exist_ok=True)
    (options.out / f'{options.name}.json').write_text(json.dumps(result, indent=1) + '\n')


def compare_worktree(options):
    """The tests from nothing, in the project and in a new worktree of it, in turns. Round 0 does not count."""
    project, at = workloads.PROJECTS[options.name], options.directory.resolve() / options.name
    build = workloads.cargo(project, 'test', '--no-run', *project['args'], *workloads.QUIET)
    there, rows = at.with_name(f'{at.name}-worktree'), []
    for number in range(options.rounds + 1):
        shutil.rmtree(at / 'target', ignore_errors=True)
        here = timed(build, at)
        timed(['git', 'worktree', 'add', '--detach', str(there)], at)
        rows.append({'round': number, 'here': here, 'worktree': timed(build, there)})
        timed(['git', 'worktree', 'remove', '--force', str(there)], at)
        print(json.dumps(rows[-1]), flush=True)
    shutil.rmtree(at / 'target')
    options.out.mkdir(parents=True, exist_ok=True)
    lines = json.dumps({'project': options.name, 'rows': rows}).replace('{"round"', '\n{"round"')
    (options.out / f'{options.name}-worktree.json').write_text(lines + '\n')
    for at, what in enumerate(('Wait', 'Processor')):
        cells = [spread([row[key][at] for row in rows[1:]]) for key in ('here', 'worktree')]
        print(f'{options.name}. {what}, s: {" and in a new worktree ".join(cells)}')


def tables(files):
    for file in files:
        result = json.loads(Path(file).read_text())
        rows = [row for row in result['rows'] if row['round'] > 0]
        print(f"\n### {result['project']}\n\n| | Wait, s | Processor, s |\n|---|---:|---:|")
        for what in dict.fromkeys(row['what'] for row in rows):
            cells = [spread([row[key] for row in rows if row['what'] == what]) for key in ('wall', 'cpu')]
            print(f"| {what} | {' | '.join(cells)} |")
        for what in ('From nothing', 'From nothing, --release'):
            some = [row for row in rows if row['what'] == what]
            one = sorted(some, key=lambda row: row['wall'])[len(some) // 2]
            share = lambda key: round(100 * one[key] / one['wall'])
            print(f"\n{what}, the middle one: {one['units']} units, {one['wall']:.1f} s. The path has {len(one['path'])} units, which "
                  f"took {share('path took')}% of the wait, and between them it waited for a processor {share('path waited')}%. "
                  f"Processors at work: {one['cpu'] / one['wall']:.1f} of {result['cores']}.")
            for it in sorted(one['path'], key=lambda it: -it['took'])[:5]:
                print(f"  - {it['name']}: {it['took']} s")
        for kind, seen in result['memory'].items():
            print(f"\nMost memory, {kind}: " + ', '.join(f"{it['name']} {it['mib']} MiB" for it in seen))


def spread(values):
    low, middle, high = statistics.quantiles(values, n=4, method='inclusive')
    return f'{middle:.3g} ({low:.3g} to {high:.3g})'


def main():
    if sys.argv[1:2] == ['watch']:
        kind, notes, *command = sys.argv[2:]
        sys.exit(watch(kind, command, notes))
    if sys.argv[1:2] == ['tables']:
        return tables(sys.argv[2:])
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('name')
    parser.add_argument('directory', type=Path)
    parser.add_argument('--rounds', type=int, default=5)
    parser.add_argument('--out', type=Path, default=Path('out'))
    parser.add_argument('--worktree', action='store_true')
    options = parser.parse_args()
    compare_worktree(options) if options.worktree else measure(options)


if __name__ == '__main__':
    main()
