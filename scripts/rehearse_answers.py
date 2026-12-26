#!/usr/bin/env python3
"""Whether `hunt_answers.py` still finds mistakes: in place of `chispa` it asks a stand-in that is wrong on purpose.

    python3 scripts/rehearse_answers.py [--seconds 60] [--out reports/rehearsals] [MISTAKE...]

The stand-in does what `docs/architecture/verdicts.md` says. It needs no Cargo, because it reads the project from the
disk, as the hunt does. Some of the mistakes below have been in our own code: `left`, `elsewhere`, `copy`, `ahead`,
`permissions`, `hidden`, `modes` and `built`. Any other word is the name of a thing that a test looks at, and the
stand-in does not see it. Without any mistake the hunt has to find nothing.

It ends with 1 if the hunt has not found a mistake, or has found one that is not there. Whether it meets one goes by
chance, so what it has not found it tries again with other seeds, three times at most.
"""
import argparse
import json
import os
import random
import sys
import tempfile
import threading
import time
from pathlib import Path
from types import SimpleNamespace

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
import hunt_answers as hunt  # noqa: E402

MISTAKES = {
    'none': 'nothing',
    'left': 'it repeats an answer after the tests of another command have left something',
    'elsewhere': 'it repeats what is true in the other worktree, whatever there is in this one',
    'copy': 'the guard asks a second time where the tests have left something the first time',
    'guard': 'the guard lets everything through',
    'added': 'the guard looks at the files, and not at what was added to the commit',
    'some': 'the guard takes some tests for all of them',
    'ahead': 'the guard goes by the tests of one package that nobody has asked for since the last edit',
    'permissions': 'the guard thinks that everybody may read every file',
    'confirmed': 'it says that something is confirmed, although it has changed since',
    'script': 'it does not see that a program may not be run any more',
    'ignored': 'it does not see what is in a file that Git ignores',
    'cases': 'it does not see a file that only a macro has looked for',
    'built': 'stock Rust takes what plain Cargo has built with an edit, though somebody has taken that back',
    'along': 'whoever asks the same as somebody else hears the answer that began before an edit',
    'more': 'it goes on saying what stock Rust said, although nobody can tell whether all is as it was',
    'alone': 'it takes for its answer that a test fails without another one that it needs',
    'hidden': 'it does not think of what Git was told not to look at, and a commit has that',
    'modes': 'the guard goes by who can execute a file here, and a commit by what Git has written down',
    'index': 'the guard looks at what is staged, also if somebody commits only some files, or all of them with `-a`',
    'worktree': 'in a linked worktree the guard looks at what is staged in the main one',
    'solved': 'the guard lets through whatever comes out of a conflict',
    'rebased': 'the guard lets everything through in the middle of a rebase',
    'checked': 'it takes for the answer of Clippy what `cargo check` says',
    'settings': 'it does not see that the settings of Clippy have come or gone',
}
# What has to be in all the projects, or the hunt may not meet the mistake.
MACROS = ['--ahead', '0', '--whispers', '1']
NEEDS = {'ahead': ['--ahead', '1'], 'cases': MACROS, 'built': MACROS, 'more': ['--ahead', '0', '--more', '1'],
         'alone': ['--order', '1'], 'checked': ['--builds', '1'], 'settings': ['--builds', '1'],
         **{it: ['--commits', '1'] for it in ('index', 'worktree', 'solved', 'rebased')}}
# Asks the stand-in, which is in another process, and ends as it says.
CLIENT = '''#!/bin/sh
[ "$1" != _committed ] || exit 0
printf '%s\\n' "$PWD" "$GIT_INDEX_FILE" "$@" > "{home}/asks"
read code < "{home}/hears"
exit "$code"
'''
HOOK = '''#!/bin/sh
chispa guard || exit 1
'''


class Known(SimpleNamespace):
    """An answer: the `question`, the `source` and the `marks` of then, what `fails`, whether it `is_sure`, and whether
    somebody `has_asked` or it was only repeated after an edit."""

    def weight(self):
        """How much it matters, among others about the same source."""
        return bool(self.fails), self.is_sure == bool(self.fails)


class StandIn:
    """What `chispa` knows of one project. It has a list of answers for each worktree."""

    def __init__(self, lane, mistake):
        self.lane, self.mistake, self.tried, self.dice = lane, mistake, set(), random.Random(lane.seed)
        self.known = {root: [] for root in lane.trees}
        # Then what it knows is good for nobody later.
        self.has_more = lane.has_more and mistake != 'more'
        # The last thing that somebody asked there, and about what.
        self.last = {}
        # What tests have left there. While it is as they have left it, the source has the same name.
        self.left = {root: set() for root in lane.trees}
        # What somebody is hearing in each worktree, and to which question.
        self.under_way = {}
        # Of what only a macro reads: what was wrong when somebody built there, and what stock Rust found the last time.
        self.built, self.noted = {root: set() for root in lane.trees}, {}

    def marks(self, root):
        return frozenset(self.lane.marks_in(root))

    def source(self, root, added=None):
        self.left[root] &= self.marks(root)
        files, around = self.lane.source(root, added)
        return files, (around, self.marks(root) - self.left[root])

    def about(self, root, source):
        """What they go by there about this source: for each question, the last answer with what the tests have left by
        now, or else the last one."""
        known = [it for it in self.known[root] if it.source == source]
        known.sort(key=lambda it: it.marks == self.marks(root))
        return list({it.question: it for it in known}.values())

    def run(self, root, programs):
        """What fails, and leaves what the tests leave."""
        fails = self.lane.expected(root, programs)
        compiles = not {'it does not compile', 'leaf twice', 'strict', 'half a package'} & set(fails)
        for name, who in [('itself', hunt.APP_TESTS), ('left', hunt.LEAVES)]:
            if compiles and who in programs and name not in self.marks(root):
                place = next(it for it in hunt.CELLS if it.name == name).place(root)
                place.parent.mkdir(parents=True, exist_ok=True)
                place.write_text(name)
                self.left[root].add(name)
        # What fails next to others is tried again, alone, and by then this one is there.
        return self.seen([it for it in fails if it != 'itself' or it not in self.marks(root)])

    def whispered(self, root):
        return {it.name for it in hunt.CELLS if it.name in hunt.WHISPERS and not it.is_good(self.lane, root)}

    def build(self, root, fails):
        """Stock Rust builds where they work, and only looks whether the files say what they said the last time."""
        now = self.whispered(root)
        says = {it.name: hunt.look(it.place(root)) for it in hunt.CELLS if it.name in hunt.WHISPERS}
        if self.noted.get(root) != says:
            self.built[root], self.noted[root] = now, says
        return sorted(set(fails) - now | self.built[root])

    def seen(self, fails):
        return [] if fails == [self.mistake] else fails

    def answer(self, args, dir, index=None):
        """The code, what goes to the standard output, and what goes to the other one. In a hook of a commit, `index`
        has what will be in it."""
        root = next(it for it in self.lane.trees if dir.is_relative_to(it))
        verb, rest = args[0], [it for it in args[1:] if it not in ('--json', '--again')]
        if verb == 'test':
            inside = '' if dir == root else os.path.relpath(dir, root)
            question = inside, tuple(self.lane.for_cargo(root, inside, args))
            asked, theirs = self.under_way.get(root, (None, None))
            if self.mistake == 'along' and asked == question:
                return theirs
            said = self.test(root, question, '--engine' in rest or 'Cargo.toml' in ' '.join(rest))
            self.under_way.setdefault(root, (question, said))
            return said
        if verb == 'ahead' and root in self.last:
            self.test(root, self.last[root][0], False, has_asked=False)  # Nobody hears it.
        if verb in hunt.VERBS:
            question = os.path.relpath(dir, root).removeprefix('.'), tuple(self.lane.for_cargo(root, '', args))
            return self.test(root, question, True)
        if verb == 'guard' and 'install' in rest:
            hook = root / '.git/hooks/pre-commit'
            hook.parent.mkdir(exist_ok=True)
            hook.write_text(HOOK)
            hook.chmod(0o755)
            return 0, '', ''
        if verb == 'guard':
            return self.guard(root, index)
        return self.look(root, verb == 'wait') if verb in ('status', 'wait') else (0, '', '')

    def look(self, root, is_waiting):
        """What is known there about the source of now. If that is nothing and something about the last question is
        not sure yet, they go by what was around the files then."""
        now = self.source(root)
        known = self.about(root, now)
        if not known and root in self.last:
            known = self.about(root, (now[0], self.last[root][1][1]))
            known = [it for it in known if not all(it.is_sure for it in known)]
        unsure = [it for it in known if self.has_more or not it.is_sure]
        if is_waiting and unsure:
            settled = [self.settle(root, now, it.question, it.has_asked) for it in unsure]
            known = self.about(root, now) if unsure[0].source == now else settled
        if not known:
            return 2 if is_waiting else 0, json.dumps({'verdict': 'unanswered'}), ''
        worst = max(known, key=Known.weight)
        if self.has_more and worst.is_sure and not is_waiting:
            return 0, json.dumps({'verdict': 'unanswered'}), ''
        if self.mistake == 'confirmed' and not worst.fails:
            worst = Known(**{**vars(worst), 'is_sure': True})
        return 101 if is_waiting and worst.fails else 0, self.word(root, worst), ''

    def settle(self, root, now, question, has_asked, fails=None):
        """Stock Rust answers about what there is now."""
        if fails is None:
            fails = self.seen(self.what_fails(root, question))
        self.known[root].append(Known(question=question, source=now, marks=self.marks(root), fails=fails, is_sure=True,
                                      has_asked=has_asked))
        return self.known[root][-1]

    def test(self, root, question, is_sure, has_asked=True):
        others = [it for it in self.known.values() if it is not self.known[root]] if self.mistake == 'elsewhere' else []
        now = self.source(root)
        self.last[root] = question, now
        answers = [it for known in [*others, self.known[root]] for it in known]
        same = [it for it in answers if (it.question, it.source) == (question, now)]
        if self.mistake not in ('left', 'elsewhere'):
            same = [it for it in same if it.marks == self.marks(root)]
        if same and not self.has_more:
            same[-1].has_asked |= has_asked
            return 101 if same[-1].fails else 0, self.word(root, same[-1]), 'Reused the answer'
        if question[1][:1] and question[1][0] in hunt.VERBS:
            return self.build_only(root, question, now)
        fails = self.run(root, self.programs(question))
        if is_sure and self.mistake == 'built' and hunt.APP in self.programs(question):
            fails = self.build(root, fails)
        if not is_sure and self.mistake == 'alone' and hunt.ORDER in self.programs(question):
            fails = fails or ['order'] * (self.dice.random() < .1)
        this = Known(question=question, source=now, marks=self.marks(root), fails=fails, is_sure=is_sure,
                     has_asked=has_asked)
        self.known[root].append(this)
        return 101 if fails else 0, self.word(root, this), ''

    def build_only(self, root, question, now):
        fails = self.what_fails(root, question)
        if self.mistake == 'checked':
            fails = [it for it in fails if it not in hunt.LINTS]
        if self.mistake == 'settings':
            fails = [it for it in fails if it != 'settings of Clippy']
        this = self.settle(root, now, question, True, fails)
        return 101 if fails else 0, self.word(root, this), ''

    def what_fails(self, root, question, added=None):
        return self.lane.what_fails(root, question[0], list(question[1]), added)

    def lets_all_through(self, root):
        """Whether it does, because of what Git is doing there."""
        there = {'solved': ['MERGE_HEAD', 'CHERRY_PICK_HEAD'], 'rebased': ['rebase-merge']}.get(self.mistake, [])
        return any((Path(self.lane.head(root, '--absolute-git-dir')) / it).exists() for it in there)

    def guard(self, root, index=None):
        if self.lets_all_through(root):
            return 0, json.dumps({'may_commit': True}), ''
        if self.mistake == 'worktree' and root != self.lane.trees[0]:
            index = Path(self.lane.head(self.lane.trees[0], '--absolute-git-dir')) / 'index'
        if self.mistake == 'index':
            index = None
        added = None if self.mistake == 'added' else self.lane.added(root, index, 'added, for the stand-in')
        source = self.source(root, added)

        def stock(programs):
            bad = set(self.lane.expected(root, programs, added)) - self.lane.unwritten(root)
            if self.mistake == 'permissions' and hunt.APP_TESTS in programs:
                bad = bad - {'key', 'public'} | {'key'}
            if self.mistake == 'hidden':
                bad = {it.name for it in hunt.CELLS if it.name in bad and self.lane.is_here(it, root)}
            if self.mistake == 'modes':
                bad = bad - {'script'} | {'script'} & set(self.lane.expected(root, programs))
            return self.seen(sorted(bad))

        for it in self.about(root, source):
            if not it.is_sure:
                self.settle(root, source, it.question, it.has_asked, stock(self.programs(it.question)))
        known = self.about(root, source)
        fails = {name for it in known for name in it.fails}
        counts = [it.question[1] for it in known if it.has_asked or self.mistake == 'ahead']
        if self.mistake != 'some':
            counts = [it for it in counts if hunt.is_enough(it)]
        if not fails and not counts:
            fails = set(stock(hunt.ALL))
            if self.mistake == 'copy':
                fails, self.tried = fails - self.tried, self.tried | {'itself'} & fails
            else:
                self.settle(root, source, ('', ('--workspace',)), True, sorted(fails))
        if self.mistake == 'guard':
            fails = set()
        return 1 if fails else 0, json.dumps({'may_commit': not fails}), ''

    @staticmethod
    def programs(question):
        return next((it[2] for it in [*hunt.ASKS, *hunt.NAMED] if (it[0], tuple(it[1])) == question), set())

    def word(self, root, known):
        word = ('confirmed' if known.is_sure else 'provisional') + ('_fail' if known.fails else '_pass')
        dir, words = known.question
        command = {'dir': dir, 'args': [*words] if words[:1] and words[0] in hunt.VERBS else ['test', *words]}
        is_enough = word == 'confirmed_pass' and known.has_asked and hunt.is_enough(known.question[1])
        may_commit = is_enough and (self.mistake == 'hidden' or not self.lane.lacks_files(root))
        return json.dumps({'verdict': word, 'may_commit': may_commit, 'command': command})


class Lane(hunt.Lane):
    """The one of the hunt, where neither `chispa` nor Cargo runs."""

    mistake = 'none'

    def program(self):
        for it in ('asks', 'hears'):
            os.mkfifo(self.home / it)
        client = self.home / 'client'
        client.write_text(CLIENT.format(home=self.home))
        client.chmod(0o755)
        return client

    def answer_hooks(self, child):
        """Answers what the hooks of this command of Git ask, until it ends."""
        def end():
            child.wait()
            (self.home / 'asks').write_text('')

        threading.Thread(target=end).start()
        while asked := (self.home / 'asks').read_text():
            dir, index, *args = asked.split('\n')[:-1]
            code, _, _ = self.stand_in.answer(args, Path(dir), Path(dir) / index if index else None)
            (self.home / 'hears').write_text(f'{code}\n')
        return child

    def start(self, args, dir, more=None):
        if args[0] == 'git':
            return self.answer_hooks(super().start(args, dir, more))
        if args[0] == self.options.chispa:
            self.stand_in = getattr(self, 'stand_in', None) or StandIn(self, self.mistake)
            said = self.stand_in.answer([str(it) for it in args[1:]], Path(dir))
            return SimpleNamespace(said=said, poll=lambda: None)  # It is on its way until somebody hears it.
        if args[0] == 'cargo':
            verb, *words = [it for it in args[1:] if it != '--no-fail-fast']
            return SimpleNamespace(said=self.cargo(verb, words, Path(dir)))
        return super().start(args, dir, more)

    def finish(self, child, limit=600):
        if not hasattr(child, 'said'):
            return super().finish(child, limit)
        if hasattr(self, 'stand_in'):
            under_way = self.stand_in.under_way
            for root in [it for it, (_, said) in under_way.items() if said is child.said]:
                del under_way[root]
        return child.said

    def cargo(self, verb, words, dir):
        root = next(it for it in self.trees if dir.is_relative_to(it))
        inside = '' if dir == root else os.path.relpath(dir, root)
        if verb in hunt.VERBS:
            return 101 if self.does_not_build(root, inside, [verb, *words]) else 0, '', ''
        if '--no-run' in words and hasattr(self, 'stand_in'):
            self.stand_in.built[root] = self.stand_in.whispered(root)
        for where, args, programs in [*hunt.ASKS, *hunt.NAMED]:
            if where == inside and [it for it in args if it != '--no-fail-fast'] == words:
                break
        else:
            programs = hunt.ALL
        return 101 if self.expected(root, programs) else 0, '', ''


def hunts_well(mistake, options, seed):
    """Whether the hunt finds this mistake and blames `chispa` for it, or finds nothing if there is none."""
    out = options.out / mistake
    with tempfile.TemporaryDirectory(prefix='rehearsal-') as folder:
        sys.argv = ['hunt', 'stand-in', '--folder', folder, '--out', str(out), '--steps', '60',
                    '--minutes', str(options.seconds / 60), '--seed', str(seed), '--lanes', str(options.lanes),
                    '--without', 'halfway,cargo test', *NEEDS.get(mistake, [])]
        try:
            hunt.main()
        except SystemExit as end:
            return end.code == 0 if mistake == 'none' else any(out.glob('finding-*'))
    return False


def main():
    parser = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    parser.add_argument('mistakes', nargs='*', metavar='MISTAKE', default=list(MISTAKES))
    parser.add_argument('--seconds', type=float, default=60)
    parser.add_argument('--seed', type=int, default=1)
    parser.add_argument('--lanes', type=int, default=4)
    parser.add_argument('--out', type=Path, default=Path('reports/rehearsals'))
    options = parser.parse_args()
    hunt.Lane, are_right = Lane, True
    hunt.takes_short_names = lambda: True
    # Nobody has to wait for a stand-in.
    hunt.time = SimpleNamespace(time=time.time, strftime=time.strftime, sleep=lambda _: None)
    for mistake in options.mistakes:
        Lane.mistake = mistake
        print(f'== {mistake}: {MISTAKES.get(mistake, "it does not see that")}', flush=True)
        for turn in range(1 if mistake == 'none' else 4):
            is_right = hunts_well(mistake, options, options.seed + 1000 * turn)
            if is_right:
                break
        are_right = are_right and is_right
        print(f'== {mistake}: {"right" if is_right else "THE HUNT IS WRONG"}', flush=True)
    sys.exit(0 if are_right else 1)


if __name__ == '__main__':
    main()
