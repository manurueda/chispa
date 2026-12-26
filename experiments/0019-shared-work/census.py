#!/usr/bin/env python3
"""census.py VERB WORK [NAME...]: how much compile work do worktrees share? The README next to it says what for.

  history WORK NAME...   from Git alone: which pairs of commits to compare, and how often the dependencies change
  keys WORK NAME...      builds each commit of the pairs in a worktree of its own and writes down every compile
  cache WORK NAME...     builds the two of each pair with our cache, and reads its journal
  cost WORK NAME...      what the cache costs: the same commit without it, with it empty and with it full
  week WORK NAME...      builds a week of commits, and then nine edits, and looks at how large the store gets
  short NAME...          makes what is in `results` small enough to keep: sums, without each compile
  tables                 from what is in `results`, the tables of the README. It builds nothing

NAME is one of workloads/workloads.json, or `native`: the project in this directory whose crates have C, assembly and
odd build scripts. WORK is a directory outside of this repository. `cache`, `cost` and `week` want
CHISPA=/path/to/chispa. What comes out goes to `results`, or to $CENSUS_OUT.
"""
import datetime
import json
import os
import re
import resource
import shutil
import subprocess
import sys
import time
from collections import Counter, defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
RESULTS = Path(os.environ.get('CENSUS_OUT') or HERE / 'results')
RUST = re.search(r'^channel = "(.+)"$', (ROOT / 'rust-toolchain.toml').read_text(), re.M).group(1)
PROJECTS = json.loads((ROOT / 'workloads/workloads.json').read_text())
PROJECTS['native'] = {'args': ['--workspace']}
WEEK, YEAR = 7 * 86400, 365 * 86400
# The pull requests, from the smallest to the largest: at which part of the way each one of those that we take is.
SIZES = [0.1, 0.3, 0.5, 0.7, 0.9, 1.0]
WEEKS = 3
CODE = re.compile(r'\.rs$|(^|/)(Cargo\.(toml|lock)|build\.rs)$')
MANIFESTS = re.compile(r'(^|/)Cargo\.(toml|lock)$')


def run(words, at, env=None, check=True):
    done = subprocess.run([str(it) for it in words], cwd=at, env=env, text=True, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT, errors='replace')
    if check and done.returncode:
        raise RuntimeError(f"`{' '.join(map(str, words))}` in {at} fails:\n{done.stdout[-3000:]}")
    return done.stdout


def git(at, *words):
    return subprocess.run(['git', *words], cwd=at, check=True, text=True, capture_output=True, errors='replace').stdout


def save(name, what, found):
    RESULTS.mkdir(parents=True, exist_ok=True)
    (RESULTS / f'{name}-{what}.json').write_text(json.dumps(found, indent=1, sort_keys=True) + '\n')


def known(name, what):
    return json.loads((RESULTS / f'{name}-{what}.json').read_text())


def day(at):
    return datetime.datetime.fromtimestamp(at, datetime.timezone.utc).strftime('%Y-%m-%d')


# Where things are


def source(work, name):
    """The repository of a project, with all its history."""
    at = work / 'source' / name
    if at.exists():
        return at
    at.parent.mkdir(parents=True, exist_ok=True)
    if name == 'native':
        shutil.copytree(HERE / 'native', at)
        run(['git', 'init', '--quiet', '-b', 'main'], at)
        run(['git', 'add', '-A'], at)
        run(['git', '-c', 'user.name=census', '-c', 'user.email=census@example.invalid', 'commit', '-qm', 'native'], at)
    else:
        run(['git', 'clone', '--quiet', PROJECTS[name]['url'], at], at.parent)
        run(['git', 'checkout', '--quiet', '--detach', PROJECTS[name]['commit']], at)
    return at


def pinned(work, name):
    return PROJECTS[name].get('commit') or git(source(work, name), 'rev-parse', 'HEAD').strip()


def clean_environment():
    """As at home: Cargo does something else where CI is set, and nothing of ours is in the way."""
    left_out = ('CARGO_', 'RUSTC', 'RUSTFLAGS', 'CHISPA_', 'GIT_', 'CENSUS_')
    env = {name: value for name, value in os.environ.items() if name != 'CI' and not name.startswith(left_out)}
    return {**env, 'RUSTUP_TOOLCHAIN': RUST, 'CARGO_TERM_COLOR': 'never'}


class Worktree:
    """A commit in a directory of its own. All the paths have the same length."""
    count = 0

    def __init__(self, work, name, commit):
        Worktree.count += 1
        self.source, self.at = source(work, name), work / 'trees' / f'{Worktree.count:04}-{commit[:8]}'
        self.at.parent.mkdir(parents=True, exist_ok=True)
        run(['git', 'worktree', 'add', '--quiet', '--force', '--detach', self.at, commit], self.source)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        subprocess.run(['git', 'worktree', 'remove', '--force', str(self.at)], cwd=self.source, check=False)
        shutil.rmtree(self.at, ignore_errors=True)


def build(name, at, env):
    """Compiles all that the tests need, and says how long it took and the processor time of the whole machine."""
    run(['cargo', 'fetch', '--locked'], at, clean_environment())
    settle()
    before, started = processor(), time.time()
    said = run(['cargo', 'test', '--no-run', '--locked', '--offline', *PROJECTS[name]['args']], at, env)
    wall = time.time() - started
    settle()
    return {'wall': round(wall, 2), 'cpu': round(processor() - before, 2)}, said


def processor():
    """Seconds that the processors of this machine have worked, for anybody. Nobody else is here. A Mac does not say it
    like this, so there it is only what we have started."""
    if sys.platform == 'darwin':
        spent = resource.getrusage(resource.RUSAGE_CHILDREN)
        return spent.ru_utime + spent.ru_stime
    fields = [int(it) for it in Path('/proc/stat').read_text().split('\n')[0].split()[1:]]
    return (fields[0] + fields[1] + fields[2] + fields[5] + fields[6]) / os.sysconf('SC_CLK_TCK')


def settle():
    """Until what a build left behind has ended. Only our cache leaves anything."""
    ours = os.environ.get('CHISPA')
    for _ in range(600):
        if not ours or subprocess.run(['pgrep', '-f', ours], stdout=subprocess.DEVNULL, check=False).returncode:
            return
        time.sleep(0.2)


# From the history


def history(work, name):
    at, commit = source(work, name), pinned(work, name)
    commits = since(at, commit)
    pulls = [it for it in commits if it['pull'] and it['rust']]
    pulls.sort(key=lambda it: (it['rust'], it['commit']))
    chosen = {pulls[round(size * (len(pulls) - 1))]['commit']: None for size in SIZES} if pulls else {}
    pairs = [pair('the same', commit, commit, None)]
    for it in pulls:
        if it['commit'] in chosen:
            pairs.append(pair('a pull request', it['before'], it['commit'], it))
    pairs += weeks(commits)
    save(name, 'history', {'commit': commit, 'pairs': pairs, 'busiest': busiest(commits), 'pulls': len(pulls),
                           'commits': len(commits), 'dependencies': dependencies(at, name, commits)})


def pair(kind, before, after, it):
    return {'kind': kind, 'before': before, 'after': after, **({'rust_lines': it['rust'], 'files': it['files'],
            'at': day(it['at'])} if it else {})}


def since(at, last):
    """A year of what somebody merged, the oldest first."""
    end = int(git(at, 'show', '-s', '--format=%ct', last))
    said = git(at, 'log', '--first-parent', '-m', '--numstat', f'--since={end - YEAR - WEEK}',
               '--format=%x01%H %P%x02%ct%x02%B%x02', last)
    found = []
    for entry in said.split('\x01')[1:]:
        names, when, text, changes = entry.split('\x02')
        commit, *parents = names.split()
        rows = [line.split('\t') for line in changes.strip().split('\n') if '\t' in line]
        rust = sum(int(a) + int(b) for a, b, file in rows if file.endswith('.rs') and a != '-')
        found.append({'commit': commit, 'before': parents[0] if parents else None, 'at': int(when), 'rust': rust,
                      'files': len(rows), 'code': any(CODE.search(file) for _, _, file in rows),
                      'manifests': any(MANIFESTS.search(file) for _, _, file in rows), 'pull': is_pull(text)})
    return found[::-1]


def is_pull(text):
    """Whether it says that it was a pull request. GitHub does it in two ways, and ripgrep in another."""
    subject = text.strip().split('\n')[0]
    return bool(re.search(r'\(#\d+\)$|^Merge pull request #\d+', subject)
                or re.search(r'(?m)^(PR|Closes) .*#\d+', text))


def weeks(commits):
    """Pairs of commits that are a week apart, with something to compile in between, spread over the year."""
    last, found = commits[-1]['at'], []
    for index, it in enumerate(commits):
        old = [other for other in commits[:index] if other['at'] <= it['at'] - WEEK]
        between = commits[len(old):index + 1]
        if old and it['at'] > last - YEAR and any(other['code'] for other in between):
            total = {'rust': sum(other['rust'] for other in between), 'files': sum(other['files'] for other in between)}
            found.append(pair('a week', old[-1]['commit'], it['commit'], {**total, 'at': it['at']}))
    return [found[round(part * (len(found) - 1) / (WEEKS - 1))] for part in range(WEEKS)] if found else []


def busiest(commits):
    """The commits of the seven days with the most of them that change code."""
    code = [it for it in commits if it['code']]
    windows = [[it for it in code if first['at'] <= it['at'] < first['at'] + WEEK] for first in code]
    best = max(windows, key=len, default=[])
    if not best:
        return None
    return {'from': day(best[0]['at']), 'to': day(best[-1]['at']), 'commits': [it['commit'] for it in best]}


def dependencies(at, name, commits):
    """How often what is not from the project itself was another thing: a package, its version or its features. Cargo
    says which ones the tests need, so one that is only for another system does not count."""
    found, before = [], None
    for index, it in enumerate(commits):
        if index and not it['manifests']:
            continue
        run(['git', 'checkout', '--quiet', '--force', '--detach', it['commit']], at)
        words = ['cargo', 'tree', '--locked', '--prefix=none', '--no-dedupe', '-f', '{p} {f}', *PROJECTS[name]['args']]
        env = clean_environment()
        said = subprocess.run(words, cwd=at, env=env, text=True, capture_output=True)
        if said.returncode:
            found.append({'commit': it['commit'], 'at': it['at'], 'trouble': said.stderr.strip().split('\n')[0][:200]})
            continue
        now = {re.sub(r' \(proc-macro\)', '', line) for line in said.stdout.split('\n') if line and '(/' not in line}
        if before is not None and now != before:
            gone, new = before - now, now - before
            found.append({'commit': it['commit'], 'at': it['at'], 'day': day(it['at']), 'of': len(now),
                          'changed': len({line.split()[0] for line in gone | new}),
                          'only_features': only_features(gone, new)})
        before = now
    run(['git', 'checkout', '--quiet', '--force', '--detach', commits[-1]['commit']], at)
    looked = sum(it['manifests'] for it in commits)
    return {'looked': looked, 'changes': found, 'from': day(commits[0]['at']), 'to': day(commits[-1]['at']),
            'packages': len(before or [])}


def only_features(gone, new):
    versions = lambda lines: {tuple(line.split()[:2]) for line in lines}
    return versions(gone) == versions(new)


# Every compile, written down


def keys(work, name):
    done = {}
    for commit, again in to_build(work, name):
        for how in ('come', 'neutral'):
            done[f'{commit}{" again" if again else ""} {how}'] = recorded(work, name, commit, how)
            save(name, 'units', done)


def to_build(work, name):
    if name == 'native':
        return [(pinned(work, name), False), (pinned(work, name), True)]
    commits = dict.fromkeys(it[end] for it in known(name, 'history')['pairs'] for end in ('before', 'after'))
    return [(it, False) for it in commits] + [(pinned(work, name), True)]


def recorded(work, name, commit, how):
    """Builds a commit, and what each compile of it was. Without what rustc remembers, because with that the same crate
    has other names inside each time, and its bytes say nothing."""
    log = work / 'log'
    shutil.rmtree(log, ignore_errors=True)
    log.mkdir(parents=True)
    with Worktree(work, name, commit) as tree:
        env = {**clean_environment(), 'RUSTC_WRAPPER': str(HERE / 'record.py'), 'CARGO_INCREMENTAL': '0',
               'CENSUS_TREE': str(tree.at), 'CENSUS_LOG': str(log)}
        if how == 'neutral':
            env['CENSUS_NEUTRAL'] = '1'
        try:
            took, trouble = build(name, tree.at, env)[0], None
        except RuntimeError as error:
            took, trouble = {}, str(error)[-1500:]
        file = log / 'units.jsonl'
        units = [json.loads(line) for line in file.read_text().splitlines()] if file.exists() else []
        print(name, commit[:8], how, took, len(units), trouble or '', flush=True)
        return {**took, 'trouble': trouble, 'units': [named(it, str(tree.at)) for it in units if not it.get('failed')]}


def named(unit, tree):
    """What the comparison needs of a compile."""
    script, there = unit['kind'] == 'run', lambda text: text.replace(tree, '.')
    # What a compile has read of its variables is in what comes out, unless there is no worktree in that.
    inside = lambda value: value if unit['holds'] and not script else there(value)
    parts = {
        'told': [there(it) for it in unit['told']], 'sources': unit['sources'], 'natives': unit['natives'],
        'variables': {it: inside(value) for it, value in unit['variables'].items()}, 'externs': unit['externs'],
        'names': unit['names'],
    }
    come = [unit['cwd'], unit['told'], unit['variables'], unit['externs'], unit['names'], unit['sources'],
            unit['natives']]
    return {
        **{it: unit[it] for it in ('package', 'version', 'own', 'crate', 'kind', 'test', 'cost', 'holds')},
        'come': short(come), 'neutral': short(parts), 'parts': {it: short(value) for it, value in parts.items()},
        'out': unit['out'], 'variables': {it: short(value) for it, value in parts['variables'].items()},
    }


def short(value):
    import hashlib
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()[:12]


# With our cache


def with_cache(work, tree, store):
    return {**clean_environment(), 'RUSTC_WRAPPER': os.environ['CHISPA'], 'CHISPA_CACHE_DIR': str(store),
            'CHISPA_HOME': str(work / 'home'), 'CHISPA_UPDATE': 'off'}


def journal(store, skip=0):
    files = [store / it for it in ('journal.old', 'journal') if (store / it).exists()]
    lines = [line for file in files for line in file.read_text().splitlines()]
    return [json.loads(line) for line in lines[skip:]]


def told(entry, tree):
    """A line of the journal, without the directories of this machine."""
    hide = lambda text: text and text.replace(str(tree), '.')
    return {**{it: entry.get(it) for it in ('what', 'outcome', 'cost', 'took', 'waited', 'resumed')},
            'own': str(entry['here']).startswith(str(tree)), 'why': hide(entry['why']),
            'unshared': hide(entry['unshared'])}


def cache(work, name):
    found = []
    # Without a history, one commit in two worktrees.
    has_history = (RESULTS / f'{name}-history.json').exists()
    pairs = known(name, 'history')['pairs'] if has_history else [pair('the same', *[pinned(work, name)] * 2, None)]
    for it in pairs:
        store, row = work / 'store', dict(it)
        shutil.rmtree(store, ignore_errors=True)
        try:
            for end in ('before', 'after'):
                with Worktree(work, name, it[end]) as tree:
                    seen = len(journal(store))
                    row[f'{end}_took'], _ = build(name, tree.at, with_cache(work, tree.at, store))
                    row[f'{end}_journal'] = [told(entry, tree.at) for entry in journal(store, seen)]
                    row[f'{end}_store'] = size(store)
        except RuntimeError as error:
            row['trouble'] = str(error)[-1500:]
        print(name, it['kind'], it['after'][:8], row.get('before_took'), row.get('after_took'), row.get('trouble', ''),
              flush=True)
        found.append(row)
        save(name, 'cache', found)


def cost(work, name):
    found, store, commit = [], work / 'store', pinned(work, name)
    for block in range(3):
        for how in ('without', 'empty', 'full'):
            if how == 'empty':
                shutil.rmtree(store, ignore_errors=True)
            with Worktree(work, name, commit) as tree:
                seen = len(journal(store))
                env = clean_environment() if how == 'without' else with_cache(work, tree.at, store)
                took, _ = build(name, tree.at, env)
                entries = [] if how == 'without' else [told(entry, tree.at) for entry in journal(store, seen)]
            print(name, block, how, took, len(entries), flush=True)
            found.append({'block': block, 'how': how, **took, 'journal': entries})
            save(name, 'cost', found)


def size(folder):
    """What a directory takes on the disk, in MB."""
    return round(int(run(['du', '-sk', folder], '/').split()[0]) / 1024, 1)


def week(work, name):
    store = work / 'store'
    shutil.rmtree(store, ignore_errors=True)
    found = {'commits': [], 'edits': []}
    for commit in known(name, 'history')['busiest']['commits']:
        with Worktree(work, name, commit) as tree:
            row = {'commit': commit}
            try:
                row.update(build(name, tree.at, with_cache(work, tree.at, store))[0])
            except RuntimeError as error:
                row['trouble'] = str(error)[-1500:]
            row.update(store=size(store), target=size(tree.at / 'target') if (tree.at / 'target').exists() else 0)
        print(name, row, flush=True)
        found['commits'].append(row)
        save(name, 'week', found)
    shutil.rmtree(store, ignore_errors=True)
    with Worktree(work, name, pinned(work, name)) as tree:
        env = with_cache(work, tree.at, store)
        build(name, tree.at, env)
        found['before_edits'] = size(store)
        for number in range(1, 10):
            patch = ROOT / 'workloads' / name / f'E{number}.patch'
            run(['git', 'apply', '--index', patch], tree.at)
            took, _ = build(name, tree.at, env)
            found['edits'].append({'edit': f'E{number}', **took, 'store': size(store)})
            print(name, found['edits'][-1], flush=True)
            run(['git', 'reset', '--quiet', '--hard'], tree.at)
            build(name, tree.at, env)
            found['edits'][-1]['store_after_undoing'] = size(store)
            save(name, 'week', found)


# What it says


def what(unit):
    return (unit['package'], unit['crate'], unit['kind'], unit['test'])


def reason(unit, others):
    """Why nobody has what a compile asks for, if one can go by all but the paths."""
    alike = [it for it in others if what(it) == what(unit)]
    if not alike:
        return 'there was no such crate, program or test'
    same = [it for it in alike if it['version'] == unit['version']]
    if not same:
        return 'another version of the package'
    near = max(same, key=lambda it: sum(it['parts'][part] == unit['parts'][part] for part in unit['parts']))
    parts = ('sources', 'told', 'natives', 'variables', 'externs', 'names')
    other = [part for part in parts if near['parts'][part] != unit['parts'][part]]
    words = {'sources': 'its own source', 'told': 'its features or options', 'natives': 'what its build script made',
             'variables': 'the variable ' + ', '.join(differ(unit['variables'], near['variables'])),
             'externs': 'only something below it', 'names': 'only something below it'}
    return words[other[0]] if other else 'nothing'


def differ(one, two):
    return sorted(it for it in {*one, *two} if one.get(it) != two.get(it))


def compare(before, after):
    """How much of the work of a build somebody had done in another one, by each of the three keys."""
    come, neutral = ({it[key] for it in before[key]['units']} for key in ('come', 'neutral'))
    made = {short(it['out']) + str(what(it)) for it in before['neutral']['units']}
    row = {'total': 0, 'come': 0, 'neutral': 0, 'ideal': 0, 'units': 0, 'groups': defaultdict(Counter),
           'why': Counter(), 'only_paths': Counter(), 'other_bytes': Counter(), 'spared': Counter()}
    # Each key is looked for in the build that was made for it. The weight is that of the same build for all.
    of_come = defaultdict(list)
    for it in after['come']['units']:
        of_come[what(it) + (it['version'], it['parts']['told'], it['parts']['names'])].append(it['come'])
    for it in after['neutral']['units']:
        group = 'build scripts at work' if it['kind'] == 'run' else 'the project' if it['own'] else 'others'
        twins = of_come[what(it) + (it['version'], it['parts']['told'], it['parts']['names'])]
        same_bytes = short(it['out']) + str(what(it)) in made
        # What was made from the same can be used, also if it never comes out the same.
        hits = {'come': bool(twins) and twins.pop() in come, 'neutral': it['neutral'] in neutral,
                'ideal': it['neutral'] in neutral or same_bytes}
        row['total'] += it['cost']
        row['units'] += 1
        row['groups'][group]['total'] += it['cost']
        row['groups'][group]['units'] += 1
        for key, hit in hits.items():
            row[key] += it['cost'] * hit
            row['groups'][group][key] += it['cost'] * hit
        if not hits['neutral']:
            row['why'][reason(it, before['neutral']['units'])] += it['cost']
        if hits['neutral'] and not hits['come']:
            row['only_paths'][group if group != 'others' else f"others: {it['package']}"] += it['cost']
        if hits['neutral'] and not same_bytes:
            row['other_bytes'][' '.join(what(it)[:3])] += it['cost']
        if hits['ideal'] and not hits['neutral']:
            row['spared'][reason(it, before['neutral']['units'])] += it['cost']
    return row


def compared(name):
    units = known(name, 'units')
    of = lambda commit: {how: units.get(f'{commit} {how}') for how in ('come', 'neutral')}
    if name == 'native':
        commit = next(iter(units)).split()[0]
        pairs = [pair('the same', commit, commit, None)]
    else:
        pairs = known(name, 'history')['pairs']
    for it in pairs:
        before, after = of(it['before']), of(it['after'] + (' again' if it['kind'] == 'the same' else ''))
        if any(not side or side['trouble'] for both in (before, after) for side in both.values()):
            yield it, None
        else:
            yield it, compare(before, after)


def tables():
    share = lambda part, of: f'{100 * part / (of or 1):.0f}%'
    keys = ('come', 'neutral', 'ideal')
    shares = lambda sums: ', '.join(f"{key} {share(sums.get(key, 0), sums['total'])}" for key in keys)
    for name in PROJECTS:
        for it in known(name, 'keys') if (RESULTS / f'{name}-keys.json').exists() else []:
            row = it['sums']
            print(f"\n{name}, {it['kind']}, {it['after'][:8]}, {it.get('rust_lines')} lines of Rust, "
                  f"{it.get('files')} files")
            if not row:
                print('  one of the two does not build')
                continue
            print(f"  {row['total'] / 1000:.1f} s, {row['units']} units: {shares(row)}")
            for group, sums in sorted(row['groups'].items()):
                print(f"    {group}: {sums['total'] / 1000:.1f} s, {sums['units']} units, {shares(sums)}")
            for title in ('why', 'only_paths', 'other_bytes', 'spared'):
                most = Counter(row[title]).most_common(6)
                print(f'    {title}: ' + '; '.join(f"{why} {share(ms, row['total'])}" for why, ms in most))
        if (RESULTS / f'{name}-bytes.json').exists():
            print_bytes(name)
        if (RESULTS / f'{name}-cache.json').exists():
            for it in known(name, 'cache'):
                print_cache(name, it)
        if (RESULTS / f'{name}-cost.json').exists():
            print_cost(name)
        if (RESULTS / f'{name}-week.json').exists():
            found = known(name, 'week')
            stores = ', '.join(str(it['store']) for it in found['commits'])
            targets = sum(it['target'] for it in found['commits'])
            print(f'\n{name}, a week: {stores} MB; the targets {targets:.0f} MB')
            edits = ', '.join(f"{it['edit']} {it['store']}" for it in found['edits'])
            print(f"  edits, from {found.get('before_edits')} MB: {edits}")


def short_journal(entries):
    """The sums of a stretch of the journal. What failed is a question of a build script to the compiler."""
    work = [it for it in entries if it['outcome'] in ('Kept', 'Tied', 'Alone', 'Failed')]
    reused = [it for it in entries if it['outcome'] == 'Reused']
    took = sorted(it['took'] - sum((it['waited'] or {}).values()) for it in reused)

    def by(field):
        sums = defaultdict(lambda: [0, 0])
        for it in work:
            if it[field]:
                sums[it[field]][0] += it['cost']
                sums[it[field]][1] += 1
        return sorted(([text, *both] for text, both in sums.items()), key=lambda it: -it[1])
    return {'outcomes': Counter(it['outcome'] for it in entries), 'saved': sum(it['cost'] for it in reused),
            'spent': sum(it['cost'] for it in work), 'resumed': sum(bool(it['resumed']) for it in entries),
            'middle_took': took[len(took) // 2] if took else None, 'why': by('why'), 'unshared': by('unshared')}


def shorten(name):
    for what, fields in (('cache', ('before_journal', 'after_journal')), ('cost', ('journal',))):
        if (RESULTS / f'{name}-{what}.json').exists():
            rows = known(name, what)
            for row in rows:
                row.update({it: short_journal(row[it]) for it in fields if isinstance(row.get(it), list)})
            save(name, what, rows)
    if (RESULTS / f'{name}-units.json').exists():
        save(name, 'keys', [{**it, 'sums': row} for it, row in compared(name)])
        if name == 'native':
            save(name, 'bytes', bytes_of(name))
        (RESULTS / f'{name}-units.json').unlink()


def print_cache(name, it):
    before, after = it.get('before_journal'), it.get('after_journal')
    print(f"\n{name} with the cache, {it['kind']}, {it['after'][:8]}, {it.get('rust_lines')} lines of Rust")
    if not after or it.get('trouble'):
        print('  one of the two does not build')
        return
    both = after['saved'] + after['spent']
    print(f"  the journal: saved {after['saved'] / 1000:.1f} s, spent {after['spent'] / 1000:.1f} s: "
          f"{100 * after['saved'] / (both or 1):.0f}%. {after['resumed']} resumed, {dict(after['outcomes'])}")
    print(f"  the machine: the first {it['before_took']}, the second {it['after_took']}")
    for field, side in (('why', after), ('unshared', before)):
        for text, ms, times in side[field][:8]:
            print(f'    {field}: {ms / 1000:.1f} s, {times}: {text}')


def print_cost(name):
    print(f'\n{name}, what the cache costs')
    for it in known(name, 'cost'):
        there = it['journal']
        print(f"  {it['how']}: {it['wall']} s, processor {it['cpu']} s, {sum(there['outcomes'].values())} units, "
              f"{there['outcomes'].get('Reused', 0)} reused, {there['middle_took']} ms each")


def bytes_of(name):
    """What comes out of each compile and script of a commit in two worktrees: is it the same, as it comes and without
    paths? This is experiment 0001 again."""
    units, found = known(name, 'units'), {}
    commit = next(iter(units)).split()[0]
    for how in ('come', 'neutral'):
        sides = [defaultdict(list), defaultdict(list)]
        for side, key in zip(sides, (f'{commit} {how}', f'{commit} again {how}')):
            for it in units[key]['units']:
                side[what(it) + (it['version'], it['parts']['told'], *sorted(it['parts']['names']))].append(it['out'])
        same, other = Counter(), []
        for key, outs in sides[0].items():
            for one, two in zip(outs, sides[1].get(key, [])):
                kind = 'scripts' if key[2] == 'run' else 'compiles'
                same[kind] += 1
                same[f'{kind}, the same'] += one == two
                if one != two:
                    files = differ(one, two)
                    other.append([key[0], key[1], key[2], len(files), len(one), files[:6]])
        found[how] = {'counts': same, 'other': sorted(other)}
    return found


def print_bytes(name):
    print(f'\n{name}: what comes out in two worktrees')
    for how, both in known(name, 'bytes').items():
        print(f"  {how}: {both['counts']}")
        for package, crate, kind, files, of, names in both['other']:
            print(f"    {package} {crate} {kind}: {files} of {of}: {', '.join(it.split('/')[-1] for it in names)}")


def main(words):
    verbs = {'history': history, 'keys': keys, 'cache': cache, 'cost': cost, 'week': week}
    if words == ['tables']:
        return tables()
    if words[:1] == ['short'] and not set(words[1:]) - set(PROJECTS):
        return [shorten(name) for name in words[1:]]
    if len(words) < 3 or words[0] not in verbs or set(words[2:]) - set(PROJECTS):
        sys.exit(__doc__)
    work = Path(words[1]).resolve()
    if work == ROOT or ROOT in work.parents:
        sys.exit(f'{work} is inside of this repository')
    for name in words[2:]:
        verbs[words[0]](work, name)


if __name__ == '__main__':
    main(sys.argv[1:])
