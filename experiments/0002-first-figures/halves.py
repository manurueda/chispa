#!/usr/bin/env python3
"""halves.py [FILE...]: does the benchmark agree with itself? Two halves of one run, with the same setup in both.

For each step it cuts the blocks into two halves in every way there is, and says by how much the middle wait of one is
apart from that of the other. Without a FILE it takes those of `results`. What takes less than 0.1 s is left out.
"""
import json
import statistics
import sys
from collections import defaultdict
from itertools import combinations
from pathlib import Path


def apart(waits):
    """How far apart the two halves are, in every way to cut them. The longest wait of each block is what counts."""
    half = len(waits) // 2
    for some in combinations(waits, half):
        rest = [waits[it] for it in waits if it not in some]
        yield abs(statistics.median(waits[it] for it in some) / statistics.median(rest) - 1)


def main(files):
    print('| | Setup | Blocks | The step in the middle | The worst step |\n|---|---|---:|---:|---:|')
    for file in files:
        steps = defaultdict(lambda: defaultdict(list))
        for row in map(json.loads, file.read_text().splitlines()[1:]):
            if not row['warmup'] and (row['latency_s'] or 0) > 0.1:
                steps[row['setup'], row['step']][row['block']].append(row['latency_s'])
        for setup in sorted({setup for setup, _ in steps}):
            waits = [{block: max(it) for block, it in blocks.items()} for (whose, _), blocks in steps.items()
                     if whose == setup]
            blocks = max(map(len, waits))
            middle = [statistics.median(apart(it)) for it in waits if len(it) == blocks]
            print(f'| {file.stem} | {setup} | {blocks} | {statistics.median(middle):.1%} | {max(middle):.1%} |')


if __name__ == '__main__':
    here = Path(__file__).resolve().parent / 'results'
    main([Path(it) for it in sys.argv[1:]] or [here / f'{it}.jsonl' for it in ('hexyl', 'ripgrep', 'helix')])
