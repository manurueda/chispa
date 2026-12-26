#!/usr/bin/env python3
"""What a build waits because the libraries of its macros are new to macOS, as they are in each new worktree.

  macros.py PROJECT FOLDER [ROUNDS]

It builds PROJECT, a package with `src/lib.rs`, once in FOLDER. Then it clones all of that for each build, as a cache
does when it brings something to another worktree, and changes a comment in the library. So Cargo builds the package
again, and the compiler loads its macros. It does so in turn as it is and after having macOS look through the macros,
and prints the milliseconds of each of the ROUNDS (8)."""
import glob
import json
import os
import statistics
import subprocess
import sys

from first_launch import ask, together, took


def build(place):
    subprocess.run(['cargo', 'build', '--quiet', '--offline', '--locked'], cwd=place, check=True)


def main():
    project, folder, rounds = sys.argv[1], sys.argv[2], int(sys.argv[3]) if len(sys.argv) > 3 else 8
    os.makedirs(folder)
    built = f'{folder}/built'
    subprocess.run(['cp', '-cR', project, built], check=True)
    build(built)
    macros = [os.path.relpath(it, built) for it in glob.glob(f'{built}/target/debug/**/*.dylib', recursive=True)]
    builds = {'as it is': [], 'after asking about the macros': []}
    asking = []
    for turn in range(rounds):
        for how, times in sorted(builds.items(), reverse=turn % 2 == 0):
            place = f'{folder}/{turn}-{how[:2]}'
            subprocess.run(['cp', '-cRp', built, place], check=True)
            with open(f'{place}/src/lib.rs', 'a') as source:
                source.write(f'// {turn} {how}\n')
            if how != 'as it is':
                asking.append(took(together, ask, [f'{place}/{it}' for it in macros]))
            times.append(took(build, place))
    said = {'macros': [os.path.basename(it) for it in macros]}
    for what, times in {'to ask about all of them at once': asking, **builds}.items():
        said[what] = {'each': [round(it) for it in times], 'the middle': round(statistics.median(times))}
    print(json.dumps(said, indent=1))


if __name__ == '__main__':
    main()
