# RFC 0000: The command line, without a daemon

- **Status:** draft
- **Author:** Manu Rueda, with Claude
- **Opened:** 2026-12-23
- **Work packages:** WP-204

## The problem

The command is the first thing that people touch. With stock Rust alone it has to be as good as `cargo test`: the same results, the same exit codes, and nothing in the way when it fails. With a fast engine it has to say how sure it is, and somebody has to ask stock afterwards, when whoever typed has already gone on.

The plan gave that second part to a daemon for each user, which schedules and remembers. [D7](../decisions.md) had already taken the tests away from it, because macOS gives permissions to a program and its children, and a daemon may not have yours. What was left is small: to know what was asked, to decide when it is worth confirming, and to start it. This document proposes to do that with files, locks and a process that ends, and describes the code in [`crates/chispa`](../../crates/chispa/src/lib.rs), which already works like that.

## The proposal

### The commands

| Command | What it does | It ends with |
|---|---|---|
| `chispa check`, `clippy`, `build` or `test`, with Cargo's own arguments | Answers about the source as it is now | What Cargo would end with. 2 if nobody can tell. |
| `chispa status` | Says what is known about the source as it is now, and runs nothing | 0 |
| `chispa wait [--timeout SECONDS]` | Confirms what was asked about it, here and now. With 0 seconds, [now and behind](#when-a-step-is-finished). | The same as `test` once it is confirmed, and 2 if it is not |
| `chispa guard` | Decides whether what is staged may be committed. Asks stock about it if nobody has. | 0 or 1 |
| `chispa guard install` or `remove` | Puts that before each `git commit` in the repository, or takes it away | 0 |
| `chispa ahead` | For a hook that runs after each edit. It has [the answer ready before the question](#answers-before-the-question). | 0 |
| `chispa explain` | Says who answered and why, why Cargo had to build if it had to, what was reused, what was compared, and what stock is doing. Also if stock [changed its mind](../architecture/verdicts.md#a-clean-build-is-the-judge) the last time. | 0 |
| `chispa engines` | Lists who can answer here, how often each was right, and [what it cost](#what-it-prints) to find that out | 0 |
| `chispa engines try NAME` | Puts an engine through [the rules](0000-engine-interface.md#what-an-engine-has-to-respect) | 1 if it breaks one |
| `chispa engines trust NAME` | Uses it again here, after it was wrong | 0 |
| `chispa reserve -- COMMAND` | Runs something heavy when there is room for it | What that command ends with |
| `chispa doctor` | Looks for problems in the setup, and changes nothing | 1 if there is one |
| `chispa update` | Puts [the newest version](0000-updates.md) in the place of this one, if its author has signed it | 1 if it is not for us to do |
| `chispa cache` | Says what the [shared cache](0000-shared-cache.md) takes, what it was good for, and why some things were compiled again. Also what the shadow copies and `quick` take, and [what Cargo has left](#what-cargo-leaves). | 0 |
| `chispa cache --no-names` | The same for somebody else, [who must not learn what your things are called](../slow-builds.md#what-to-send): figures, versions, and reasons with `…` in the place of every name. | 0 |
| `chispa cache clear` | Empties it. Whoever is compiling goes on. | 0 |
| `chispa clean [--days N]` | Lists the target directories [that Cargo has left](#what-cargo-leaves): their worktree is gone, or nothing has been compiled there for 7 days, or for N. Deletes nothing. | 0 |
| `chispa clean --yes` | Deletes what that list says | 1 if something of it had to stay |
| `chispa review` | Says that [the code in this worktree is not yours](#code-that-is-not-yours), so the others get nothing of what it makes | 0 |
| `chispa review end` | Ends that | 0 |

Any of them ends with 2 if it was typed wrong or something of ours fails, and with 130 if somebody stops it with Ctrl-C. The first time it may still finish, or put away what it made. The second time it ends at once.

`check`, `clippy`, `build` and `test` have four options of ours. They go before `--`, and Cargo never sees them:

- `--engine NAME` chooses who answers first. The variable `CHISPA_ENGINE` does the same, and the option wins.
- `--again` runs it even if this source has an answer, and also what has not changed.
- `--quiet` or `-q` shows the output only if something fails, and then without the names of the tests that passed. The one of Cargo also reaches the test programs, which then refuse another one after `--`. Ours does not.
- `--json` answers for programs.

`--color` means what it means for Cargo, and Cargo does not see it either: colors would hide the lines that Chispa has to recognise.

Two options of Cargo are refused, `--message-format` and `--target-dir`, because Chispa has to choose them to read and compare the answers.

### Who answers

`check`, `clippy` and `build` go straight to stock. Without tests to run there is little to gain, and the answer is final.

`test` goes to the engine with the best record in this repository. At the beginning nobody has one, and then it is [`quick`](0000-engine-interface.md#two-kinds-of-engine). If every engine has been wrong here and nobody has explained why, it is stock. Whoever chooses an engine with `--engine` gets it, also one that was wrong before: it will be confirmed like any other.

If the same source already has an answer that passes, that is the answer, whoever gave it. It is not if [tests have left something](../architecture/verdicts.md#snapshots) since then, or something else in the worktree where it was given. Only somebody who chooses an engine, stock included, gets what that one says, unless stock has already confirmed it. One that fails runs again, because whoever sees a failure wants to read it, and what it printed is not kept. The same goes for a `check` or a `clippy` with warnings, and for whoever wants to read what the tests print, with `--nocapture`, `--show-output` or `--list`. And `build` always builds, like `test --no-run`: whoever types that wants the programs, and the answer may come from another worktree.

Stock repeats the command in a copy, and there a whole path would lead back to your files. So if `--manifest-path`, which is also `-m`, or `--config` has one, we write it as a path from your directory. The address of a package, such as `path+file:///work/leaf#0.1.0`, is always a whole one, and there it is that of the copy. With a whole path to your files anywhere else, as in `-- /work/leaf/data.json`, plain Cargo runs, and nobody confirms it.

If two people ask the same thing in one worktree at once, there is one run, and the second reads along. If the first is stopped, the second takes over. Where [nobody can look at all that is around the source](../architecture/verdicts.md#snapshots), something may have changed since the first one began. So what stock Rust says there is only for the first, and the second asks again after that.

If a file changes while the engine works, it starts again, once. If it changes again, nobody can tell, and with a test that writes something else each time that is always so, until it writes where Git ignores it. A test that generates code may write a file of the source each time and leave it as it was. If the second run does that too, there is an answer. From then on an engine needs only one run for it, because stock Rust confirms in a copy. Where stock Rust answers in your worktree there are always two. If the second time it is only something that Git ignores, there is an answer too, because a server may write in another file each time. If it is stock Rust that answers, it says which file it was, and that answer is for whoever asked and for nobody else, because it may have read that file before or after. Cargo changes one itself: when somebody adds a dependency, it chooses a version and writes `Cargo.lock`. It does that before it compiles anything, so we start again there and then, and no test runs twice. That is not the one time that it starts again.

### What tests share

What runs behind can meet what runs in front, or in another worktree. Many tests write in the temporary directory, always under the same names, so each worktree and each copy has one of its own: `/tmp/chispa-` and eight digits, which only you can open. `TMPDIR` says where it is, for the whole `cargo test`. It is shorter than the one of macOS, because the path of a socket cannot have more than 104 bytes. If you have chosen a `TMPDIR` yourself, ours is inside it. Three days after the last tests in one, somebody takes it away [with the rest](#how-much-room-it-takes). macOS waits as long before it takes something out of `/tmp`, and it does so without us too.

Nothing separates tests that use a fixed network port, a database or a file somewhere else. If they fail for that, [they run again](0000-what-a-verdict-is.md#when-two-answers-are-not-the-same), and a test that changes its mind is unstable and accuses nobody.

### Answers before the question

An agent lets some seconds pass between its last edit and its question. A hook of the agent, or of an editor, can use them: it runs `chispa ahead` after each edit. That only writes down the time, so it costs nothing to whoever edits.

Whoever asks something in a worktree where that has happened in the last hour leaves a process behind. When the edits stop for a moment, it asks the same question again, in the same directory and with the same variables. When the person asks, the answer is there or on its way, and a failure that was found like this can be read once without running it again. The process ends when somebody asks anything, because they leave another one, and after an hour without edits.

For a commit, an answer that nobody has asked for counts if it is about every package of the project, because [the guard](#the-guard) would ask the same by itself. After `chispa test -p leaf` it does not, because the next edit may be in another package. Then `status` and `wait` say that nobody has asked, and the guard has all of them tested. As soon as somebody asks for it, it counts, and nothing runs again for that.

**So with that hook things run by themselves.** After each edit your last question runs again, tests included, and nobody has asked for it. It is not for projects whose tests do something that should not happen often. Nothing is installed for you: without the hook there is no process.

### When a step is finished

An agent that has finished a step wants to know that it is right before it builds on it, and it may have something else to do meanwhile. `chispa wait --timeout 0` says that. Stock starts behind at once, without waiting for a pause, and the news comes with the next command. If it had started already with this source, it goes on. The command ends with 2, like any `wait` that has not seen the end.

### Stopping at the first failure

**This is only a proposal. No code does it yet.**

Cargo builds everything before it runs the first test. `quick` runs a test while it builds the rest, so it can know that it fails long before the end, and [it says so at once](#what-it-prints). That is good for whoever is looking at the terminal. An agent reads nothing until the command ends. So without `--no-fail-fast`, `chispa test` could stop building there, and answer.

*An indication, from one run of each on a GitHub machine with Linux and 4 processors, with Rust 1.100.1:* after an edit in `helix-core`, of helix 25.07.1, two of its tests fail there, also with Cargo. `quick` knew it after 1.6 seconds and answered after 16.0. Plain Cargo answered after 12.8. Nobody has looked on a Mac yet.

**When it may stop.** The answer has to be about the same test that Cargo would stop at. If not, whoever types `cargo test` to look at it sees another one, and the answer depends on what was ready first.

- Cargo runs the test programs in its own order. So a failure ends the command only if every program that comes before it has passed, now or before with exactly what it is made of now. If one of those is still missing, only what they need goes on being built.
- If Cargo has to build, as after a new file in `tests`, there may be other programs in another order. Then it does not stop.
- A test that did not fail the last time runs again alone before we believe it. Here it is the compilers that could disturb it, so they stop first. If it passes then, the build goes on.

**What the answer says about the rest.** That nobody has built it. The word is `provisional_fail` as today, because what there is to do is the same. One line has the names of the packages that were left, and says that nobody knows whether they compile and that `--no-fail-fast` builds them. For programs, they are in `not_built`, a new field. Today an answer without `errors` that names a test that failed also says that everything compiles. With `not_built` it would not, so this has to be decided before people have programs that read it.

**What stock makes of it.** Such an answer claims that this test fails, and so that the source does not pass. It claims nothing about what it has not built.

| Stock | What it means |
|---|---|
| Stops at the same test | They agree, as today |
| Never gets to that test, because something else does not compile | It is confirmed that the source does not pass, in the words of stock, so whoever waits reads what does not compile. It is no evidence for or against the engine, as when [both refuse the program for different reasons](0000-what-a-verdict-is.md#when-two-answers-are-not-the-same). |
| Builds everything, and that test passes | As today: both run it again, and if each one goes on saying the same, the engine was wrong |

The second row comes before anything else. Today that would be an engine that accepts what stock refuses, the worst mistake that there is, and nobody would use it again in that repository.

**What it costs.**

- What does not compile comes one question later. Somebody changes a function that others use, and with it breaks a test. Today they read about both. With this they mend the test first, and then they hear of the others. For an agent, one more question can take longer than what it has saved.
- What the compilers had half done is lost. What was finished stays.
- It saves nothing if the next edit does not touch what was left, because then somebody has to build it all the same.

**What would decide it.** How often a test fails in a source where something else does not compile either. The diary has the questions and the answers, and stock says the rest, so it can be counted without asking anybody. And how long people wait for a test that fails, on a Mac and in more than one project.

**Another way** is to answer there and go on building behind, as with confirmations. Nothing is lost, and what does not compile comes with the next answer. But the processors go on working for somebody who is already editing the same crate, and the next question has to stop that first or wait for it.

### Which Rust is yours

The name of an environment has the version of your Rust, and to ask for it takes three processes. So what `rustc` and `cargo` say is kept in `state/tools`, and they are asked again when they may say something else. That is when a file of the toolchain is another one, or [a library that its compiler loads from elsewhere](0000-shared-cache.md#which-compiler-it-is), or the list by which Linux finds those, or when something changes where rustup looks for who chose it: its variables, its settings, its list of toolchains, and the first `rust-toolchain` or `rust-toolchain.toml` from your directory up.

We know where it looks because we have read rustup, up to [this version](../supported.md#versions-of-rust). The scripts that Homebrew puts in front of it name another file in the place of `/etc/rustup/settings.toml`, and then that one counts. With a newer one, with a toolchain that somebody chose by its path, or with anything else in the place of `rustc`, they are asked each time. Whoever confirms asks them again too, so if we remember something wrong, it ends there and nothing is confirmed with it. And if somebody chooses another toolchain, or other settings, while stock works, nobody can tell which of them it has used, so what it says does not count. Where people work it begins again, but only once. What it was asked in the copy waits until somebody asks again with the tools of before, and `chispa explain` says why.

### With a Rust that we do not know

There is a new one every six weeks, and what we know of each was read in its sources. So every part has [a first and a last version that we know](../supported.md#versions-of-rust). With any other it does without what it knows by heart, and `chispa doctor` says so. Answers take longer, and stock goes on confirming them. Two things still depend on what a newer one does. One are [the lines that it prints](0000-engine-interface.md#the-text-that-nobody-promises). The other are the files outside the worktree where Cargo reads its configuration: if there is a new one, we would not notice that it has changed.

### What it prints

What people read goes to standard error, all of it, as it happens. The tests that did not run again are only counted there, and `chispa explain` lists their programs. Standard output has only the verdict: a few lines, or one object with `--json`. That is [the message](0000-what-a-verdict-is.md#what-programs-read) with up to four more fields: `output`, the file with what stock printed when it confirmed, `reports`, the ones for the authors of an engine that was wrong, `under_review`, which is only there when it is true, and `mistakes`, what [the shared cache was wrong about](#if-the-cache-was-wrong).

If a test fails while `quick` is still building others, a line says at once which one it is and where. Whoever is mending it waits for exactly that. It is not the answer yet, and what the test printed comes later, where Cargo would have it. Of a test program that fails while others run, the tests that failed run again alone. If they fail in the same place, that is the answer. If not, all of the program runs again alone. What it prints is not said twice if it is the same: one line says that it fails in the same way.

An answer is about the source and [what is around it](0000-what-a-verdict-is.md#what-a-verdict-is-about). So whoever asks in one terminal and waits in another, with another variable, or a `PATH` with another compiler, has asked nothing there. If the last question of that worktree was about the same source, `status`, `wait` and `explain` say what is not the same, as `DATABASE_URL` or `cc`. They have its name and never its value.

**An answer that waits for stock is still there if only something around your files changes:** what Git ignores, an empty folder, or who can read a file. A server that writes its log would make it disappear each time. So until stock has answered, what `status` says may be about what was there when you asked, also if it is a failure. It never says then that you can commit, and `wait` has stock answer about what there is now.

`explain`, `engines`, `doctor`, `cache`, `clean` and [`update`](0000-updates.md#the-proposal) have objects of their own, all with `schema`. In the one of `engines`, `cost` is what asking stock about the answers of each one took in this repository, in the last 30 `days`. It has `cpu_seconds`, how many answers are `settled`, how many of those were `wrong`, and how many times stock was stopped or failed before the end, as `unfinished`. The tests that both sides had to run again count too. In the one of `cache`, `checks` says how many results were compiled again to compare them, as `right`, `wrong` and `never the same`, and `left` is what Cargo has left, as `folders` and `bytes`. With `--no-names` it has `versions` in the place of `dir` and `used`, and in each reason only [the words that we write ourselves](../../crates/chispa-cache/src/nameless.rs) come out. So a sentence that nobody has thought of says less than it could, and the only names that come out are those that are one of these words, as a crate called `log`. In the one of `clean`, `bytes` is what would come back, `freed` what has come back, and there is one of the `folders` for each directory. Its `why` is `gone`, `unused` or `unfinished`, `worktrees` are the ones that we have seen build there, `built` is when somebody did it for the last time, in seconds since 1970, and `stays` names what stays in it. If something had to stay that should have gone, `why_not` says why. In the one of `explain`, `why` says why there are no answers, if there are none, and `unconfirmed_commits` are the ones that [went past the guard](#the-guard). `engines try` prints one object for each rule, as it goes: the name of the `rule`, and in `broken` how the engine breaks it, if it does. `guard` prints one message for each verdict that stops the commit. If there is none, an object says whether somebody `may_commit`, and `why` not.

The commands that only do something say whether it is `done`, and it is not if there was nothing to do. They are `ahead`, `review`, `guard install` and `remove`, `engines trust` and `cache clear`. `ahead` also says `why` nobody will answer there, `guard install` where the `hook` is, and `cache clear` how many bytes it has `freed`.

If something of ours fails, there is an object with the `error`. So a program always has something to read, unless the command was typed wrong or somebody pressed Ctrl-C. Only `reserve` has no `--json`: all that follows it belongs to the command of somebody else.

If whoever reads leaves before the end, as `head` does, the work goes on and ends as it would. News that nobody can have read is told again the next time. So is news that we could not note as read, as with a full disk, and a warning says so. The answer is the same, and it is still one object.

### If the cache was wrong

Whoever confirms behind [compiles again](../architecture/correctness.md#shadow-checks) one in a hundred of the results that it takes from the shared cache, to compare them. With `CHISPA_CHECKS=100` that is all of them, and with `CHISPA_CHECKS=0` none. Stock [begins from an empty target directory](../architecture/verdicts.md#a-clean-build-is-the-judge) in as many of its confirmations.

If one is not right, everybody has to know, whatever they are doing. So the next command in each worktree begins with `THE CACHE WAS WRONG`, the name of the package and a file that says what happened. It says it once. From then on nothing that was answered before counts, so even a question that stock had confirmed is asked again.

`chispa doctor` goes on saying it, because that package is compiled in every worktree now. What both compiles made is in `wrong`, a directory in the cache with a folder for each package. Whoever deletes that folder has the package shared again. `chispa cache clear` leaves it there.

### When it steps aside

If Chispa cannot work somewhere, the command says why and becomes plain Cargo, with the same arguments. The process is replaced, so nothing of what Cargo prints or ends with is different. It happens outside a Git repository, when the source, the command or the configuration of Cargo in your home needs files that are not in the worktree, and when our own directories cannot be used, which `chispa doctor` says too. If there is no `Cargo.toml` from where you are up to the top of the worktree, Cargo takes the first one that it finds above, and that is a file that is not in it too. With `--json` there is first an object that says `unanswered` and why, and what Cargo prints goes to standard error. Whoever runs `chispa wait` later for the same source hears the same reason.

### Code that is not yours

`chispa review` puts a worktree under review. It is for the branch of somebody whom you do not know, and it goes before the first build. It runs no Cargo and nothing of what is in the worktree, so it is safe to type in one that you have just checked out.

From then on that worktree has a home of its own, `review/<32 digits>` in each of the two [directories](#where-it-keeps-things). There is everything that we keep: the compiled results, the verdicts, the ledger, the tests that change their mind, the diary and the shadow copy. The ledger and the tests that change their mind are there because they are about the whole repository. If they were common, a branch could have an engine thrown out in all your worktrees, make it earn a trust that it does not deserve, or have a test that fails not counted.

It takes from the others only [what they have compiled](0000-shared-cache.md#worktrees-under-review), and shares with them the turns of the machine. What was already compiled there is with the others, and the command says how to take it away. It also says that the code still runs as you.

How somebody notices that a worktree is under review:

- `chispa status` has a line that says it. With `--json`, every message has `under_review`. An answer in words has no extra line, because whoever asks has nothing to do about it.
- `chispa cache` says it too, and there it is only about the cache of that worktree, like `chispa cache clear`. In any other one, the sizes include those under review, and `chispa cache clear` empties them all.

`chispa review end` ends it. What was found out there stays there, and nothing is brought to the others. But what is in the target directory is used for the next builds, and the others get those, so the command says that `cargo clean` takes it away.

### Recording a session

*Proposed on 24 December 2026. The code is there, and nobody has discussed it.*

[When stock Rust confirms](../architecture/verdicts.md#when-to-confirm) was chosen with sessions that we invented. To choose it better we need some real ones, from people who want to give them. That needs no new command, only a variable with the name of a file:

```sh
export CHISPA_RECORD=~/session.jsonl
```

While it is there, every `check`, `clippy`, `build`, `test`, `wait` and `guard` adds a line to that file, and so does whoever confirms behind them. A line has [times, numbers and a few fixed words](../recording.md#what-is-in-it). It has no names, paths, code or dates, and nothing of what was typed after the command. Nothing sends the file anywhere.

- **How somebody notices.** The first command says that it records, where, and how to stop it. `chispa doctor` says it for as long as the variable is there.
- **It only writes in a file that it has begun,** or in one that is empty or not there. It refuses one in the worktree, because each line would make it another source.
- **No answer depends on it.** If it cannot write, a line says why, and the answer and the exit code are the same.

### No daemon

```mermaid
sequenceDiagram
  participant You as You or an agent
  participant T as chispa test
  participant D as Diary and locks
  participant B as chispa _confirm
  participant R as Stock Rust
  You->>T: test this
  T->>D: what it is going to say
  T->>B: starts it, and it is in charge
  T-->>You: passed, provisional
  Note over T: ends
  B->>D: is it worth it now?
  B->>R: asks, in the shadow copy
  B->>D: how it ended
  Note over B: nothing left, ends
  You->>D: the next command brings the news
```

Each worktree has a **diary**, a file where every line is something that happened. The commands that people type write in it, the process behind reads it, and there is no other communication between them.

1. `chispa test` writes what it has answered, how much trust the engine has, and whether the change is of a risky kind.
2. It tries to take the **charge**, which is a lock. If somebody has it, there is nothing else to do: they will read the diary.
3. If it was free, it starts `chispa _confirm` and hands the lock over to it. So there is no moment without anybody in charge, even if the machine takes seconds to start a process.
4. That process has a group of its own, so closing the terminal does not end it, and a low priority: *utility* on macOS, and not *background*, which [would keep it on the slow cores](../architecture/verdicts.md#sharing-one-machine).
5. [`policy.rs`](../../crates/chispa-verdict/src/policy.rs) decides, from the diary, [when it is worth it](../architecture/verdicts.md#when-to-confirm). Then it needs a permit. There are [a few](../architecture/verdicts.md#sharing-one-machine) for all the worktrees of the user, depending on the cores and the memory.
6. It brings the copy to that source, asks stock, compares, and writes the result in the book, the ledger and the diary.
7. It stops if a newer source matters more, unless it is nearly done. It ends when there is nothing left, after looking at the diary once more while nobody can write in it.

`wait` and `guard` do not wait for that process. They tell it to let go and do the work themselves, in the same copy, because what runs behind is slow on a busy machine. Their compilers go before those that nobody waits for, and after those of a fast answer ([permits](../architecture/sharing.md#threads)). If they are stopped or die halfway, it goes on with the work.

| Lock of a worktree | Who has it |
|---|---|
| `pen` | Whoever writes in the diary |
| `confirming-…`, one for each environment | Whoever is in charge, and takes the file away when there is nothing left |
| `copy` | Whoever uses the shadow copy |
| `in-front` | Everybody who waits in front of the screen, at the same time |

The system frees a lock when the process that has it ends, however it ends. That is what makes this work without anybody who watches.

### The guard

`chispa guard` looks at what is staged, which may not be what is in the files. It lets a commit through by [the rules for commits](0000-what-a-verdict-is.md#what-a-commit-may-rely-on). If nobody has confirmed that yet, it asks stock there and then, and says that it does. It refuses only if stock cannot answer, if something fails, or if somebody adds something else meanwhile. If something fails, it names the files that are not as they were staged, and those that Git leaves out of the worktree.

It asks at the top of the repository. If there is no `Cargo.toml` there, as where the project is in a directory of its own, it says so and refuses until somebody asks about what is staged where the project is: `chispa test` in that directory is enough.

**It looks twice.** While a hook runs, Git lets others add files, and then it commits those too. So before it says yes, the guard looks again at what is staged. If that is not the same any more, it says so and refuses, and whoever commits again has it ask about what is there now. From this second look until Git reads what is staged there are some milliseconds that no hook can close. What somebody adds then is committed, and `post-commit` says that nobody had confirmed it.

`chispa guard install` writes a `pre-commit` hook and a `post-commit` one for all the worktrees of the repository. Only with a `core.hooksPath` that is not a whole path does each worktree have its own hooks, and then each one needs the command. If `chispa` is not in the `PATH`, the hooks let everything through: a tool that is gone must not block anybody's work.

The hooks that were there go on working, whatever language they are in, and come back when ours leave. In `pre-commit` theirs goes first and the guard last, because theirs can still change what will be committed, as those do that format it. If theirs refuses, the commit ends there and nobody asks the guard. If another version of Chispa wrote the guard, the same command writes it again, and `chispa doctor` says that it is needed.

It refuses, and changes nothing, in three cases. In all of them you add `chispa guard` yourself to what runs before a commit, and there is no trace of whoever goes past it:

- The hooks are in a directory that other repositories share.
- They are files of the project. `git commit -a` would give everybody our hook, and not the one that was there.
- The one that was there goes by its own name, as those of husky and rusty-hook do. Ours would have to give it another one, and then it does nothing and says nothing.

**What Git says to a hook stays there.** It tells its hooks in variables which repository, which files and whose commit they are about. With those, a test that uses Git would work in your repository instead of in its own, and change it. So nothing that Chispa builds or tests gets them, whether the guard asks or you do in a hook of yours, and the answer is the one that you would get in your shell.

**Whoever goes past it leaves a trace.** `git commit --no-verify` skips the first hook and not the second, which looks at what is in the commit. If stock has not confirmed exactly that, it says so there and then, and `chispa explain` lists the commit for 30 days. It does not say who it was or why. If stock had confirmed it, skipping the guard did no harm and nothing is written. Git asks no guard about the commits that it makes by itself, as in a rebase, a cherry-pick, a revert or a merge, so those have no trace either. And it is a trace, not a wall: whoever turns off all the hooks leaves none.

### Where it keeps things

Inside a project there are those hooks, if somebody installs them, and what is built. [`quick`](0000-engine-interface.md#two-kinds-of-engine) builds in `chispa`, a directory in the project's own target directory. Each of the other engines builds in one with its name inside that, in `chispa/engines`. They are apart so that they never wait for your `cargo build`, and so that [none takes for its own what another one has built](0000-engine-interface.md#what-it-is-asked). They are there so that `cargo clean` takes them away. If Git does not ignore that place, or it is on another disk than the cache, they are next to the shadow copies instead. Stock builds where `cargo` does. The shared cache leaves [a few small files](../../crates/chispa-cache/src/lib.rs) next to what Cargo builds. [Where things live](../architecture/README.md#where-things-live) says what is lost if you delete each part.

| | State: verdicts, ledger, diaries, reports | Cache: compiled results, shadow copies, permits |
|---|---|---|
| macOS | `~/Library/Application Support/chispa` | `~/Library/Caches/chispa` |
| Linux | `$XDG_STATE_HOME/chispa`, or `~/.local/state/chispa` | `$XDG_CACHE_HOME/chispa`, or `~/.cache/chispa` |
| With `CHISPA_HOME` | `state` in it | `cache` in it |
| With `CHISPA_CACHE_DIR` | As without it | That directory. Take one with nothing else in it. |

Only you can open what is in them. If other users can write in one of the two, Chispa uses nothing that is there: the command says so and becomes [plain Cargo](#when-it-steps-aside), and the shared cache is off.

What is only for a worktree [under review](#code-that-is-not-yours) is in `review`, a directory in each of the two. What says that it is under review is a file called `chispa-review` in the directory where Git keeps what is about that worktree.

If somebody [records a session](#recording-a-session), `recordings` has what it needs to go on, among the verdicts: hashes that say which worktree and which source each number is. It is never a part of the recording, and goes away 30 days after the last line.

### How much room it takes

| What | At most | To change it, in whole gigabytes |
|---|---|---|
| The shared cache | 30 GB | `CHISPA_CACHE_LIMIT` |
| What we build: the shadow copies, and what `quick` and the other engines build in every project | 50 GB | `CHISPA_BUILDS_LIMIT` |

`CHISPA_CACHE_LIMIT=10` is 10 GB, and so are `10G`, `10GB` and `10GiB`. Anything else, such as `500MB` or `5.5`, is as if nobody had said it, and `chispa doctor` says so.

Neither of them may take more than what is free on the disk. Every 512 MB that the shared cache keeps, and at least once an hour while somebody compiles, somebody looks at it and deletes what was used longest ago. If fewer are free, every compile sends for that unless somebody has done it in the last minute, also when nothing can be kept any more. In the second one every file counts whole, also those that are copies of what is in the cache and take almost nothing. So on a Mac it takes less than it says.

In the shared cache, on a Mac, only what would come back counts. A copy in a worktree shares its room with the cache until one of the two changes, so to delete it here would give nothing back. It stays, and it saves work like the rest. When the worktree goes, or builds that crate again, it counts from the next look on. `du` and Finder count all of it, so they say much more than what you would win. `chispa cache` says both: what would come back, which is what the limit is for, and what they say.

With Time Machine there is one more thing between. macOS [makes a snapshot of the disk about every hour and keeps it for 24](https://support.apple.com/en-us/102154), and what goes from the cache gives its room back only when the last snapshot that has it is gone. So a disk that is almost full can stay so for a day after we have deleted what we could. That is what Apple says of its snapshots, and nobody has tried it with the cache.

What is only for a worktree under review counts in both. What it has compiled is good for nobody else, so all of those worktrees together get no more than half of the shared cache, each of them the same.

Once an hour somebody deletes what nobody needs any more. Whoever confirms behind does it, when there is nothing else to do. Many people only use the cache with Cargo, and for them nobody confirms anything. So there a compile looks at the date of the last time, and starts `chispa _tidy` if that was an hour ago. No build waits for it.

What is about worktrees that are gone goes first. Then it looks at how much we have built. If that is too much, it deletes what was used longest ago: all the copy of a worktree, or all that the engines have built for it. What somebody is using stays, and there is a lock that says so. What goes is built again when somebody needs it. Once a day it also forgets the verdicts that are older than 90 days, and whatever else nobody has added anything to for that long. [The whole list](../architecture/README.md#what-goes-away-by-itself) says when each thing goes, and what stays until you take it away.

**A worktree that still exists is yours, and Chispa never deletes it,** also if it seems that an agent made it and left. Nothing in Git says who made a worktree. That nobody has asked anything there for weeks does not say that nobody wants what is in it. Git calls a worktree *prunable* only when its folder is gone, and that is when we clean up too.

### What Cargo leaves

None of that is the largest thing on the disk of somebody with several worktrees. That is their target directories. Cargo never deletes one, also when its worktree is long gone, and with `CARGO_TARGET_DIR` it is not even inside of that.

The shared cache sees all of them. When something of a workspace is compiled, it writes down in `state/targets` in which directory that was, and for which worktree. It does so once an hour, and all the other compiles only look at the date of a file. On 24 December 2026 we counted the calls to the system of one compile of `chispa-store` on GitHub's Linux: that is one more, of some 15,700. Once an hour it is eight, and a process of its own cleans up, which no build waits for. The packages that a workspace downloads cost none. For those who only ask `chispa test` it is what Cargo says when we ask it where it builds. What somebody built before they had Chispa is not known until they build there again.

`chispa cache` says how much is in the directories where nothing has been compiled for a week, or whose worktree is gone, and `chispa clean` lists them. For that they have to look at every file in there, which can take seconds, so no other command does it.

When somebody built there for the last time is not what we wrote down but what the directory says, because every build that compiles something makes new files there, also without us. If there was nothing to compile, Cargo has read a file at the top of the directory, `.rustc_info.json`, and that counts too if the disk says when it was. Linux usually writes it down once a day, but not with `noatime`. A Mac often does not: on the one where we tried it, a file that had been read once kept that date. So somebody who runs `cargo run` every day, and never has anything to compile, can find their directory on the list after a week. If they delete it, they lose a build and no program. That is why the list only says that nothing has been compiled there.

A worktree is gone when its folder is gone and the disk where that was is there. If somebody has built in the directory more than two hours after the last build that we have seen for the worktrees that are gone, it was for one that we do not know, and then only the week counts.

`chispa clean` begins with the largest, says why each one can go and what stays in it, and deletes nothing. `chispa clean --yes` deletes what the list says at that moment. With `--days 30` nothing has to have been compiled there for 30 days, and with `--days 0` everything goes that nobody is using right now. **Chispa never runs it by itself:** what is in your projects is yours to delete.

| In a target directory | If there still is a worktree | If all of them are gone |
|---|---|---|
| `.fingerprint`, `build`, `deps` and `incremental` in every profile, which Cargo makes again | Goes | Goes |
| The examples of `debug`, which `cargo test` leaves there | Go | Go |
| The programs of `debug` | Stay, because somebody may start one every day without building it | Go, but not those that Cargo has only built for a test |
| The programs of `release` and of the other profiles, also those of examples | Stay. One of them may be what you hand out. | Stay |
| Everything else, such as what `cargo doc`, criterion or you have put there | Stays | Stays |
| The directory itself | Stays | Goes, if nothing else is left in it |

It only knows the directories that are written down. Each has to be yours, and to have the `CACHEDIR.TAG` and the locks that Cargo leaves in one. What is at the top of `debug` goes only if the `.d` next to it is one that Cargo has written, with the name of that program in it. Next to a program that only a test needs, Cargo writes none, so that one stays, and the list names it. Where there is a link on the way to it, it is not listed, and links in it are not followed. On a network disk, Cargo for Linux takes no lock. Nobody can know there whether somebody is building, so what is there is not listed either.

Before it deletes anything in a directory it takes Cargo's own locks there. If somebody has one, all of it stays, and the command says so. Then it looks again, and if somebody has been there since it made the list, all of it stays too. Each folder that goes gets another name in the same directory, `chispa-clean-…`, and the locks are free before any of it is deleted. So a Cargo that starts at that moment waits for some milliseconds, and finds nothing instead of half. It needs no room for that, because whoever wants to delete something may have none.

Less comes back than what `du` or Finder say, as [in the shared cache](#how-much-room-it-takes). What the cache has too stays there, and from then on it counts for its limit. So whoever has deleted something has somebody look at that limit. What only two of these directories share is in no figure, so a bit more than what the command says may come back.

## How it fails

| What happens | What it does | How it is noticed |
|---|---|---|
| The command is killed | Its locks are free. If it had not written in the diary, nobody was told anything. | There is no answer |
| The process behind is killed | The charge is free, and the question is still in the diary. The next command that gets a provisional answer sends for somebody, who sees that a confirmation was left open. Nothing starts by itself, for example after a restart of the Mac. | `chispa status` still says provisional |
| The copy does not have a file that Git ignores, and a test fails there. It is too large, or it says that the files around it are of a repository somewhere else. | Nothing is confirmed, because that failure proves nothing | `wait` names the file, and the command that asks stock where you work |
| A test leaves something in the copy that we cannot delete, as Docker does when it runs as another user | Nothing is confirmed until somebody deletes it, because [a test could pass thanks to that](../architecture/verdicts.md#snapshots) | `wait` names it |
| A test passes where you work and always fails in the copy, as with a socket whose path is too long there | It is confirmed that it fails, because stock says so | The answer names the test, and says that it passed where you work |
| A test always fails where you work, and stock passes it in the copy | Nothing is confirmed, because the copy cannot tell | `wait` names the test, and the command that asks stock where you work |
| Either is killed with no time to clean up | A shell that waits for this ends the Cargo and the tests that were running. | It is not |
| Two commands at once in one worktree | In front, if they ask the same, one run is for both. If not, Cargo's own lock puts one build after the other. Behind, only one is in charge, and only one uses the copy. | One waits |
| A full disk | If the verdict cannot be written, plain Cargo runs. If only the diary cannot, the answer is good and nobody will confirm it. | The command says which |
| `CHISPA_HOME` is on a disk without hard links, such as exFAT | Plain Cargo runs. Your project can be on one of those. | The command says it, with the name of the file that it could not make |
| A hostile build script | It can write in the diary and hold our locks, because it is you. Then `wait` and `guard` wait until somebody presses Ctrl-C. [More](0000-what-a-verdict-is.md#how-it-fails). | Nothing moves |
| A hostile branch, in a worktree under review | The same, and it can write where the others keep their things, or take away the file that says that it is under review. [What it is good for](../architecture/untrusted-code.md#worktrees-under-review). | It is not |
| An old version next to a new one | The old one finds a book or a line that it does not understand, and leaves it alone. Without a book, a ledger or the lists of tests in doubt, it runs plain Cargo. Without a diary there is an answer, and nobody confirms it. Behind, it finishes the confirmation that is running, and ends. The next new command starts a new one. | The old one says so. Behind, it is in `behind.log`. |
| The program is replaced, or is not there for a moment, while it confirms behind | The build of stock Rust starts whatever is in its place now. If that cannot take the place of `rustc`, the build does not start. That says nothing about the engine, so the verdict stays as it was, and it tries again. | `chispa explain` has the reason |
| Somebody takes Chispa away while it works behind | It sees that its directories are gone, stops Cargo and ends. It does not make them again. | It is not |
| Stock cannot run: no network, no memory | The verdict stays as it was. It tries again after one minute, then two, then four. | `chispa explain` has the reason |
| A test hangs behind, where nobody sees it | After half an hour without a word it is stopped. The next try waits for as long as that one took, and then twice as long each time. | `chispa explain` has the reason, and with `chispa wait` you see where it hangs |
| The process behind does not start | The answer is good, and nobody will confirm it | `warning: nobody will confirm this`, and why |
| `chispa clean --yes` is killed | What it was deleting is called `chispa-clean-…`, and Cargo never looks there. `--yes` deletes that too, the next time. | `chispa clean` lists it, also if somebody builds there again |
| Somebody builds where it wants to delete, or two of them delete at once | One directory after another, only one of them is there. What somebody else has stays as it is. | It says which, and ends with 1 |
| A program or a test from such a directory is still running | Cargo has no lock for that. What runs goes on, and does not find what it has not read or started yet. | It fails |

### What is wrong today

Found by reading the code for this document. Each one goes away from this list when it is fixed.

- If your shell has a variable that starts with `DYLD_`, the guard does not see it, because macOS takes those away from its own programs, and the `git` and the `sh` that start a hook are two of them. So it sees another environment, knows nothing about it, and asks stock about the whole workspace before each commit. The answer is right, and slow.
- What is around a source has the programs that a variable names, and [those that builds and tests start most](../../crates/chispa-snapshot/src/tools.rs), such as `cc`, `node` or `python3`. Any other that a test finds in `PATH`, such as `git`, is not there, nor the version that `pyenv global` and its like have chosen. If one of those changes, we repeat the answer of before, also a confirmed one, and the guard goes by it. `chispa test --again` runs the tests.
- Other files outside of the worktree are not there either, such as a library of Homebrew that a test loads or is linked with, except [those that are found by going up](../architecture/verdicts.md#snapshots). On a Mac with a library in `/usr/local/lib`, a hook can even link another one than your shell, because Apple's `git` has the linker look there, and for us both are the same environment. Nor is what a database or a server says, or which day it is: a certificate for the tests can be too old by now. If one of those changes, we repeat the answer of before too, and say from when it is.
- The name of a source is about its files, and not about what Git knows of them. A test that asks which commit this is, or what has changed, can have another answer after a commit. We repeat the one of before.
- The permits for whole confirmations are counted apart from those of compilers. Test programs ask for none, and [that is on purpose](../architecture/sharing.md#why-tests-do-not-ask).
- `quick` builds in `target/chispa`, and a test cannot see that. One that asks where the target directory is, as with `cargo metadata`, hears `target`, and if it then refuses a program that is somewhere else, it fails here and passes with stock Rust. You see a provisional fail with the test's own message, which has `target/chispa` in it, and later that stock Rust contradicts it. From then on stock Rust answers in front in that project, so nothing is wrong there any more, and nothing is faster. We do not try such a test again with `CARGO_TARGET_DIR`, because what is wrong only without that variable would pass.
- `doctor` does not say that with some older versions of Rust the cache [shares less](../architecture/sharing.md#with-older-versions-of-rust).

## What we considered instead

- **Do nothing.** `cargo test`, and remembering to run it again after the fast tool. It is what everybody does.
- **A daemon for each user,** as WP-204 planned. It could watch files, and keep in memory what we read from disk each time. It also needs a socket that only its owner can open, an agreement on versions with each client, a way to start and a way to end, and an answer to D7. And it can be alive and wrong, which a process that ends cannot be for long. It comes back if naming a source from scratch turns out to be a visible part of an answer.
- **A service of `launchd`.** It would start again after a restart. It has to be installed and removed, and it is further from the terminal and its permissions.
- **A tool of the Model Context Protocol.** Any agent that builds can already run a command and read its JSON, and a second way to say the same would have to be kept too. It could be added later on top of the same functions.
- **A program called `cargo`** that takes the place of the real one. Nobody would have to type anything new. But a provisional answer under that name is presented as something else, and editors and scripts would get it without having asked.
- **Writing in the commit** that nobody had confirmed it. Git also runs a `prepare-commit-msg` hook when somebody skips the guard, and what it adds to the message would travel with the commit. But it would put words of ours in the history of a project, and `git notes` would put objects of ours in it.
- **`chispa test --review`,** an option in the place of a command. Whoever forgets it once has published.
- **A question in each new worktree.** Agents open new ones all day. Soon nobody would read it, and an agent would answer anything.
- **Confirm in the same process,** after answering. The terminal would stay busy, and closing it would end the confirmation.
- **`chispa record`,** to turn a recording on and off. It would be on in every terminal until somebody remembers it. A variable goes away with the terminal, and the agents that start there have it too.
- **A recording made from what we write already.** The diary of a worktree forgets what has been confirmed. The journal of the cache has the compiles, but no edits and no answers. Both are full of names.
- **Delete what Cargo has left without being asked,** as we do with what is ours. It would be in somebody's project, and one mistake there is worse than a full disk.
- **`cargo clean` in each worktree,** and nothing of our own. It needs the worktree, which may be gone. It takes no lock, and it deletes the whole directory, also what no build has made.
- **Look for target directories on the whole disk.** It would find those from before Chispa too. It takes minutes, and it looks into folders that are none of our business.
- **Move them to the Trash.** There they take as much room as before.
- **Only the parts that nobody has used,** in a directory where people do build. [mr-boxington](https://github.com/jdx/mr-boxington) and [kache](https://github.com/kunobi-ninja/kache) do that. Whether somebody has used a part is only known where the disk writes down who reads. It could come later, on top of the same list.

## Evidence

- [The tests](../../crates/chispa/tests) run the real command in a real repository: an answer that is confirmed behind, one that is contradicted and told once, a commit that is refused, answers before the question, Ctrl-C, whoever waits and dies, and nothing left running afterwards. They do not kill it at every point, or fill the disk.
- We have started to use it on this repository.
- macOS takes the variables that start with `DYLD_` away from its own programs, and `taskpolicy`, which gives the low priority, is one. They are part of the environment, so they go through it as words. `confirm.rs` has the case, on macOS 27.
- The week that nobody has to have built in a directory is a guess.
- The 50 GB are a guess. On 24 December 2026 a worktree of this repository took 1.1 GB in its copy and 0.8 GB for `quick`. In a larger project, [one user's worktree](https://docspring.com/blog/posts/rust-git-worktrees-kache/) had 8.2 GB, and we would have built that twice.
- How many confirmations run at once is a guess: one for every six cores, and half of the memory for all of them. So is the half hour of silence.
- **What the command adds to a build that has nothing to do** was measured on 25 December 2026 on the Linux of GitHub, with ten small crates that are made up, 25 times in turns. It is an indication, and nobody has measured it on a Mac. If a file has changed that Cargo does not know, `cargo check` takes 13 ms and `chispa check` 29, `cargo build` 15 and `chispa build` 32. `cargo test` takes 124 ms, nearly all for documentation tests, `chispa test` 77, and with `--engine stock` 142. So where Cargo runs, we add 16 to 18 ms. If nothing at all has changed, `check` and `test` say what they know in 4 to 5 ms. `build` always runs Cargo.
- **Answering and confirming take twice the processor of plain Cargo** after an edit there, 2.0 to 2.1 times, measured on the same day and machine. After an edit in a crate that nobody uses, a sixth of that is our own program. Nearly all the rest are compilers, linkers, tests and Cargo, which work once for the answer and once more for the confirmation.
- **What nobody has checked, and could reverse this:** which permissions macOS gives to a process whose parent has ended. If it treats it as a daemon, tests that need yours would fail behind and pass in front, and an engine would be blamed for it. Then only `wait` and `guard` should confirm.

## Migration and exit

There is nothing to move: nobody uses it yet, and a project does not change when somebody starts.

To leave, run `chispa guard remove` in each repository that has the guard, `chispa review end` in each worktree that is under review, take `chispa ahead` out of the hooks of your agent, delete the two directories, and delete the program. It does not matter if something is working behind. `cargo clean` removes what is in a target directory, and the system empties `/tmp`, where the tests had their temporary files. Nobody of ours is there any more to do it sooner, so whoever does not want to wait deletes the folders called `chispa-` and eight digits. [A test](../../crates/chispa/tests/leaving.rs) does what the README says and looks for anything else. A guard that was forgotten lets everything through. A `RUSTC_WRAPPER=chispa` that was forgotten does not: Cargo stops, and says that it cannot find `chispa`.

To go back to an older version, [install it](../versions.md#going-back-to-an-older-version). If it says that a file is from another version, there are two ways out: the newer one, or without what is in the directory of the verdicts. [A test](../../crates/chispa/tests/versions.rs) follows those steps while somebody works behind. It plays the newer version, because there is only one yet.

What a hook does belongs to the version that wrote it. An older one can take away only the hooks that it knows. That is why the guard goes first, and comes back afterwards.

Whoever changes what we write on disk follows three rules, so that no version misreads another:

- A line can have one more field only if the line is still true for whoever does not know it.
- Anything else that is new gets a new word, and older versions stop there. In the book, it gets another `schema`.
- A word that has been in a version that people have is read for ever. The tests have the words as they are on disk.

If a daemon turns out to be needed, the diary is what it would read, and the commands stay as they are.

## Open questions

1. `chispa test` ends with 0 for a provisional pass, [like Cargo](0000-what-a-verdict-is.md#open-questions). Is that what scripts need?
2. `wait` confirms what was asked about this source. If nobody has asked, it says so and ends with 2. Should it ask?
3. A graphical Git client may not have `chispa` in its `PATH`, and then the hook lets everything through in silence. Should it say so?
4. If something of ours fails in the guard, the commit is refused. [D10](../decisions.md) says that when we are unavailable we step aside. Which of the two is right here?
5. A new file that nobody has staged makes what is tested different from what is committed, so the guard asks stock again. Is that too strict for a note that somebody left there?
6. A [recording](#recording-a-session) does not know what plain `cargo` does. Should it, for people who only use the shared cache? Then `chispa` would have to write it in the place of `rustc`, where there is no edit, no question and no answer.
