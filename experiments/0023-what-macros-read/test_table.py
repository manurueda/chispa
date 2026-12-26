#!/usr/bin/env python3
"""Tries `table.py` with lines like those that a Mac would give, because Linux gives none: python3 test_table.py"""
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
PLACE = '/private/var/folders/ab/xyz/T/chispa-0023.abcdef'
ONE, TWO = f'{PLACE}/worktrees/one', f'{PLACE}/worktrees/two'
HOME = '/Users/somebody'
TOOLCHAIN = f'{HOME}/.rustup/toolchains/1.100.1-aarch64-apple-darwin'
DOWNLOADS = f'{PLACE}/cargo/registry/src/index.crates.io-0123'
ABOUT = {
    'place': PLACE, 'toolchain': TOOLCHAIN, 'path': f'{TOOLCHAIN}/bin:/usr/bin:/bin', 'registries': ['index.crates.io-0123'],
    'developer': f'{HOME}/Applications/Xcode.app/Contents/Developer', 'should_see': True, 'date': '2026-01-01',
    'private': [HOME, PLACE, 'the-mac.local', '/var/folders/'], 'rust': 'Rust 1.100.1', 'system': 'macOS', 'commit': 'c' * 40,
    'seconds': {'one': 1, 'two': 2}, 'megabytes': 3,
}
SEEN = {'files': [], 'folders': [], 'dated': [], 'present': [], 'links': [], 'absent': [], 'variables': [], 'all_variables': False,
        'clock': False, 'place': False, 'machine': [], 'known': [], 'written': [], 'started': [], 'blind': []}


def crate(name, told=(), asked=(), is_watched=True, **seen):
    folder = f'{ONE}/{name}'
    return {'kind': 'crate', 'package': name, 'version': '0.1.0', 'folder': folder, 'out': None, 'here': ONE,
            'crate': name.replace('-', '_'), 'is_download': False, 'is_watched': is_watched, 'may_run_macros': True,
            'has_worked': True, 'told': {'files': [f'{name}/src/lib.rs', *told], 'variables': list(asked), 'trouble': None},
            'seen': {**SEEN, **seen}}


def script(name, log, said=(), included=()):
    return {'kind': 'script', 'package': name, 'version': '1.0.0', 'folder': f'{DOWNLOADS}/{name}-1.0.0', 'here': '/',
            'out': f'{ONE}/target/debug/build/{name}/0123456789abcdef/out', 'has_worked': True, 'log': ['w1', *log],
            'said': list(said), 'included': list(included)}


def control():
    folder = f'{ONE}/macro-control-everything'
    return crate('macro-control-everything', files=[f'{folder}/words.txt'], folders=[f'{folder}/words'],
                 absent=[f'{folder}/not-there.txt'], variables=['CARGO_MANIFEST_DIR', 'CONTROL_VARIABLE', 'RUST_BACKTRACE'],
                 clock=True, started=['/usr/bin/true'], blind=['runs /usr/bin/true, which nobody can look into',
                 'connects to 127.0.0.1:1, which is not one of its own servers'])


class Tables(unittest.TestCase):
    def make(self, lines, journals=((), ()), changes=('macro_control_everything',), **about):
        """The table, what somebody who runs it hears, and how it ends."""
        with tempfile.TemporaryDirectory() as folder:
            work, out = Path(folder, 'work'), Path(folder, 'out')
            work.mkdir()
            (work / 'about.json').write_text(json.dumps({**ABOUT, **about}))
            names = {it['crate'] for it in lines if it['kind'] == 'crate'}
            macros = [{'crate': it.replace('_', '-'), 'uses': it, 'how': 'as usual'} for it in sorted(names)]
            scripts = sorted({it['package'] for it in lines if it['kind'] == 'script'} | {'unseen'})
            scripts = [{'name': it, 'version': '1.0.0'} for it in scripts]
            (work / 'subjects.json').write_text(json.dumps({'macros': macros, 'scripts': scripts}))
            (work / 'spy').write_text(''.join(json.dumps(it) + '\n' for it in lines))
            for number, journal in enumerate(journals, 1):
                (work / f'journal-{number}').write_text(''.join(json.dumps(it) + '\n' for it in journal))
                same = lambda it: number if it in changes else 0
                (work / f'twice-{number}').write_text(''.join(f'{same(it)} {it}\n' for it in sorted(names)))
            done = subprocess.run([sys.executable, '-I', HERE / 'table.py', work, out], capture_output=True, text=True)
            texts = {it.name: it.read_text() for it in out.iterdir()} if out.exists() else {}
            for text in texts.values():
                for private in ABOUT['private']:
                    self.assertNotIn(private, text)
            return texts.get('table.md', ''), done.stdout + done.stderr, done.returncode

    def row(self, table, name):
        rows = [it for it in table.split('\n') if it.startswith(f'| `{name}`')]
        self.assertEqual(len(rows), 1, f'{name} in\n{table}')
        return rows[0]

    def usual(self, *lines, **more):
        nothing = crate('macro-control-nothing', variables=['RUST_BACKTRACE'])
        table, said, code = self.make([control(), nothing, script('a-script', ['srustc']), *lines], **more)
        self.assertEqual(code, 0, said)
        return table

    def test_what_nobody_was_told_of(self):
        folder = f'{ONE}/macro-it'
        table = self.usual(
            crate('macro-it', told=['macro-it/said.txt'], asked=['SAID'], files=[f'{folder}/said.txt', f'{folder}/secret.txt',
                  f'{ONE}/target/debug/libsome.dylib'], absent=[f'{PLACE}/.env'], dated=[folder]))
        row = self.row(table, 'macro_it')
        self.assertIn('**a file:** `<worktree>/macro-it/secret.txt`; **a file that is not there:** `<place>/.env` |', row)
        self.assertIn('| reads files, reads variables |', row)
        for it in ('said.txt', 'dylib', 'SAID'):
            self.assertNotIn(it, row)

    def test_what_every_macro_does_is_of_none(self):
        table = self.usual(crate('macro-pure', variables=['RUST_BACKTRACE', 'CARGO_PKG_NAME', '']))
        self.assertIn('| nothing | pure |', self.row(table, 'macro_pure'))
        self.assertIn('| nothing | reads files |', self.row(self.usual(crate('macro-honest', told=['macro-honest/a.txt'])), 'macro_honest'))

    def test_one_that_goes_by_chance(self):
        table = self.usual(crate('macro-dice'), changes=('macro_control_everything', 'macro_dice'))
        self.assertIn('| by chance |', self.row(table, 'macro_dice'))

    def test_a_script(self):
        package, out = f'{DOWNLOADS}/z-1.0.0', f'{ONE}/target/debug/build/z/0123456789abcdef/out'
        sdk = f'{ABOUT["developer"]}/SDKs/MacOSX.sdk/usr/include'
        log = [f'm{ONE}/target/debug/build/z/0123456789abcdef/real-build-script', f'r{package}/src/z.c', f'r{package}/named.h',
               f'd{out}/z.o', 'vCC', 'vZ_STATIC', 'vOUT_DIR', 'k', f'a{TOOLCHAIN}/bin/tool', 'a/usr/bin/tool', 'scc', 'n/usr/bin/cc',
               'o-c', 'gPATH', f's{TOOLCHAIN}/bin/rustc', f'r{HOME}/.config/z.toml', 'xasks for the time', 'xuses the network',
               'xforgets something']
        table = self.usual(script('z', log, ['cargo:rerun-if-env-changed=CC', 'cargo::rerun-if-changed=named.h', 'cargo:rustc-link-lib=z'],
                                  [f'. {sdk}/stdio.h', f'.. {sdk}/stddef.h']))
        row = self.row(table, 'z 1.0.0')
        for it in ('**a file:** `2 headers of Xcode`, `<home>/.config/z.toml`;', '`Z_STATIC`', '`all of them, which the crate',
                   '**a program:** `cc`, `tool, looked for in PATH`;', 'the date', '**the network:**', '`forgets something`', '| 1 |'):
            self.assertIn(it, row)
        for it in ('`CC`', 'OUT_DIR', 'rustc', 'z.o', 'named.h', 'nothing'):
            self.assertNotIn(it, row)
        # If it says nothing, Cargo goes by all that there is in the package.
        self.assertIn('| 0 |', self.row(self.usual(script('z', [f'r{package}/src/z.c'])), 'z 1.0.0'))
        self.assertIn('| not seen |', self.row(table, 'unseen 1.0.0'))

    def test_the_second_folder(self):
        entry = lambda what, outcome, **more: {'what': what, 'here': f'{TWO}/x', 'outcome': outcome, 'why': None, 'unshared': None,
                                               'cost': 1000, **more}
        journals = ([entry('macro_a', 'Kept'), entry('macro_b', 'Tied', unshared=f'it names {ONE}/x'), entry('the build script of z', 'Kept')],
                    [entry('macro_a', 'Reused'), entry('macro_b', 'Tied', unshared=f'it names {TWO}/x'),
                     entry('the build script of z', 'Reused')])
        table = self.usual(crate('macro-a'), crate('macro-b'), script('z', []), journals=journals)
        self.assertTrue(self.row(table, 'macro_a').endswith('| yes |'))
        self.assertTrue(self.row(table, 'macro_b').endswith('| no: it names <worktree>/x |'))
        self.assertTrue(self.row(table, 'z 1.0.0').endswith('| yes |'))
        self.assertIn('| 1.0 | 1 | it names <worktree>/x | macro_b |', table)

    def test_a_spy_that_does_not_see_is_not_believed(self):
        nothing = crate('macro-control-nothing')
        table, said, code = self.make([control(), nothing, script('z', [])], changes=())
        self.assertEqual(code, 1, said)
        self.assertIn('not all: chance', table)
        self.assertEqual(self.make([control(), nothing])[2], 1, 'there was no build script')
        everything = ('macro_control_everything', 'macro_control_nothing')
        self.assertEqual(self.make([control(), nothing, script('z', [])], changes=everything)[2], 1, 'all of them change')

    def test_nothing_of_the_machine_is_written(self):
        lines = [control(), crate('macro-control-nothing'), script('z', ['xasks the-mac.local'])]
        table, said, code = self.make(lines)
        self.assertEqual((table, code), ('', 1), said)
        self.assertIn('nothing is written', said)

    def test_where_nobody_can_see(self):
        lines = [crate('macro-it', is_watched=False)]
        table, said, code = self.make(lines, should_see=False)
        self.assertEqual(code, 0, said)
        self.assertIn('does not show what macros and build scripts look at', table)
        self.assertIn('| not seen | not seen |', self.row(table, 'macro_it'))
        self.assertNotIn('pure', table)
        self.assertEqual(self.make(lines)[2], 1, 'a Mac should have seen it')


if __name__ == '__main__':
    unittest.main()
