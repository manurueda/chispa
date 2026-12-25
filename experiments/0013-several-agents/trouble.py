#!/usr/bin/env python3
"""trouble.py waits|link|kill: what goes on when several agents get in each other's way, only on Linux.

`waits`  How long each answer waits, and for what: its turn, or somebody who was doing the same.
`link`   One or two agents start a huge link, and two others go on making edits.
`kill`   Somebody ends one of four agents, or whoever confirms behind. How long it is until all is as before.

It has the project, the edits and the ways of asking of `measure.py`, and starts the agents itself, because each of them
does something else. Every tenth of a second it looks at what each one has running.

  --chispa PROGRAM  the one to use. If not given, it is built
  --work DIRECTORY  where to build, which has to be empty or not there
  --out FILE        what was measured, one line of JSON each
  --setups NAMES    only these: `cargo`, `cache`, `cache-no-turns`, `chispa`
  --times 2         how many times each thing
"""
import argparse
import itertools
import json
import os
import shutil
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

import measure

LOOK = 0.1
AGENTS = 4
# A link that takes this many gigabytes for so many seconds. The machines of GitHub have 16. Two of these leave hardly
# anything there, and two of nine took the machine with them.
HUGE_GB, HUGE_SECONDS = 6, 15
LINKER = f'''\
#!/usr/bin/env python3
# Takes as much memory as the link of a very large program, for a while, and then links.
import os, sys, time
open('/proc/self/oom_score_adj', 'w').write('1000')
memory = bytearray(b'x') * ({HUGE_GB} << 30)
time.sleep({HUGE_SECONDS})
del memory
os.execvp('cc', ['cc', *sys.argv[1:]])
'''
# Programs that wait for others or start them. Anything else that a build has is work.
NOT_WORK = {'cargo', 'chispa', 'chispa-rustc', 'sh', 'git'}
numbers = (it for it in itertools.count(1001) if it % 5)


def processes():
    """All of them by number: the one that started it, its name and what it is doing."""
    found = {}
    for it in os.listdir('/proc'):
        if it.isdigit():
            try:
                text = open(f'/proc/{it}/stat').read()
            except OSError:
                continue
            name, rest = text.split('(', 1)[1].rsplit(')', 1)
            state, parent = rest.split()[:2]
            found[int(it)] = (int(parent), name, state)
    return found


def below(root, all_of_them):
    """A process with everything that it has started."""
    children = {}
    for number, (parent, _, _) in all_of_them.items():
        children.setdefault(parent, []).append(number)
    found, left = [], [root]
    while left:
        found.append(left.pop())
        left += children.get(found[-1], [])
    return [it for it in found if it in all_of_them]


def memory():
    """Megabytes that are free, megabytes of swap in use, and how many programs the system has ended for want of it."""
    it = {line.split(':')[0]: int(line.split()[1]) // 1024 for line in open('/proc/meminfo')}
    ended = next(int(line.split()[1]) for line in open('/proc/vmstat') if line.startswith('oom_kill '))
    return it['MemAvailable'], it['SwapTotal'] - it['SwapFree'], ended


class Machine(threading.Thread):
    """Looks at what each agent has running, all the time."""

    def __init__(self, table):
        super().__init__(daemon=True)
        self.table, self.asking, self.over = table, {}, False
        self.least_free, self.most_swap = 1 << 30, 0
        self.start()

    def run(self):
        while not self.over:
            started = time.monotonic()
            self.look()
            time.sleep(max(0.0, LOOK - (time.monotonic() - started)))

    def look(self):
        free, swap, _ = memory()
        self.least_free, self.most_swap = min(self.least_free, free), max(self.most_swap, swap)
        there = processes()
        # The kernel says who waits for a lock on a file. That is how whoever wants the same waits, and nobody else.
        blocked = {int(line.split()[5]) for line in open('/proc/locks') if '->' in line and ' FLOCK ' in line}
        try:
            lines = [line.split() for line in open(self.table, errors='replace')]
        except OSError:
            lines = []
        in_line = {int(it[2]) for it in lines if len(it) > 8 and it[0] == '-'}
        for root, seen in list(self.asking.items()):
            ours = below(root, there)
            works = any(there[it][1] not in NOT_WORK and there[it][2] != 'Z' for it in ours)
            turn, same = (any(it in who for it in ours) for who in (in_line, blocked))
            seen['looks'] += 1
            seen['some_wait_for_a_turn'] += turn
            seen['some_wait_for_the_same'] += same
            seen['all_wait_for_a_turn'] += turn and not works
            seen['all_wait_for_the_same'] += same and not works and not turn

    def end(self):
        self.over = True
        self.join()


class Agent:
    """Somebody with a worktree of their own."""

    def __init__(self, desk, number):
        self.desk, self.number = desk, number
        self.worktree, self.temporary = desk.place / f'agent-{number}', desk.place / f'temporary-{number}'
        self.temporary.mkdir()
        measure.git(desk.repository, 'worktree', 'add', '--detach', str(self.worktree))
        if desk.linker:
            shutil.copytree(desk.huge, self.worktree / 'huge')

    def edit(self, crate):
        source = self.worktree / f'crates/{crate}/src/number.rs'
        before = next(it for it in source.read_text().splitlines() if it.strip().isdigit())
        source.write_text(source.read_text().replace(before, f'    {next(numbers)}', 1))

    def start(self, command, **more):
        said = open(self.desk.place / f'said-{self.number}', 'w+')
        env = {**self.desk.env, 'TMPDIR': str(self.temporary), **more}
        # Each one has a terminal of its own.
        child = subprocess.Popen(command, cwd=self.worktree, env=env, stdout=said, stderr=subprocess.STDOUT,
                                 start_new_session=True)
        child.said, child.began = said, time.monotonic()
        return child

    def wait(self, child, what):
        """Waits for the answer, and says how it was."""
        seen = dict.fromkeys(('looks', 'some_wait_for_a_turn', 'some_wait_for_the_same', 'all_wait_for_a_turn',
                              'all_wait_for_the_same'), 0)
        self.desk.machine.asking[child.pid] = seen
        exit_code = child.wait()
        took = time.monotonic() - child.began
        self.desk.machine.asking.pop(child.pid, None)
        share = took / max(1, seen.pop('looks'))
        if exit_code not in (0, -signal.SIGKILL):
            child.said.seek(0)
            print(f'{what}, agent {self.number}: ended with {exit_code}\n{child.said.read()[-3000:]}', flush=True)
        return {'setup': self.desk.setup, 'what': what, 'agent': self.number, 'seconds': round(took, 2),
                'exit': exit_code, **{name: round(it * share, 2) for name, it in seen.items()}}

    def ask(self, what):
        return self.wait(self.start(self.desk.command), what)

    def link(self, what):
        """Builds the program with the huge link, after an edit."""
        (self.worktree / 'huge/src/main.rs').write_text(f'fn main() {{\n    println!("{{}}", {next(numbers)});\n}}\n')
        target = f'CARGO_TARGET_{self.desk.host.upper().replace("-", "_")}_LINKER'
        command = ['cargo', 'build', '--manifest-path', 'huge/Cargo.toml']
        return self.wait(self.start(command, **{target: str(self.desk.linker)}), what)


class Desk:
    """A setup with nothing built and an empty store."""

    def __init__(self, options, setup, repository, chispa, linker=None):
        self.options, self.setup, self.repository, self.linker = options, setup, repository, linker
        self.place = options.work / setup
        shutil.rmtree(self.place, ignore_errors=True)
        measure.git(repository, 'worktree', 'prune')
        self.place.mkdir()
        home = self.place / 'home'
        self.env = {**os.environ, 'RUSTUP_TOOLCHAIN': measure.RUST, 'CARGO_NET_OFFLINE': 'true',
                    'CARGO_TERM_COLOR': 'never', 'CHISPA_HOME': str(home), 'CHISPA_UPDATE': 'off'}
        self.chispa = chispa
        self.command = [chispa, *measure.TEST] if setup == 'chispa' else ['cargo', *measure.TEST]
        if setup.startswith('cache'):
            self.env['RUSTC_WRAPPER'] = chispa
        self.table = home / 'cache/permits/table-1'
        if setup.endswith('no-turns'):
            (home / 'cache').mkdir(parents=True, mode=0o700)
            home.chmod(0o700)
            (home / 'cache/permits').touch(0o600)
        says = subprocess.run(['rustc', '-vV'], env=self.env, check=True, capture_output=True, text=True).stdout
        self.host = says.split('host: ')[1].split()[0]
        self.huge = self.place / 'huge'
        if linker:
            (self.huge / 'src').mkdir(parents=True)
            (self.huge / 'Cargo.toml').write_text('[package]\nname = "huge"\nedition = "2021"\n\n[workspace]\n')
        self.agents = [Agent(self, it) for it in range(AGENTS)]
        self.machine = Machine(self.table)

    def say(self, **row):
        row = {'setup': self.setup, **row}
        with open(self.options.out, 'a') as file:
            file.write(json.dumps(row) + '\n')
        print(json.dumps(row), flush=True)

    def together(self, jobs, every=0.0):
        """Each one in a thread, so many seconds after each other. They give rows, or nothing."""
        def work(at, job):
            time.sleep(at * every)
            found = job()
            for it in found if isinstance(found, list) else [found] if found else []:
                self.say(**it)

        threads = [threading.Thread(target=work, args=it) for it in enumerate(jobs)]
        for it in threads:
            it.start()
        for it in threads:
            it.join()

    def edits(self, agent, what, times=3):
        """What an agent does all day: a change, a question, and some seconds of thinking."""
        rows = []
        for crate, wait in zip(itertools.cycle(measure.CRATES), measure.WAITS[:times]):
            agent.edit(crate)
            rows.append(agent.ask(what))
            time.sleep(wait)
        return rows

    def quiet(self, limit=120):
        """Waits until nothing of a build is running any more. Says how long that took."""
        started = time.monotonic()
        while time.monotonic() - started < limit:
            if not any(name in ('cargo', 'chispa', 'rustc') and state != 'Z' for _, name, state in processes().values()):
                return round(time.monotonic() - started, 2)
            time.sleep(LOOK)
        return None

    def is_ours(self, number):
        """Whether a process works for one of these agents. Whoever else builds on this machine has another home."""
        try:
            variables = Path(f'/proc/{number}/environ').read_bytes().split(b'\0')
        except OSError:
            return False
        return f'CHISPA_HOME={self.env["CHISPA_HOME"]}'.encode() in variables

    def end(self):
        self.quiet()
        self.machine.end()
        shutil.rmtree(self.place)


def waits(desk):
    desk.together([lambda agent=it: agent.ask('from nothing') for it in desk.agents], every=2)
    desk.quiet()
    desk.together([lambda agent=it: desk.edits(agent, 'edits') for it in desk.agents])


def link(desk):
    first, second, *others = desk.agents
    desk.together([lambda agent=it: agent.ask('from nothing') for it in desk.agents])

    def with_links(name, *jobs):
        desk.quiet()
        machine = desk.machine
        machine.least_free, machine.most_swap = 1 << 30, 0
        ended = memory()[2]
        desk.together([*jobs, *(lambda agent=it: desk.edits(agent, name) for it in others)])
        desk.say(what=f'{name}: the machine', least_free_mb=machine.least_free, most_swap_mb=machine.most_swap,
                 ended_for_want_of_memory=memory()[2] - ended)

    with_links('no link')
    with_links('a link that nobody knows', lambda: first.link('the link, not known'))
    with_links('a link', lambda: first.link('the link'))
    with_links('two links', lambda: first.link('two at once'), lambda: second.link('two at once'))


def kill(desk):
    first, *others = desk.agents

    def dies():
        child = first.start(desk.command)
        time.sleep(8)
        there = processes()
        started = [(it, there[it][1]) for it in below(child.pid, there)]
        # Only the one that the agent has started, which is the worst that can happen: nobody tells the others.
        os.kill(child.pid, signal.SIGKILL)
        killed = time.monotonic()
        child.wait()
        while any(it in there and there[it][1] == name and there[it][2] != 'Z' for it, name in started):
            time.sleep(0.02)
            there = processes()
        rows = [{'what': 'what it had started is gone', 'seconds': round(time.monotonic() - killed, 2),
                 'processes': len(started)}]
        return rows + [first.ask('from nothing, once more after it was killed')]

    desk.together([dies, *(lambda agent=it: agent.ask('from nothing, and one is killed') for it in others)], every=1)
    desk.quiet()
    if desk.setup != 'chispa':
        return
    for what in ('nobody is killed', 'whoever confirms is killed'):
        first.edit('globset')
        desk.say(**first.ask(f'an edit, and {what}'))
        if what != 'nobody is killed':
            time.sleep(0.5)
            behind = [it for it, (_, name, state) in processes().items()
                      if name in ('cargo', 'chispa') and state != 'Z' and desk.is_ours(it)]
            for it in behind:
                try:
                    os.kill(it, signal.SIGKILL)
                except ProcessLookupError:
                    pass
            desk.say(what='killed behind', processes=len(behind))
        desk.say(**first.wait(first.start([desk.chispa, 'wait']), f'stock Rust confirms, and {what}'))
        desk.say(what=f'quiet after that, and {what}', seconds=desk.quiet())
    first.edit('cli')
    desk.say(**first.ask('the next edit'))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('what', choices=['waits', 'link', 'kill'])
    parser.add_argument('--chispa', type=Path)
    parser.add_argument('--work', type=Path, default=Path('/tmp/trouble'))
    parser.add_argument('--out', type=Path)
    parser.add_argument('--setups', type=lambda text: text.split(','), default=['cargo', 'cache', 'chispa'])
    parser.add_argument('--times', type=int, default=1)
    options = parser.parse_args()
    repository, linker = options.work / 'repository', options.work / 'linker.py'
    # In there it deletes what has the name of a setup, and a clone of this repository is called `chispa` too.
    if options.work.exists() and any(options.work.iterdir()) and not linker.exists():
        sys.exit(f'error: {options.work} is not empty. What is there could be deleted, so give another directory')
    for name in measure.NOT_AT_HOME:
        os.environ.pop(name, None)
    options.out = (options.out or measure.HERE / f'results/{options.what}.jsonl').resolve()
    options.out.parent.mkdir(parents=True, exist_ok=True)
    options.out.unlink(missing_ok=True)
    if not options.chispa:
        measure.run('cargo', 'build', '--release', '--locked', '-p', 'chispa', cwd=measure.REPOSITORY)
        options.chispa = Path(os.environ.get('CARGO_TARGET_DIR', measure.REPOSITORY / 'target')) / 'release/chispa'
    options.work.mkdir(parents=True, exist_ok=True)
    linker.write_text(LINKER)
    linker.chmod(0o755)
    measure.fetch(repository)
    measure.with_numbers(repository)
    for _ in range(options.times):
        for setup in options.setups:
            desk = Desk(options, setup, repository, str(options.chispa.resolve()),
                        linker if options.what == 'link' else None)
            {'waits': waits, 'link': link, 'kill': kill}[options.what](desk)
            desk.end()


if __name__ == '__main__':
    sys.exit(main())
