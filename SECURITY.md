# Security

Chispa is at the design stage and has no released software. The design still matters for security, because Chispa will run code from branches that nobody has reviewed, recommend a cache that hands compiled code from one worktree to another, and tell people when something is safe to commit.

## Reporting a problem

Report privately through GitHub: **[Report a vulnerability](https://github.com/manurueda/chispa/security/advisories/new)**. Please do not open a public issue for something exploitable.

Say what an attacker needs, what they get, and how to reproduce it. You will get an answer when a maintainer reads it; at this stage nobody can promise a response time. We will credit you unless you ask us not to.

## What counts

Reports about the design count as much as reports about code. In particular:

- a way for one worktree, project or user to make another one run or link something it did not compile;
- a way to make Chispa say *confirmed* about something that stock rustc did not confirm;
- a way to make the cache we recommend reuse a result that does not match its inputs;
- a build script or procedural macro reaching something the design says it cannot reach;
- another user of the same Mac reading from, or talking to, somebody else's daemon;
- a secret (an environment variable, a path, a token) ending up in a stored verdict, a log or a report.

## What the design does and does not promise

The threat model is in [`docs/architecture/untrusted-code.md`](docs/architecture/untrusted-code.md). The short version: a dependency's build script already runs as you, with or without Chispa. The design aims never to make that worse, and to contain it where macOS allows. It does not claim to protect you from code you have already chosen to run with your own user.
