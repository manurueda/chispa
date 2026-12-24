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
| `chispa guard install` or `remove` | Puts that before every commit of the repository, or takes it away | 0 |
| `chispa ahead` | For a hook that runs after each edit. It has [the answer ready before the question](#answers-before-the-question). | 0 |
| `chispa explain` | Says who answered and why, what was reused, what was compared, and what stock is doing | 0 |
| `chispa engines` | Lists who can answer here, how often each was right, and [what it cost](#what-it-prints) to find that out | 0 |
| `chispa engines try NAME` | Puts an engine through [the rules](0000-engine-interface.md#what-an-engine-has-to-respect) | 1 if it breaks one |
| `chispa engines trust NAME` | Uses it again here, after it was wrong | 0 |
| `chispa reserve -- COMMAND` | Runs something heavy when there is room for it | What that command ends with |
| `chispa doctor` | Looks for problems in the setup, and changes nothing | 1 if there is one |
| `chispa update` | Puts [the newest version](0000-updates.md) in the place of this one, if its author has signed it | 1 if it is not for us to do |
| `chispa cache` | Says what the [shared cache](0000-shared-cache.md) takes, what it was good for, and why some things were compiled again. Also what the shadow copies and `quick` take. | 0 |
| `chispa cache clear` | Empties it. Whoever is compiling goes on. | 0 |
| `chispa review` | Says that [the code in this worktree is not yours](#code-that-is-not-yours), so the others get nothing of what it makes | 0 |
| `chispa review end` | Ends that | 0 |

Any of them ends with 2 if it was typed wrong or something of ours fails, and with 130 if somebody presses Ctrl-C.

`check`, `clippy`, `build` and `test` have four options of ours. They go before `--`, and Cargo never sees them:

- `--engine NAME` chooses who answers first. The variable `CHISPA_ENGINE` does the same, and the option wins.
- `--again` runs it even if this source has an answer, and also what has not changed.
- `--quiet` or `-q` shows the output only if something fails.
- `--json` answers for programs.

Two options of Cargo are refused, `--message-format` and `--target-dir`, because Chispa has to choose them to read and compare the answers.

### Who answers

`check`, `clippy` and `build` go straight to stock. Without tests to run there is little to gain, and the answer is final.

`test` goes to the engine with the best record in this repository. At the beginning nobody has one, and then it is [`quick`](0000-engine-interface.md#two-kinds-of-engine). If every engine has been wrong here and nobody has explained why, it is stock. Whoever chooses an engine with `--engine` gets it, also one that was wrong before: it will be confirmed like any other.

If the same source already has an answer that passes, that is the answer, whoever gave it. Only somebody who chooses an engine, stock included, gets what that one says, unless stock has already confirmed it. One that fails runs again, because whoever sees a failure wants to read it, and what it printed is not kept. The same goes for a `check` or a `clippy` with warnings, and for whoever wants to read what the tests print, with `--nocapture`, `--show-output` or `--list`. And `build` always builds, like `test --no-run`: whoever types that wants the programs, and the answer may come from another worktree.

Stock repeats the command in a copy, and there a whole path would lead back to your files. So if `--manifest-path` or `--config` has one, we write it as a path from your directory.

If two people ask the same thing in one worktree at once, there is one run, and the second reads along. If the first is stopped, the second takes over.

If a file changes while the engine works, it starts again, once. If it changes again, nobody can tell. Cargo changes one itself: when somebody adds a dependency, it chooses a version and writes `Cargo.lock`. It does that before it compiles anything, so we start again there and then, and no test runs twice.

### What tests share

What runs behind can meet what runs in front, or in another worktree. Many tests write in the temporary directory, always under the same names, so each worktree and each copy has one of its own: `/tmp/chispa-` and eight digits, which only you can open. `TMPDIR` says where it is, for the whole `cargo test`. It is shorter than the one of macOS, because the path of a socket cannot have more than 104 bytes. If you have chosen a `TMPDIR` yourself, ours is inside it. The system empties `/tmp`, and we do not.

Nothing separates tests that use a fixed network port, a database or a file somewhere else. If they fail for that, [they run again](0000-what-a-verdict-is.md#when-two-answers-are-not-the-same), and a test that changes its mind is unstable and accuses nobody.

### Answers before the question

An agent lets some seconds pass between its last edit and its question. A hook of the agent, or of an editor, can use them: it runs `chispa ahead` after each edit. That only writes down the time, so it costs nothing to whoever edits.

Whoever asks something in a worktree where that has happened in the last hour leaves a process behind. When the edits stop for a moment, it asks the same question again, in the same directory and with the same variables. When the person asks, the answer is there or on its way, and a failure that was found like this can be read once without running it again. The process ends when somebody asks anything, because they leave another one, and after an hour without edits.

**So with that hook things run by themselves.** After each edit your last question runs again, tests included, and nobody has asked for it. It is not for projects whose tests do something that should not happen often. Nothing is installed for you: without the hook there is no process.

### When a step is finished

An agent that has finished a step wants to know that it is right before it builds on it, and it may have something else to do meanwhile. `chispa wait --timeout 0` says that. Stock starts behind at once, without waiting for a pause, and the news comes with the next command. If it had started already with this source, it goes on. The command ends with 2, like any `wait` that has not seen the end.

### Which Rust is yours

The name of an environment has the version of your Rust, and to ask for it takes three processes. So what `rustc` and `cargo` say is kept in `state/tools`, and they are asked again when they may say something else. That is when a file of the toolchain is another one, or when something changes where rustup looks for who chose it: its variables, its settings, its list of toolchains, and the first `rust-toolchain` or `rust-toolchain.toml` from your directory up.

We know where it looks because we have read rustup, up to [this version](../supported.md#versions-of-rust). With a newer one, with a toolchain that somebody chose by its path, or with a script in the place of `rustc`, they are asked each time. Whoever confirms asks them again too, so if we remember something wrong, it ends there and nothing is confirmed with it.

### With a Rust that we do not know

There is a new one every six weeks, and what we know of each was read in its sources. So every part has [a first and a last version that we know](../supported.md#versions-of-rust). With any other it does without what it knows by heart, and `chispa doctor` says so. Answers take longer, and stock goes on confirming them. Two things still depend on what a newer one does. One are [the lines that it prints](0000-engine-interface.md#the-text-that-nobody-promises). The other are the files outside the worktree where Cargo reads its configuration: if there is a new one, we would not notice that it has changed.

### What it prints

What people read goes to standard error, all of it, as it happens. Standard output has only the verdict: a few lines, or one object with `--json`. That is [the message](0000-what-a-verdict-is.md#what-programs-read) with up to four more fields: `output`, the file with what stock printed when it confirmed, `reports`, the ones for the authors of an engine that was wrong, `under_review`, which is only there when it is true, and `mistakes`, what [the shared cache was wrong about](#if-the-cache-was-wrong).

`explain`, `engines`, `doctor` and `cache` have objects of their own, all with `schema`. In the one of `engines`, `cost` is what asking stock about the answers of each one took in this repository, in the last 30 `days`. It has `cpu_seconds`, how many answers are `settled`, how many of those were `wrong`, and how many times stock was stopped or failed before the end, as `unfinished`. The tests that both sides had to run again count too, and looking for a smaller command does not. In the one of `cache`, `checks` says how many results were compiled again to compare them, as `right`, `wrong` and `never the same`. In the one of `explain`, `unconfirmed_commits` are the ones that [went past the guard](#the-guard). `guard` prints one message for each verdict that stops the commit, and none if it lets it through or if the reason is another one.

If whoever reads leaves before the end, as `head` does, the work goes on and ends as it would. News that nobody can have read is told again the next time.

### If the cache was wrong

Whoever confirms behind [compiles again](../architecture/correctness.md#shadow-checks) one in a hundred of the results that it takes from the shared cache, to compare them. With `CHISPA_CHECKS=100` that is all of them, and with `CHISPA_CHECKS=0` none.

If one is not right, everybody has to know, whatever they are doing. So the next command in each worktree begins with `THE CACHE WAS WRONG`, the name of the package and a file that says what happened. It says it once. From then on nothing that was answered before counts, so even a question that stock had confirmed is asked again.

`chispa doctor` goes on saying it, because that package is compiled in every worktree now. What both compiles made is in `wrong`, a directory in the cache with a folder for each package. Whoever deletes that folder has the package shared again. `chispa cache clear` leaves it there.

### When it steps aside

If Chispa cannot work somewhere, the command says why and becomes plain Cargo, with the same arguments. The process is replaced, so nothing of what Cargo prints or ends with is different. It happens outside a Git repository, when the source or the command needs files that are not in the worktree, and when our own directories cannot be used. With `--json` there is first an object that says `unanswered` and why, and what Cargo prints goes to standard error.

### Code that is not yours

`chispa review` puts a worktree under review. It is for the branch of somebody whom you do not know, and it goes before the first build. It runs no Cargo and nothing of what is in the worktree, so it is safe to type in one that you have just checked out.

From then on that worktree has a home of its own, `review/<32 digits>` in each of the two [directories](#where-it-keeps-things). There is everything that we keep: the compiled results, the verdicts, the ledger, the tests that change their mind, the diary and the shadow copy. The ledger and the tests that change their mind are there because they are about the whole repository. If they were common, a branch could have an engine thrown out in all your worktrees, make it earn a trust that it does not deserve, or have a test that fails not counted.

It takes from the others only [what they have compiled](0000-shared-cache.md#worktrees-under-review), and shares with them the turns of the machine. What was already compiled there is with the others, and the command says how to take it away. It also says that the code still runs as you.

How somebody notices that a worktree is under review:

- `chispa status` has a line that says it. With `--json`, every message has `under_review`. An answer in words has no extra line, because whoever asks has nothing to do about it.
- `chispa cache` says it too, and there it is only about the cache of that worktree, like `chispa cache clear`. In any other one, the sizes include those under review, and `chispa cache clear` empties them all.

`chispa review end` ends it. What was found out there stays there, and nothing is brought to the others. But what is in the target directory is used for the next builds, and the others get those, so the command says that `cargo clean` takes it away.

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

If the engine was wrong, whoever has found it out starts one more process, `chispa _reduce`, and hands the lock of the copy over to it. That one looks for [a smaller command](../architecture/verdicts.md#a-smaller-command-that-shows-the-same) for the report. The copy still has that source, so you can go on editing.

| Lock of a worktree | Who has it |
|---|---|
| `pen` | Whoever writes in the diary |
| `confirming-…`, one for each environment | Whoever is in charge |
| `copy` | Whoever uses the shadow copy |
| `copy-wanted` | Everybody who waits for it, at the same time. Whoever only looks for a smaller command leaves then. |
| `in-front` | Everybody who waits in front of the screen, at the same time |

The system frees a lock when the process that has it ends, however it ends. That is what makes this work without anybody who watches.

### The guard

`chispa guard` looks at what is staged, which may not be what is in the files. It lets a commit through by [the rules for commits](0000-what-a-verdict-is.md#what-a-commit-may-rely-on). If nobody has confirmed that yet, it asks stock there and then, and says that it does. It refuses only if something fails or if stock cannot answer, and then it names the files that are not as they were staged.

`chispa guard install` writes a `pre-commit` hook and a `post-commit` one for all the worktrees of the repository. Those that were there run after ours, and come back when ours leave. It refuses if the hooks are in a directory that other repositories share. If `chispa` is not in the `PATH`, the hooks let everything through: a tool that is gone must not block anybody's work.

**Whoever goes past it leaves a trace.** `git commit --no-verify` skips the first hook and not the second, which looks at what is in the commit. If stock has not confirmed exactly that, it says so there and then, and `chispa explain` lists the commit for 30 days. It does not say who it was or why. If stock had confirmed it, skipping the guard did no harm and nothing is written. Git asks no guard about the commits that it makes by itself, as in a rebase, a cherry-pick, a revert or a merge, so those have no trace either. And it is a trace, not a wall: whoever turns off all the hooks leaves none.

### Where it keeps things

Inside a project there are those hooks, if somebody installs them, and what is built. [`quick`](0000-engine-interface.md#two-kinds-of-engine) builds in `chispa`, a directory in the project's own target directory. Each of the other engines builds in one with its name inside that, in `chispa/engines`. They are apart so that they never wait for your `cargo build`, and so that [none takes for its own what another one has built](0000-engine-interface.md#what-it-is-asked). They are there so that `cargo clean` takes them away. If Git does not ignore that place, or it is on another disk than the cache, they are next to the shadow copies instead. Stock builds where `cargo` does. The shared cache leaves [a few small files](../../crates/chispa-cache/src/lib.rs) next to what Cargo builds. [Where things live](../architecture/README.md#where-things-live) says what is lost if you delete each part.

| | State: verdicts, ledger, diaries, reports | Cache: compiled results, shadow copies, permits |
|---|---|---|
| macOS | `~/Library/Application Support/chispa` | `~/Library/Caches/chispa` |
| Linux | `$XDG_STATE_HOME/chispa`, or `~/.local/state/chispa` | `$XDG_CACHE_HOME/chispa`, or `~/.cache/chispa` |
| With `CHISPA_HOME` | `state` in it | `cache` in it |
| With `CHISPA_CACHE_DIR` | As without it | That directory |

Only you can open what is in them. If other users can write in one of the two, Chispa uses nothing that is there: the command says so and becomes [plain Cargo](#when-it-steps-aside), and the shared cache is off.

What is only for a worktree [under review](#code-that-is-not-yours) is in `review`, a directory in each of the two. What says that it is under review is a file called `chispa-review` in the directory where Git keeps what is about that worktree.

### How much room it takes

| What | At most | To change it, in gigabytes |
|---|---|---|
| The shared cache | 30 GB | `CHISPA_CACHE_LIMIT` |
| What we build: the shadow copies, and what `quick` and the other engines build in every project | 50 GB | `CHISPA_BUILDS_LIMIT` |

Neither of them may take more than what is free on the disk. Every 512 MB that the shared cache keeps, and at least once an hour while somebody compiles, somebody looks at it and deletes what was used longest ago. If fewer are free, every compile sends for that unless somebody has done it in the last minute, also when nothing can be kept any more. In the second one every file counts whole, also those that are copies of what is in the cache and take almost nothing. So on a Mac it takes less than it says.

In the shared cache, on a Mac, only what would come back counts. A copy in a worktree shares its room with the cache until one of the two changes, so to delete it here would give nothing back. It stays, and it saves work like the rest. When the worktree goes, or builds that crate again, it counts from the next look on.

What is only for a worktree under review counts in both. What it has compiled is good for nobody else, so all of those worktrees together get no more than half of the shared cache, each of them the same.

Once an hour, whoever confirms behind deletes what is about worktrees that are gone. Then it looks at how much we have built. If that is too much, it deletes what was used longest ago: all the copy of a worktree, or all that the engines have built for it. What somebody is using stays, and there is a lock that says so. What goes is built again when somebody needs it. Once a day it also forgets the verdicts that are older than 90 days.

**A worktree that still exists is yours, and Chispa never deletes it,** also if it seems that an agent made it and left. Nothing in Git says who made a worktree. That nobody has asked anything there for weeks does not say that nobody wants what is in it. Git calls a worktree *prunable* only when its folder is gone, and that is when we clean up too.

## How it fails

| What happens | What it does | How it is noticed |
|---|---|---|
| The command is killed | Its locks are free. If it had not written in the diary, nobody was told anything. | There is no answer |
| The process behind is killed | The charge is free, and the question is still in the diary. The next command that gets a provisional answer sends for somebody, who sees that a confirmation was left open. Nothing starts by itself, for example after a restart of the Mac. | `chispa status` still says provisional |
| A file that Git ignores is too large for the copy, and a test fails there | Nothing is confirmed, because that failure proves nothing | `wait` names the file, and the command that asks stock where you work |
| A test passes where you work and always fails in the copy, as with a socket whose path is too long there | It is confirmed that it fails, because stock says so | The answer names the test, and says that it passed where you work |
| A test always fails where you work, and stock passes it in the copy | Nothing is confirmed, because the copy cannot tell | `wait` names the test, and the command that asks stock where you work |
| Either is killed with no time to clean up | Nobody stops the Cargo that it had started. It goes on until it ends, and nobody reads it. | It is not |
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
| Whoever looks for a smaller command has to leave, is killed or does not start | The report has what it had found when it left. In the other two cases it stays as it was. Nobody tries again. | The report says that there was no time, or that nobody has looked |

### What is wrong today

Found by reading the code for this document. Each one goes away from this list when it is fixed.

- If your shell has a variable that starts with `DYLD_`, the guard does not see it, because macOS takes those away from its own programs, and the `git` and the `sh` that start a hook are two of them. So it sees another environment, knows nothing about it, and asks stock about the whole workspace before each commit. The answer is right, and slow.
- The name of a source is about its files, and not about what Git knows of them. A test that asks which commit this is, or what has changed, can have another answer after a commit. We repeat the one of before.
- The permits for whole confirmations are counted apart from those of compilers. Test programs ask for none, and [that is on purpose](../architecture/sharing.md#why-tests-do-not-ask).
- `doctor` does not say that with some older versions of Rust the cache [shares less](../architecture/sharing.md#with-older-versions-of-rust).

## What we considered instead

- **Do nothing.** `cargo test`, and remembering to run it again after the fast tool. It is what everybody does.
- **A daemon for each user,** as WP-204 planned. It could watch files, and keep in memory what we read from disk each time. It also needs a socket that only its owner can open, an agreement on versions with each client, a way to start and a way to end, and an answer to D7. And it can be alive and wrong, which a process that ends cannot be for long. It comes back if naming a source from scratch turns out to be a visible part of an answer.
- **A service of `launchd`.** It would start again after a restart. It has to be installed and removed, and it is further from the terminal and its permissions.
- **A tool of the Model Context Protocol,** task 210.4. Any agent can already run a command and read its JSON. It could be added later on top of the same functions.
- **A program called `cargo`** that takes the place of the real one. Nobody would have to type anything new. But a provisional answer under that name is presented as something else, and editors and scripts would get it without having asked.
- **Writing in the commit** that nobody had confirmed it. Git also runs a `prepare-commit-msg` hook when somebody skips the guard, and what it adds to the message would travel with the commit. But it would put words of ours in the history of a project, and `git notes` would put objects of ours in it.
- **`chispa test --review`,** an option in the place of a command. Whoever forgets it once has published.
- **A question in each new worktree.** Agents open new ones all day. Soon nobody would read it, and an agent would answer anything.
- **Confirm in the same process,** after answering. The terminal would stay busy, and closing it would end the confirmation.

## Evidence

- [The tests](../../crates/chispa/tests) run the real command in a real repository: an answer that is confirmed behind, one that is contradicted and told once, a commit that is refused, answers before the question, Ctrl-C, whoever waits and dies, and nothing left running afterwards. They do not kill it at every point, or fill the disk.
- We have started to use it on this repository.
- macOS takes the variables that start with `DYLD_` away from its own programs, and `taskpolicy`, which gives the low priority, is one. They are part of the environment, so they go through it as words. `confirm.rs` has the case, on macOS 27.
- The 50 GB are a guess. On 24 December 2026 a worktree of this repository took 1.1 GB in its copy and 0.8 GB for `quick`. In a larger project, [one user's worktree](https://docspring.com/blog/posts/rust-git-worktrees-kache/) had 8.2 GB, and we would have built that twice.
- How many confirmations run at once is a guess: one for every six cores, and half of the memory for all of them. So are the half hour of silence, and the ten minutes to look for a smaller command.
- Nobody has measured what the command adds to a build that has nothing to do. It is task 204.11.
- **What nobody has checked, and could reverse this:** which permissions macOS gives to a process whose parent has ended. If it treats it as a daemon, tests that need yours would fail behind and pass in front, and an engine would be blamed for it. Then only `wait` and `guard` should confirm.

## Migration and exit

There is nothing to move: nobody uses it yet, and a project does not change when somebody starts.

To leave, run `chispa guard remove` in each repository that has the guard, `chispa review end` in each worktree that is under review, take `chispa ahead` out of the hooks of your agent, delete the two directories, and delete the program. It does not matter if something is working behind. `cargo clean` removes what is in a target directory, and the system empties `/tmp`, where the tests had their temporary files. [A test](../../crates/chispa/tests/leaving.rs) does what the README says and looks for anything else. A guard that was forgotten lets everything through. A `RUSTC_WRAPPER=chispa` that was forgotten does not: Cargo stops, and says that it cannot find `chispa`.

To go back to an older version, [install it](../../README.md#going-back-to-an-older-version). If it says that a file is from another version, there are two ways out: the newer one, or without what is in the directory of the verdicts. [A test](../../crates/chispa/tests/versions.rs) follows those steps while somebody works behind. It plays the newer version, because there is only one yet.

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
