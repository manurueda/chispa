#!/usr/bin/env python3
"""measure.py PROJECT...: what people pay for `cargo test` in these projects, with plain Cargo and with Chispa.

It fetches the projects of projects.json, builds Chispa and the harness, measures, and writes one table for everything.
Without a project it takes them all. The README next to it says what is measured and what that does not say.

  --out DIRECTORY      where the samples and the tables go, `results` next to this file if it is not there
  --work DIRECTORY     where to build, if the temporary directory has no room
  --debug usual,none   with the usual debug information, without any, or first one and then the other
  --setups NAMES       only these, such as `plain,chispa`
  --edits NAMES        only the first build and these edits of projects.json, such as `inside-1,new-1`
  --blocks N           10 if it does not say. With fewer there are figures, but they support no claim. With 1 nothing is
                       warmed up before, and that is enough to see whether everything works
  --minutes N          begin no block after so long, and write the tables with what there is until then. A block that
                       has begun gets 40 minutes more
  --noisy              measure even if the machine is not quiet, and mark every sample
"""
import argparse
import itertools
import json
import os
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPOSITORY = HERE.parent.parent
RUST = '1.100.1'
# Since Rust 1.99, Cargo compiles nothing incrementally if `CI` is set, even if it is empty, and the machines of GitHub
# set it (https://github.com/rust-lang/cargo/pull/17220). `TF_BUILD` does the same on others. Nobody has them at home,
# and with them every edit takes longer than for anybody, with plain Cargo and with Chispa. To set
# `CARGO_INCREMENTAL=1` is not the way out: that also turns it on for `release`, which nobody has either.
NOT_AT_HOME = ('CI', 'TF_BUILD', 'CARGO_INCREMENTAL', 'CARGO_BUILD_INCREMENTAL')
PLAIN = 'cargo-test'
SETUPS = {'plain': PLAIN, 'chispa': 'chispa-test', 'wrapper': 'cargo-test-with-our-cache'}
QUESTION = 'How long do people wait for `cargo test`, and what does it take, with plain Cargo and with Chispa?'
DECISION = 'what Chispa says about itself in public, and what has to be mended first'
WOULD_CHANGE_IT = 'a step that takes longer or much more of the machine with Chispa than with plain Cargo'
SECOND, FIRST_EDIT = 'A second worktree with the same source', 'The first edit there: '
# How long a block that has begun may go on after `--minutes`. One of helix takes half an hour.
LAST_BLOCK = 40
started = time.monotonic()


def run(*command, **options):
    """Runs something that has to go well."""
    command = [str(it) for it in command]
    print('$', ' '.join(command), flush=True)
    return subprocess.run(command, check=True, text=True, **options)


def git(directory, *args, **options):
    return subprocess.run(['git', '-C', str(directory), *args], check=True, capture_output=True, text=True,
                          **options).stdout


def fetch(project, here):
    """The history of a project, with its commit checked out and all that it depends on in the cache of Cargo. And what
    its tests want to find, if that is not in it."""
    directory = here / 'repository'
    if not directory.exists():
        run('git', 'clone', '--quiet', project['url'], directory)
        for command in project.get('prepare', []):
            run(*command, cwd=here)
    git(directory, 'checkout', '--quiet', '--detach', project['commit'])
    # Inside of our repository, Cargo takes a project without a workspace for a part of ours.
    with tempfile.TemporaryDirectory() as place:
        tree = Path(place) / 'tree'
        git(directory, 'worktree', 'add', '--quiet', '--detach', str(tree), project['commit'])
        run('cargo', f'+{RUST}', 'fetch', '--locked', cwd=tree)
        git(directory, 'worktree', 'remove', '--force', str(tree))


def write_edits(project, repository, directory):
    """Writes the patch of each edit, on top of those that the same worktree has before.

    Each one is a commit of the project, or some of its files, or some pieces of them. They come from after the commit
    that we start from, but not one right after the other, so Git joins each one with what there is, as in a
    `cherry-pick`.
    """
    with tempfile.TemporaryDirectory() as place:
        for worktree in dict.fromkeys(it['worktree'] for it in project['edits']):
            tree = Path(place) / worktree
            git(repository, 'worktree', 'add', '--quiet', '--detach', str(tree), project['commit'])
            for edit in (it for it in project['edits'] if it['worktree'] == worktree):
                git(tree, 'apply', '--3way', '-', input=patch_of(edit, repository))
                (directory / f"{edit['name']}.patch").write_text(git(tree, 'diff-index', '-p', '--cached', 'HEAD'))
                git(tree, '-c', 'user.name=x', '-c', 'user.email=x@example.com', '-c', 'commit.gpgsign=false',
                    'commit', '--quiet', '--no-verify', '-m', edit['name'])
            git(repository, 'worktree', 'remove', '--force', str(tree))


def patch_of(edit, repository):
    """What a commit changes, only in these files if it says some. `src/lib.rs:1,3` is its first and its third piece."""
    whole = ''
    for file in edit.get('files', ['*.rs']):
        path, _, pieces = file.partition(':')
        patch = git(repository, 'diff-tree', '-p', '--no-commit-id', '--full-index', edit['commit'], '--', path)
        if pieces:
            top, *all_of_them = patch.split('\n@@ ')
            chosen = [all_of_them[int(it) - 1] for it in pieces.split(',')]
            patch = '\n@@ '.join([top, *chosen]).rstrip('\n') + '\n'
        whole += patch
    return whole


def steps(project, options):
    """What happens in each block. The edits of a project say in which step they are, and in which worktree."""
    whole = [('The first build', ['one'], [])]
    if not options.edits:
        whole += [('Nothing has changed', ['one'], []), (SECOND, ['two'], [])]
    for name in dict.fromkeys(it['step'] for it in project['edits']):
        edits = [it for it in project['edits'] if it['step'] == name]
        whole.append((name, [it['worktree'] for it in edits], [it['name'] for it in edits]))
    return whole


def setup(name, project, debug):
    """The table of a way of building. Everything that it does not say is as people have it."""
    env = {'RUSTUP_TOOLCHAIN': RUST, 'CARGO_TERM_COLOR': 'never', 'CARGO_NET_OFFLINE': 'true', **project.get('env', {})}
    if debug == 'none':
        env['CARGO_PROFILE_DEV_DEBUG'] = '0'
    args = project['args']
    table = {'name': SETUPS[name], 'command': ['cargo', 'test', *args]}
    if name != 'plain':
        env.update(CHISPA_HOME='{store}/chispa', CHISPA_UPDATE='off')
        # What goes on behind has this name, and it counts too.
        table['daemon'] = 'chispa'
        # Why each crate and each test program took what it took, for whoever asks later where a step spends its time.
        table['keep'] = [f'{{store}}/chispa/cache/{it}' for it in ('journal', 'tests')]
    if name == 'wrapper':
        env['RUSTC_WRAPPER'] = '{here}/chispa'
    if name == 'chispa':
        table |= {'command': ['{here}/chispa', 'test', '--json', *args], 'confirm': ['{here}/chispa', 'wait', '--json']}
    return table, env


def toml(value):
    """A text, a number or a list. JSON writes them in the same way."""
    return json.dumps(value)


def write_scenario(file, name, project, repository, debug, options):
    lines = [f'{key} = {toml(value)}' for key, value in {
        'question': QUESTION, 'decision': DECISION, 'would_change_it': WOULD_CHANGE_IT, 'mode': 'life',
        'blocks': options.blocks, 'warmup': int(options.blocks > 1), 'baseline': PLAIN,
        'timeout_seconds': 1800}.items()]
    lines += ['', '[workload]', f'name = {toml(name)}', f'directory = {toml(str(repository))}',
              f"commit = {toml(project['commit'])}"]
    for edit in project['edits']:
        patch = f"{edit['name']}.patch"
        lines += ['', '[[edit]]', f"name = {toml(edit['name'])}", f'patch = {toml(patch)}']
    for step, worktrees, edits in steps(project, options):
        lines += ['', '[[step]]', f'name = {toml(step)}', f'worktrees = {toml(worktrees)}', f'edits = {toml(edits)}']
    for one in options.setups:
        table, env = setup(one, project, debug)
        lines += ['', '[[setup]]', *(f'{key} = {toml(value)}' for key, value in table.items())]
        lines += ['[setup.env]', *(f'{key} = {toml(value)}' for key, value in env.items())]
    file.write_text('\n'.join(lines) + '\n')


def check_that_edits_are_incremental(place):
    """A small crate, built as people do. If Cargo leaves nothing for the next edit, no figure would be like theirs."""
    crate = Path(place) / 'incremental'
    (crate / 'src').mkdir(parents=True)
    (crate / 'Cargo.toml').write_text('[package]\nname = "small"\nversion = "0.0.0"\nedition = "2024"\n[workspace]\n')
    (crate / 'src/main.rs').write_text('fn main() {}\n')
    run('cargo', f'+{RUST}', 'build', '--quiet', '--offline', '--target-dir', crate / 'target', cwd=crate)
    if not any(it.is_dir() for it in (crate / 'target').glob('**/incremental/*')):
        sys.exit('Cargo compiles nothing incrementally here, and nobody works like that. Something has turned it off.')


def misnamed(project, samples):
    """The answers that fail where their edit should pass, or the reverse. Then the names of the rows are wrong."""
    fails = {it['name'] for it in project['edits'] if it.get('fails')}
    lines = samples.read_text().split('\n')[:-1] if samples.exists() else []
    ended = [it for it in map(json.loads, lines) if it.get('ended') == 'exited']
    return [f"{it['setup']} has ended with {it['exit']} in block {it['block']}, in \"{it['step']}\", {it['edit']}"
            for it in ended if (it['exit'] != 0) != (it['edit'] in fails)]


def together(results):
    """What people wait in a new worktree if they ask, edit and ask again.

    Chispa answers the first time with what another worktree knows and builds nothing, so the first edit there pays for
    that. Neither step alone says what somebody waits. They are added up in each block, because the median of the sums
    is not the sum of the medians.
    """
    lines = ['| Samples | Setup | Blocks | Asking, editing and asking again in a new worktree |', '|---|---|---|---|']
    for samples in results:
        sums = {}
        for it in map(json.loads, samples.read_text().split('\n')[:-1]):
            step = it.get('step') or ''
            if it.get('warmup') is False and (step == SECOND or step.startswith(FIRST_EDIT)):
                sums.setdefault(it['setup'], {}).setdefault(it['block'], []).append(it['latency_s'])
        for name, blocks in sums.items():
            whole = [sum(both) for both in blocks.values() if len(both) == 2]
            if len(whole) > 1:
                low, middle, high = statistics.quantiles(whole, n=4, method='inclusive')
                lines.append(f'| {samples.stem} | {name} | {len(whole)} | {middle:.2f} s ({low:.2f} to {high:.2f} s) |')
            elif whole:
                lines.append(f'| {samples.stem} | {name} | 1 | {whole[0]:.2f} s |')
    return '\n'.join(lines) + '\n'


def only(edits, project):
    """The project with these edits and no others. Each patch is made on top of those that are left before it."""
    unknown = set(edits or ()) - {it['name'] for it in project['edits']}
    if unknown:
        sys.exit(f"{project['url']} has no edit called {', '.join(sorted(unknown))}")
    return project if not edits else {**project, 'edits': [it for it in project['edits'] if it['name'] in edits]}


def is_over(options, more=0):
    return options.minutes is not None and time.monotonic() > started + (options.minutes + more) * 60


def is_between_blocks(project, samples, options):
    """Whether every block that has begun is whole. The harness writes each sample before it goes on."""
    written = samples.read_text().count('\n') - 1 if samples.exists() else 0
    return written % (len(options.setups) * sum(len(worktrees) for _, worktrees, _ in steps(project, options))) == 0


def measure(scenario, samples, project, options):
    """One run of the harness. If the time is over, it ends with the block that it was doing and keeps every sample."""
    command = [str(options.out / 'bin/chispa-bench'), 'run', str(scenario), '--out', str(samples)]
    command += ['--work', str(options.work)] if options.work else []
    command += ['--noisy'] if options.noisy else []
    print('$', ' '.join(command), flush=True)
    process, is_late = subprocess.Popen(command), False
    while process.poll() is None:
        time.sleep(5)
        is_late = is_over(options) and (is_between_blocks(project, samples, options) or is_over(options, LAST_BLOCK))
        # Whoever tries one life wants to know all that is wrong with it.
        if is_late or (options.blocks > 1 and misnamed(project, samples)):
            process.send_signal(signal.SIGINT)
            process.wait()
    wrong = misnamed(project, samples)
    print('\n'.join(wrong) or ('the time is over, so this run ends here' if is_late else ''), flush=True)
    return bool(wrong) or (process.returncode != 0 and not is_late)


def options_of(words):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    names = lambda text: text.split(',')
    parser.add_argument('projects', nargs='*')
    parser.add_argument('--out', type=Path, default=HERE / 'results')
    parser.add_argument('--work', type=Path)
    parser.add_argument('--debug', type=names, default=['usual', 'none'])
    parser.add_argument('--setups', type=names, default=list(SETUPS))
    parser.add_argument('--edits', type=names)
    parser.add_argument('--blocks', type=int, default=10)
    parser.add_argument('--minutes', type=float)
    parser.add_argument('--noisy', action='store_true')
    options = parser.parse_args(words)
    options.out = options.out.resolve()
    return options


def main():
    options = options_of(sys.argv[1:])
    projects = json.loads((HERE / 'projects.json').read_text())
    for name in NOT_AT_HOME:
        os.environ.pop(name, None)
    (options.out / 'bin').mkdir(parents=True, exist_ok=True)
    # This also brings the version of Rust, if it is not there.
    run('cargo', 'build', '--release', '--locked', '-p', 'chispa', '-p', 'chispa-bench', cwd=REPOSITORY)
    with tempfile.TemporaryDirectory() as place:
        check_that_edits_are_incremental(place)
    target = Path(os.environ.get('CARGO_TARGET_DIR', REPOSITORY / 'target')) / 'release'
    for program in ('chispa', 'chispa-bench'):
        shutil.copy2(target / program, options.out / 'bin' / program)
    results, is_wrong = [], False
    for name, debug in itertools.product(options.projects or projects, options.debug):
        project, here = only(options.edits, projects[name]), options.out / name
        scenario, samples = here / f'{debug}.toml', options.out / f'{name}-{debug}-debug.jsonl'
        if is_over(options):
            print(f'there is no time left for {samples.name}, nor for what comes after it', flush=True)
            break
        here.mkdir(exist_ok=True)
        fetch(project, here)
        write_edits(project, here / 'repository', here)
        shutil.copy2(options.out / 'bin/chispa', here / 'chispa')
        write_scenario(scenario, name, project, here / 'repository', debug, options)
        if measure(scenario, samples, project, options):
            is_wrong = True
            print(f'{samples.name}: something is wrong, and that matters more than any figure', flush=True)
            if options.blocks > 1:
                sys.exit(1)
        results.append(samples)
    run(options.out / 'bin/chispa-bench', 'report', *results, '--out', options.out / 'tables.md')
    (options.out / 'together.md').write_text(together(results))
    sys.exit(is_wrong)


if __name__ == '__main__':
    main()
