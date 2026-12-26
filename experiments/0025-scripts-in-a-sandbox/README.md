# 0025: What breaks if build scripts may only look at what is theirs?

**Of 45 popular packages, none.** In a sandbox without the network, where they could only read their own package, the compilers and what comes with macOS, their scripts did exactly the same. Of 22 packages chosen because they compile C in some odd way, one broke: `openssl-sys` (*measured* on a Mac on 26 December 2026).

**Refusing files and network is not enough.** A script could still get out in four ways. With three rules more it could not, and the packages did the same as without them.

## Why it matters

A build script can do all that you can do. [We have written](../../docs/architecture/untrusted-code.md#build-scripts) that one day it should only read what it has said, and that nobody can propose that before knowing what it would break.

- **Question:** which build scripts still do the same if they may only read what is theirs, only write in their own directory, and not use the network?
- **What would change our mind:** if many popular ones broke, or went on with something else and did not say so, it would have to be something that you ask for, package by package.

## Method

[`jail.py`](jail.py) builds two projects: the packages with a build script of [experiment 0023](../0023-what-macros-read/README.md#method), which are among the ones that people download most, and those of [experiment 0019](../0019-shared-work/README.md#experiment-0001-again-with-c-and-assembly) that compile C and assembly with cmake, make, Perl or by themselves. Each script runs four times in the same folder: twice as always, and twice with `sandbox-exec`. We compare the files that it leaves and what it says to Cargo.

| | What it may do |
|---|---|
| **Read** | Its own package, the results of the packages that it depends on if they gave it a path, what it named with `rerun-if-changed`, the toolchain, Xcode, cmake, and what comes with macOS |
| **Write** | Its `OUT_DIR` and a temporary folder |
| **Network** | Nothing |
| **Other programs** | It may not end them nor read their variables, and of the services of macOS it has three: who you are, what your groups are, and where temporary files go |
| **Left open** | Whether a file exists, how large it is and its date. Its own variables. Which programs it starts. |

In the third run the system **refuses** the rest: whoever asks gets an error. In the fourth one it **ends** the program that asks. That is how to notice a refusal, because whoever gets an error may go on as if there were nothing.

**Whether to believe it.** A script of ours reads a file that is not its own, lists a folder, writes outside of its own and calls somebody. It can do all of that in the first two runs and nothing in the third, and in the fourth it is ended. If not, `jail.py` stops.

## Result

Made with Rust 1.100.1 on an M3 Max with macOS 27.0 and Xcode's compilers.

| | Packages | Do the same if refused | … and if whoever asks is ended |
|---|---:|---:|---:|
| [Popular ones](results/popular.md) | 45 | **45** | 45 |
| [Those with C](results/difficult.md), and two of ours | 24 | **23** | 20 |

- **`openssl-sys` breaks** because its script copies the source of OpenSSL, which is in another package: `openssl-src`, a dependency of the script. So a script also needs to read the packages that it is made of.
- **Three more break only if whoever asks is ended:** `aws-lc-sys` (`dsymutil`), `libz-ng-sys` (cmake) and `tikv-jemalloc-sys` (`configure`). Those programs look at things that they do not need. If they are refused, they go on and the result is the same.
- **Apple's `cc` needs a place more.** It writes in a temporary folder of the system, whatever `TMPDIR` says, which compiler of Xcode it has to start. Without that, each script that compiles C passes on a warning of `cc` that was not there before. The profile lets it.
- **Nobody went on with another result.** That was what we feared most.

Those four packages leave some other bytes each time that they run, without a sandbox too: libraries of C, and records of what they tried. That is not counted as a change.

### Can a script get out?

[`escape.py`](escape.py) does nineteen things that a script should not do. Each one works without a sandbox, or it would prove nothing. Then it does them inside, first with only files and network refused, and then with the rules for other programs too:

| What a script tries | Files and network refused | And other programs |
|---|---|---|
| Read a file | Refused | Refused |
| … through a symbolic link | Refused | Refused |
| … through a hard link | Refused | Refused |
| … through a clone | Refused | Refused |
| … by the other name of the disk | Refused | Refused |
| … by its number | Refused | Refused |
| … with a child that stays | Refused | Refused |
| … with a job of launchd | Refused | Refused |
| … with an app that macOS opens | **Reads it** | Refused |
| Read what somebody has copied | **Reads it** | Refused |
| Read the variables of another program | **Reads it** | Refused |
| Write in a file of the shared store | Refused | Refused |
| … through a hard link | Refused | Refused |
| … by putting another one in its place | Refused | Refused |
| … with the program that keeps the settings | Refused | Refused |
| Call a server | Refused | Refused |
| … by a socket in a folder | Refused | Refused |
| Ask for a name in DNS | Refused | Refused |
| End another program | **Ends it** | Refused |

- **An app is the way out.** A script can write a small app in its own folder and ask macOS to open it. It is macOS who starts it, outside of the sandbox, and it reads and calls whatever it wants. Whoever only looks at files and at the network does not see it.
- **What you have copied and the variables of your other programs** were there for any script to read, and that is where people have keys. It could also end your other programs.
- **Three rules shut the four.** No services of macOS but three, no signals to others, and nothing about the processes of others. Of the last one there are two halves, and either of them alone does nothing. With only two services `ring` and `aws-lc-sys` broke, because Clang asks what your groups are before it writes a file in between.
- **They break nothing more.** The 45 popular packages and 19 of the 24 difficult ones do the same with them as in the tables above. The other five have not run with them: `blake3`, `openssl-sys`, `psm` and two of ours.

## What we conclude

- **Refusing is possible for nearly everybody.** A profile of some fifteen lines was enough, with one rule more for the packages that a script is made of.
- **Ending whoever asks is too much** for scripts that start tools. A sandbox of ours would have to know which questions do not matter, as [Blaze does](../../docs/blaze.md#what-we-can-reuse), or tell the person what was refused and go on.
- **It is not worth building yet.** Nobody has asked for it, and [our cache](../../docs/architecture/sharing.md#what-build-scripts-do) does not need it: it watches what scripts look at.

## What it does not show

- **That nobody gets out.** We tried what we could think of, and not faults of macOS. What asks the person something, such as one program that sends orders to another, we did not try.
- **Packages that look for a library that you have installed,** with `pkg-config` or in Homebrew's folder. Experiment 0023 left them out, and this would refuse them.
- **Scripts of projects.** They read the files of their project, `.git` among them, and often do not say so.
- **What was refused.** The system does not write it down for whoever starts `sandbox-exec`. We only know who asked.
- **Intel Macs, and other versions of macOS.** `sandbox-exec` is deprecated.
- **Times.** Others were working on that Mac.

## Run it

```sh
python3 experiments/0025-scripts-in-a-sandbox/jail.py /tmp/scripts-in-a-sandbox
python3 experiments/0025-scripts-in-a-sandbox/escape.py /tmp/out-of-the-sandbox
```

It needs a Mac with Xcode or its command line tools, cmake, Python 3.9, the Rust of this repository, the network and 4 GB. It took a quarter of an hour. It writes the tables in `results` and leaves its folder there. The second one takes a minute.
