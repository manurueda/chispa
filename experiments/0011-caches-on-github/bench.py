"""What a build finds on a machine that starts empty, by what somebody kept of an earlier build.

The project is Dardo, which is public. All of one part is measured on one machine, so that the numbers can be compared.
Before each build there is a new checkout, only what was kept is there, and the system has forgotten every file.

bench.py all PART CRATES...           builds a commit from nothing, keeps it in several ways, and builds two later ones
bench.py content CRATES...            the same with what Cargo prepares: it looks at the content and not at the times
bench.py best PART COMMITS CRATES...  our cache where it can do most on Linux, next to the two best ways without it
bench.py ages                         how old may be what is kept, if rustc's own memory of the crates is in it
bench.py some                         one cache with everything, and builds of some crates
bench.py ours                         what Chispa's own first build takes, and with the crates of others there
"""
import glob
import json
import os
import re
import resource
import shutil
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
HOME = os.path.expanduser('~')
OUT = os.path.join(os.environ.get('GITHUB_WORKSPACE', '/tmp'), 'out')
MIRROR, PROJECT, KEPT = f'{HOME}/mirror', f'{HOME}/work/project/project', f'{HOME}/kept'
REGISTRY, STORE = f'{HOME}/.cargo/registry', f'{HOME}/store'
COMMITS = {
    # Version 0.4.76, and three older ones.
    'base': '1f8a3638a6b8bd2e0df4130e9d42af2e4d9f13cf',
    '0.4.74': '0a036e3969b3e4e15661ff3e246a345160ce62fd',
    '0.4.60': '072477580af577c9aa0b44955060ff52e14fff65',
    '0.4.50': 'd5acb9ff573f969a998c3ad8c2b008107a01001f',
    # 38 minutes after 0.4.76, with a change in two crates that few others need.
    'small': '7e7d9d7cba683ed5908ad6f45e148fef4969853b',
    # An hour after it, with changes in twelve crates. Almost all the others need some of them.
    'large': '4e30b18eb913319a575a44ccfefa6096a6ef32ff',
}
RUST = os.environ.get('BENCH_RUST', '1.96.0')
ENVIRONMENT = os.environ | {
    'CARGO_TERM_COLOR': 'never', 'CARGO_INCREMENTAL': '0', 'CARGO_PROFILE_DEV_DEBUG': '0', 'RUSTUP_TOOLCHAIN': RUST,
    'ORT_CACHE_DIR': f'{PROJECT}/target/ort.pyke.io',
}


def run(*words, cwd=PROJECT, **more):
    return subprocess.run(words, cwd=cwd, check=True, **more)


def said(*words, cwd=PROJECT):
    return run(*words, cwd=cwd, capture_output=True, text=True).stdout.strip()


def remove(*paths):
    for path in paths:
        if os.path.isdir(path) and not os.path.islink(path):
            shutil.rmtree(path)
        elif os.path.lexists(path):
            os.remove(path)


def mirror():
    """What Git needs, once, so that each checkout is only a copy from this disk."""
    if os.path.isdir(MIRROR):
        return
    run('git', 'init', '-q', '--bare', MIRROR, cwd='/')
    run('git', 'config', 'uploadpack.allowAnySHA1InWant', 'true', cwd=MIRROR)
    run('git', 'fetch', '-q', '--depth', '1', 'https://github.com/manurueda/dardo.git', *COMMITS.values(), cwd=MIRROR)


def checkout(commit):
    """A new checkout, always in the same place, as on the machines of GitHub."""
    mirror()
    remove(PROJECT)
    os.makedirs(PROJECT)
    run('git', 'init', '-q')
    run('git', 'fetch', '-q', '--depth', '1', MIRROR, COMMITS[commit])
    run('git', 'checkout', '-q', '--detach', 'FETCH_HEAD')


def forget():
    """What this machine has read is in its memory, and that of a new one is empty."""
    run('sync', cwd='/')
    run('sudo', 'sh', '-c', 'echo 3 > /proc/sys/vm/drop_caches', cwd='/')


def bytes_in(path):
    return int(said('du', '-sb', path, cwd='/').split()[0]) if os.path.exists(path) else 0


def files_in(path):
    return sum(len(files) for _, _, files in os.walk(path))


ROWS = []


def note(**row):
    ROWS.append(row)
    print('ROW ' + json.dumps(row), flush=True)
    os.makedirs(OUT, exist_ok=True)
    with open(f'{OUT}/rows.json', 'w') as out:
        json.dump(ROWS, out, indent=1)


def pack(name, *paths):
    """As `actions/cache` does it."""
    paths = [it.lstrip('/') for it in paths if os.path.exists(it)]
    start = time.time()
    run('tar', '--posix', '--use-compress-program', 'zstdmt --long=30', '-cf', f'{KEPT}/{name}.tzst', '-C', '/', *paths,
        cwd='/')
    note(what='packed', name=name, seconds=round(time.time() - start, 2), packed=os.path.getsize(f'{KEPT}/{name}.tzst'),
         bytes=sum(bytes_in(f'/{it}') for it in paths), files=sum(files_in(f'/{it}') for it in paths))


def unpack(name):
    start = time.time()
    run('tar', '--use-compress-program', 'unzstd --long=30', '-xf', f'{KEPT}/{name}.tzst', '-C', '/', cwd='/')
    return time.time() - start


def units(label):
    """What each unit took, from what Cargo writes with `--timings`."""
    found = sorted(glob.glob(f'{PROJECT}/target/cargo-timings/cargo-timing-*.html'), key=os.path.getmtime)
    if not found:
        return
    page = open(found[-1]).read()
    text = re.search(r'const UNIT_DATA = (\[.*?\n\]);', page, re.S)
    if not text:
        shutil.copy(found[-1], f'{OUT}/units-{label}.html')
        return
    keep = ('name', 'version', 'mode', 'target', 'start', 'duration', 'rmeta_time', 'sections')
    with open(f'{OUT}/units-{label}.json', 'w') as out:
        json.dump([{key: it.get(key) for key in keep} for it in json.loads(text[1])], out)


def build(label, crates, more=(), environment={}, toolchain=()):
    """Compiles the tests of some crates and runs none. Says how long it took and what was compiled."""
    forget()
    remove(f'{PROJECT}/target/cargo-timings')
    command = ['cargo', *toolchain, *more, 'test', '--locked', '--tests', '--no-run', '--timings', *crates]
    before, start = resource.getrusage(resource.RUSAGE_CHILDREN), time.time()
    done = subprocess.run(command, cwd=PROJECT, env=ENVIRONMENT | environment, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT, text=True)
    took, after = time.time() - start, resource.getrusage(resource.RUSAGE_CHILDREN)
    os.makedirs(OUT, exist_ok=True)
    with open(f'{OUT}/build-{label}.log', 'w') as out:
        out.write(done.stdout)
    if done.returncode:
        print(done.stdout[-3000:])
        sys.exit(f'{label}: the build failed')
    units(label)
    names = re.findall(r'^ *Compiling (\S+)', done.stdout, re.M)
    ours = [it for it in names if it.startswith('dardo')]
    cpu = sum(getattr(after, it) - getattr(before, it) for it in ('ru_utime', 'ru_stime'))
    return {'build': round(took, 2), 'cpu': round(cpu, 1), 'others': len(names) - len(ours), 'own': len(ours)}


def download():
    forget()
    start = time.time()
    run('cargo', 'fetch', '--locked', '-q', env=ENVIRONMENT)
    return round(time.time() - start, 2)


def take_ours_away():
    """What Dardo keeps today: the crates of others, and nothing that is linked."""
    target = f'{PROJECT}/target'
    remove(f'{target}/cargo-timings', f'{target}/package')
    for built in glob.glob(f'{target}/debug') + glob.glob(f'{target}/*/debug'):
        remove(f'{built}/incremental', f'{built}/examples', *files_of(built))
        remove(*(it for it in files_of(f'{built}/deps') if '.' not in os.path.basename(it)))
        for folder in ('deps', 'build', '.fingerprint'):
            remove(*glob.glob(f'{built}/{folder}/dardo*'), *glob.glob(f'{built}/{folder}/libdardo*'))


def files_of(folder):
    return [it.path for it in os.scandir(folder) if it.is_file()] if os.path.isdir(folder) else []


def chispa():
    return {'RUSTC_WRAPPER': f'{HOME}/bin/chispa', 'CHISPA_CACHE_DIR': STORE}


def journal(label):
    """What our cache says of each compile, and why."""
    if os.path.exists(f'{STORE}/journal'):
        shutil.copy(f'{STORE}/journal', f'{OUT}/journal-{label}.txt')


def measure(mode, commit, crates, turn):
    label = f'{mode}-{commit}-{turn}'
    checkout(commit)
    remove(REGISTRY, STORE)
    forget()
    row = {'what': 'build', 'mode': mode, 'commit': commit, 'turn': turn}
    if mode == 'nothing':
        row['download'] = download()
    for name in {'nothing': [], 'both': ['others', 'store']}.get(mode, [mode]):
        row['unpack'] = round(row.get('unpack', 0) + unpack(name), 2)
    if mode in ('whole', 'remembers'):
        start, known = time.time(), {'whole': 'times', 'remembers': 'times-remembers'}[mode]
        row['times'] = said('python3', '-I', f'{HERE}/times.py', 'restore', f'{KEPT}/{known}.json')
        row['times took'] = round(time.time() - start, 2)
    with_ours = mode in ('store', 'both', 'best store')
    remove(f'{STORE}/journal')
    environment = chispa() if with_ours else {}
    if mode in ('remembers', 'best store'):
        environment |= {'CARGO_INCREMENTAL': '1'}
    row |= build(label, crates, environment=environment)
    if with_ours:
        journal(label)
    note(**row)


def processor():
    with open('/proc/cpuinfo') as text:
        return next((line.split(':')[1].strip() for line in text if line.startswith('model name')), 'unknown')


def everything(part, crates):
    os.makedirs(KEPT, exist_ok=True)
    note(what='machine', part=part, cores=os.cpu_count(), processor=processor())
    # The first build of all, from nothing, and what can be kept of it.
    checkout('base')
    remove(REGISTRY, STORE)
    downloaded = download()
    note(what='build', mode='nothing', commit='base', turn=0, download=downloaded, **build('nothing-base-0', crates))
    remove(f'{PROJECT}/target/cargo-timings')
    run('python3', '-I', f'{HERE}/times.py', 'save', f'{KEPT}/times.json')
    pack('whole', f'{PROJECT}/target', REGISTRY)
    take_ours_away()
    pack('others', f'{PROJECT}/target', REGISTRY)
    note(what='size', of='the registry', bytes=bytes_in(REGISTRY), files=files_in(REGISTRY))
    # The same, with what rustc remembers of each crate for its next compile.
    checkout('base')
    remember = {'CARGO_INCREMENTAL': '1'}
    note(what='build', mode='remembers, from nothing', commit='base', turn=0,
         **build('remembers-base-0', crates, environment=remember))
    remove(f'{PROJECT}/target/cargo-timings')
    run('python3', '-I', f'{HERE}/times.py', 'save', f'{KEPT}/times-remembers.json')
    pack('remembers', f'{PROJECT}/target', REGISTRY)
    # The same with our cache, which starts empty.
    checkout('base')
    forget()
    note(what='build', mode='store fills', commit='base', turn=0, **build('fills-base-0', crates, environment=chispa()))
    journal('fills-base-0')
    pack('store', STORE, REGISTRY)
    note(what='size', of='the store', bytes=bytes_in(STORE), files=files_in(STORE))
    # Each time in another order, so that no way is always the first one.
    turns = [
        [('others', 'base'), ('whole', 'base'), ('store', 'base'), ('others', 'small'), ('whole', 'small'),
         ('store', 'small'), ('remembers', 'small'), ('others', 'large'), ('whole', 'large'), ('store', 'large'),
         ('both', 'large'), ('remembers', 'large')],
        [('remembers', 'large'), ('whole', 'large'), ('others', 'large'), ('whole', 'small'), ('others', 'small')],
        [('others', 'small'), ('whole', 'small'), ('others', 'large'), ('whole', 'large'), ('nothing', 'large')],
    ]
    for turn, all_of_it in enumerate(turns, 1):
        for mode, commit in all_of_it:
            measure(mode, commit, crates, turn)


PARTS = {
    'brain': ['-p', 'dardo-server', '-p', 'dardo'],
    'gate': ['-p', 'dardo-gate', '-p', 'dardo-text', '-p', 'dardo-lines', '-p', 'dardo-kernel', '-p', 'dardo-protocol',
             '-p', 'dardo-picture', '-p', 'dardo-http'],
}


def passed(crates, environment):
    """Runs the tests with what is built. How many pass and fail, and how long they take."""
    start = time.time()
    done = subprocess.run(['cargo', 'test', '--locked', '--tests', '--no-fail-fast', *crates], cwd=PROJECT,
                          env=ENVIRONMENT | environment, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    counts = re.findall(r'^test result: \S+ (\d+) passed; (\d+) failed', done.stdout, re.M)
    return {'passed': sum(int(it[0]) for it in counts), 'failed': sum(int(it[1]) for it in counts),
            'compiled': len(re.findall(r'^ *Compiling', done.stdout, re.M)), 'seconds': round(time.time() - start, 1)}


def ages():
    """How old may be what somebody kept: the same later commit, each time with what an older version had left."""
    os.makedirs(KEPT, exist_ok=True)
    note(what='machine', part='ages', cores=os.cpu_count(), processor=processor())
    remember = {'CARGO_INCREMENTAL': '1'}
    for age in ('0.4.74', '0.4.60', '0.4.50'):
        for part, crates in PARTS.items():
            checkout(age)
            remove(REGISTRY)
            download()
            note(what='build', mode='remembers, from nothing', commit=age, turn=part,
                 **build(f'first-{age}-{part}', crates, environment=remember))
            remove(f'{PROJECT}/target/cargo-timings')
            run('python3', '-I', f'{HERE}/times.py', 'save', f'{KEPT}/times-remembers.json')
            pack('remembers', f'{PROJECT}/target', REGISTRY)
            oldest = age == '0.4.50'
            if oldest:
                take_ours_away()
                pack('others', f'{PROJECT}/target', REGISTRY)
                measure('others', 'large', crates, f'{age}-{part}')
                note(what='tests', part=part, mode='others', **passed(crates, {}))
            measure('remembers', 'large', crates, f'{age}-{part}')
            if oldest:
                note(what='tests', part=part, mode='remembers', **passed(crates, remember))


# All that Linux builds and tests there, in one build.
EVERYTHING = [*PARTS['gate'], *PARTS['brain'], '-p', 'dardo-live', '-p', 'dardo-realtime', '-p', 'dardo-speech',
              '-p', 'dardo-planner', '-p', 'dardo-decide', '-p', 'dardo-instant', '-p', 'dardo-models',
              '-p', 'dardo-data', '-p', 'dardo-console', '-p', 'dardo-linux']
# What somebody asked for that day, while they were mending something.
ASKED = {
    'five': ['-p', 'dardo-live', '-p', 'dardo-server', '-p', 'dardo-speech', '-p', 'dardo', '-p', 'dardo-protocol'],
    'gate': ['-p', 'dardo-gate'],
    'program': ['-p', 'dardo-console', '-p', 'dardo-linux'],
}


def some():
    """One cache for whatever somebody asks for: it has everything, and they want some crates of a later commit."""
    os.makedirs(KEPT, exist_ok=True)
    note(what='machine', part='some', cores=os.cpu_count(), processor=processor())
    checkout('base')
    remove(REGISTRY)
    download()
    remember = {'CARGO_INCREMENTAL': '1'}
    note(what='build', mode='everything, from nothing', commit='base', turn=0,
         **build('everything', EVERYTHING, environment=remember))
    remove(f'{PROJECT}/target/cargo-timings')
    run('python3', '-I', f'{HERE}/times.py', 'save', f'{KEPT}/times-remembers.json')
    pack('remembers', f'{PROJECT}/target', REGISTRY)
    take_ours_away()
    pack('others', f'{PROJECT}/target', REGISTRY)
    for commit in ('small', 'large'):
        for asked, crates in ASKED.items():
            for mode in ('others', 'remembers'):
                measure(mode, commit, crates, asked)
        measure('remembers', commit, EVERYTHING, 'everything')


def settle():
    """What our cache keeps for others when a build is over, it keeps in processes that nobody waits for."""
    start, ours_are_running = time.time(), ['pgrep', '-x', 'chispa']
    while time.time() - start < 60 and subprocess.run(ours_are_running, stdout=subprocess.DEVNULL).returncode == 0:
        time.sleep(0.2)
    return round(time.time() - start, 1)


def best(part, commits, crates):
    """Our cache where it can do most on Linux: with a Rust for which it shares programs and macros there, and with what
    rustc remembers. Next to it, what Dardo keeps today, and the whole target with what rustc remembers."""
    os.makedirs(KEPT, exist_ok=True)
    note(what='machine', part=part, cores=os.cpu_count(), processor=processor(), rust=RUST)
    remember = {'CARGO_INCREMENTAL': '1'}
    checkout('base')
    remove(REGISTRY, STORE)
    download()
    note(what='build', mode='remembers, from nothing', commit='base', turn=0,
         **build(f'first-{part}', crates, environment=remember))
    remove(f'{PROJECT}/target/cargo-timings')
    run('python3', '-I', f'{HERE}/times.py', 'save', f'{KEPT}/times-remembers.json')
    pack('remembers', f'{PROJECT}/target', REGISTRY)
    take_ours_away()
    pack('others', f'{PROJECT}/target', REGISTRY)
    checkout('base')
    note(what='build', mode='best store fills', commit='base', turn=0,
         **build(f'fills-{part}', crates, environment=chispa() | remember))
    journal(f'fills-{part}')
    note(what='settled', seconds=settle())
    pack('best store', STORE, REGISTRY)
    note(what='size', of='the store', bytes=bytes_in(STORE), files=files_in(STORE))
    for commit in commits:
        for mode in ('best store', 'others', 'remembers'):
            measure(mode, commit, crates, part)


def content(crates):
    """With `build.fingerprint = "content"` a new checkout is as good as the old folder, if it does what it says."""
    flags = ['-Zchecksum-freshness', '--config', 'build.fingerprint="content"']
    checkout('base')
    remove(REGISTRY)
    download()
    note(what='content', step='from nothing', **build('content-nothing', crates, more=flags))
    for step, commit in enumerate(('base', 'small', 'large', 'large'), 1):
        run('mv', f'{PROJECT}/target', f'{HOME}/target-aside')
        checkout(commit)
        run('mv', f'{HOME}/target-aside', f'{PROJECT}/target')
        row = build(f'content-{step}-{commit}', crates, more=flags)
        note(what='content', step=f'{step}: a new checkout of {commit}', **row)


def ours():
    """The first build of most of our own jobs, which run all the tests of the workspace."""
    here = os.environ['GITHUB_WORKSPACE']
    command = ['cargo', '--config', '.github/cargo.toml', 'test', '--workspace', '--locked', '--no-run', '--timings']
    run('cargo', 'fetch', '--locked', '-q', cwd=here)
    for step in ('from nothing', 'with the crates of others', 'with everything'):
        if step == 'with the crates of others':
            run('bash', '-c', '''
                find target/debug -maxdepth 1 -type f -delete
                for folder in target/debug/{build,deps,.fingerprint}; do
                  [ -d "$folder" ] || continue
                  find "$folder" -maxdepth 1 \\( -name 'chispa*' -o -name 'libchispa*' \\) -exec rm -rf {} +
                done; du -sh target/debug''', cwd=here)
        forget()
        start = time.time()
        done = run(*command, cwd=here, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        names = re.findall(r'^ *Compiling (\S+)', re.sub(r'\x1b\[[0-9;]*m', '', done.stdout), re.M)
        own = sum(it.startswith('chispa') for it in names)
        note(what='ours', step=step, build=round(time.time() - start, 2), others=len(names) - own, own=own)


def main():
    what, *words = sys.argv[1:]
    if what == 'all':
        everything(words[0], words[1:])
    elif what == 'content':
        content(words)
    elif what == 'best':
        best(words[0], words[1].split(','), words[2:])
    elif what == 'ages':
        ages()
    elif what == 'some':
        some()
    elif what == 'ours':
        ours()


if __name__ == '__main__':
    main()
