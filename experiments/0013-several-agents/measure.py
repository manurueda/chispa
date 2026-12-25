#!/usr/bin/env python3
"""measure.py edits|start|first: several agents at once on one machine, each in its own worktree of ripgrep.

`edits`  Everything is built. Each agent makes an edit, asks, thinks for some seconds, and makes another one.
`start`  Nothing is built and nothing is known. All of them ask at nearly the same moment.
`first`  One has built everything, and another one opens a worktree and makes an edit there, and then another one.

It fetches ripgrep, builds Chispa and the harness, measures, and writes a table. The README next to it says what is
measured, and what that does not say.

  --out DIRECTORY   where the samples and the table go, `results` next to this file if it is not there
  --work DIRECTORY  where to build, if the temporary directory has no room
  --counts 1,2,4    how many agents at once
  --builds 3        how many edits each of them makes, with `edits`
  --blocks 1        how many times all of that. With fewer than 10 the figures support no claim
  --setups NAMES    only these, such as `cargo,chispa`
  --threads N       every rustc may use N threads of its own, as on nightly
  --before PROGRAM  measure another `chispa` too, next to this one, with every setup that uses it
  --table           measure nothing: write the table of what is in the directory
"""
import argparse
import json
import os
import shutil
import statistics
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPOSITORY = HERE.parent.parent
RUST = '1.100.1'
# Cargo compiles nothing incrementally if one of the first two is set, and the machines of GitHub set it. Nobody has
# them at home. The harness hides them from what it measures, and this from what we build before.
NOT_AT_HOME = ('CI', 'TF_BUILD', 'CARGO_INCREMENTAL', 'CARGO_BUILD_INCREMENTAL')
PROJECT = {'url': 'https://github.com/BurntSushi/ripgrep', 'commit': '6670aede458f62440fc8a9aab753230902860e0e'}
TEST = ['test', '--workspace', '--locked']
# Seconds between the end of an answer and the next question. Nobody has recorded what agents do, so they are made up,
# and shorter than what one sees: the more they ask, the more they are in each other's way.
WAITS = [2, 3, 4, 6, 10]
# The crates that are edited, from one that others use to one that only the program does.
CRATES = ['globset', 'searcher', 'printer', 'cli']

NUMBER = '''\
//! A number, to know which source a program was built from. ripgrep does not have it: this experiment puts it here.

/// The number.
pub fn number() -> u32 {
    7
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_is_the_one_of_the_source() {
        let source = std::fs::read_to_string("src/number.rs").unwrap();
        let written = source.lines().find_map(|line| line.trim().parse::<u32>().ok());
        assert_eq!(Some(super::number()), written);
    }

    #[test]
    fn it_is_no_multiple_of_five() {
        assert_ne!(super::number() % 5, 0);
    }
}
'''
MODULE = '''
/// A number, to know which source a program was built from.
pub mod number;
'''
NUMBERS = '''\
    [
        ignore::number_of_globset(),
        grep::searcher::number::number(),
        grep::printer::number::number(),
        grep::cli::number::number(),
    ]
'''
# What Cargo has built from an older source, or somebody has taken from another worktree, is noticed here.
TESTS = '''\
use std::fs;
use std::process::Command;

fn written() -> Vec<u32> {
    let number = |name: &str| {
        let source = fs::read_to_string(format!("crates/{name}/src/number.rs")).unwrap();
        source.lines().find_map(|line| line.trim().parse().ok()).unwrap()
    };
    ["globset", "searcher", "printer", "cli"].map(number).to_vec()
}

fn built() -> [u32; 4] {
''' + NUMBERS + '''\
}

#[test]
fn the_libraries_are_those_of_the_source() {
    assert_eq!(built().to_vec(), written());
}

#[test]
fn the_program_is_the_one_of_the_source() {
    let output = Command::new(env!("CARGO_BIN_EXE_rg")).env("RG_NUMBERS", "").output().unwrap();
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), format!("{:?}", written()));
}
'''
MAIN = 'fn main() -> ExitCode {\n'


def run(*command, **options):
    """Runs something that has to go well."""
    command = [str(it) for it in command]
    print('$', ' '.join(command), flush=True)
    return subprocess.run(command, check=True, text=True, **options)


def git(directory, *args, **options):
    return subprocess.run(['git', '-C', str(directory), *args], check=True, capture_output=True, text=True,
                          **options).stdout.strip()


def fetch(repository):
    """ripgrep, with all that it depends on in the cache of Cargo."""
    if not repository.exists():
        run('git', 'clone', '--quiet', PROJECT['url'], repository)
    git(repository, 'checkout', '--quiet', '--force', '--detach', PROJECT['commit'])
    run('cargo', f'+{RUST}', 'fetch', '--locked', cwd=repository)


def with_numbers(repository):
    """One commit on top of ripgrep, always the same one: some crates have a number, and tests that know if a program was
    built from another source. Without them nobody would notice an old one."""
    def add(name, text):
        with (repository / name).open('a') as file:
            file.write(text)

    for crate in CRATES:
        (repository / f'crates/{crate}/src/number.rs').write_text(NUMBER)
        add(f'crates/{crate}/src/lib.rs', MODULE)
    add('crates/ignore/src/lib.rs', '\npub use globset::number::number as number_of_globset;\n')
    add('tests/tests.rs', '// Whether everything was built from the source that is there.\nmod numbers;\n')
    (repository / 'tests/numbers.rs').write_text(TESTS)
    main = repository / 'crates/core/main.rs'
    text = main.read_text()
    assert text.count(MAIN) == 1
    says = '    if std::env::var_os("RG_NUMBERS").is_some() {\n        println!("{:?}", numbers());\n' \
        '        return ExitCode::SUCCESS;\n    }\n'
    main.write_text(text.replace(MAIN, MAIN + says) + '\nfn numbers() -> [u32; 4] {\n' + NUMBERS + '}\n')
    git(repository, 'add', '--all')
    when = '2026-12-24T00:00:00Z'
    git(repository, '-c', 'user.name=x', '-c', 'user.email=x@example.com', '-c', 'commit.gpgsign=false', 'commit',
        '--quiet', '--no-verify', '-m', 'A number in some crates',
        env={**os.environ, 'GIT_AUTHOR_DATE': when, 'GIT_COMMITTER_DATE': when})
    return git(repository, 'rev-parse', 'HEAD')


def write_edits(repository, directory):
    """An edit of each crate: another number inside a function. The harness puts a new one in its place each time."""
    for crate in CRATES:
        file = repository / f'crates/{crate}/src/number.rs'
        file.write_text(NUMBER.replace('    7\n', '    4242\n'))
        (directory / f'{crate}.patch').write_text(git(repository, 'diff') + '\n')
        git(repository, 'checkout', '--quiet', '--', '.')


def setups(options):
    """The ways of asking, by name: the command, and which `chispa` it uses."""
    ours = {'': '{here}/chispa'} | ({'-before': '{here}/chispa-before'} if options.before else {})
    found = {'cargo': (['cargo', *TEST], None)}
    for end, chispa in ours.items():
        found[f'cache{end}'] = (['cargo', *TEST], chispa)
        found[f'chispa{end}'] = ([chispa, 'test', '--json', *TEST[1:]], chispa)
    for name in ('cache', 'chispa'):
        command, chispa = found[name]
        found[f'{name}-no-turns'] = (['sh', '{here}/no-turns.sh', *command], chispa)
    return {name: it for name, it in found.items() if not options.setups or name in options.setups}


def toml(value):
    """A text, a number or a list. JSON writes them in the same way."""
    return json.dumps(value)


def write_scenario(file, commit, repository, options):
    table = {
        'question': 'What happens when several agents edit and test at the same time, each in its own worktree?',
        'decision': 'what has to be mended in our turns and in our cache before anybody uses them with several agents',
        'would_change_it': 'an answer that is wrong, or somebody who waits for longer with Chispa than with plain Cargo',
        'mode': {'edits': 'incremental', 'start': 'cold', 'first': 'life'}[options.what],
        'blocks': options.blocks, 'warmup': 0, 'baseline': 'cargo', 'timeout_seconds': 1200}
    lines = [f'{key} = {toml(value)}' for key, value in table.items()]
    if options.what != 'first':
        lines += ['', '[clients]', f'counts = {toml(options.counts)}']
    if options.what == 'edits':
        lines += [f'builds = {options.builds}', 'arrival = "closed"', 'trace = "waits.jsonl"']
    elif options.what == 'start':
        lines += ['builds = 1', 'arrival = "open"', 'every_seconds = 2']
    lines += ['', '[workload]', 'name = "ripgrep"', f'directory = {toml(str(repository))}', f'commit = {toml(commit)}']
    # What a clean build would say: the tests fail if a number is a multiple of five. Plain Cargo has to say it too.
    if options.what == 'first':
        # There each answer has to be the one of plain Cargo.
        lines += write_steps(repository, file.parent)
    else:
        lines += ['', '[correct]', 'clean = ["sh", "{here}/passes.sh"]', 'answer = ["true"]']
    for crate in CRATES if options.what == 'edits' else []:
        lines += ['', '[[edit]]', f'name = {toml(crate)}', f'patch = "{crate}.patch"', 'vary = "4242"']
    for name, (command, chispa) in setups(options).items():
        lines += ['', '[[setup]]', f'name = {toml(name)}', f'command = {toml(command)}']
        env = {'RUSTUP_TOOLCHAIN': RUST, 'CARGO_TERM_COLOR': 'never', 'CARGO_NET_OFFLINE': 'true'}
        if options.threads:
            # Stable has no option for it, so it has to believe that it is a nightly.
            env |= {'RUSTC_BOOTSTRAP': '1', 'RUSTFLAGS': f'-Zthreads={options.threads}'}
        if chispa:
            env |= {'CHISPA_HOME': '{store}/chispa', 'CHISPA_UPDATE': 'off'}
            env |= {} if name.startswith('chispa') else {'RUSTC_WRAPPER': chispa}
            # What goes on behind has this name, and it counts too.
            lines += [f'daemon = {toml(Path(chispa).name)}']
            if options.what == 'first':
                lines += ['keep = ["{store}/chispa/cache/journal"]']
            else:
                lines += [f'stop = {toml(["sh", "{here}/keep.sh", "{store}", name])}']
        lines += ['[setup.env]', *(f'{key} = {toml(value)}' for key, value in env.items())]
    file.write_text('\n'.join(lines) + '\n')


def write_waits(file):
    """The trace that the harness takes its waits from: one client, whose builds take no time."""
    lines, at = [{'trace': 2}], 0.0
    for wait in [*WAITS, 0]:
        lines.append({'at': at, 'client': 0, 'command': 'test', 'result': 'passed', 'seconds': 0.0})
        at += wait
    file.write_text(''.join(json.dumps(it) + '\n' for it in lines))


# What happens in `first`, with the number that each edit writes. Nobody has built anything in `new` and `newer` before.
STEPS = [('nothing-built', 'old', None), ('built', 'old', ('globset', 11)), ('built-again', 'old', ('globset', 12)),
         ('first-below', 'new', ('globset', 13)), ('second-below', 'new', ('globset', 14)),
         ('first-above', 'newer', ('cli', 16)), ('second-above', 'newer', ('cli', 17))]


def write_steps(repository, directory):
    """Each edit on top of those before it in the same worktree. The tables that say so for the scenario."""
    lines, written = [], {}
    for name, worktree, edit in STEPS:
        lines += ['', '[[step]]', f'name = "{name}"', f'worktrees = ["{worktree}"]']
        if edit:
            crate, number = edit
            old = written.get((worktree, crate), 7)
            written[worktree, crate] = number
            file = repository / f'crates/{crate}/src/number.rs'
            file.write_text(NUMBER.replace('    7\n', f'    {old}\n'))
            git(repository, 'add', '--all')
            file.write_text(NUMBER.replace('    7\n', f'    {number}\n'))
            (directory / f'{name}.patch').write_text(git(repository, 'diff') + '\n')
            git(repository, 'reset', '--quiet', '--hard')
            lines += [f'edits = ["{name}"]', '[[edit]]', f'name = "{name}"', f'patch = "{name}.patch"']
    return lines


SCRIPTS = {
    'no-turns.sh': '''\
# Runs something as if we had no turns: there is a file where all the builds of a machine would share them.
umask 077
mkdir -p "$CHISPA_HOME/cache"
[ -e "$CHISPA_HOME/cache/permits" ] || : > "$CHISPA_HOME/cache/permits"
exec "$@"
''',
    'keep.sh': '''\
# keep.sh STORE SETUP: after each round, keeps what Chispa has written down until then.
to="$(dirname "$0")/kept"
mkdir -p "$to"
number=$(ls "$to" | grep -c "^$2,")
mkdir "$to/$2,$number"
for file in cache/journal state/ledger state/book state/costs; do
  [ -e "$1/chispa/$file" ] && cp -R "$1/chispa/$file" "$to/$2,$number/"
done
exit 0
''',
    'passes.sh': '''\
# Whether the tests of the source that is here pass, without building it.
for file in crates/*/src/number.rs; do
  [ $(($(grep -E '^ +[0-9]+$' "$file") % 5)) != 0 ] || exit 101
done
''',
}


def measure(options):
    for name in NOT_AT_HOME:
        os.environ.pop(name, None)
    options.out.mkdir(parents=True, exist_ok=True)
    # This also brings the version of Rust, if it is not there.
    run('cargo', 'build', '--release', '--locked', '-p', 'chispa', '-p', 'chispa-bench', cwd=REPOSITORY)
    built = Path(os.environ.get('CARGO_TARGET_DIR', REPOSITORY / 'target')) / 'release'
    shutil.copy2(built / 'chispa', options.out / 'chispa')
    if options.before:
        shutil.copy2(options.before, options.out / 'chispa-before')
    repository = options.out / 'repository'
    fetch(repository)
    commit = with_numbers(repository)
    write_edits(repository, options.out)
    write_waits(options.out / 'waits.jsonl')
    for name, text in SCRIPTS.items():
        (options.out / name).write_text(text)
    scenario = options.out / f'{options.what}.toml'
    write_scenario(scenario, commit, repository, options)
    command = [built / 'chispa-bench', 'run', scenario, '--out', options.out / f'{options.what}.jsonl', '--noisy']
    run(*command, *(['--work', options.work] if options.work else []))


def rounds(samples):
    """The samples of each setup with so many agents, in the order in which they were measured."""
    found = {}
    for it in samples:
        found.setdefault((it['setup'], it['block'], it['clients']), []).append(it)
    return found


def what_waited(options, setup, number):
    """What the journal of our cache says of a round and not of the one before."""
    def read(number):
        file = options.out / 'kept' / f'{setup},{number}' / 'journal'
        return file.read_text().splitlines() if number >= 0 and file.exists() else []

    before, now = read(number - 1), read(number)
    # Each block begins with nothing, and so does each round of `start`.
    old = len(before) if now[:len(before)] == before else 0
    return [json.loads(it) for it in now[old:]]


def is_wrong(sample):
    """An answer that is not that of the source: it passes and should not, or it fails for something else."""
    failed = (sample.get('tests') or {}).get('failed', [])
    return sample['correct'] is not True or any('it_is_no_multiple_of_five' not in name for name in failed)


def write_table(options):
    lines = (options.out / f'{options.what}.jsonl').read_text().splitlines()[1:]
    samples = [json.loads(it) for it in lines]
    names, seen, rows = [], {}, {}
    for (setup, block, clients), round_ in rounds(samples).items():
        number = seen[setup] = seen.get(setup, -1) + 1
        names += [] if setup in names else [setup]
        rows.setdefault((clients, setup), []).append((round_, what_waited(options, setup, number)))
    table = ['| Agents | Setup | Answers | Wait, median (s) | The longest (s) | Processor for each (s) | Memory (GB) '
             '| Threads that want to run, average | At most | Compiles that waited for a turn (s), and the longest '
             '| For somebody who was doing the same (s) | Not right |', '|' + '---|' * 12]
    for clients, setup in sorted(rows, key=lambda it: (it[0], names.index(it[1]))):
        all_of_them = [sample for round_, _ in rows[clients, setup] for sample in round_]
        entries = [entry for _, journal in rows[clients, setup] for entry in journal]
        waits = [it['latency_s'] for it in all_of_them]
        turns = [it['waited']['for_a_turn'] / 1000 for it in entries if 'waited' in it]
        same = [it['waited']['for_the_same'] / 1000 for it in entries if 'waited' in it]
        cells = [clients, setup, len(waits), f'{statistics.median(waits):.1f}', f'{max(waits):.1f}',
                 f"{sum(it['machine_s'] or 0 for it in all_of_them) / len(waits):.1f}",
                 f"{max(it['peak_footprint_bytes'] or 0 for it in all_of_them) / 2 ** 30:.1f}",
                 f"{statistics.mean(it['threads'] or 0 for it in all_of_them):.1f}",
                 max(it['most_threads'] or 0 for it in all_of_them),
                 f'{sum(turns):.0f}, {max(turns):.1f}' if turns else '', f'{sum(same):.0f}' if same else '',
                 sum(map(is_wrong, all_of_them))]
        table.append('| ' + ' | '.join(map(str, cells)) + ' |')
    text = '\n'.join(table) + '\n'
    (options.out / f'{options.what}.md').write_text(text)
    print(text)
    for it in filter(is_wrong, samples):
        print('NOT RIGHT:', json.dumps({key: it[key] for key in ('setup', 'clients', 'client', 'edit', 'exit', 'tests')}))


def write_steps_table(options):
    """The median of each step for each setup, with the processor time of all that it started."""
    samples = [json.loads(it) for it in (options.out / 'first.jsonl').read_text().splitlines()[1:]]
    names = list(dict.fromkeys(it['setup'] for it in samples))
    lines = ['| Step | ' + ' | '.join(names) + ' |', '|---' * (len(names) + 1) + '|']
    for step, _, _ in STEPS:
        cells = [[it for it in samples if (it['step'], it['setup']) == (step, name)] for name in names]
        cells = [f"{statistics.median(it['latency_s'] for it in cell):.1f} "
                 f"({statistics.median(it['machine_s'] or 0 for it in cell):.1f})" for cell in cells]
        lines.append(f'| {step} | ' + ' | '.join(cells) + ' |')
    lines.append(f"\n{len(samples)} answers, {sum(it['correct'] is not True for it in samples)} of them not right.\n")
    (options.out / 'first.md').write_text('\n'.join(lines))
    print('\n'.join(lines))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    names = lambda text: text.split(',')
    parser.add_argument('what', choices=['edits', 'start', 'first'])
    parser.add_argument('--out', type=Path, default=HERE / 'results')
    parser.add_argument('--work', type=Path)
    parser.add_argument('--counts', type=lambda text: [int(it) for it in names(text)], default=[1, 2, 4])
    parser.add_argument('--builds', type=int, default=3)
    parser.add_argument('--blocks', type=int, default=1)
    parser.add_argument('--setups', type=names)
    parser.add_argument('--threads', type=int)
    parser.add_argument('--before', type=Path)
    parser.add_argument('--table', action='store_true')
    options = parser.parse_args()
    options.out = options.out.resolve()
    if not options.table:
        measure(options)
    (write_steps_table if options.what == 'first' else write_table)(options)


if __name__ == '__main__':
    main()
