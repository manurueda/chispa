#!/usr/bin/env python3
"""copies.py WORK [NAME=PROGRAM...]: what does it save on a Mac if rustc gets a clone where it asks for a hard link?

WORK is where scripts/workloads.py has fetched the pinned projects. First it gives 1,000 small files a hard link, a
clone and a copy each, and says how long that takes. Then it makes the edits E1 to E9 of each project, one after
another, and builds the tests after each one:

  links     with stock Cargo
  clones    the same, with `clone.c` in every program that takes it
  NAME      with PROGRAM as the wrapper of rustc, for each one that you give

Each has its own target directory and they take turns. An edit is made ROUNDS times and once more before, which does
not count: from then on only a number in it changes. The output goes to `out/copies.json`.

If WORK is a file with such an output, it only prints the tables again.
"""
import argparse
import ctypes
import json
import os
import platform
import resource
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent.parent / 'scripts'))
from workloads import NUMBER, PROJECTS, RUST, applied, patches  # noqa: E402

EDITS = [f'E{number}' for number in range(1, 10)]
LEFT_OUT = ('CI', 'CARGO_BUILD_', 'CARGO_INCREMENTAL', 'CARGO_PROFILE_', 'CHISPA_', 'DYLD_', 'RUSTC', 'RUSTFLAGS')
FILES, TURNS = 1000, 5
SYSTEM = ctypes.CDLL(None, use_errno=True)


def clone(file, to):
    if SYSTEM.clonefile(os.fsencode(file), os.fsencode(to), 0):
        raise OSError(ctypes.get_errno(), 'this disk makes no clones')


def small_files(work):
    """What one more file of 16 KB takes in each way, and then to delete it, in microseconds."""
    rows = []
    with tempfile.TemporaryDirectory(dir=work) as place:
        first = Path(place, 'first')
        first.mkdir()
        for number in range(FILES):
            (first / str(number)).write_bytes(os.urandom(16384))
        for turn in range(TURNS):
            for way, do in (('link', os.link), ('clone', clone), ('copy', shutil.copyfile)):
                more = Path(place, f'{way}-{turn}')
                more.mkdir()
                made = timed(lambda: [do(first / str(it), more / str(it)) for it in range(FILES)])
                gone = timed(lambda: [(more / str(it)).unlink() for it in range(FILES)])
                rows.append({'way': way, 'turn': turn, 'made': made, 'deleted': gone})
    return rows


def timed(work):
    """The wait and the processor time for each file, in microseconds."""
    wait, processor = time.monotonic(), time.process_time()
    work()
    return [round(1e6 / FILES * it, 1) for it in (time.monotonic() - wait, time.process_time() - processor)]


def setups(work, programs):
    """What each way to build has in its environment."""
    library = work / 'clone.dylib'
    subprocess.run(['cc', '-O2', '-dynamiclib', '-o', library, HERE / 'clone.c'], check=True)
    ways = {'links': {}, 'clones': {'DYLD_INSERT_LIBRARIES': str(library)}}
    for name, program in programs:
        places = {f'CHISPA_{it}': str(work / f'{name}-{it.lower()}') for it in ('CACHE_DIR', 'HOME')}
        ways[name] = {'RUSTC_WRAPPER': str(Path(program).resolve()), 'CHISPA_UPDATE': 'off', **places}
    return ways


def target(at, way):
    return at.parent / f'{at.name}-{way}'


def build(project, at, way, more):
    clean = {name: it for name, it in os.environ.items() if not name.startswith(LEFT_OUT)}
    clean |= {'CARGO_TARGET_DIR': str(target(at, way)), 'CARGO_BUILD_JOBS': '4', **project['env'], **more}
    command = ['cargo', f'+{RUST}', 'test', '--no-run', '--locked', '--offline', *project['args']]
    before, start = resource.getrusage(resource.RUSAGE_CHILDREN), time.monotonic()
    subprocess.run(command, cwd=at, env=clean, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    wait, after = time.monotonic() - start, resource.getrusage(resource.RUSAGE_CHILDREN)
    return {'wait': round(wait, 3), 'load': round(os.getloadavg()[0], 1),
            'processor': round(after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime, 3)}


def edited(name, work, ways, rounds):
    """One build in each way after each change."""
    project, at, number, order = PROJECTS[name], work / name, int(NUMBER), list(ways)
    for way, more in ways.items():
        build(project, at, way, more)
    for edit in EDITS:
        patch = patches(project)[edit].read_text()
        for turn in range(rounds + 1):
            number += 1
            order = order[1:] + order[:1]
            with applied(patch.replace(NUMBER, str(number)), at):
                rows = [{'project': name, 'edit': edit, 'way': it, **build(project, at, it, ways[it])} for it in order]
            yield from rows if turn else []


def leave(place):
    """Deletes a target directory, and gives what `du` says that it took, in MB. A clone counts whole there."""
    said = subprocess.run(['du', '-sk', place], capture_output=True, text=True, check=True).stdout
    shutil.rmtree(place)
    return round(int(said.split()[0]) / 1024)


def said_of_files(files):
    for way in ('link', 'clone', 'copy'):
        made, gone = ([statistics.median(it[what][at] for it in files if it['way'] == way) for at in (0, 1)]
                      for what in ('made', 'deleted'))
        print(f'One {way}: {made[0]:.0f} µs, {made[1]:.0f} of processor. Deleted: {gone[0]:.0f}, {gone[1]:.0f}.')


def table(rows, rooms):
    """The middle one of the edits of each project, and how it compares with hard links: the clones with stock Cargo,
    and the later programs with the first one."""
    print('| Project | | Wait, s | Of the links | Processor, s | Of the links | `du`, MB |')
    print('|---|---|---:|---:|---:|---:|---:|')

    def middle(name, way, what):
        mine = [it for it in rows if (it['project'], it['way']) == (name, way)]
        return [statistics.median(it[what] for it in mine if it['edit'] == edit) for edit in EDITS]

    for name, takes in rooms.items():
        ways = list(takes)
        for way, megabytes in takes.items():
            first, cells = ways[0 if way in ways[:2] else 2], []
            for what in ('wait', 'processor'):
                mine = middle(name, way, what)
                shares = [one / other for one, other in zip(mine, middle(name, first, what))]
                cells += [f'{statistics.median(mine):.2f}',
                          f'{statistics.median(shares):.2f} ({min(shares):.2f} to {max(shares):.2f})']
            print(f'| {name} | {way} | {" | ".join(cells)} | {megabytes:,} |')


def main():
    asked = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    asked.add_argument('work', type=lambda it: Path(it).resolve())
    asked.add_argument('programs', nargs='*', type=lambda it: it.split('=', 1), metavar='NAME=PROGRAM')
    asked.add_argument('--rounds', type=int, default=3)
    asked.add_argument('--project', action='append', choices=['hexyl', 'ripgrep', 'wasm-tools'])
    given = asked.parse_args()
    if given.work.is_file():
        kept = json.loads(given.work.read_text())
        said_of_files(kept['files'])
        return table(kept['builds'], kept['megabytes'])
    ways, files, rows, rooms = setups(given.work, given.programs), small_files(given.work), [], {}
    for name in given.project or ['hexyl', 'ripgrep', 'wasm-tools']:
        rows += edited(name, given.work, ways, given.rounds)
        rooms[name] = {way: leave(target(given.work / name, way)) for way in ways}
    machine = f'{platform.system()} {platform.machine()}, {os.cpu_count()} processors'
    said = json.dumps({'machine': machine, 'megabytes': rooms, 'files': files, 'builds': rows})
    lines = said.replace('{"way"', '\n{"way"').replace('{"project"', '\n{"project"')
    Path('out').mkdir(exist_ok=True)
    Path('out/copies.json').write_text(lines + '\n')
    said_of_files(files)
    table(rows, rooms)


if __name__ == '__main__':
    main()
