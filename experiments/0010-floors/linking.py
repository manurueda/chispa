#!/usr/bin/env python3
"""linking.py WORK [ROUNDS]: how long the linker takes by itself for the programs of the three pinned workloads.

WORK is where scripts/workloads.py has fetched them. It builds each program with stock Rust, asks rustc which command it
gives to the linker, and gives that one again ROUNDS times, 20 if you do not say, one program after the other. Where
that is not LLD, it also does it with the LLD that comes with Rust. The output goes to `out/linking.json`. The smallest
program of all is in `floors`.
"""
import json
import os
import platform
import re
import resource
import shlex
import statistics
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent.parent / 'scripts'))
from workloads import RUST  # noqa: E402

PROGRAMS = {'hexyl': 'hexyl', 'ripgrep': 'rg', 'wasm-tools': 'wasm-tools'}
LEFT_OUT = ('CI', 'RUSTFLAGS', 'RUSTC_WRAPPER', 'CARGO_BUILD_RUSTC_WRAPPER')


def built(folder, program):
    """The command that links the program, after everything has been built. rustc leaves its files for the linker."""
    env = {**{name: it for name, it in os.environ.items() if name not in LEFT_OUT}, 'CARGO_TARGET_DIR': 'target'}
    build = ['cargo', f'+{RUST}', 'rustc', '--locked', '--bin', program, '--', '-Csave-temps', '--print=link-args']
    done = subprocess.run(build, cwd=folder, env=env, stdout=subprocess.PIPE, text=True, check=True)
    return max(done.stdout.splitlines(), key=len)


def with_lld(line):
    asked = subprocess.run(['rustc', f'+{RUST}', '--print=sysroot', '--print=host-tuple'], stdout=subprocess.PIPE,
                           text=True, check=True).stdout.split()
    folder = Path(asked[0], 'lib/rustlib', asked[1], 'bin/gcc-ld')
    return f'{line} -B{shlex.quote(str(folder))} -fuse-ld=lld' if folder.exists() and 'gcc-ld' not in line else None


def sizes(line, folder):
    """What goes in and what comes out, in MB."""
    words = shlex.split(line)
    out = folder / words[words.index('-o') + 1]
    given = {folder / it for it in words if re.search(r'\.(o|rlib|a)$', it)} - {out}
    return [round(sum(it.stat().st_size for it in them if it.exists()) / 1e6, 1) for them in (given, [out])]


def linked(line, folder):
    before, start = resource.getrusage(resource.RUSAGE_CHILDREN), time.monotonic()
    subprocess.run(line, shell=True, cwd=folder, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    wait, after = time.monotonic() - start, resource.getrusage(resource.RUSAGE_CHILDREN)
    return {'wait': round(wait, 4), 'load': round(os.getloadavg()[0], 1),
            'processor': round(after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime, 4)}


def main(work, rounds=20):
    first = {name: built(work / name, program) for name, program in PROGRAMS.items()}
    lines = {(name, linker): line for name, it in first.items()
             for linker, line in (('as it comes', it), ('LLD', with_lld(it))) if line}
    links, size = [], {}
    for number in range(rounds + 1):
        for (name, linker), line in lines.items():
            links.append({'program': name, 'linker': linker, 'round': number, **linked(line, work / name)})
            size[f'{name}, {linker}'] = sizes(line, work / name)
    result = {'machine': f'{platform.system()} {platform.machine()}, {os.cpu_count()} processors', 'megabytes': size,
              'links': links}
    Path('out').mkdir(exist_ok=True)
    Path('out/linking.json').write_text(json.dumps(result).replace('{"program"', '\n{"program"') + '\n')
    print('| Program | Linker | Goes in, MB | Comes out, MB | Wait, ms | Processor, ms |')
    print('|---|---|---:|---:|---:|---:|')
    for name, linker in lines:
        # The first round reads from the disk what nobody has read for a while.
        mine = [it for it in links if (it['program'], it['linker']) == (name, linker) and it['round']]
        times = [[1000 * it[what] for it in mine] for what in ('wait', 'processor')]
        said = [f'{statistics.median(it):.0f} ({min(it):.0f} to {max(it):.0f})' for it in times]
        into, out = size[f'{name}, {linker}']
        print(f'| {name} | {linker} | {into:.0f} | {out:.0f} | {said[0]} | {said[1]} |')


if __name__ == '__main__':
    main(Path(sys.argv[1]).resolve(), *map(int, sys.argv[2:]))
