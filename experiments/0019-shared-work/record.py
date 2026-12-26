#!/usr/bin/python3 -I
"""In the place of rustc and of each build script: writes down what each one was made from, its cost and what came out.

Cargo starts it as `record.py RUSTC ARGUMENTS`. After a build script has been compiled, a small program takes its place
and starts `record.py --script PROGRAM ARGUMENTS`. One line of JSON for each goes to $CENSUS_LOG/units.jsonl.

  CENSUS_TREE     the worktree. All of them have paths of the same length, so in a binary one can stand for another
  CENSUS_NEUTRAL  if it is there, rustc writes a dot in the place of the worktree, as our cache has it do
"""
import hashlib
import json
import os
import resource
import subprocess
import sys

TREE, LOG = os.environ.get('CENSUS_TREE', ''), os.environ.get('CENSUS_LOG', '')
# What only says where things go or how the compiler talks. No key needs it.
WITH_VALUE_LEFT_OUT = {'--out-dir', '--error-format', '--json', '--color', '--diagnostic-width'}
# What Cargo tells a build script, next to all that begins with CARGO_ or DEP_.
FOR_SCRIPTS = {'TARGET', 'HOST', 'PROFILE', 'OPT_LEVEL', 'DEBUG', 'OUT_DIR'}
# But not these: they say nothing of the package, or are another each time.
NOT_FOR_SCRIPTS = {'CARGO', 'CARGO_MAKEFLAGS', 'NUM_JOBS', 'RUSTC', 'RUSTDOC', 'RUSTC_WRAPPER', 'CARGO_HOME'}


def digest(data):
    return hashlib.sha256(data).hexdigest()[:24]


def neutral(text):
    return text.replace(TREE, '.')


def read(path):
    with open(path, 'rb') as file:
        return file.read()


def sum_of(path):
    """The digest of a library. The next one that uses it does not read it again."""
    state = os.stat(path)
    known = os.path.join(LOG, 'sums', digest(f'{path} {state.st_size} {state.st_mtime_ns}'.encode()))
    try:
        return read(known).decode()
    except FileNotFoundError:
        found = digest(read(path))
        with open(f'{known}.{os.getpid()}', 'w') as file:
            file.write(found)
        os.rename(file.name, known)
        return found


def pairs(args):
    """The arguments, each option with its value."""
    found, rest = [], iter(args)
    for arg in rest:
        takes = arg in WITH_VALUE_LEFT_OUT or arg in ('-C', '-L', '-l', '--extern', '--cfg', '--check-cfg',
                                                     '--cap-lints', '--crate-name', '--crate-type', '--target',
                                                     '--emit', '--edition',
                                                     '-A', '-W', '-D', '-F', '--allow', '--warn', '--deny', '--forbid')
        name, equals, value = arg.partition('=')
        if takes:
            found.append((arg, next(rest)))
        elif arg.startswith('--') and equals:
            found.append((name, value))
        elif arg[:2] in ('-C', '-L', '-l') and len(arg) > 2:
            found.append((arg[:2], arg[2:]))
        else:
            found.append((arg, ''))
    return found


def value_of(options, name, start=''):
    return next((value[len(start):] for option, value in options if option == name and value.startswith(start)), '')


def dep_info(path, cwd):
    """The files that rustc has read and the variables that it looked at, as it says itself."""
    files, variables = set(), {}
    for line in read(path).decode(errors='replace').split('\n'):
        if line.startswith('# env-dep:'):
            name, _, value = line[len('# env-dep:'):].partition('=')
            variables[name] = value
        elif line and not line.startswith('#') and line.endswith(':'):
            files.add(os.path.join(cwd, line[:-1].replace('\\ ', ' ')))
    return files, variables


def below(folder):
    for at, folders, names in os.walk(folder):
        folders[:] = sorted(it for it in folders if it not in ('target', '.git'))
        yield from (os.path.join(at, it) for it in sorted(names))


def contents(files):
    """What is in some files, whatever the worktree is called."""
    found = {}
    for path in files:
        if os.path.isfile(path):
            found[neutral(path)] = digest(read(path).replace(TREE.encode(), b'.'))
    return found


def run(words, **options):
    """Its status, what it says if somebody wants it, and the processor time of all that it started, in ms."""
    before = resource.getrusage(resource.RUSAGE_CHILDREN)
    # Cargo leaves the tokens of its jobserver open, for whoever it starts.
    done = subprocess.run(words, close_fds=False, **options)
    after = resource.getrusage(resource.RUSAGE_CHILDREN)
    spent = after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime
    return done.returncode, done.stdout, round(spent * 1000)


def write(unit):
    line = json.dumps(unit, sort_keys=True) + '\n'
    file = os.open(os.path.join(LOG, 'units.jsonl'), os.O_WRONLY | os.O_APPEND | os.O_CREAT, 0o644)
    os.write(file, line.encode())
    os.close(file)


def package():
    folder = os.environ.get('CARGO_MANIFEST_DIR', '')
    return {'package': os.environ.get('CARGO_PKG_NAME', ''), 'version': os.environ.get('CARGO_PKG_VERSION', ''),
            'own': folder.startswith(TREE + '/') or folder == TREE}


def for_apple(crate, options):
    """The linker of a Mac writes where it found each object, and where a library is going to be (experiment 0001)."""
    if sys.platform != 'darwin':
        return []
    is_library = {('--crate-type', it) for it in ('proc-macro', 'cdylib', 'dylib')} & set(options)
    name = [f'-Clink-arg=-Wl,-install_name,@rpath/lib{crate}.dylib'] if is_library else []
    return [f'-Clink-arg=-Wl,-oso_prefix,{TREE}/', *name]


def compile(rustc, args):
    options = pairs(args)
    out_dir, crate = value_of(options, '--out-dir'), value_of(options, '--crate-name')
    if not out_dir or not crate or '-' in args or 'CENSUS_INSIDE' in os.environ:
        os.execvp(rustc, [rustc, *args])
    # What is compiled against is as it is now: Cargo does not change it.
    externs = {}
    for name, value in options:
        if name == '--extern' and '=' in value:
            called, _, path = value.partition('=')
            externs[called] = sum_of(path)
    more = [f'--remap-path-prefix={TREE}=.', *for_apple(crate, options)] if 'CENSUS_NEUTRAL' in os.environ else []
    status, _, cost = run([rustc, *args, *more])
    if status:
        write({**package(), 'crate': crate, 'failed': True, 'cost': cost})
        return status
    stem = crate + value_of(options, '-C', 'extra-filename=')
    out = {}
    holds = False
    for name in sorted(os.listdir(out_dir)):
        path = os.path.join(out_dir, name)
        if name.startswith((stem, 'lib' + stem)) and not name.endswith('.d') and os.path.isfile(path):
            data = read(path)
            holds = holds or TREE.encode() in data
            out[name.replace(value_of(options, '-C', 'extra-filename='), '')] = digest(data)
    files, variables = dep_info(os.path.join(out_dir, stem + '.d'), os.getcwd())
    names = [value for name, value in options if name == '-C' and value.startswith(('metadata=', 'extra-filename='))]
    left_out = lambda name, value: (name in WITH_VALUE_LEFT_OUT or name == '--extern' or value in names
                                    or (name == '-C' and value.startswith('incremental='))
                                    or (name == '-L' and value.startswith('dependency=')))
    told = [f'{name} {value}'.strip() for name, value in options if not left_out(name, value)]
    natives = [value.partition('=')[2] or value for name, value in options if name == '-L' and TREE in value
               and not value.startswith('dependency=')]
    write({**package(), 'crate': crate, 'kind': value_of(options, '--crate-type') or 'test', 'test': '--test' in args,
           'cost': cost, 'cwd': os.getcwd(), 'told': told, 'names': names, 'externs': externs,
           'sources': contents(files), 'variables': variables, 'holds': holds,
           'natives': contents(it for at in natives for it in below(at)), 'out': out})
    if crate.startswith('build_script_') and stem in out_names(out_dir, stem):
        stand_in(os.path.join(out_dir, stem))
    return 0


def out_names(out_dir, stem):
    return [it for it in os.listdir(out_dir) if it == stem]


def stand_in(program):
    os.rename(program, program + '.real')
    words = ['/usr/bin/python3', '-I', os.path.abspath(__file__), '--script', program + '.real']
    with open(program, 'w') as file:
        # Not a script for sh: that of Ubuntu drops the variables with a hyphen in their name, and Cargo has some.
        file.write(f'#!/usr/bin/python3 -I\nimport os, sys\nos.execv({words[0]!r}, {words!r} + sys.argv[1:])\n')
    os.chmod(program, 0o755)


def script(program, args):
    given = {name: value for name, value in os.environ.items()
             if name.startswith(('CARGO_', 'DEP_')) or name in FOR_SCRIPTS}
    given = {name: value for name, value in given.items() if name not in NOT_FOR_SCRIPTS}
    here = package()
    sources = contents(below(os.environ['CARGO_MANIFEST_DIR'])) if here['own'] else {}
    status, said, cost = run([program, *args], stdout=subprocess.PIPE, env={**os.environ, 'CENSUS_INSIDE': '1'})
    sys.stdout.buffer.write(said)
    sys.stdout.flush()
    out = contents(below(os.environ['OUT_DIR']))
    out['what it says'] = digest(said.replace(TREE.encode(), b'.'))
    write({**here, 'crate': 'build script', 'kind': 'run', 'test': False, 'cost': cost, 'cwd': os.getcwd(),
           'told': args, 'names': [], 'externs': {'program': digest(read(program))}, 'sources': sources,
           'variables': given, 'holds': False, 'natives': {}, 'out': out})
    return status


if __name__ == '__main__':
    os.makedirs(os.path.join(LOG, 'sums'), exist_ok=True)
    if sys.argv[1] == '--script':
        sys.exit(script(sys.argv[2], sys.argv[3:]))
    sys.exit(compile(sys.argv[1], sys.argv[2:]))
