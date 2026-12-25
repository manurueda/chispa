#!/usr/bin/env python3
"""What the first launch of a new program takes on this Mac, and whether macOS can look through it beforehand.

  first_launch.py PROGRAM FOLDER [ROUNDS]

PROGRAM ends at once when it starts with `--version`. FOLDER is made and deleted again. Each launch is of a copy that is
signed with a name of its own, so macOS has never seen it. It prints the middle of the ROUNDS (5), in milliseconds.

Asking macOS to look is one call, `F_CHECK_LV` of `sys/fcntl.h`: whether this process may load the program as a library.
It runs nothing of the program."""
import fcntl
import json
import os
import shutil
import statistics
import struct
import subprocess
import sys
import threading
import time

F_CHECK_LV = 98


class Copies:
    """Copies of a program that nobody has ever started."""

    def __init__(self, folder):
        self.folder, self.made = folder, 0
        os.makedirs(folder)

    def new(self, program, many=1):
        paths = [f'{self.folder}/{self.made + it}' for it in range(many)]
        self.made += many
        for path in paths:
            subprocess.run(['cp', '-c', program, path], check=True)
            name = f'chispa.first.{os.getpid()}.{os.path.basename(path)}'
            sign = ['/usr/bin/codesign', '-s', '-', '-f', '-i', name, path]
            subprocess.run(sign, check=True, stderr=subprocess.DEVNULL)
        return paths


def ask(path):
    """Has macOS look through a program, and waits until it has."""
    with open(path, 'rb') as file:
        try:
            fcntl.fcntl(file, F_CHECK_LV, struct.pack('qQQ', 0, 0, 0))
        except OSError:
            pass  # It may not be a library, and that is no use to us.


def ask_and_go(path, patience=0.001):
    """The same from a process that does not wait for the answer."""
    child = os.fork()
    if child == 0:
        threading.Thread(target=ask, args=(path,), daemon=True).start()
        time.sleep(patience)
        os._exit(0)
    os.waitpid(child, 0)


def launch(path):
    subprocess.run([path, '--version'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, stdin=subprocess.DEVNULL)


def took(does, *words):
    start = time.perf_counter()
    does(*words)
    return (time.perf_counter() - start) * 1000


def together(does, paths):
    threads = [threading.Thread(target=does, args=(path,)) for path in paths]
    for it in threads:
        it.start()
    for it in threads:
        it.join()


def middle(rounds, one):
    return round(statistics.median(one() for _ in range(rounds)), 1)


def larger(program, folder, megabytes):
    """A program with that many megabytes that nobody can press together."""
    name = f'{folder}/of-{megabytes}'
    with open(f'{name}.bin', 'wb') as file:
        file.write(os.urandom(megabytes << 20))
    with open(f'{name}.c', 'w') as file:
        file.write(f'__asm__(".const\\n.globl _all\\n_all: .incbin \\"{name}.bin\\"\\n.text");\n'
                   'extern const char all[]; int main(void) { return all[1] == 0 && all[2] == 0 && all[3] == 0; }\n')
    subprocess.run(['cc', '-o', name, f'{name}.c'], check=True)
    return name


def processor_of_the_system():
    """Seconds of processor of whoever looks through programs, since they started."""
    said = subprocess.run(['ps', '-Ao', 'time=,comm='], capture_output=True, text=True).stdout
    names = ('syspolicyd', 'XprotectService', 'amfid', 'trustd')
    times = [line.split(None, 1)[0] for line in said.splitlines() if line.rstrip().endswith(names)]
    return sum(int(minutes) * 60 + float(seconds) for minutes, seconds in (it.rsplit(':', 1) for it in times))


def main():
    program, folder, rounds = sys.argv[1], sys.argv[2], int(sys.argv[3]) if len(sys.argv) > 3 else 5
    copies = Copies(folder)
    new = lambda: copies.new(program)[0]
    said = {'program, MB': round(os.path.getsize(program) / 1e6, 1)}

    def before(does, wait, path=None):
        """The first launch, some time after that was done to the program."""
        path = path or new()
        does(path)
        time.sleep(wait)
        return took(launch, path)

    said['first launch'] = middle(rounds, lambda: took(launch, new()))
    known = new()
    launch(known)
    said['second launch'] = middle(rounds, lambda: took(launch, known))
    said['to ask and wait for the answer'] = middle(rounds, lambda: took(ask, new()))
    said['to ask about one that it knows'] = middle(rounds, lambda: took(ask, known))
    said['first launch after that'] = middle(rounds, lambda: before(ask, 0))
    said['first launch, somebody asked and was gone after 1 ms'] = middle(rounds, lambda: before(ask_and_go, 0.4))
    for wait in (0, 0.05, 0.1):
        key = f'first launch, {round(wait * 1000)} ms after somebody asked'
        said[key] = middle(rounds, lambda: before(ask_and_go, wait))
    for many in (2, 4, 8, 16):
        said[f'{many} first launches at once, until the last one has ended'] = middle(
            rounds, lambda: took(together, launch, copies.new(program, many)))
    said['16 one after another'] = round(sum(took(launch, it) for it in copies.new(program, 16)), 1)

    def second(how):
        path = f'{folder}/second-{time.perf_counter_ns()}'
        how(known, path)
        return path

    clone = lambda old, path: subprocess.run(['cp', '-c', old, path], check=True)
    for what, how in (('clone', clone), ('copy', shutil.copy), ('second name', os.link)):
        said[f'first launch of a {what} of one that it knows'] = middle(rounds, lambda: took(launch, second(how)))
        said[f'to ask about a {what} of one that it knows'] = middle(rounds, lambda: took(ask, second(how)))
    for megabytes in (10, 30, 100):
        large = larger(program, folder, megabytes)
        said[f'first launch of a program of {megabytes} MB'] = middle(3, lambda: took(launch, copies.new(large)[0]))
        said[f'to ask about one of {megabytes} MB'] = middle(3, lambda: took(ask, copies.new(large)[0]))
        said[f'first launch of one of {megabytes} MB after that'] = middle(
            3, lambda: before(ask, 0, copies.new(large)[0]))
    for name, does in (('launches', launch), ('questions', ask), ('questions, each with a launch 1 ms later',
                                                               lambda it: before(ask_and_go, 0, it))):
        paths = copies.new(program, 12)
        time.sleep(1)
        start = processor_of_the_system()
        for path in paths:
            does(path)
        time.sleep(1)
        said[f'processor of the system for each of 12 {name}'] = round((processor_of_the_system() - start) / 12 * 1000)
    shutil.rmtree(folder)
    print(json.dumps(said, indent=1))


if __name__ == '__main__':
    main()
