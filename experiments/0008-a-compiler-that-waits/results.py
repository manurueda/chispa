"""results.py OUT RESULTS [WHERE]: what job.sh has written, as one JSON file with only the figures. `gain.txt` is there
if somebody has measured what it gives to go on before rustc has ended. WHERE says on which machine, and when."""
import json
import os
import re
import sys

out, to = sys.argv[1:3]
WHERE = ' '.join(sys.argv[3:]) or 'ubuntu-latest of GitHub Actions, x86_64, 4 cores, 24 December 2026'
FIGURE = r'(-?[\d.]+) \((-?[\d.]+) to (-?[\d.]+)\)'


def figure(it):
    return dict(zip(('median', 'p10', 'p90'), map(float, it)))


life = {}
for line in open(f'{out}/life.txt'):
    found = re.match(rf'(.*?)\s+{FIGURE}, n=(\d+)$', line)
    life[found[1]] = figure(found.groups()[1:4]) | {'n': int(found[5])}

edits, case, who = {}, None, None
for line in open(f'{out}/edit.txt'):
    if line.startswith('==='):
        case = edits.setdefault(line[4:].strip(), {})
        continue
    if not line.startswith(' '):
        who = case.setdefault(line[:45].strip(), {})
    for name, *it in re.findall(rf'(metadata|after link|link|exit|processor)\s+{FIGURE}', line):
        if float(it[0]):
            who[name.replace(' ', '_')] = figure(it)
    found = re.search(r'(\d+) MB, n=(\d+), (\d+) failed', line)
    if found:
        who |= dict(zip(('most_mb', 'n', 'failed'), map(int, found.groups())))

passes = {}
for line in open(f'{out}/passes.txt'):
    if not line.startswith(' '):
        name, rest = line.split(':', 1)
        found = re.search(rf'{FIGURE}, n=(\d+)', rest)
        now = passes[name] = {'whole': figure(found.groups()[:3]) | {'n': int(found[4])}, 'passes': {}}
        continue
    found = re.match(rf'\s+(\S+)\s+{FIGURE}', line)
    now['passes'][found[1]] = figure(found.groups()[1:4])

# Those that are not a part of another one, so that they can be added up.
GROUPS = {
    'reading, macros and names': ['parse_crate', 'macro_expand_crate', 'resolve_crate', 'drop_ast'],
    'types, borrows and other checks': ['misc_checking_1', 'type_check_crate', 'MIR_borrow_checking', 'misc_checking_3'],
    'metadata and code': ['generate_crate_metadata', 'codegen_crate', 'finish_ongoing_codegen'],
    'saving what it remembers': ['serialize_dep_graph', 'serialize_work_products', 'incr_comp_finalize_session_directory'],
    'the linker': ['run_linker'],
}
for now in passes.values():
    whole = now['whole']['median']
    of = lambda names: sum(now['passes'].get(it, {'median': 0})['median'] for it in names)
    where = {'start and end': whole - now['passes']['total']['median']} | {it: of(names) for it, names in GROUPS.items()}
    now['where'] = {it: round(ms, 1) for it, ms in where.items()} | {'the rest': round(whole - sum(where.values()), 1)}

going_on = {}
if os.path.exists(f'{out}/gain.txt'):
    for line in open(f'{out}/gain.txt'):
        if found := re.match(rf'(\S.*?)\s+(base|new)\s+(less than.*?:)?\s*{FIGURE.replace(")$", "")[:-2]}, n=(\d+)\)', line):
            what = 'less, pair by pair' if found[3] else {'base': 'waits', 'new': 'goes on'}[found[2]]
            if not (found[3] and found[2] == 'base'):
                going_on.setdefault(found[1], {})[what] = figure(found.groups()[3:6]) | {'n': int(found[7])}

waiting = {}
for line in open(f'{out}/waiting.txt'):
    if found := re.match(r'(\d+) that wait', line):
        now = waiting[found[1]] = {'own_kb': []}
    elif found := re.search(r'only its own (\d+) written', line):
        now['own_kb'].append(int(found[1]))
    elif found := re.search(FIGURE, line):
        now['until_all_wait'] = figure(found.groups())

same = open(f'{out}/same.txt').read()
compared = re.findall(r'^\S+, edit \d+, loaded: (\w+), status (\d+) and (\d+)', same, re.M)
kinds = {}
for loaded, _, _ in compared:
    kinds.setdefault(loaded, 0)
    kinds[loaded] += 1
different = {}
for part in re.split(r'^(?=\S+, edit)', same, flags=re.M):
    head = re.match(r'\S+, edit \d+, loaded: (\w+)', part)
    if head:
        for file in set(re.findall(r'only the \w+:\s+\S*/([^/ ]+) ', part)):
            kind = 'library (.rlib)' if file.endswith('.rlib') else file
            different.setdefault(head[1], {}).setdefault(kind, 0)
            different[head[1]][kind] += 1
json.dump({
    'unit': 'milliseconds, unless the name says another one; the median and the 10th and 90th percentiles',
    'rustc': 'rustc 1.100.1', 'where': WHERE,
    'life': life, 'waiting': waiting, 'edits': edits, 'passes': passes,
    'whole chispa test, waiting for the end of rustc or not': going_on,
    'same': {'compared (loaded before: how many)': kinds, 'what was different, and in how many': different,
             'all ended well': all(it[1] == it[2] == '0' for it in compared)},
}, open(to, 'w'), indent=1)
