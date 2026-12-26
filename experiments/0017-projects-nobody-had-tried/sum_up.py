#!/usr/bin/env python3
"""Reads the NAME.json of try_project.py and prints what the README says: sum_up.py FOLDER"""
import json
import sys
from collections import defaultdict
from pathlib import Path

results = [json.loads(path.read_text()) for path in sorted(Path(sys.argv[1]).rglob('*.json')) if '"steps"' in path.read_text()]
HERE = f'experiments/{Path(__file__).resolve().parent.name}'
SHARED = ('Reused', 'Linked')

print('| Project | Compiles | Reused in the second worktree | By processor time | Tests | Differences |\n|---|---:|---:|---:|---:|---:|')
for result in results:
    rows = [row for row in result.get('shared', {}).get('same', []) if row['outcome'] != 'Failed']
    times, cpu = sum(row['times'] for row in rows), sum(row['cpu'] for row in rows)
    reused = [row for row in rows if row['outcome'] in SHARED]
    tests = sum(next(iter(result.get('tests_of', [])), {}).get('stock', {}).values())
    share = f"{100 * sum(row['cpu'] for row in reused) / cpu:.0f}%" if cpu else ''
    print(f"| {result['project']} | {times:,} | {sum(row['times'] for row in reused):,} | {share} | {tests:,} | {len(result['differences'])} |")

for version in ('same', 'parent', 'new number'):
    reasons = defaultdict(dict)
    for result in results:
        rows = [row for row in result.get('shared', {}).get(version, []) if row['outcome'] != 'Failed']
        cpu = sum(row['cpu'] for row in rows) or 1
        for row in rows:
            if row['outcome'] not in SHARED:
                reason = row['unshared'] or row['why'] or row['outcome']
                times, share = reasons[reason].get(result['project'], (0, 0))
                reasons[reason][result['project']] = (times + row['times'], share + 100 * row['cpu'] / cpu)
    print(f'\nNot reused in `{version}`, with its part of the processor time of all compiles\n')
    for reason, by in sorted(reasons.items(), key=lambda it: -sum(share for _, share in it[1].values())):
        print(f'- {reason}: ' + ', '.join(f'{name} {share:.0f}% ({times})' for name, (times, share) in by.items()))

for result in results:
    print(f"\n### {result['project']}\n\n```console\npython3 {HERE}/try_project.py {result['project']} --commit {result['commit']}\n```\n")
    for file in result.get('files', []):
        print(f"- {file['version']}: {file['the same']:,} files of {file['files']:,} are the same, plain Cargo or a second build does not repeat "
              f"{file['not repeated without us either']}, {file['only ours']} differ")
    for test in result.get('unstable', []):
        print('- a test that changes its mind:', test)
    for trouble in result['trouble']:
        print('- not ours:', trouble[:600])
    for difference in result['differences']:
        print('- **different**:', difference['kind'], difference['version'], str(difference['what'])[:300])
