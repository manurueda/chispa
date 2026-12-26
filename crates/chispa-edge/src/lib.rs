//! What an edit can have changed, read in the source of a crate.
//!
//! Change the inside of a private function, and Cargo compiles again every crate that depends on yours. Here we
//! read the files of a crate, without rustc, and give three digests that say what can be skipped. Each one says less
//! than the one before:
//!
//! - **`placed`**: if it is the same, rustc would make the same and say the same, so it does not have to start.
//!   What does not move any code does not change it: the unit tests at the end of a file, a comment at the end of a
//!   line, what the documentation says if there is no code in it. With code, it is also a test.
//! - **`code`**: if it is the same, rustc would make the same, but the numbers of the lines and columns can be others.
//!   Then it is not important where the comments and the tests are, nor how long.
//! - **`interface`**: if it is the same, a crate that depends on this one would be the same machine code with
//!   either version, and links with both, except for the numbers of the lines and columns. So only this crate has to be
//!   compiled.
//!
//! With other numbers, a panic can say line 41 when it is in line 43. So this is for
//! [provisional answers](https://github.com/manurueda/chispa/blob/main/docs/architecture/verdicts.md), with rustc
//! behind to confirm them. Whenever we are not sure the digest changes, which only costs time.
//!
//! Only the compiler runs the macros of a crate, and it does not say in which line one fails. So there `placed` does
//! not count the numbers ([`Compile::has_macros`]), unless somebody can hear of them: there is an example in the
//! documentation, which is a test with the line in its name, or the code asks where it is, as `Location::caller()`
//! does.
//!
//! ```
//! use chispa_edge::{Compile, File, Summary, edge};
//!
//! let digests = |text: &str| {
//!     let summary = Summary::of(text.as_bytes());
//!     edge(&[File { name: "src/lib.rs", summary: &summary }], &Compile::default())
//! };
//! let before = digests("pub fn area(side: u32) -> u32 { side * side }")?;
//!
//! let after = digests("pub fn area(side: u32) -> u32 { side * side } // Of a square.")?;
//! assert_eq!(after, before);
//!
//! let after = digests("// Of a square.\npub fn area(side: u32) -> u32 { side * side }")?;
//! assert_ne!(after.placed, before.placed);
//! assert_eq!(after.code, before.code);
//!
//! let after = digests("pub fn area(side: u32) -> u32 { square(side) } fn square(a: u32) -> u32 { a * a }")?;
//! assert_ne!(after.code, before.code);
//! assert_eq!(after.interface, before.interface);
//! # Ok::<(), chispa_edge::Reason>(())
//! ```
//!
//! # How to use it
//!
//! [`Summary::of`] reads one file and is the slow part. It depends only on what the file holds, so keep it until
//! the file changes or this crate does. [`edge()`] joins the summaries of all the files that rustc read the last time
//! that it compiled the crate with the same flags, and does not need to parse anything. What other rules said is not
//! good for these ones, so keep [`RULES`] too.
//!
//! The digests only know what is in those files. It is up to whoever compares them that:
//!
//! - the compiler, its flags, the crates that this one uses and the environment variables that it reads are the
//!   same;
//! - with the same `interface`, the crates that depend on this one get the *old* `.rmeta`, also inside of the
//!   `.rlib`, and everything that has this crate inside is linked again: programs, dynamic libraries and macros;
//! - [`Compile::has_macros`] and [`Compile::shows_everything`] are set when they have to be;
//! - it is rustc who compiles. Clippy also reads the comments, and rustdoc the documentation. What rustdoc tests is the
//!   same with the same `placed`.
//!
//! # What others do not need
//!
//! The interface is the code without these things. Anything that is not here counts, and so does what we do not
//! understand.
//!
//! - **The body of a function**, if others can only call it. They compile it themselves if it has type or constant
//!   parameters, or is in an `impl` that has them; if it is in a trait; if it is `#[inline]`, `const` or `async`; if
//!   it takes or returns `impl Trait`, or a type that a macro writes, which can be one; or if it has an attribute that
//!   we do not know, which can be a macro. And a body counts if there is something for others in it, such as an `impl`
//!   or `#[no_mangle]`.
//!
//!   A macro of the crate can also write something like that where somebody calls it, and we do not see what it is. All
//!   that a file says counts if it calls one inside of a function. That can mention anything, so of the other files
//!   only the bodies do not count then.
//! - **Private things that nobody mentions.** We start with what is public and follow the names. If something that
//!   counts mentions a name, everything that has it counts too, wherever it can be seen from there. What macros
//!   mention can be anywhere. Some things count without a name:
//!   - an `impl`, unless it is for a type or of a trait of the same module that does not count;
//!   - an import that can be a trait, if some code that counts calls methods, because it can change what they are;
//!   - every `*`, and the private names that can hide something that comes with one;
//!   - how many `impl` blocks there are above one that counts: rustc puts the number in the names of its functions;
//!   - what the linker looks for, such as `#[no_mangle]`, and what a macro receives between two items.
//! - **Lints and documentation**, unless a macro receives them.
//!
//! The interface is the whole code when we cannot tell them apart:
//!
//! - with [`Compile::has_macros`] or [`Compile::shows_everything`], and in tests;
//! - with parts of the language that are not finished, if the compiler takes them ([`Compile::is_stable`]);
//! - if there is a `line!` or a `column!` anywhere but in the bodies that others do not need;
//! - if we do not see what a macro is, because another one writes it. In `when! { macro_rules! m { ... } }` we do see
//!   it, if the rules of `when` say that it can only pass what it receives. We know that `cfg_if!` does. And so we do
//!   in `macro_rules! parts { () => { ... } }`, which always writes the same, also if it is a `mod name;`;
//! - if a file that is included, and that can be code, is one that we cannot read.
//!
//! There are no digests, and [`edge()`] says why, if a module cannot be read, or if it is so long or has so many things
//! one inside another that reading it would take too much memory.
//!
//! # What nobody checks
//!
//! With the same `placed`, what rustc made before is not wrong, but some of it is old:
//!
//! - The documentation in the `.rmeta`, and the hash of the source in what debuggers read. Some debuggers say that the
//!   source has changed, and rustc does not show the lines of this crate in a message about another one.
//! - In a crate with macros, the numbers of the lines. A debugger shows them, and rustc if somebody asks it where a
//!   macro fails or if a message about another crate shows where one is.
//! - What rustc says about code that it does not compile. If it does not accept something in a unit test, or a `cfg`
//!   has a name that nobody knows, whoever compiles the tests hears it and whoever compiles the library does not.
//!
//! These make a program that does not link, so somebody finds out, and has to compile everything again:
//!
//! - In a debug build a crate can use the copy of a generic function that one of its dependencies has. If a body
//!   stops using `Vec<X>::push`, the copy goes away, and with it what another crate was counting on. **It will
//!   happen**: in the small libraries of `tests/judge`, with about one in 200 of the edits that keep the interface.
//!   If a body starts to use it, nothing is wrong: rustc would now leave it out of the other crate, and the old one
//!   has its own.
//! - A crate that is used for the first time, and only in what a macro writes. If it is written in a body we do see
//!   it, and the interface changes.
//! - A `dylib` that depends on this crate has a list of the functions to export, and it would be the old one.
//!
//! These would give a wrong answer. They have to be rare, but we have not counted them:
//!
//! - A macro of another crate that uses something of this one that is not written in the call: an item, or a trait
//!   that whoever calls it has to import. We know about `write!`.
//! - A macro of another crate, called in a body, that writes something for the outside without receiving it: an
//!   `impl`, a `#[no_mangle]`, or a function that runs when the program starts.
//! - A macro that receives the name of another one apart from its `!`, and puts them together: `apply!(make, !, (1))`.
//!   Or the name of `line!` or `column!`: `apply!(line)`.
//! - A macro of another crate that does not always write the same for the same words, because it counts its calls.
//! - A derive of another crate that is called like one of the standard library, if no `use` of the file has its name.
//! - A crate called `cfg_if` that is not the one that many have, if its macro changes the macros that it receives.
//! - A name that is a type with one `cfg` and a trait with another, if the trait comes with a `*`.
//! - Code that uses the number of a line for more than a message, and gets it from `Location::caller()` or from the
//!   `Span` of a macro. We do see `line!` and `column!`, but not inside of the macros of other crates, such as
//!   those that write the result of a test back in its source. Only `placed` is right about those, and not in a crate
//!   with macros.
//! - A macro that reads the comments and the empty lines between the words that it receives, or that takes names from
//!   the documentation.
//!
//! # How we know
//!
//! `tests/judge` changes small libraries, by hand and at random. If a digest does not change, rustc has to agree: it
//! compiles the library and a crate that uses all of it, we compare the machine code, and run the old crate with the
//! new library. If not even `placed` changes, the library has to be the same with its debug information, and the
//! warnings too. `cargo test` tries a few edits, and `CHISPA_EDGE_EDITS=1000` that many for each library.

#![forbid(unsafe_code)]

mod attributes;
mod body;
mod cfg;
mod depth;
mod edge;
mod macros;
mod marks;
mod mentions;
mod names;
mod nodes;
mod outside;
mod paths;
mod piece;
mod places;
mod reader;
mod received;
mod scope;
mod std_names;
mod summary;
mod tokens;
mod traits;
mod tree;
mod uses;

pub use edge::{Compile, Edge, File, edge};
pub use summary::Summary;

/// The name of the rules of this version. What we say of a file or of a crate can only be compared with what the same
/// rules say, so whoever keeps it for later keeps this name with it. When a rule changes, a test says the new one.
pub const RULES: &str = "b781f06aa70fb2b3";

/// Why there is no answer, in words for the person who asks.
pub type Reason = String;
