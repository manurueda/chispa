# Decisions

What has been decided, why, and what would make us change it. Newest at the end. An accepted [RFC](rfcs/README.md) becomes a row here.

All of these were taken on 23 December 2026 while designing the project, before any code or measurement. They are easy to change now, so if you disagree with one, [say it now](https://github.com/manurueda/chispa/issues/new?template=design-challenge.yml).

| | Decision | Why | We would change it if |
|---|---|---|---|
| D1 | **Stock rustc confirms every fast answer** | It is the only definition of Rust that everybody accepts | A fast engine agrees with it for months on the code of many people |
| D2 | **We do not write a compiler, a back end or a front end** | Others are doing it with more people and money. The scarce thing is knowing when they are right. | The ones that exist disappear, or none works on a Mac |
| D3 | **We do not write a cache** | kache and others already do most of what we designed | They stop, or do not want the improvements we need |
| D4 | **The referee comes first** | It is useful even if nothing else is built, and everything else needs it | |
| D5 | **Engines are separate programs behind one interface** | They change every day, they crash, and any of them can disappear | |
| D6 | **A verdict belongs to one exact snapshot** | People do not stop typing | |
| D7 | **The command you type launches the tests, not the daemon** | macOS gives permissions to a program and its children, and a daemon may not have yours | Somebody shows that a daemon inherits them safely |
| D8 | **One user, no root, no system extension** | A tool for building code should not be able to do more than the person who uses it | |
| D9 | **What we cannot observe is not shared** | Every cache that guessed has been wrong at least once | |
| D10 | **If data is damaged or unsure, do the work again. If we are unavailable, step aside.** | Two different failures need opposite answers | |
| D11 | **A patched program is always a new file** | macOS remembers signatures by file | |
| D12 | **No GPU, no Neural Engine** | The arithmetic [does not work](architecture/accelerators.md) | [One of these](architecture/accelerators.md#what-would-change-our-mind) happens |
| D13 | **Improvements to other projects are made in those projects** | They help more people there, and somebody maintains them | A project is not interested and the improvement matters |
| D14 | **Every phase has a gate and a reason to stop, written before** | Otherwise nobody ever stops | |
| D15 | **Every figure has a label** | Most of the first draft's figures were right and measured something else | |
| D16 | **English, and the same licences as Rust** | The people we want to work with | |
| D17 | **The introduction is a web page, not a PDF** | It can be read on a phone, linked slide by slide and corrected by anybody | |
| D18 | **Reuse from Blaze: the program first, then ideas, and only small pieces of code** | Its licence allows everything, but a copy has to be maintained | Its authors publish some of these pieces as libraries |
| D19 | **Nix is optional for contributors, and never part of the product** | It fixes the tools around Rust, not the wait, and on a Mac it changes the linker and the SDK. [The analysis](nix.md). | [One of these](nix.md#what-would-change-our-mind) happens |
| D20 | **The first engines we try keep rustc's front end: Ohm, then Forge or Cranelift** | They check names, types and borrows with rustc's own code, so there are fewer places to be wrong. Fewer is not none: [both have given wrong results](architecture/verdicts.md#which-one-first), so they are confirmed like any other. A new compiler such as Blaze can be faster and has more to prove. | In WP-011 a new compiler agrees with rustc as often as they do on public projects |
