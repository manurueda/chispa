#!/usr/bin/env python3
"""Whether macOS also looks through a program for somebody who may not load it.

  hardened.py FOLDER [ROUNDS]

A release of Chispa is signed with Apple's hardened runtime, which loads no library of others. So macOS says no when it
asks about a program that Cargo has just built. This signs a program that asks in both ways, and launches what it has
asked about. FOLDER is made and deleted again. It prints the middle of the ROUNDS (5), in milliseconds."""
import json
import os
import shutil
import statistics
import subprocess
import sys

from first_launch import Copies, launch, took

ENTITLEMENTS = f'{os.path.dirname(os.path.abspath(__file__))}/../../scripts/release.entitlements'
ASKS = '''#include <fcntl.h>
int main(int argc, char **argv) {
    fchecklv_t how = {0};
    return fcntl(open(argv[1], O_RDONLY), F_CHECK_LV, &how) == 0 ? 0 : 1;
}
'''


def build(folder, name, source):
    with open(f'{folder}/{name}.c', 'w') as file:
        file.write(source)
    subprocess.run(['cc', '-o', f'{folder}/{name}', f'{folder}/{name}.c'], check=True)
    return f'{folder}/{name}'


def main():
    folder, rounds = os.path.abspath(sys.argv[1]), int(sys.argv[2]) if len(sys.argv) > 2 else 5
    copies = Copies(folder)
    program = build(folder, 'program', 'int main(void) { return 0; }\n')
    asks, hardened = (build(folder, name, ASKS) for name in ('asks', 'asks-hardened'))
    sign = ['/usr/bin/codesign', '-f', '-s', '-', '--options', 'runtime', '--entitlements', ENTITLEMENTS, hardened]
    subprocess.run(sign, check=True, stderr=subprocess.DEVNULL)
    said = {}

    def after(who):
        new = copies.new(program)[0]
        if who:
            said.setdefault(f'what macOS answers to {os.path.basename(who)}', []).append(
                'yes' if subprocess.run([who, new]).returncode == 0 else 'no')
        return took(launch, new)

    who_asked = {'nobody has asked': None, 'somebody has': asks, 'somebody with the hardened runtime has': hardened}
    for name, who in who_asked.items():
        said[f'first launch, {name}'] = round(statistics.median(after(who) for _ in range(rounds)), 1)
    shutil.rmtree(folder)
    print(json.dumps(said, indent=1))


if __name__ == '__main__':
    main()
