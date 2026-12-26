#!/usr/bin/env python3
"""How long people wait for their answer before and after something changed in Chispa, as a table.

  before_and_after.py BEFORE.jsonl AFTER.jsonl [--first]

Both are samples of `chispa-bench` with the same steps. Each figure is the median of all blocks but the first one, which
only warms the machine up. With `--first` it is that block alone. Where several clients work at once it is the one that
waits longest."""
import collections
import json
import statistics
import sys

SETUPS = {
    'cargo-test': 'Plain Cargo',
    'cargo-test-with-our-cache': 'Cargo with our cache',
    'chispa-test': '`chispa test`',
}


def waits(file, is_first):
    """By setup and step, in order: how long whoever asked waited in each block."""
    longest = collections.defaultdict(dict)
    with open(file) as lines:
        samples = [json.loads(line) for line in list(lines)[1:]]
    for it in samples:
        if it['warmup'] == is_first:
            blocks = longest[it['setup'], it['step']]
            blocks[it['block']] = max(blocks.get(it['block'], 0), it['latency_s'])
    return longest


def main():
    files = [waits(file, '--first' in sys.argv) for file in sys.argv[1:3]]
    steps = list(dict.fromkeys(step for _, step in files[1]))
    print('| |' + ''.join(f' {name}, before | After |' for name in SETUPS.values()))
    print('|---|' + '---:|---:|' * len(SETUPS))
    for step in steps:
        cells = (list(file[setup, step].values()) for setup in SETUPS for file in files)
        print(f'| {step} | ' + ' | '.join(f'{statistics.median(it):.2f}' if it else '' for it in cells) + ' |')
    for name, file in zip(('Before', 'After'), files):
        blocks = (f'{len(file[setup, steps[-1]])} of {setup}' for setup in SETUPS)
        print(f'\n{name}, blocks: ' + ', '.join(blocks))


if __name__ == '__main__':
    main()
