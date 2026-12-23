# Governance

Chispa starts small. Today it has one maintainer, [@manurueda](https://github.com/manurueda). This page says how decisions are made now and how that changes as people join.

## Roles

| Role | Can do | How you get there |
|---|---|---|
| **Contributor** | Open issues, claim packages, send pull requests, review anything | Show up |
| **Area lead** | Merge in their area, shape its packages, call for an RFC | Two or more merged packages in the area, and a maintainer's invitation |
| **Maintainer** | Merge anywhere, accept RFCs, change this file, cut releases | Sustained work across areas, agreed by the existing maintainers |

The areas are those of the plan: foundations, benchmarks, cache, verdicts, correctness, security, back end, image, front end, hardware and documentation. An area with no lead belongs to the maintainers.

People who have not been active for six months are moved to an emeritus list with thanks, and can come back by asking.

## How decisions are made

- **Everyday changes:** one approval from the area lead or a maintainer.
- **Changes that need an RFC** ([list](CONTRIBUTING.md#what-needs-an-rfc-first)): at least seven days open, two approvals once there are two maintainers, and no unanswered objection. An objection has to come with a reason that could be tested.
- **Disagreements:** settled by a measurement when one is possible. When it is not, the area lead decides and writes down why. Anybody can ask the maintainers to look again, once, with something new.
- **Stopping something:** every phase has [exit gates and stop conditions](docs/roadmap.md) written before it starts. Meeting a stop condition ends the phase by default; continuing needs an RFC. This is deliberate. The most likely way for this project to waste people's time is to keep building something that stopped making sense.

Accepted decisions are recorded in [`docs/decisions.md`](docs/decisions.md), with what would make us revisit them.

## Upstream first

Rust, Cargo, Cranelift, TPDE, Wild, kache and the fast compilers have their own people and their own plans. When a change would help their users too, we propose it there first, in their way and at their pace, and keep a local version only while it is under review. If upstream ships something that does the job of one of our components, we delete ours and say thank you.

## Independence

Chispa is an independent community project. It is not affiliated with, or endorsed by, the Rust Foundation, the Rust Project or Apple. Rust and Cargo are trademarks of the Rust Foundation; Apple, Mac and macOS are trademarks of Apple Inc.

## Changing this page

By pull request, open for at least seven days, approved by all active maintainers.
