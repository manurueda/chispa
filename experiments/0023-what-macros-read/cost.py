#!/usr/bin/env python3
"""cost.py MEASURE WORK [NAME...]: what does it cost to look into each compiler? Only for a Mac.

MEASURE is the program of `cargo build --release -p chispa-witness --example measure`, and WORK is where
scripts/workloads.py has fetched the pinned projects. It builds the tests of each one from nothing, and compiles each
crate five times with our library inside and five without it, in turns. The output goes to `out/cost-NAME.json`, with a
line for each crate.
"""
import json
import os
import statistics
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent.parent / 'scripts'))
from workloads import PROJECTS, RUST  # noqa: E402

LEFT_OUT = ('CI', 'CARGO_BUILD_', 'CARGO_INCREMENTAL', 'CARGO_PROFILE_', 'DYLD_', 'RUSTC', 'RUSTFLAGS')


def compile_all(name, work, measure, file):
    clean = {name: it for name, it in os.environ.items() if not name.startswith(LEFT_OUT)}
    clean |= {'CARGO_TARGET_DIR': str(work / f'{name}-cost'), 'CARGO_BUILD_JOBS': '2', 'CARGO_INCREMENTAL': '0',
              'RUSTC_WRAPPER': str(measure), 'MEASURED': str(file), **PROJECTS[name]['env']}
    build = ['cargo', f'+{RUST}', 'test', '--no-run', '--locked', '--offline', *PROJECTS[name]['args']]
    subprocess.run(build, cwd=work / name, env=clean, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def said(crates, at):
    """What a crate takes without us and how much more with us, in the middle, for the wait (0) or the processor (1)."""
    middle = [[statistics.median(it[at] for it in crate[way]) for way in ('without', 'with')] for crate in crates]
    more = sorted(with_us - without for without, with_us in middle)
    tenth = len(more) // 10
    return [f'{statistics.median(without for without, _ in middle):.0f}',
            f'{statistics.median(more):.1f} ({more[tenth]:.1f} to {more[-1 - tenth]:.1f})',
            f'{sum(more) / sum(without for without, _ in middle):.1%}']


def main(measure, work, *names):
    out = Path('out').resolve()
    out.mkdir(exist_ok=True)
    print('| | Crates | Wait, ms | More with us | Of all | Processor, ms | More with us | Of all |')
    print('|---|---:|---:|---:|---:|---:|---:|---:|')
    for name in names or ['hexyl', 'ripgrep']:
        file = out / f'cost-{name}.json'
        file.unlink(missing_ok=True)
        compile_all(name, Path(work).resolve(), Path(measure).resolve(), file)
        crates = [json.loads(it) for it in file.read_text().splitlines()]
        print(f'| {name} | {len(crates)} | {" | ".join(said(crates, 0) + said(crates, 1))} |')


if __name__ == '__main__':
    main(*sys.argv[1:])
