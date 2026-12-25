"""Gives the files that are as they were in an earlier build the times that they had then, as if the folder had been
here all the time. Cargo goes by the times: it compiles again what is older than a file that it was made from, and a
checkout gives a new time to every file.

times.py save FILE       after a build: writes down the content and the time of every file of the checkout
times.py restore FILE    before the next one, on another machine: gives them back to the files with the same content

A file with another content keeps its new time, and one that Git does not know too. So nothing looks older than it is.
"""
import json
import os
import subprocess
import sys
import time


def git(*words):
    return subprocess.run(['git', *words], capture_output=True, check=True).stdout.decode().split('\0')


def files():
    """The files of the checkout, each with the name that Git has for its content. Without those that somebody has
    written in since: what Git says is not what is in them."""
    written = set(git('diff', '--name-only', '-z'))
    for line in filter(None, git('ls-files', '--stage', '-z')):
        about, path = line.split('\t', 1)
        mode, content, _ = about.split(' ')
        # The time of a link is that of what it leads to.
        if mode.startswith('100') and path not in written:
            yield path, f'{mode} {content}'


def save(file):
    known = {path: [content, os.stat(path).st_mtime_ns] for path, content in files()}
    with open(file, 'w') as out:
        json.dump({'at': time.time_ns(), 'files': known}, out)


def restore(file):
    with open(file) as text:
        known = json.load(text)
    if known['at'] >= time.time_ns():
        sys.exit('That build was after now. One of the two clocks is wrong, so every file stays new')
    same = 0
    for path, content in files():
        was, at = known['files'].get(path, (None, None))
        if was == content:
            os.utime(path, ns=(at, at))
            same += 1
    print(f'{same} files are as they were, of {len(known["files"])}')


if __name__ == '__main__':
    {'save': save, 'restore': restore}[sys.argv[1]](sys.argv[2])
