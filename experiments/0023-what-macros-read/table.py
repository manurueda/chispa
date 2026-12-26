#!/usr/bin/env python3
"""table.py WORK OUT: makes the lists of this experiment from what `run.sh` leaves in WORK.

It reads the lines of the spy (`spy`), the journal of the cache after each folder (`journal-1`, `journal-2`), what came out of
each macro when it ran twice (`twice-1`, `twice-2`), who was asked (`subjects.json`) and where everything was (`about.json`).

It leaves in OUT the same lines without the paths of this machine, and `table.md`. It ends with an error if the machine
should have seen what macros do and did not see it in `macro-control-everything`, whose macro does one thing of each kind.
"""
import collections
import json
import os
import re
import sys
from pathlib import Path

# The kinds, in the order in which they are shown.
FILE, LIST, THERE, ABSENT = 'a file', 'the list of a folder', 'whether it is there', 'a file that is not there'
VARIABLE, PROGRAM, DATE = 'a variable', 'a program', 'the date'
NETWORK, CHANCE, MACHINE = 'the network', 'chance', 'the machine'
WRITES, PLACE, UNSEEN = 'writes', 'where it is', 'and something that we cannot follow'
KINDS = [FILE, LIST, THERE, ABSENT, VARIABLE, PROGRAM, DATE, NETWORK, CHANCE, MACHINE, WRITES, PLACE, UNSEEN]
# What `macro-control-everything` does.
CONTROL = {FILE, LIST, ABSENT, VARIABLE, PROGRAM, DATE, NETWORK, CHANCE}
CONTROLS = ('macro_control_everything', 'macro_control_nothing')

# What Cargo tells rustc and the scripts, and so nobody has to say that they read it.
OF_CARGO = re.compile(r'CARGO|CARGO_(PKG|MANIFEST|CFG|FEATURE)_.*|CARGO_(CRATE_NAME|BIN_NAME|PRIMARY_PACKAGE|TARGET_TMPDIR|'
                      r'RUSTC_CURRENT_DIR|ENCODED_RUSTFLAGS|MAKEFLAGS)|DEP_.*|OUT_DIR|TARGET|HOST|PROFILE|DEBUG|OPT_LEVEL|'
                      r'NUM_JOBS|RUSTC|RUSTDOC|RUSTC_LINKER|MAKEFLAGS|MFLAGS')
CALLS_THE_NETWORK = re.compile(r'in the network$|^connects to|connection|address|^asks how this machine is connected|'
                               r'^uses the network|^calls `(getaddrinfo|gethostby|res_|dns_|nw_|connectx)')


class Names:
    """Says every path in the same way in each folder and on each machine."""

    def __init__(self, about):
        here = about['place']
        pairs = [(f'{here}/worktrees/{it}/target', '<target>') for it in ('one', 'two')]
        pairs += [(f'{here}/worktrees/{it}', '<worktree>') for it in ('one', 'two')]
        pairs += [(f'{here}/cargo/registry/src/{it}', '<downloads>') for it in about['registries']]
        pairs += [(f'{here}/tmp', '<temporary>'), (f'{here}/home', '<home>'), (here, '<place>'),
                  (about['toolchain'], '<toolchain>')]
        pairs += [(it, '<xcode>') for it in (about.get('developer'), '/Library/Developer/CommandLineTools') if it]
        # The folders above: a macro that goes up looks in each one.
        above = Path(here).parent
        while above != above.parent:
            pairs.append((str(above), '<above>'))
            above = above.parent
        # macOS says the same path in two ways.
        for path, name in list(pairs):
            if path.startswith('/private/'):
                pairs.append((path.removeprefix('/private'), name))
        self.pairs = [(re.compile(re.escape(path) + r'(?=$|[^\w.-])'), name)
                      for path, name in sorted(set(pairs), key=lambda it: -len(it[0]))]
        # A machine called Mac is not a secret, and the word is in the table.
        self.private = [re.compile(r'(?<!\w)' + re.escape(it)) for it in about['private'] if len(it) > 4]

    def of(self, text):
        for path, name in self.pairs:
            text = path.sub(name, text)
        text = re.sub(r'/(Users|home)/[^/\s"\']+', '<home>', text)
        # Cargo gives every folder of the target directory a number.
        return re.sub(r'\b[0-9a-f]{16}\b', '…', text)

    def everywhere(self, what):
        if isinstance(what, str):
            return self.of(what)
        if isinstance(what, list):
            return [self.everywhere(it) for it in what]
        if isinstance(what, dict):
            return {self.of(name): self.everywhere(it) for name, it in what.items()}
        return what

    def leaks(self, text):
        return [line for line in text.split('\n') if any(it.search(line) for it in self.private)]


def absolute(path, folder):
    return os.path.normpath(os.path.join(folder, path))


def is_in(path, folder):
    return bool(folder) and (path == folder or path.startswith(folder.rstrip('/') + '/'))


class Looked:
    """What somebody looked at: all of it, and what nobody was told of. Both are pairs of a kind and a name."""

    def __init__(self):
        self.all, self.hidden, self.own = set(), set(), set()
        self.is_seen = self.has_worked = False
        self.said_something = False

    def add(self, kind, name, is_told=False):
        self.all.add((kind, name))
        if not is_told:
            self.hidden.add((kind, name))

    def join(self, other):
        for name in ('all', 'hidden', 'own'):
            getattr(self, name).update(getattr(other, name))
        self.is_seen |= other.is_seen
        self.has_worked |= other.has_worked
        self.said_something |= other.said_something


def trouble(looked, why):
    """Something that stops the cache, in the words of its libraries."""
    program = re.match(r'runs (.*), which nobody can look into$', why)
    if program:
        looked.add(PROGRAM, program[1])
    elif why == 'asks for the time':
        looked.add(DATE, DATE)
    elif CALLS_THE_NETWORK.search(why):
        looked.add(NETWORK, why)
    else:
        looked.add(UNSEEN, why)


def of_crate(line, about):
    """What the macros of a crate looked at."""
    looked, seen = Looked(), line['seen']
    looked.is_seen, looked.has_worked = line['is_watched'], line['has_worked']
    here = line['here'] or '/'
    files = {absolute(it, here) for it in line['told']['files'] or []}
    variables = set(line['told']['variables'] or [])
    for it in files:
        if not it.endswith('.rs') and not is_in(it, line['out'] or ''):
            looked.add(FILE, it, True)
    for it in variables:
        if not OF_CARGO.fullmatch(it):
            looked.add(VARIABLE, it, True)

    def is_known(path):
        # The macros themselves, the compiler, and the way to something that somebody said.
        return (is_in(path, about['toolchain']) or path.endswith(('.dylib', '.so', '.rmeta', '.rlib'))
                or any(is_in(it, path) for it in files) or path == '/')

    for key, kind in (('files', FILE), ('folders', LIST), ('dated', THERE), ('present', THERE), ('links', THERE),
                      ('absent', ABSENT)):
        for path in seen[key]:
            if kind == LIST or not is_known(path):
                looked.add(kind, path, kind != LIST and path in files)
    for it in seen['variables']:
        # `dotenvy` asks for one without a name, and nobody can set that one.
        if it and not OF_CARGO.fullmatch(it):
            looked.add(VARIABLE, it, it in variables)
    if seen['all_variables']:
        looked.add(VARIABLE, 'all of them')
    if seen['clock']:
        looked.add(DATE, DATE)
    if seen['place']:
        looked.add(PLACE, PLACE)
    for it in seen['machine']:
        looked.add(MACHINE, it)
    for it in seen['written']:
        looked.add(WRITES, it)
    for it in seen['started']:
        looked.add(PROGRAM, it)
    for it in seen['blind']:
        program = re.match(r'runs (.*), which nobody can look into$', it)
        # The line above has its words too.
        if not program or not any(started.split(' ')[0] == program[1] for started in seen['started']):
            trouble(looked, it)
    return looked


def of_script(line, about):
    """What a build script did."""
    looked = Looked()
    log, package = line['log'], line['folder']
    looked.is_seen, looked.has_worked = bool(log) and log[0] == 'w1', line['has_worked']
    said = [it.removeprefix('cargo:').removeprefix(':').split('=', 1) for it in line['said']]
    files = {absolute(it[1].strip(), package) for it in said if it[0] == 'rerun-if-changed' and len(it) == 2}
    variables = {it[1].strip() for it in said if it[0] == 'rerun-if-env-changed' and len(it) == 2}
    looked.said_something = bool(files or variables)
    # Its directory, and the one of its program.
    own = [os.path.dirname(line['out']), about['toolchain']] if line['out'] else [about['toolchain']]
    # The program that Cargo runs, and its folder.
    programs = {os.path.dirname(it[1:]) for it in log if it.startswith('m') and it.endswith('/real-build-script')}
    searched = [it for it in about['path'].split(':') if it]

    def place(kind, path):
        path = absolute(path, package)
        if any(is_in(path, it) for it in [*own, *programs]) or path == '/' or path.startswith('/dev/'):
            return
        if os.path.dirname(path) in searched and kind in (THERE, ABSENT):
            looked.add(PROGRAM, f'{os.path.basename(path)}, looked for in PATH')
        elif is_in(path, package):
            is_told = not looked.said_something or any(is_in(path, it) for it in files)
            if not is_told and kind in (FILE, LIST):
                looked.own.add((kind, path))
        else:
            looked.add(kind, path, any(is_in(path, it) for it in files))

    started = None
    for line_of_log in log:
        event, what = line_of_log[0], line_of_log[1:]
        if event in 'rlefa':
            place({'r': FILE, 'l': LIST, 'e': THERE, 'f': THERE, 'a': ABSENT}[event], what)
        elif event == 'v' and not OF_CARGO.fullmatch(what):
            looked.add(VARIABLE, what, what in variables)
        elif event == 'k':
            looked.add(VARIABLE, 'all of them, which the crate `cc` copies')
        elif event == 's':
            started = what
            # Cargo runs the script again if the compiler is another one.
            if not (is_in(what, about['toolchain']) or os.path.basename(what) in ('rustc', 'cargo')):
                looked.add(PROGRAM, what)
        elif event == 'n' and started and '/' not in started and is_in(what, about['toolchain']):
            looked.hidden.discard((PROGRAM, started))
        elif event == 'd':
            path = absolute(what, package)
            if not any(is_in(path, it) for it in own) and not path.startswith('/dev/'):
                looked.add(WRITES, path)
        elif event == 'x':
            trouble(looked, what)
    for it in line['included']:
        place(FILE, it.lstrip('. '))
    return looked


def headers(pairs):
    """A C compiler reads hundreds of files of Xcode. They count as one."""
    is_one = lambda it: it[0] == FILE and it[1].startswith('<xcode>')
    many = sum(map(is_one, pairs))
    return {it for it in pairs if not is_one(it)} | ({(FILE, f'{many} headers of Xcode')} if many else set())


def in_words(pairs, limit=6):
    """For a cell of the table."""
    by_kind = collections.defaultdict(list)
    for kind, name in sorted(headers(pairs)):
        by_kind[kind].append(name)
    texts = []
    for kind in KINDS:
        names = by_kind.get(kind)
        if not names:
            continue
        if kind in (DATE, PLACE):
            texts.append(kind)
            continue
        shown = ', '.join(f'`{it}`' for it in names[:limit]).replace('|', '\\|').replace('\n', ' ')
        more = f' and {len(names) - limit} more' if len(names) > limit else ''
        texts.append(f'**{kind}:** {shown}{more}')
    return '; '.join(texts) or 'nothing'


def classes(looked, by_chance):
    """Those of task 504.2, for all that it looked at, whether somebody was told or not."""
    if not looked.is_seen:
        return 'not seen'
    kinds = {kind for kind, _ in looked.all}
    found = [name for name, those in [
        ('reads files', {FILE, LIST, THERE, ABSENT}), ('reads variables', {VARIABLE}), ('asks the network', {NETWORK}),
        ('runs programs', {PROGRAM}), ('asks for the date', {DATE}), ('asks about the machine', {MACHINE}),
        ('writes', {WRITES}), ('by chance', {CHANCE}), ('not all seen', {UNSEEN})] if those & kinds]
    if found:
        return ', '.join(found)
    return 'pure' if by_chance is False else 'pure, but nobody tried whether it goes by chance'


def journal(path):
    """The last thing that happened to each crate and script, and all the lines."""
    lines = [json.loads(it) for it in path.read_text().splitlines()] if path.exists() else []
    return {it['what'].replace('-', '_'): it for it in lines}, lines


def shared(what, first, second):
    """Whether the second folder got it from the first one, and why not."""
    then, before = second.get(what), first.get(what)
    if not then:
        return 'nobody asked for it'
    if then['outcome'] in ('Reused', 'Linked'):
        return 'yes'
    why = (before or {}).get('unshared') or then.get('unshared') or then.get('why') or 'nobody says why'
    return 'no: ' + why.replace('|', '\\|')[:300]


def costs(lines):
    """Why the second folder had to do something, by the processor time that it took."""
    work = [it for it in lines if it['outcome'] in ('Kept', 'Tied', 'Alone', 'Failed')]
    reasons = collections.defaultdict(list)
    for it in work:
        reasons[it.get('unshared') or it.get('why') or 'nobody says why'].append(it)
    total = sum(it['cost'] for it in lines)
    text = [f'{len(lines)} compiles and scripts, which are {total / 1000:.1f} s of processor. '
            f'{len(work)} had to be done again, and they took {sum(it["cost"] for it in work) / 1000:.1f} s.', '']
    if work:
        text += ['| Seconds | How many | Why | Which |', '|---:|---:|---|---|']
    for why, all_ in sorted(reasons.items(), key=lambda it: -sum(one['cost'] for one in it[1])):
        names = sorted({it['what'].replace('the build script of', 'script of') for it in all_})
        more = f' and {len(names) - 8} more' if len(names) > 8 else ''
        why = why.replace('|', '\\|')[:300]
        text.append(f'| {sum(it["cost"] for it in all_) / 1000:.1f} | {len(all_)} | {why} | {", ".join(names[:8])}{more} |')
    return text


def twice(work):
    """What each crate of ours was in two compiles in the same folder, or nothing if nobody tried."""
    read = lambda name: dict(it.split()[::-1] for it in (work / name).read_text().splitlines()) if (work / name).exists() else {}
    one, two = read('twice-1'), read('twice-2')
    return {name: one[name] != two[name] for name in one.keys() & two.keys()}


def main():
    work, out = Path(sys.argv[1]), Path(sys.argv[2])
    about = json.loads((work / 'about.json').read_text())
    subjects = json.loads((work / 'subjects.json').read_text())
    names = Names(about)
    spied = [json.loads(it) for it in (work / 'spy').read_text().splitlines()] if (work / 'spy').exists() else []
    changes = twice(work)

    crates, scripts = {}, {}
    for line in spied:
        is_crate = line['kind'] == 'crate'
        if is_crate and not line['may_run_macros'] and not line['is_watched']:
            continue
        looked = (of_crate if is_crate else of_script)(line, about)
        for pairs in (looked.all, looked.hidden, looked.own):
            these = {(kind, names.of(name)) for kind, name in pairs}
            pairs.clear()
            pairs.update(these)
        name = line['crate'] if is_crate else f'{line["package"]} {line["version"]}'
        if is_crate and line['is_download']:
            name = f'{line["package"]} {line["version"]}'
        (crates if is_crate else scripts).setdefault(name, Looked()).join(looked)
    for name, it in crates.items():
        if changes.get(name):
            it.add(CHANCE, 'it comes out another way each time')

    # What every macro does, because of how it is loaded.
    usual = set(crates.get(CONTROLS[1], Looked()).hidden)
    for name, it in crates.items():
        if name != CONTROLS[1]:
            it.hidden -= usual
            it.all -= usual

    first, lines_1 = journal(work / 'journal-1')
    second, lines_2 = journal(work / 'journal-2')
    can_see = any(it.is_seen for it in [*crates.values(), *scripts.values()])
    text = [f'Made on {about["date"]} with {about["rust"]} on {about["system"]}, from commit {about["commit"][:12]}.', '']
    if not can_see:
        text += ['**This machine does not show what macros and build scripts look at.** The cache can only look into them on a '
                 'Mac with an Apple processor. So the lists are empty because nobody could see, and *not seen* does not say '
                 'that they read nothing.' + (' This one is such a Mac, so something went wrong.' if about['should_see'] else ''), '']

    missing = CONTROL - {kind for kind, _ in crates.get(CONTROLS[0], Looked()).hidden}
    if changes.get(CONTROLS[1]):
        # Then everything comes out another way each time, and that says nothing of a macro.
        missing.add(CHANCE)
    text += ['## Does the spy see it?', '']
    if can_see:
        text.append('`macro-control-everything` does one thing of each kind, and the spy saw '
                    + ('all of them.' if not missing else f'**not all: {", ".join(sorted(missing))}. Do not believe the lists.**'))
        text.append('`macro-control-nothing` does nothing. What it looked at is taken away from all the others: '
                    + in_words(usual) + '.')
    else:
        text.append('Nobody can tell here.')
    # This needs no spy.
    text += ['', 'Compiled twice in the same folder, these came out another way: '
             + (', '.join(f'`{it}`' for it in sorted(changes) if changes[it]) or 'none') + f', of {len(changes)}.']

    def cells(looked, by_chance, what):
        hidden = in_words(looked.hidden) if looked.is_seen else 'not seen'
        if looked.is_seen and not looked.has_worked:
            hidden += ' (it failed)'
        return f'{hidden} | {classes(looked, by_chance)} | {shared(what, first, second)} |'

    text += ['', '## Macros', '', '| Crate | How it is used | What it looked at and nobody was told of | Class | Does the second '
             'folder get it from the first one? |', '|---|---|---|---|---|']
    for it in subjects['macros']:
        name = it['crate'].replace('-', '_')
        looked = crates.get(name, Looked())
        text.append(f'| `{it["uses"]}` | {it["how"]} | {cells(looked, changes.get(name), name)}')

    text += ['', '## Build scripts', '', '*Its own files* are those of its package that it read and did not name although it named '
             'others. Cargo never looks at them in a download, because nobody changes one.', '',
             '| Package | What it looked at and nobody was told of | Its own files | Class | Does the second folder get it '
             'from the first one? |', '|---|---|---:|---|---|']
    chosen = [f'{it["name"]} {it["version"]}' for it in subjects['scripts']]

    def script(name):
        looked = scripts.get(name, Looked())
        hidden, others = cells(looked, None, f'the build script of {name.split()[0]}'.replace('-', '_')).split(' | ', 1)
        others = others.replace('pure, but nobody tried whether it goes by chance', 'pure, as far as we see')
        return f'| `{name}` | {hidden} | {len(looked.own) if looked.is_seen else ""} | {others}'

    text += map(script, chosen)
    rest = sorted(set(scripts) - set(chosen))
    if rest:
        text += ['', 'Others that ran because something above needs them:', '',
                 '| Package | What it looked at and nobody was told of | Its own files | Class | Does the second folder get it '
                 'from the first one? |', '|---|---|---:|---|---|', *map(script, rest)]

    ours = {it['crate'].replace('-', '_') for it in subjects['macros']}
    others = sorted((name, it) for name, it in crates.items() if name not in ours and it.is_seen and it.hidden)
    seen = sum(it.is_seen for name, it in crates.items() if name not in ours)
    text += ['', '## Other crates that use macros', '',
             f'{seen} of those below ours were seen, and in {len(others)} a macro looked at something that nobody was told of.']
    if others:
        text += ['', '| Crate | What |', '|---|---|', *(f'| `{name}` | {in_words(it.hidden)} |' for name, it in others)]

    text += ['', '## What the second folder had to do again', '', *costs(lines_2), '',
             '## Counts', '', f'- {len(subjects["macros"])} crates with a macro, and {sum(crates.get(it, Looked()).is_seen for it in ours)} of them seen.',
             f'- {len(chosen)} chosen build scripts, and {sum(scripts.get(it, Looked()).is_seen for it in chosen)} of them seen. '
             f'{len(rest)} more ran and were seen.',
             f'- The first folder took {about["seconds"]["one"]} s and the second one {about["seconds"]["two"]} s, once each.']

    out.mkdir(parents=True, exist_ok=True)
    # The table has names from the journal too.
    files = {'table.md': names.of('\n'.join(text) + '\n')}
    lines = lambda all_: ''.join(json.dumps(names.everywhere(it), ensure_ascii=False) + '\n' for it in all_)
    files |= {'looked.jsonl': lines(spied), 'journal-1.jsonl': lines(lines_1), 'journal-2.jsonl': lines(lines_2)}
    public = {name: about[name] for name in ('date', 'rust', 'system', 'commit', 'seconds', 'megabytes')}
    files['about.json'] = json.dumps(public, indent=1) + '\n'
    for name, content in files.items():
        if leaks := names.leaks(content):
            sys.exit(f'{name} would name something of this machine, so nothing is written: {leaks[0][:2000]}')
    for name, content in files.items():
        (out / name).write_text(content)

    print('\n'.join(text[:8]))
    if about['should_see'] and (not can_see or missing or not scripts):
        sys.exit(f'this machine should have seen everything, and it did not: {", ".join(sorted(missing)) or "no build script"}')


if __name__ == '__main__':
    main()
