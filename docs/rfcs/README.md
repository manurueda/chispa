# RFCs

Short design documents for decisions that are expensive or dangerous to undo. [CONTRIBUTING.md](../../CONTRIBUTING.md#what-needs-an-rfc-first) lists what needs one.

1. Copy [`0000-template.md`](0000-template.md) to `0000-your-title.md` and open a pull request.
2. The number is the pull request's number, assigned once it is open.
3. It stays open for at least seven days. The discussion happens on the pull request.
4. When accepted, it is merged here and summarised in [`../decisions.md`](../decisions.md).

A rejected RFC is merged too, with its status changed and the reason written down, so nobody has to repeat the argument.

These are drafts. They describe code that already exists, and nobody has discussed them yet:

| Draft | Work package |
|---|---|
| [What a verdict is](0000-what-a-verdict-is.md) | [WP-201](../../DELEGATION.md#wp-201-rfc-what-a-verdict-is) |
| [The engine interface](0000-engine-interface.md) | [WP-202](../../DELEGATION.md#wp-202-engine-interface-with-stock-cargo-as-the-first-engine) |
| [The command line, without a daemon](0000-command-line.md) | [WP-204](../../DELEGATION.md#wp-204-the-chispa-command) |
| [Our own shared cache](0000-shared-cache.md) | [WP-101](../../DELEGATION.md#wp-101-a-shared-cache), and parts of [WP-103](../../DELEGATION.md#wp-103-observed-inputs-on-macos) and [WP-105](../../DELEGATION.md#wp-105-one-pool-of-threads-for-the-whole-mac) |
| [Is this file still a valid program?](0000-image-checker.md) | [WP-403](../../DELEGATION.md#wp-403-image-checker) |
| [A program that keeps itself up to date](0000-updates.md) | [WP-905](../../DELEGATION.md#wp-905-releases-and-versions) |
