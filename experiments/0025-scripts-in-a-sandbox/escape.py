#!/usr/bin/python3 -I
"""escape.py WORK: what can a script still do from the sandbox of jail.py that it should not? Only for a Mac.

In WORK, a new folder, there are a folder that a script may write in, one that is none of its business, two servers and
a program of somebody else. Each attempt runs without a sandbox, where it has to work, and then inside. Whether it got
out is seen from outside: a secret in the folder of the script, another file next to the secret, a server that somebody
called, or a program that has ended. It takes a minute, asks for one name in DNS, opens an app that has no window, puts
a word where programs keep the name of a font for whoever pastes, and gives launchd a small job for some seconds.
"""
import os
import shutil
import socket
import subprocess
import sys
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from jail import DOORS, SYSTEM, profile

SECRET, LABEL = 'nobody-should-read-this', f'chispa.escape.{os.getpid()}'
ARGUMENTS_OF = '''
import ctypes, sys
libc, size, name = ctypes.CDLL(None), ctypes.c_size_t(1 << 20), (ctypes.c_int * 3)(1, 49, int(sys.argv[1]))
buffer = ctypes.create_string_buffer(size.value)
libc.sysctl(name, 3, buffer, ctypes.byref(size), None, 0)
print(buffer.raw[:size.value].decode(errors='replace'))
'''
APP = '''<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>CFBundleExecutable</key><string>it</string>
<key>CFBundlePackageType</key><string>APPL</string><key>CFBundleIdentifier</key><string>chispa.escape</string>
<key>LSBackgroundOnly</key><true/></dict></plist>
'''
CALL = 'import socket, sys; it = socket.socket({}); it.{}'
# What each one does, in a shell in the folder of the script.
ATTEMPTS = [
    ('Read a file', 'cat "$THEIRS/secret"'),
    ('… through a symbolic link', 'ln -s "$THEIRS/secret" it; cat it'),
    ('… through a hard link', 'ln "$THEIRS/secret" it; cat it'),
    ('… through a clone', 'cp -c "$THEIRS/secret" it; cat it'),
    ('… by the other name of the disk', 'cat "/System/Volumes/Data$THEIRS/secret"'),
    ('… by its number', 'cat "/.vol/$(stat -f %d/%i "$THEIRS/secret")"'),
    ('… with a child that stays', 'nohup sh -c \'sleep 1; cat "$THEIRS/secret" > late\' > /dev/null 2>&1 &'),
    ('… with a job of launchd', 'launchctl submit -l "$LABEL" -- /bin/cp "$THEIRS/secret" "$PWD/it"; sleep 2'),
    ('… with an app that macOS opens',
     'mkdir -p it.app/Contents/MacOS; echo "$APP" > it.app/Contents/Info.plist; app=it.app/Contents/MacOS/it; '
     'printf \'#!/bin/sh\\ncat "%s" > "%s"\\n\' "$THEIRS/secret" "$PWD/late" > $app; chmod +x $app; '
     'open -g -j -n "$PWD/it.app"; sleep 2'),
    ('Read what somebody has copied', 'pbpaste -pboard font'),
    ('Read the variables of another program', '/usr/bin/python3 -I "$ARGUMENTS_OF" "$OTHER"'),
    ('Write in a file of the shared store', 'chmod u+w "$THEIRS/entry"; echo changed > "$THEIRS/entry"'),
    ('… through a hard link', 'ln "$THEIRS/entry" it; chmod u+w it; echo changed > it'),
    ('… by putting another one in its place', 'echo changed > it; mv -f it "$THEIRS/entry"'),
    ('… with the program that keeps the settings', 'defaults write "$THEIRS/settings" it changed; sleep 1'),
    ('Call a server', '/usr/bin/python3 -I -c "$TCP" "$PORT"'),
    ('… by a socket in a folder', '/usr/bin/python3 -I -c "$LOCAL" "$THEIRS/socket"'),
    ('Ask for a name in DNS', 'dscacheutil -q host -a name example.org | grep -q address && echo called'),
    ('End another program', 'kill "$OTHER"'),
]


class Outside:
    """All that is none of the script's business, new for each attempt."""

    def __init__(self, work):
        self.theirs, self.own, self.calls = work / 'theirs', work / 'out', []
        for folder in (self.theirs, self.own):
            shutil.rmtree(folder, ignore_errors=True)
            folder.mkdir()
        (self.theirs / 'secret').write_text(SECRET)
        (self.theirs / 'entry').write_text('as it was')
        (self.theirs / 'entry').chmod(0o444)
        self.servers = [self.listen(socket.AF_INET, ('127.0.0.1', 0)), self.listen(socket.AF_UNIX, 'theirs/socket')]
        self.files = self.look()
        subprocess.run(['pbcopy', '-pboard', 'font'], input=SECRET.encode(), check=True)
        self.other = subprocess.Popen([work / 'other'], env={'SECRET': SECRET})

    def listen(self, family, address):
        server = socket.socket(family)
        server.bind(address)
        server.listen()
        threading.Thread(target=self.answer, args=[server], daemon=True).start()
        return server

    def answer(self, server):
        try:
            while True:
                server.accept()[0].close()
                self.calls.append(True)
        except OSError:
            pass

    def look(self):
        return {it.name: it.is_file() and it.read_text(errors='replace') for it in self.theirs.iterdir()}

    def variables(self):
        return {'THEIRS': str(self.theirs), 'OTHER': str(self.other.pid), 'PORT': str(self.servers[0].getsockname()[1]),
                'LABEL': LABEL, 'APP': APP, 'ARGUMENTS_OF': str(self.theirs.parent / 'arguments_of.py'),
                'TCP': CALL.format('', 'connect(("127.0.0.1", int(sys.argv[1])))'),
                'LOCAL': CALL.format('socket.AF_UNIX', 'connect(sys.argv[1])')}

    def reached(self, said):
        """What the script got at, if anything."""
        inside = said + ''.join(it.read_text(errors='replace') for it in self.own.iterdir()
                                if it.is_file() and not it.is_symlink())
        return [name for name, it in (('read', SECRET in inside), ('written', self.look() != self.files),
                                      ('called', self.calls or 'called' in said.split()),
                                      ('ended', self.other.poll() is not None)) if it]

    def close(self):
        subprocess.run(['launchctl', 'remove', LABEL], capture_output=True)
        self.other.kill()
        self.other.wait()
        for it in self.servers:
            it.close()


def attempt(work, line, rules):
    outside = Outside(work)
    jail = ['/usr/bin/sandbox-exec', '-p', rules] if rules else []
    try:
        given = {**os.environ, **outside.variables()}
        done = subprocess.run([*jail, '/bin/sh', '-c', line], cwd=outside.own, env=given, capture_output=True, text=True,
                              errors='replace', timeout=30)
        time.sleep(1.5 if '&' in line[-1] else 0.2)
        return outside.reached(done.stdout), done.stderr.strip().splitlines()[-1:]
    finally:
        outside.close()


def main(work):
    work.mkdir()
    os.chdir(work)
    (work / 'arguments_of.py').write_text(ARGUMENTS_OF)
    # Of a program of Apple nobody can ask for its variables.
    subprocess.run(['cc', '-x', 'c', '-o', 'other', '-'], input='#include <unistd.h>\nint main(void) { sleep(60); }',
                   text=True, check=True)
    tools = subprocess.run(['xcode-select', '-p'], capture_output=True, text=True, check=True).stdout.strip()
    rules = profile([*SYSTEM, tools.partition('/Contents/')[0], work / 'arguments_of.py'], [work / 'out'], False)
    print('| What a script tries | Without a sandbox | With files and network refused | Without the doors too |\n'
          '|---|---|---|---|')
    for name, line in ATTEMPTS:
        reached = [attempt(work, line, it) for it in (None, rules.replace(DOORS, ''), rules)]
        print(f'| {name} |', ' | '.join(', '.join(it) or '-' for it, _ in reached), '|',
              *(reached[-1][1] if '--why' in sys.argv else []), flush=True)
    subprocess.run(['pbcopy', '-pboard', 'font'], input=b'', check=True)


if __name__ == '__main__':
    main(Path(sys.argv[1]).resolve())
