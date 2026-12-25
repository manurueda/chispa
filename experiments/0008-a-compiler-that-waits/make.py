"""make.py DIR CRATES FILES OTHERS: makes up a workspace that is a Git repository, with a test in every crate."""
import os
import subprocess
import sys


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, 'w') as out:
        out.write(text)


def make(root, crates, files, others):
    write(f'{root}/Cargo.toml', '[workspace]\nresolver = "3"\nmembers = ["crates/*"]\n')
    write(f'{root}/.gitignore', 'target\n')
    for at in range(crates):
        # Layers of ten: each crate uses up to three of the layer below.
        below = [it for it in range(max(0, (at // 10 - 1) * 10), at // 10 * 10)][at % 5:][:3]
        needs = ''.join(f'part{it} = {{ path = "../part{it}" }}\n' for it in below)
        folder = f'{root}/crates/part{at}'
        write(f'{folder}/Cargo.toml',
              f'[package]\nname = "part{at}"\nversion = "0.1.0"\nedition = "2021"\n\n[dependencies]\n{needs}')
        mods = ''.join(f'pub mod m{it};\n' for it in range(files))
        uses = ' + '.join([f'part{it}::total(1)' for it in below] or ['0'])
        write(f'{folder}/src/lib.rs',
              f'//! Made up.\n{mods}\npub fn total(more: u64) -> u64 {{\n    let own = 1;\n    own + more + {uses}\n}}\n\n'
              '#[cfg(test)]\nmod tests {\n    #[test]\n    fn it_adds() {\n        assert!(super::total(1) >= 1);\n    }\n}\n')
        for it in range(files):
            lines = ''.join(f'pub fn f{n}(x: u64) -> u64 {{\n    x.wrapping_mul({n + 3}) ^ {it}\n}}\n' for n in range(8))
            write(f'{folder}/src/m{it}.rs', f'//! Module {it}.\n{lines}')
    for at in range(others):
        write(f'{root}/docs/d{at % 40}/page{at}.md', f'# Page {at}\n\n' + 'Some words that nobody reads. ' * 40 + '\n')
    git = ['git', '-c', 'user.name=x', '-c', 'user.email=x@example.com']
    for args in (['init', '-q'], ['add', '-A'], ['commit', '-qm', 'made up']):
        subprocess.run(git + args, cwd=root, check=True)


make(sys.argv[1], *map(int, sys.argv[2:5]))
