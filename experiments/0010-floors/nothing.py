#!/usr/bin/env python3
"""nothing.py WORK [ROUNDS]: what Cargo does when there is nothing to do, in the three pinned workloads.

WORK is where scripts/workloads.py has fetched them. It builds each program with stock Rust, and then asks for it again
ROUNDS times, 10 if you do not say, twice each time: as people do, and with CARGO_LOG_PROFILE, with which Cargo writes
down when each of its parts begins and ends. The output goes to `out/nothing.json`.
"""
import json
import os
import platform
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from linking import LEFT_OUT, PROGRAMS, RUST

# The parts of Cargo, by the names that it gives them, from the outside to the inside.
PARTS = {'What there is to build': ['main', 'exec', 'compile_ws', 'create_bcx'],
         'Is each part up to date?': ['main', 'exec', 'compile_ws', 'compile', 'compile'],
         'The queue': ['main', 'exec', 'compile_ws', 'compile', 'execute'],
         'All of it': ['main']}


def asked(folder, program, here, more):
    """How many milliseconds one took. Cargo leaves its trace `here`: inside of the project it would be a change."""
    env = {name: it for name, it in os.environ.items() if name not in LEFT_OUT}
    env |= {'CARGO_TARGET_DIR': str(folder / 'target'), **more}
    build = ['cargo', f'+{RUST}', 'build', '--locked', '--bin', program, '--manifest-path', folder / 'Cargo.toml']
    start = time.monotonic()
    subprocess.run(build, cwd=here, env=env, check=True, stderr=subprocess.DEVNULL)
    return round(1000 * (time.monotonic() - start), 1)


def parts(here):
    """How many milliseconds each part took, from the trace that Cargo has left."""
    [trace] = here.glob('trace-*.json')
    open_, took = [], dict.fromkeys(PARTS, 0)
    for event in json.loads(trace.read_text()):
        if event['ph'] == 'B':
            open_.append(event)
        elif event['ph'] == 'E':
            names, begun = [it['name'] for it in open_], open_.pop()['ts']
            for part in (it for it, path in PARTS.items() if path == names):
                took[part] += (event['ts'] - begun) / 1000
    trace.unlink()
    return {part: round(it, 2) for part, it in took.items()}


def main(work, rounds=10):
    rows = []
    with tempfile.TemporaryDirectory() as here:
        for name, program in PROGRAMS.items():
            asked(work / name, program, here, {})
            for _ in range(rounds):
                wait = asked(work / name, program, here, {})
                asked(work / name, program, here, {'CARGO_LOG_PROFILE': 'true'})
                rows.append({'project': name, 'load': round(os.getloadavg()[0], 1), 'wait': wait, **parts(Path(here))})
    result = {'machine': f'{platform.system()} {platform.machine()}, {os.cpu_count()} processors', 'rows': rows}
    Path('out').mkdir(exist_ok=True)
    Path('out/nothing.json').write_text(json.dumps(result).replace('{"project"', '\n{"project"') + '\n')
    print(f"| | As people ask, ms | {' | '.join(PARTS)} |\n|---|{'---:|' * (len(PARTS) + 1)}")
    for name in PROGRAMS:
        middle = [statistics.median(it[what] for it in rows if it['project'] == name) for what in ('wait', *PARTS)]
        print(f"| {name} | {' | '.join(f'{it:.0f}' for it in middle)} |")


if __name__ == '__main__':
    main(Path(sys.argv[1]).resolve(), *map(int, sys.argv[2:]))
