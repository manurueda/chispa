# RFC 0000: Our own shared cache

- **Status:** draft
- **Author:** Manu Rueda, with Claude
- **Opened:** 2026-12-24
- **Work packages:** WP-101, WP-103, WP-105

## The problem

Every new worktree compiles what the others have already compiled, and several agents compile the same dependency at once. [The chapter about sharing](../architecture/sharing.md) has the thirteen things that we need from a layer that prevents it, what other tools cover, and [why we wrote our own](../decisions.md).

A cache can do worse than be slow. It can give somebody a result that was made from another source, and [every cache that we studied](../evidence.md#shared-build-caches) has done it at least once. With ours there is more at stake, because the build that [confirms](0000-what-a-verdict-is.md) an answer goes through it too. So this document is about one question: when is it right to give one worktree what was compiled in another, and what happens when we do not know?

## The proposal

Cargo can run a program of your choice in the place of rustc. That program is `chispa` itself. For each compile it looks for a result. If there is one, it puts copies where Cargo wants them, and says again what the compiler said. If not, it runs the compiler and keeps what comes out. There is no daemon: each compile is a process, and they meet in files with locks.

This describes what [`chispa-cache`](../../crates/chispa-cache/src/lib.rs) does today. The documentation of the crate has the exact lists, and is changed together with them.

### Two names

A result is found in two steps, because nobody knows what a compile reads until it has happened once.

| | Made from | What is under it |
|---|---|---|
| **First name** | [The compiler](#which-compiler-it-is), by the content of its own directory and of the libraries that it loads from elsewhere. Its options. With `target-cpu=native`, what the compiler says of the processor. The variables that rustc reads without saying so, and those with which Cargo describes the package. Where the source is. For a program, the linker too, and what is installed in the folders where it looks for libraries by itself. | A list of what such a compile looks at: files, folders, links, variables, and places where there was nothing |
| **Second name** | The first name, the content of the libraries that it uses, and how everything in that list is here and now | The result |

The list has only names in it, so it stays the same after most edits. That lets us name the next result before anybody has made it. A file that has not changed since the last time costs one question to the file system.

Three rules keep the names honest:

- **What we do not understand is never left out of a name.** If there is an option that is not in our lists, the compiler runs as if we were not there, and `chispa cache` says why.
- **What is not there counts too.** A file that appears where a macro or rustc had looked for one changes the result.
- **What changes while it is compiled is not kept.** Nobody can say which version the compiler saw. The time of the file tells, and some disks round it down: to [hundredths of a second in exFAT](https://learn.microsoft.com/en-us/windows/win32/fileio/exfat-specification#749-10msincrement-fields), and to one or two seconds in older formats. What may be from before or from after counts as a change too. The disk can also be in another computer, as when a container sees a folder of the Mac around it, and its files have the time of that clock. So a new file next to the outputs says what time it is there. If somebody moves a folder, the files in it keep their times, so the folders that lead from the top of the worktree to a file count too: if one of them has changed and the one that it is in has changed as well, it may be another one now. The compiler, the linker and the libraries that it gets have to be the same as before it waited for its turn, which can take minutes.

Names are BLAKE3 digests of texts with their lengths in front, so two lists of texts never look the same. The value of a variable that the code or a macro asks for goes in with a key that never leaves the cache, so what we keep does not help to guess a password.

### Which compiler it is

For whoever has rustup, the `rustc` in the `PATH` is rustup itself under another name. It looks for the toolchain that somebody has chosen, and starts the compiler of that one. Cargo does without it, because it takes time for every crate, but it only recognises it if `rustc` and `rustup` are equally long. With [the rustup of Homebrew](https://github.com/Homebrew/homebrew-core/blob/2973948405bf6036a456694c2117cb9b9a87978c/Formula/r/rustup.rb#L58) they are not [since May 2026](https://github.com/Homebrew/homebrew-core/commit/cfffe64fa6fc4d56b3b2299ce07f224191098b6a): each name is a script for bash that starts rustup with a variable. Then all that Cargo tells us is the word `rustc`. To ask it for its version takes 11.9 ms by that script, 7.7 ms by rustup and 4.1 ms by itself, and that is for every crate (*an indication*: the median of 200, on GitHub's Linux, 24 December 2026).

So [we look through both](../../crates/chispa-toolchain/src/rustup.rs), and work with the compiler that would run in the end. Nothing is guessed for that:

- Below its own Cargo, rustup has already said in a variable which toolchain it is. If it has not, only rustup can say.
- The script has to be one of Homebrew's [to the letter](https://github.com/Homebrew/brew/blob/95c8bd7561aa889b08b6d452efd730954ec22bc8/Library/Homebrew/extend/pathname.rb#L324-L327), and what it starts has to be rustup. If somebody has one of their own, which may add an option, it runs as it is, and what it makes is not shared.

It is the same compiler and it is told the same. A macro that looks for it can tell that rustup was not there, for example because `RUST_RECURSION_COUNT` is one less. So it is for everybody whose rustup Cargo recognises. The documentation of the crate has the whole list.

A build script that starts `rustc` still starts what is in the `PATH`. There it can have rustup choose another toolchain, with a variable that it adds or takes away, and we would not see which. So with the rustup of Homebrew such a script runs in every worktree.

The name of a compiler comes from every file that makes it what it is. Those of rustup have all of them in their own directory, except on Linux the library of C and the few others that come with the system. Homebrew and the distributions of Linux also have one LLVM for everybody somewhere else, and update it without touching the compiler. So [what it loads from elsewhere](../../crates/chispa-toolchain/src/loaded/mod.rs) counts too, by the name under which the system finds it. On Linux we look again after every change of `/etc/ld.so.cache`, because then the same name can lead to another file. If we cannot tell where something comes from, nothing is shared.

### One name in every worktree

Two directories are different in each worktree: the workspace, and the one where Cargo builds. In a name they are `<workspace>` and `<profile>`. In what rustc writes they are `.` and `./target/debug`, because we ask for that with `--remap-path-prefix`, which is stable. If the workspace is only a part of its repository, there is a third one, `<repository>`: a macro can look for something next to the workspace, and in each worktree that is another file. If Cargo builds outside of the worktree, there is also `<target>`, with what is next to the profile.

A package that is not in the folder of its workspace goes on having its whole path in what rustc writes, wherever Cargo builds. Cargo gives rustc that path, and somebody may look for it: `trybuild` compiles the crate that it tests like this, and compares the errors. What `cargo vendor` leaves among the sources gets its whole path from Cargo too, but there we do write a dot in the place of the workspace, which is the first folder above with a `Cargo.lock`. For Cargo it is the same package in every worktree, so all of them can have it, and a panic in it says `./vendor/…`.

In an error rustc also shows the lines of another crate, and it looks for a path with a dot from where it runs. For a workspace inside of the other one that is another folder, and for `trybuild` too. So if Cargo builds for one of those, which we tell by where it builds, a vendored package has its whole path. Three kinds of errors are still not what they would be without us:

- Those in a package that is outside or downloaded, about a crate of the workspace. They show `./leaf/src/lib.rs`, and none of its lines.
- Those about a vendored package in a workspace inside of the one that has it, if Cargo builds far from both. They name a file that is not there.
- Those of a compile that somebody else starts, as rustdoc does with each example in the documentation. About what is vendored or what a build script has written they show its lines, and a path with a dot in the place of the whole one.

Around the worktree nothing has a name of its own. A macro can go up from there, as `dotenvy` does when it finds no `.env`, and then look at anything on its way, or below it. From a worktree in another folder it would get somewhere else. We see where a macro looks, and not how it got there. *Near* the worktree is everything in the same top folder of the disk, such as `/Users`, except what Cargo downloads and the toolchains of rustup. If a macro looks at something near:

- And finds it, the result is only good for the worktrees in the same folder. If a variable leads there, as `PATH` does to a program, and the macro has asked for that variable, everybody gets to the same place.
- And finds nothing, the result is good wherever nobody would find anything either: in none of the folders that the other worktree is in there may be something with that name.

A macro can also go up from where Cargo builds, because `OUT_DIR` says where that is. So a target directory that is outside of the worktree counts like the worktree. For a package that Cargo has downloaded it is all that we know: its sources are in one place for all, but on the way up from what it builds there is the worktree. If a macro finds something there for a download, the result is only good where it was found.

Something outside can also have the name of the worktree. Next to `work/one` there may be a `work/one.txt`, and a `one` in the folder for temporary files. From `work/two` the same code looks for another one. So we compare the words in the name of each place outside with the names of the folders that lead to the worktree. If one of them is there, the result is only good for the worktrees that have a folder with that name in the same position. It does not matter whether the place is near, whether a variable leads to it or whether there is anything. If somebody lists a folder outside, the names in it count in the same way. What Cargo downloads, the toolchains and what only the system changes are left out.

Inside the worktree the way counts too. `quick` builds in `target/chispa/debug` and stock Cargo in `target/debug`, so the steps that lead from `OUT_DIR` to the workspace in one of them end in `target` in the other. Three things tell us that somebody may have used that way, and then the result is only good where it is the same:

- A macro looks at something of the worktree that is not in the profile, and somebody has asked for a variable that says where the profile is.
- The code or a macro looks at something in the profile, and no variable that somebody has asked for leads there. So they came from the worktree.
- Something around the workspace counts, in the repository or in the target directory. Then the place of the workspace in there counts too.

A test program always knows where it is, and many look for their project from there upwards. So for those the way from the profile to the worktree always counts.

Some crates have their own directory inside anyway, through `env!`. rustc says which variables a crate asked for. If it may have kept the value, we look for the directories in all that came out, and the result is only good [for the worktree where it was made](#who-gets-what). A library that only programs with `lto` use has no machine code, but bitcode, where a text can start at any bit. We look for them there too.

To include a file from its directory leaves nothing of it in a crate. But rustc does not say how many asked for a variable. So where that is all that the crate itself does with one, we also look for its name in the libraries that it uses: a macro of theirs may have made something out of the directory in which nobody sees it any more, such as its length. We do not see two of those: one that does it with `OUT_DIR`, because nearly all that ask for that one only include what a build script generated, and one that writes the name in pieces, as in `concat!("CARGO_", "MANIFEST_DIR")`.

A program names the objects that it was linked from, for debuggers. They come from the store in one archive, so a program from the store gets the names of what is in the archive of this worktree, and is signed again. The rest of it is the same, byte by byte. That part is [adapted from mbx](../../crates/chispa-cache/src/mach/README.md).

The library of a macro goes on saying that it lives where it was compiled first. That name is for whoever links with a library, and nobody links with a macro: rustc opens the file where it is.

For those that use a macro all of its library counts, and Apple's linker never makes the same file twice: it writes down where the objects were and when they were made. So whenever some macros are compiled again, everything above them is too, also if they [come out as they were](#what-we-considered-instead).

The hash of a library has the names of all its sources in it. If one of them is in the repository and not in the workspace, that is its whole path. So a library that comes from the store has the hash of the worktree where it was compiled, and nothing else in it is different.

### Who gets what

This is the trust boundary. Everything in the cache belongs to one person, and only they can open it. If others can write in its directory, the compiler runs as if we were not there: they could leave a result that nobody made, or another library for us to put into rustc.

| Result | Who gets it | Why |
|---|---|---|
| A library | Every worktree | |
| A program or a test, the first time that it is built in a worktree | Every worktree | After an edit they are large, change each time and nobody else wants them |
| A macro, or the program of a build script | Every worktree | |
| A crate with its own directory inside | The same worktree | Elsewhere it would point to the wrong place |
| A crate that puts files into the program with `rust-embed` | Whoever has files with the same dates, so usually the same worktree | It writes next to each file when that was changed and made, and servers say it to browsers. In a debug build it has its own directory inside instead, unless somebody asks for `debug-embed`. What is only checked is for everybody. |
| A crate in which a macro finds something [near the worktree](#one-name-in-every-worktree) | The worktrees in the same folder | Elsewhere it could find something else |
| A crate in which a macro looks at something outside that has the name of the worktree, or of a folder that it is in | The worktrees with a folder of that name in the same position | The others look for another one |
| A crate in which a macro may have gone from where Cargo builds to the worktree, or the other way | Whoever builds in the same place of the worktree | Elsewhere the same steps lead to something else |
| A crate that has the assembler read files, with `.incbin` or `.include` | Only if Cargo downloaded it, and it has no build script that could leave them | rustc does not say which files. We look for those words in the sources. |
| A crate that names a library with `+verbatim`, or with a colon before the name for the linker of GNU, if it gets a folder with libraries | Nobody | The library can have any name, and in a folder we only look at what is called like one. |
| A crate that can get at a macro, where we cannot watch macros | Every worktree, if Cargo downloaded it and it has no build script. Otherwise nobody. | It can have read anything. A download is compiled in its own folder, which is the same for all. But if it has a build script, Cargo also says where it builds, in `OUT_DIR`, and [from there the way up leads to the worktree](#one-name-in-every-worktree). That the others do not get there is a guess, and the only one that we make. |
| What a macro makes after it runs a program, changes a file, uses the network, asks for the time or about the machine, reads all the variables or the arguments of the compiler, or calls the kernel or a function that we do not know | Nobody | Nothing follows what happens there |
| With Cargo older than 1.100: a program, a test, a macro or a build script | Every worktree, where we can watch the compiler. Elsewhere nobody. | It keeps all the libraries of a profile in one directory, with those that nobody uses any more. The ones that count are [those that the compiler opens](#which-libraries-a-program-gets). |
| Anything with Rust [older than 1.78](../architecture/sharing.md#with-older-versions-of-rust) | Nobody | Its macros have their own directory inside, so there would be little to share |
| Anything with a Rust newer than [the last one that we know](../supported.md#versions-of-rust) | Nobody | Somebody has to look at [our lists](#where-a-wrong-result-could-still-come-from) for it first. An option may mean something else there, or the compiler may read one variable more, and nothing would tell us. |
| Anything for a target that can be a file of the person: by its path, or by its name while there is a `RUST_TARGET_PATH` | Nobody | rustc does not say that it has read one |
| Anything with a compiler that has something else in front of it than rustup, such as the script of nixpkgs, or that is not where a toolchain has it | Nobody | We cannot tell [what makes it what it is](#which-compiler-it-is) |
| What a linker makes that is neither Apple's nor, on Linux, the GCC of the distribution with the `ld` of GNU or the `rust-lld` of the toolchain. On a Mac that is so for every target that is not Apple's, except `wasm32-unknown-unknown`. | Nobody | We cannot say what it depends on. rustc takes many of them from `PATH`, such as MinGW, and some leave a second file that it does not tell Cargo about. GCC and `ld` [say where they look](../../crates/chispa-cache/src/linker/gnu.rs), and all that is there counts. |
| On Linux, what is linked with a library that says by itself where the ones that it wants are (`DT_RUNPATH`), if we did not look in that folder | Nobody | `ld` reads those too, and [they can change the program](../../crates/chispa-cache/src/linker/wanted.rs). We only hear of the folder after linking. |
| What Clippy says about a crate of the workspace | Every worktree, where we can watch macros. Elsewhere nobody. | Its configuration and its variables are in the first name. But for some lints it asks Cargo about the packages, and only by watching do we notice. Then nobody gets it. |
| What any other program makes in the place of rustc | Nobody | Only that program knows what it does with its words |
| What a test program or a documentation test said, if it passed and we could see all that it looked at | Every worktree, only for provisional answers. What it looks at near the worktree, or with its name, counts as in a macro. | [Above](#what-a-test-program-said) |
| What rustdoc compiles for documentation tests | Nobody | It does it by itself, in a temporary directory |
| What a compile that fails says | Nobody | People want to see it again, from the compiler |
| What the build script of a downloaded package *does* | Every worktree, on Macs with Apple processors, [if we can follow it](#what-a-build-script-does) | |
| What any other build script does | Nobody | Cargo runs it in every worktree, and what it leaves there counts as a source |

To watch macros we put a small library into rustc, [the same one](../../crates/chispa-witness/src/lib.rs) that goes into test programs. There it writes down which files, folders, links and variables they ask for, and which libraries rustc itself opens. That works on Macs with Apple processors, because rustc comes from rustup without the protection that would forbid it. If another program starts rustc, such as a wrapper of yours, the library goes through that one, writes nothing there, and only goes with the programs that can take it.

### Worktrees under review

Somebody checks out the branch of a stranger and builds it. Its macros and build scripts run next to our notes and next to the libraries that have just been compiled, in a target directory where they can write. So what comes out may not be what its name says, although neither rustc nor we have made a mistake. Before this section was written, a test showed that such a worktree published like any other.

`chispa review` says that a worktree is one of those. From then on:

| | |
|---|---|
| It takes | Everything that the others have compiled, what rustc remembers of it included, and [what their test programs said](#what-a-test-program-said). The names are the same, because the secret is. |
| It leaves | Nothing where the others look. It has a cache of its own, `review/<32 digits>` in the cache of everybody, and nobody else reads it. It counts in the same limit of size, where [all of those together get no more than half](0000-command-line.md#how-much-room-it-takes), and it goes away when the worktree does. |
| It waits for | Nobody in the others, and nobody there waits for it. The permits are the same, because they share out one machine. |
| Its confirmations | Are made by stock Rust with that same cache. A confirmation may [use the cache](#the-confirmation-uses-it-too), and there it can only have been fed by that worktree or by the others. |

**Who says so** is a file, `chispa-review`, where Git keeps what is only about that worktree: `.git` for a clone, and `.git/worktrees/<name>` of the repository for the rest. No commit can put a file there, or take it away. It disappears with the worktree when somebody removes it, and goes along when they move it. And we find it from the directory where a compile happens, without any variable, so it also works for plain Cargo with `RUSTC_WRAPPER=chispa`.

A compile looks for that file from its own directory up, from the one where it writes, and from the one where somebody typed, which is `PWD`. If the file is damaged, nothing is taken and nothing is kept: the compiler runs as if we were not there.

**It is no barrier.** It is about what a build does without meaning to. Code that looks for the store of the others finds it, because it runs as the same person, and [`review.rs`](../../crates/chispa-cache/tests/cargo/review.rs) has a build script that does. [Untrusted code](../architecture/untrusted-code.md#worktrees-under-review) says what else it does not prevent.

### Which libraries a program gets

Cargo names to rustc the crates that a program uses directly, and only the directory where the others are. What is in a library that nobody named can change without a trace in the others: the metadata of a crate say nothing about C code inside it. So whoever gets a program must have the same in every library that the linker got.

Since 1.100 each library has a directory of its own, and Cargo names those that the program needs. With older versions we use the list of the libraries that rustc opened. That is right because of how rustc looks for a crate that nobody named. It goes by the name of the file, which has a hash, and then by a digest that is written in the crate that uses it. If all that it opened is the same here, it would open the same here. One library more in the directory changes nothing, and one that rustc opened and did not want only makes us compile once more than we had to.

We share nothing if we could not watch, if we saw it open none of its own libraries, which are in every program, or if it opened a Rust library of the kind that is loaded when the program starts (`dylib`). Until 1.80 the linker looked for those in the whole directory. One for other languages (`cdylib`) does not count: it has no metadata, so the compiler finds no crate in it.

### What a build script does

Cargo asks nobody before it runs a build script. So when the one of a downloaded package is compiled, a very small program takes its place, and the script stays next to it. trucker had this idea first. The small program asks us. If Cargo runs without this cache, or if Chispa is gone, it runs the script itself.

There are two names again. In the first one are the script, the compiler, the version of macOS and all that Cargo tells the script. The second one adds how everything that it looked at is here, with one more kind of entry: *all the names below a folder*, because a C compiler would find what is new in there. The result is the files that it left and what it said. Some rules are only for scripts:

- It is kept only if its directory was empty when it started, if it ended well, and if it wrote nowhere else.
- What it says to Cargo has the directories of the worktree in it, and we put others there. In files we do not, except in those that describe a library for `pkg-config`: something else in a file can depend on a path, and then [the result is wrong and nobody notices](../evidence.md#shared-build-caches). If a file has one of those directories inside, the script runs in every worktree. We look for the last two folders of the path, such as `target/debug`, because some programs leave out the beginning: Apple's compiler does so in what it writes for the debugger.
- What a C compiler writes for the debugger is the only thing that we have it write in another way. When a script starts one to make an object, our library adds `-fdebug-prefix-map` to what it hears, with a variable for that. Then the paths of what Cargo builds start at the directory of the profile, and the object is the same in every worktree. If that does not work, for any reason, the path is still there and we find it.
- If the program of the script *could* call a function of the system that we do not know, or the kernel without any of them, it runs in every worktree.
- If it reads a file of the worktree, it runs in every worktree. The repository counts as part of it, also if the workspace is only one of its folders. If it looks at something near the worktree, the second name also says in which folder that one is and how deep the directory of the script is below it.
- Nobody uses or keeps anything in the directory of a script while something that runs there is alive. All that a script starts inherits a lock on it. If somebody kills only Cargo, the cache ends the script with all that it started, because the next build writes in the same directory. Only [a server that others use too](../architecture/correctness.md#fault-injection) goes on.
- One that starts nothing and is over in less than 20 ms is left alone, because looking for what it did takes about as long. That is by the clock: most Macs [read a program before its first launch](../architecture/image.md#the-first-launch), and each worktree has a new copy of the script.

**The exception.** A script starts other programs, and those of macOS let nobody look inside. For [a few of them](../architecture/sharing.md#what-build-scripts-do) we go by what they are told. This breaks our rule that what cannot be observed is not shared, and it is a choice: without Apple's C compiler nothing would be left that is worth sharing. What we ask in exchange is that every word is in a list, that the compiler writes down each header, and that all the variables count except those that we know, and those [whose name is nowhere](../architecture/sharing.md#variables-of-a-project) in the script and in those tools.

### One compile for all, in its turn

Whoever wants a result that somebody is making waits for them, up to two minutes. Nobody waits for somebody who is less urgent: there is one queue for each degree of hurry.

Whoever has to compile then asks for a permit, with one core and the memory that the same work took the last time. To check a crate is not the same work as to link its tests. The order matters. If they asked before, they would hold a permit while waiting for others. [Threads](../architecture/sharing.md#threads) says how permits work and what they do not cover.

### What rustc remembers

What a new worktree gets from the store does not include what rustc needs to compile only what an edit changed. So the first edit there would compile its whole crate again.

After an incremental compile that took half a second of processor or more, or a tenth if it only checks, a process that nobody waits for keeps rustc's *session* in the store, at most once an hour for each crate. Whoever compiles that crate for the first time elsewhere starts from it.

A session can have inside what the assembler read from a file, and rustc does not know it. So that process keeps nothing if a source has the assembler read one, or if somebody has changed a source since the compile started.

rustc only accepts a session that was left with the same options, and one of ours says where the worktree is. So we have rustc compile nothing with the options of the new worktree, read the name that it gives to them, and write that name at the beginning of the copy. This is a claim of ours: that the only option that differs leaves nothing else in the session. In the sources of Rust 1.88, 1.96, 1.100 and 1.101 it does not. Before 1.88 the name is written in another way, and we leave sessions alone.

In the same way we change the number that rustc has for where the outputs go, if the target directory has another name. For rustc every object depends on it, because on Windows, and where the debug information goes to files of its own, an object says it. We do not share those. A test compares the objects with those that are made in the new place from nothing. If rustc gets to the number in another way one day, ours is not in what it remembers, and the crate is compiled from nothing.

Everything else that is different is an edit for rustc, which finds it by itself. If rustc crashes with a session of ours, the session is forgotten and the crate is compiled from nothing. Cargo does not hear of it.

So it is with a session of its own in which rustc has lost an object. It leaves one like that if somebody deletes the target directory while it writes there. After that, plain Cargo refuses each edit of that crate with `cached cgu … should have an object file, but doesn't`, until somebody deletes the session too.

### What an edit does not change for others

Almost any edit gives a crate new metadata, because the metadata say in which line everything is. Then Cargo compiles everything above it again, and usually gets the same.

[`chispa-edge`](../../crates/chispa-edge/src/lib.rs) reads the source and says whether a crate shows others the same as before. If it does, they go on seeing the old metadata, now with the new code, and only the programs are linked again. We call that a *relink*.

The first metadata with which a crate shows something go to the store, under a name made from what it shows. Whoever compiles another version that shows the same gives those to the others, in any worktree. So it does not matter if somebody edits a crate before building anything: all that is above it was compiled with the same metadata, and is in the store.

Many edits do not even change the crate: a comment, or a unit test, which is only there for whoever compiles the crate with its tests. `chispa-edge` can tell that too: all the code that is left is the same and in the same place. In a crate of macros it can be in other lines, because only the compiler runs it, and it does not say in which one a macro fails. Then rustc does not start, the library stays as it was, with its date, and nothing above it is linked or run again. If the compiler had warned about a line that now says something else, the crate is compiled, because a warning shows the line.

It is not what rustc makes. A panic may name an old line, and there are rare macros with which the answer would be wrong. So only [`quick`](0000-engine-interface.md#two-kinds-of-engine) does it, in a directory of its own, and **a confirmation never does**. If the linker or Cargo complains, `quick` builds again without it, and says so.

What goes to the store is what rustc made. It says that its metadata are ready, and then it reads them again from where they are, for the library and for its session. If it found the old ones there, it would give them to everybody as its own. So the others get those, and hear that they are ready, when the library is ready too.

### Linking without the compiler

After a relink of that kind, or any other edit in a library, each program above it has to be made again, although its own code is the same. rustc would read everything, write the same object files and start the linker. For `quick`, and only on macOS, there are four shortcuts:

- **The compiler does not run.** When it links a program, ours is between rustc and the linker. It leaves next to the program what it takes to do it again: the object files and the words for the linker. The next time, if all that rustc would read for that program is as it was, except the code of its libraries, we link it ourselves. The metadata of those libraries count, so an edit that others can see always goes through rustc.
- **The object files travel too.** A program that goes to the store takes with it all that it was linked from: its object files, the words for the linker, and what the other libraries that are not of Rust were like. In a worktree where rustc has never made that program, they come from there and we link it. Everything has to be as in the first worktree, but for the code of the libraries, and the linker has to be the same one. An object file only goes where rustc would have written it.
- **What nobody edits is linked once.** The standard library and what Cargo downloaded go into a library of the system's loader, and all the programs with the same dependencies use it. Then each program is only what changes. To make that library takes longer than a link, so a process that nobody waits for does it, and until it is there programs are linked in one piece.
- **No process starts only for that.** Cargo starts us once for each program. When `quick` builds without Cargo it knows all of them, so it links them itself, several at a time, and reads once what they have in common. It is the same code that runs when Cargo starts us. If rustc may have to run for one of them, that one is started as Cargo would.

[`chispa-link`](../../crates/chispa-link/src/lib.rs) has the rules that say when a program can be cut in two and still do the same. It reads them in the object files. If there is a word, a section or a kind of name that it does not know, the program is linked as rustc asked. The same goes for whoever chooses a linker, `lto`, `strip = "symbols"` or packed debug information. If a setting of the profile is the reason, `chispa cache` names it.

For what changes there is a linker of our own, [`chispa-ld`](../../crates/chispa-ld/src/lib.rs). Apple's reads for each program what the SDK says of the whole system, although no edit changes that. Ours takes it from what Apple's wrote in the library that programs share and in whole programs, and puts the few object files that are left together in the same order and with the same tables. It only knows what rustc and clang write for plain Rust and C, for an Apple processor. With anything else it says what it is, before it has copied anything, and the program is linked as rustc asked. If it was only a name of the system that nobody had asked for, Apple's linker has said who has it by linking the whole program, and the next link is ours again. With `CHISPA_LINKER=apple`, every program is linked as rustc asked from its next link on. That is for whoever looks for a fault.

With `debug = 0` every program still has debug information, that of the standard library. So Cargo has rustc take it out, and on a Mac rustc does that after linking, with another program. When we link, the linker leaves it out from the start, and so it does in what programs share. The code, the data and the names are the same and in the same places, so a backtrace says the same as with stock Rust: the names, and no lines. If rustc could not take it out, it only warns, and then it goes on linking those programs itself.

The first time that a program is linked in a directory it comes out as rustc makes it, because that one goes to the store and stock builds use it too. A program in two parts never does. It needs a file that is not inside of it, and there is a copy next to it in case that somebody empties the cache.

### What a test program said

This is not about rustc, but it is the same question: when is what happened in one worktree good for another one?

A test program that passed would pass again if it is the same one, starts in the same way and finds everything that it looks at as it was. So [`quick`](0000-engine-interface.md#two-kinds-of-engine) lets [`chispa-witness`](../../crates/chispa-witness/src/lib.rs) look on while it runs, and keeps what it said under two names, as with a compile:

| | Made from | What is under it |
|---|---|---|
| **First name** | The name of the program, the way from there to the worktree, its arguments, where it starts and the version of the system | A list of what it looked at: programs, files, folders, links, variables, and places where there was nothing |
| **Second name** | The first name, and how everything in that list is here and now | What its tests said, and how long it took |

The program itself is in the list. What counts of it is what runs: not its symbols, its signature or the identifier that changes with each link, and with the directories of the worktree replaced by marks of the same length. So an edit that the linker left out of a program does not have it run again.

`rustdoc` is treated as one more program. Its toolchain, the linker and the libraries that the linker finds by itself are in the first name. If there was nothing to test, the libraries count only by what they show.

- **A program that did something that nobody saw is not kept.** The function of the system that it called is not in our lists, there is an instruction in it or in its libraries that calls the kernel, as in all that is written in Go, or it started another program that macOS lets nobody look into. There are two exceptions, for which we say what they look at: `cc` and `xcrun` when rustdoc starts them, and [a few programs](../../crates/chispa-cache/src/closed.rs) that change nothing and whose words say all that they read, such as `cat` and `gzip -c`. Something that can start any other program, as a shell does, can never be one of them.
- **What depends on something that changes by itself is not remembered at all,** not even in the same worktree: the network, a device, a process that was there before.
- **What it leaves behind counts, and so does what it takes away.** Outside its temporary directory, everything has to be at the end as it was before. If not, the next worktree would not get to be like this one, so the result is not kept.
- **Only what passed is kept.** People want to see a failure again.

It is only for provisional answers. A confirmation runs all the tests, and never asks for this. When it finds that something we remembered is wrong, that is [a contradiction](0000-what-a-verdict-is.md#when-two-answers-are-not-the-same) and not an unstable test, and `quick` stops believing what is remembered about that test in that repository, for 30 days.

### The confirmation uses it too

The build of stock Rust that confirms an answer takes from the store what is there. Without that, the first confirmation in each worktree would be a clean build, and every later one would compile again what the fast answer has just compiled.

The price is that a wrong result in the store would be confirmed. [Correctness](../architecture/correctness.md#what-right-means) accepts a mistake of rustc, and this would be one of ours. So when nobody waits for a confirmation, one in a hundred of the results that it would take is [compiled again and compared](../architecture/correctness.md#shadow-checks). If one is wrong, that package is not shared any more, and no answer from before counts. What else stands against it is the referee, the tests, and anybody who builds without the cache:

```sh
cargo clean
CHISPA_CACHE=off cargo test
```

It needs the first line. For Cargo, what the cache has put in a target directory is as good as what rustc made there, so it does not build it again.

### Where a wrong result could still come from

Sooner or later, that check shows whatever has a crate made into something else. It does not look at what build scripts did.

| Where | What would show it |
|---|---|
| A macro that goes by chance or by the date of a file, that calls the kernel with code that it makes while it runs, or that takes the arguments or the variables of the compiler from whoever loads it. We know the dates that `rust-embed` writes, and [they count](#who-gets-what). `include_dir` writes them too with its feature `metadata`, and those do not. | A build without the cache |
| A macro in something that Cargo downloaded, where we cannot watch it, if it finds the worktree without `OUT_DIR` or looks at something that changes by itself | The same |
| A macro that makes something out of its directory in which one cannot see it any more, if it asks for `OUT_DIR`, writes the name of the variable [in pieces](#one-name-in-every-worktree) or is a procedural one that reads the variable itself | The same |
| Our lists: options that we take for harmless, variables that rustc reads, what Clippy looks at. They were written by hand, for [the versions of Rust that we know](../supported.md#versions-of-rust), and [no newer one](#who-gets-what) goes by them. | The referee |
| Clippy, if a source is a link to another one in one worktree and a copy of it in the next. Its lint `duplicate_mod` tells them apart, and we only look at what they say. | Clippy without the cache |
| A build script that hides how it calls the kernel, or goes by chance, by the size or the date of a file, by how many things it can do at once, or by something of its directories in which one cannot see them any more | A build without the cache |
| A build script that tries out rustc with a source from standard input that brings in another file. The sources that are files we read. | The same |
| A build script that takes the name of the worktree from its directories, to look for something outside that is called like it | The same |
| What we say of Apple's `cc` and `ar`, if a word or a variable means something else to them | The same. The referee has one downloaded package that runs both, and it only tries a variable. |
| A variable that the crate `cc`, one of those tools or a library of the system reads, if the beginning of its name is in none of them as a text or as numbers in the code, and is not in [our list](../../crates/chispa-cache/src/script/unasked.rs) of what the system reads | A build without the cache |
| What we say of `cat`, `gzip` and the few others that tests start, in the same way | The confirmation, which runs the tests |
| A library in `/usr/local/lib`, or on Linux in a folder of the system, that a build script writes over, in the same file, while others link. With many libraries there, a build looks at them only once. | A build without the cache |
| A compiler for which somebody has the system take another library than the one that it names, with `DYLD_LIBRARY_PATH` or `LD_LIBRARY_PATH`, or on a Linux with musl with a file in a folder where it looks first | Nothing |
| On Linux, a library in `/usr` that is not called like its file and [sends the linker to a folder](../../crates/chispa-cache/src/linker/wanted.rs) that does not count, or a text for the linker there that names one outside. We do not ask the thousands that are there. | A build without the cache |
| A script of a person's own that is in the `bin` of a toolchain, in the place of its `rustc`. We look at what it says, and not at what it starts. | Nothing |
| Files that the assembler reads because a macro wrote the instruction, or a generic function of another crate | A build without the cache |
| A program that uses a crate with a library that can be called in any way, by its `#[link]`: with `-bundle,+verbatim`, with a colon before the name for the linker of GNU, or with a nightly by `link-arg`. That crate is for nobody else, but only the linker of the program reads the library. | The same |
| A mistake of rustc's incremental compilation. Without us it stays in one directory, and `cargo clean` removes it. Here others get it. | A build with `CARGO_INCREMENTAL=0`, which never gets one of those results |
| A session from another worktree, if a later rustc keeps something else in it | A crash, or the referee |
| Somebody sets the clock back while a source changes during its compile | Nothing |
| A source on a disk of another computer that changes during its compile, if the clock there is behind and the target directory is on another disk. Cargo does not see such a change either. | A build without the cache |
| A test that passes by chance, or goes by the hour, by the date in another time zone than yours, by how busy the machine is or by how old a file is, and we remember that it passed | The confirmation, which runs it |
| A test program that calls the kernel with code that it makes while it runs, or with a library that takes the variables from whoever loads it. We only look at the code that is in files, and at the functions that it calls. | The same |

If you suspect it, `chispa cache clear` empties the store, and what is in the target directories stays there until a `cargo clean`. A report with what differs is worth more to us than anything else.

## How it fails

| What happens | What it does | How it is noticed |
|---|---|---|
| Somebody is killed halfway | A file gets its name only when it is complete. The system unlocks what they had locked, and the next one compiles. What they were writing is deleted a day later. | It is not |
| The disk is full | The result is not kept. What the compiler said is what counts. | `chispa cache` has the reason, if there was room to write it |
| A file in the store is damaged | It is checked before it is used, thrown away and compiled again | It is not |
| Two builds want the same thing at once | One compiles it | The other waits a little |
| The one who compiles is stopped with Ctrl-Z | The others lose their patience after two minutes and compile it themselves | A long wait |
| Somebody kills Cargo and nothing else, as a tool with a time limit does | The compilers that it started stop within a moment, with their linkers, and nothing of theirs is kept. If not, they could write over the next build. One more program between Cargo and us that waits [does not hide it](../../experiments/0009-when-only-cargo-is-killed/README.md), and if there are two, or Cargo was gone before we looked, we notice because nobody reads any more what we say. | It is not |
| A hostile build script | It runs as you, so it can write in the store, also from a worktree under review. The check of each file finds accidents, and not this. | It is not. [Untrusted code](../architecture/untrusted-code.md#worktrees-under-review) says what we do not promise. |
| The file that says that a worktree is under review is damaged | Nothing is taken from the cache there, and nothing is kept. The next `chispa` in that worktree writes it again. | `chispa cache` counts nothing there |
| Nobody can read that file at the moment, because too many are open | The same, and `chispa` puts nothing under review for that | `chispa` says it, and `chispa test` is plain Cargo that time |
| An older version finds a newer store | It leaves it alone, and the compiler runs as if we were not there | Builds are slower, and `chispa cache` counts none of them |
| Somebody uses an option of rustc that is not in our lists | Compiles with it are not shared | `chispa cache` says which option |
| Rust is installed in a way that we [cannot see through](#which-compiler-it-is) | Nothing is shared. Compilers still wait for their turn. | `chispa doctor` says it after the first build, and `chispa cache` |
| Somebody updates to a Rust that we do not know yet | The same | `chispa doctor` says it, and `chispa cache` |
| We have a mistake and stop halfway | If the compiler has not run, it runs now. If it has, what it said is what counts. | It is not |
| Permits cannot be used | Compilers run without them | The machine is slower than it should be |
| Linking again without rustc does not work | rustc runs, as always | `chispa cache` counts it as compiled |
| We cannot look into a test program | It runs as always, and again the next time | `chispa cache` has the reason |
| The cache was wrong, and a check finds it | That package is not shared any more. Every question is asked again, and Cargo builds the package again. | The next command in each worktree [says it first](0000-command-line.md#if-the-cache-was-wrong) |
| Somebody takes a program of `quick` to another place | It starts while the cache still has the part that it shares, and later not | The loader says which library is missing. `cargo build` makes programs that can go anywhere. |

## What we considered instead

- **Do nothing.** Every worktree pays for a clean build, and its owner points them all at one target directory, which is [worse](../architecture/sharing.md#sharing-a-target-directory-is-not-the-way).
- **Adopt kache or mbx, and fill their gaps.** This was [decision D3](../decisions.md), for good reasons: they are ahead of us in use and in tests. It was replaced because the maintainer wants to go further than either goes now. If WP-102 says that one of them is faster and as careful, this RFC was a mistake.
- **A daemon.** It can keep the names of files in memory, so finding that nothing has changed costs less. It also has to be started, updated and trusted, and it is one more thing that can hang. We have not measured how much it would save.
- **Hard links** in place of clones. They also work on other file systems. But a tool that writes in place would change the result for everybody.
- **A slot that takes the place of the worktree,** as trucker does. Then rustc's session is right without touching it. Everything that shows a path has to be translated back.
- **For worktrees under review, a variable** such as `CHISPA_CACHE_DIR`. It is there for one shell, and the next terminal or editor in that worktree forgets it. And Cargo gives rustc the variables that the project writes in `.cargo/config.toml`, so a branch could change it.
- **A list of them in our own directory,** by path. A worktree that moves would be forgotten, and the wrapper needs a variable to find the list.
- **A setting of Git for one worktree.** Git only has those after changing the configuration of the whole repository, and each compile would have to ask Git.
- **That it takes nothing from the others.** It would be slower, and no safer: what they have was not made there.
- **A sandbox for such a worktree.** That is where this should end, and it is another piece of work, [WP-103](../../DELEGATION.md#wp-103-observed-inputs-on-macos). Without one, a mark that says what it does not do is better than nothing.
- **`-Zremap-cwd-prefix`,** as kache does. It is made for this, and it is not stable.
- **One pool of threads for all the builds,** through a pipe with a name. [We tried it](../architecture/sharing.md#threads), and a Cargo that is killed takes its tokens with it.
- **A note next to each library with those that it uses,** for Cargo older than 1.100. A program would add up the notes of its libraries. But somebody has to keep them right: when a library was there before us, came from the store or changed by hand. rustc finds out by itself every time, so we only have to look.
- **Fill a new target directory before Cargo looks,** as kache and mbx do. We had it, turned off, with the files in which Cargo writes what each thing was made from. On Linux, `cargo test --workspace --no-run` in a new worktree of this repository started 146 processes of ours instead of 170, and took 45.4, 46.6 and 45.4 s instead of 45.9, 45.9 and 45.9 s. Those files are Cargo's own, and can change with each version.
- **Go on with the earlier library of some macros if the new one runs the same,** on a Mac. Then nothing above them is compiled again after an edit in something that they are made with and do not use. We had it, and took it out: of [3,678 edits of a library](../../experiments/0015-edits-that-stop-at-the-edge/README.md#what-macros-are-made-with) in twelve projects one was in something that macros are made with, and a mistake about which bytes count is a wrong result for everybody above.
- **Wait for Cargo.** It [is designing](https://github.com/rust-lang/cargo/issues/5931) a cache for the whole user account. When it comes, this should go.

## Watching macros on Linux

**Nothing of this is built, and [for now it will not be](../decisions.md).** It is what we know, for whoever takes it up. Today a crate that can use a macro of yours is compiled in every worktree there, and so is all that is above it. For hexyl that is each of the six compiles of its own code: a library, two programs and three programs of tests.

We tried two ways of looking on 24 December 2026, with Rust 1.100.1 on GitHub's Linux, x86-64 and Arm. One puts a library into rustc with `LD_PRELOAD`, as ours goes in on a Mac. The other has the kernel stop rustc at each call that opens a file or asks about one, tell us, and let it go on (`seccomp`, which needs no special rights). A macro did each of these things, and [both saw the same on both machines](https://github.com/manurueda/chispa/actions/runs/51640525038):

| What the macro did | The library inside | The kernel |
|---|---|---|
| Read a file and asked for one that is not there, with the standard library, also in a thread | Saw it | Saw it |
| Read a variable | Saw it | Did not: that is only memory |
| Ran `cat` on a file | Saw what `cat` opened | Saw it |
| Read a file with an instruction of its own that calls the kernel | **Did not see it** | Saw it |

What each one costs, in milliseconds. *An indication: [one run](https://github.com/manurueda/chispa/actions/runs/51639924166), the middle of 21 rounds. The library is a sketch that watches six functions, and a real one has many more.*

| | A file of one line, x86-64 | The same, Arm | 1500 functions, x86-64 | The same, Arm |
|---|---|---|---|---|
| Nobody looks | 16.4 | 18.9 | 848 | 1232 |
| The library inside | 16.3 | 19.3 | 845 | 1227 |
| The kernel | 19.9 | 29.7 | 852 | 1250 |
| `strace` | 45.7 | 56.7 | 874 | 1268 |

Three more things came out of it:

- **An instruction that calls the kernel can be found before anybody runs it.** There was one in the macro library that has it, and none in three others. So the rule of the Mac, that what such a macro makes is for nobody else, would do here too.
- **Every macro library can call `syscall`,** the function of the C library that takes any number, because the standard library uses it. That one has to be watched, and a number that we do not know has to count as something that nobody saw.
- **Whoever reads all the variables needs `environ`.** A library that does so names it, and those that read one or none do not. No function is called for it, so that name has to be enough to share nothing.

**How much there is to gain:** we counted what `chispa cache` gave as the reason for not sharing something, at the end of the same steps in three projects: a first build, the same again, two edits, a second worktree with an edit, and the confirmations. In helix, ripgrep and hexyl it was macros 79, 14 and 8 times. It was the linker 337, 188 and 84 times, and since then [the usual one is described](../../crates/chispa-cache/src/linker/gnu.rs). That is an indication: one run of each, on GitHub's Linux, on 24 December 2026.

**What we would do** is the library, as on a Mac. It is the only one of the two that sees variables, it costs nothing that we could measure, and what we do with its log exists already. The kernel would be for our tests: it says whether the library has missed a file. Most of the work is the list of the functions of the C library, with a reason for each one that nobody watches.

**What we have not tried:** a macro that makes code while it runs, one that looks for a function by its name (`dlsym`), `io_uring`, a rustc for musl, a container that forbids `seccomp`, and any real project.

## Evidence

- [The tests](../../crates/chispa-cache/tests/cargo) build real workspaces with real Cargo. [`stale.rs`](../../crates/chispa-cache/tests/cargo/stale.rs) repeats mistakes that other caches found first and described in public. The others are about macros, sessions, relinks, builds that are killed and stores that are damaged. For every change they run on Linux, and [before a release](../releasing.md#what-only-a-mac-can-say) on a Mac with an Apple processor.
- [The referee](../../crates/chispa-referee/README.md) has compared builds that use the cache with clean ones after sequences of 40 random edits, also with sessions. With relinks only its first version did, which tried much less. It finds four differences, all of them in the bytes. Three are [above](#one-name-in-every-worktree): the name inside the library of a macro, the hash of a library with a source outside the workspace and, in a program that comes from the store, the names of the objects that it was linked from. The fourth is that the build script of a downloaded package can be there itself or [what we put in its place](#what-a-build-script-does). So we run it with [all four as known](../../crates/chispa-referee/README.md#what), and then nothing else differs. Until 24 December 2026 the edits that it makes *during* a build had tested nothing on a Mac: to hold the compiler, a macro of its workspace wrote a file, and the cache keeps nothing of such a compile. Now it leaves no trace. We have not kept its output, so take it as an indication. Nobody has hunted with it in the other caches: it has only repeated [two published mistakes](../../crates/chispa-referee/README.md#in-what-others-have-published), one of Cargo and one of sccache.
- On 24 December 2026 we reviewed it as somebody who wants to get a wrong result out of it, and found ten ways. The worst one needed no accident: with the workspace in a folder of the repository and a `.env` next to it, `dotenvy` compiled the value of one worktree into the program of another. The referee had found none of them, because it only built plain copies of one small workspace. All ten are fixed, and each has a test that failed before. Now the referee tries much more. We put them back one at a time, and it [finds all of them](../../crates/chispa-referee/README.md#what-it-finds-and-how-fast), nine of them by chance too. The tenth needs a disk that writes whole seconds, and luck. It also found three that nobody had seen. With one of them a build fails if a library of ours is damaged in the cache, and the others only change a message and some bytes. They are fixed too.
- On 25 December 2026 we tried it in [eight large projects of others](../../experiments/0017-projects-nobody-had-tried/README.md), on Linux. A second worktree went through four versions of each, and what the compiler said, what the tests said and the files were compared with those of plain Cargo or of an empty cache. It gave no wrong result. Nobody has done that on a Mac, and on one with an Intel processor only our tests have run it.
- How fast it is, we know from [our first figures](../figures.md), on Linux. The rest are indications: [two looks at a Mac](../../README.md#what-works-today-before-and-after), [the commits of three projects there](../../experiments/0019-shared-work/README.md#on-a-mac), and on Linux [several agents](../../experiments/0013-several-agents/README.md), [how much worktrees share](../../experiments/0019-shared-work/README.md) and [rust-analyzer](../../experiments/0006-rust-analyzer-in-each-worktree/README.md). WP-102 has to compare it with other caches.

A wrong result in a public project that we cannot explain would reverse this decision. So would a benchmark where another tool is faster and as careful.

## Migration and exit

Nobody depends on it yet. It is on for everything that goes through `chispa`, and `RUSTC_WRAPPER=chispa` turns it on for plain Cargo. Whoever has another program in that place keeps it.

`CHISPA_CACHE=off` turns it off. `chispa cache clear` empties it. To remove it, delete [its two directories](0000-command-line.md#where-it-keeps-things). In the one of the state it only keeps the date when somebody last took away [what nobody needs](../architecture/README.md#what-goes-away-by-itself), and [in which directories Cargo builds](0000-command-line.md#what-cargo-leaves). The target directories go on being good for plain Cargo.

What is in the store is never converted. A version that gives another meaning to a name uses other names, and what was there before is deleted in time, because nobody uses it.

## Open questions

1. **Is one in a hundred enough?** That is how many of the results that a confirmation takes are [checked](../architecture/correctness.md#shadow-checks), and it is a guess. With more of them a mistake shows earlier, and confirmations take longer.
2. Somebody has to say that a worktree is [under review](#worktrees-under-review). Should we ask when a branch comes from a fork, or is a guess like that worse than none?
3. Test programs ask for no permit, because [it cost more than it saved](../architecture/sharing.md#why-tests-do-not-ask). On a quiet Mac, should a long suite that only computes let the small ones go first?
4. Who looks at the lists again for each version of Rust, every six weeks? [A script shows what has changed](../new-rust.md), but somebody has to read it, and until then that version shares nothing.
5. We adapted a piece of mbx before asking its authors, and [our own rule](../blaze.md#how-we-reuse) is to ask first. They should hear it from us before a first release.
