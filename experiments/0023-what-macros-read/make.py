#!/usr/bin/env python3
"""make.py FOLDER [SUBJECTS]: writes the workspace of this experiment in a new folder, and who is in it as JSON.

There is a crate for each macro (`macro-serde`), which uses it as its documentation shows, and one for each package with a
build script (`script-libc`), which only depends on it. So what somebody sees while such a crate is compiled is because of
that macro. The versions are those of `crates.json`, which `choose.py` made, and of `Cargo.lock`.
"""
import hashlib
import json
import shutil
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
CHOICE = json.loads((HERE / 'crates.json').read_text())
CRATES = {it['name']: it for it in CHOICE['crates']}

# How many packages with a build script, among those that people download most.
SCRIPTS = 40
# Those are not for this machine, or need more than Xcode.
LEFT_OUT = ('windows', 'winapi', 'openssl-sys', 'pyo3', 'jni')
# One more, because it compiles a large file of C. `sqlx` does not take the newest one, and there can only be one.
BESIDES = {'libsqlite3-sys': ['bundled']}
CRATES['libsqlite3-sys']['version'] = '0.40.0'

SQL = 'SELECT title FROM posts WHERE id = $1'
HASH = hashlib.sha256(SQL.encode()).hexdigest()

macros = []


def macro(name, how, code, more=None, files=None, features=(), **options):
    """A crate that uses a macro. `more` are other packages that it needs, with their features."""
    needs = {}
    if name in CRATES:
        needs[name] = {'features': list(features), **options}
    for other, its_features in (more or {}).items():
        needs[other] = {'features': its_features}
    macros.append({'name': name, 'how': how, 'needs': needs, 'files': {'src/lib.rs': code, **(files or {})}})


# The two that say whether the spy can be believed.
macro('control-nothing', 'a macro of ours that does nothing', 'control::nothing!();')
macro('control-everything', 'a macro of ours that does one thing of each kind', 'control::everything!();',
      files={'words.txt': 'some words\n', 'words/one.txt': 'one\n'})
# rustc does this one itself, and says so. It needs some other crate, because without any nobody looks into the compiler.
macro('include_str', '`include_str!`, which rustc does itself',
      'pub const TEXT: &str = include_str!("words.txt");\ncontrol::nothing!();', files={'src/words.txt': 'some words\n'})

macro('serde', '`Serialize` and `Deserialize`', '''
#[derive(serde::Serialize, serde::Deserialize, Debug)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}
''', features=['derive'])
macro('serde_repr', '`Serialize_repr` and `Deserialize_repr`', '''
#[derive(serde_repr::Serialize_repr, serde_repr::Deserialize_repr, PartialEq, Debug)]
#[repr(u8)]
pub enum SmallPrime {
    Two = 2,
    Three = 3,
}
''', more={'serde': ['derive']})
macro('serde_with', '`serde_as` and `skip_serializing_none`', '''
#[serde_with::skip_serializing_none]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Data {
    pub a: Option<String>,
}

#[serde_with::serde_as]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Foo {
    #[serde_as(as = "serde_with::DisplayFromStr")]
    pub bar: u8,
}
''', features=['macros'], more={'serde': ['derive']})
macro('schemars', '`JsonSchema`', '''
#[derive(schemars::JsonSchema)]
pub struct MyStruct {
    pub my_int: i32,
    pub my_text: Option<String>,
}
''')
macro('clap', '`Parser`, with the version and the description of the package', '''
/// Simple program to greet a person
#[derive(clap::Parser, Debug)]
#[command(version, about, long_about = None)]
pub struct Args {
    /// Name of the person to greet
    #[arg(short, long)]
    pub name: String,
    /// Number of times to greet
    #[arg(short, long, default_value_t = 1)]
    pub count: u8,
}
''', features=['derive'])
macro('thiserror', '`Error`', '''
#[derive(thiserror::Error, Debug)]
pub enum DataStoreError {
    #[error("data store disconnected")]
    Disconnect(#[from] std::io::Error),
    #[error("the data for key `{0}` is not available")]
    Redaction(String),
}
''')
macro('derive_more', '`Add`, `Display` and `From`', '''
#[derive(PartialEq, derive_more::From, derive_more::Add, derive_more::Display)]
pub struct MyInt(pub i32);
''', features=['full'])
macro('strum', '`Display`, `EnumString` and `EnumIter`', '''
#[derive(Debug, PartialEq, strum::Display, strum::EnumString, strum::EnumIter)]
pub enum Color {
    #[strum(serialize = "redred")]
    Red,
    Green,
}
''', features=['derive'])
macro('num_enum', '`IntoPrimitive` and `TryFromPrimitive`', '''
#[derive(num_enum::IntoPrimitive, num_enum::TryFromPrimitive, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Number {
    Zero,
    One,
}
''')
macro('borsh', '`BorshSerialize` and `BorshDeserialize`', '''
#[derive(borsh::BorshSerialize, borsh::BorshDeserialize, PartialEq, Debug)]
pub struct A {
    pub x: u64,
    pub y: String,
}
''', features=['derive'])
macro('prost', '`Message`', '''
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Person {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(int32, tag = "2")]
    pub age: i32,
}
''')
macro('diesel', '`table!`, `Queryable` and `Selectable`', '''
diesel::table! {
    posts (id) {
        id -> Integer,
        title -> Text,
        published -> Bool,
    }
}

#[derive(diesel::Queryable, diesel::Selectable)]
#[diesel(table_name = posts)]
pub struct Post {
    pub id: i32,
    pub title: String,
    pub published: bool,
}
''')
macro('diesel_migrations', '`embed_migrations!`, for the folder `migrations`', '''
use diesel_migrations::{EmbeddedMigrations, embed_migrations};

pub const MIGRATIONS: EmbeddedMigrations = embed_migrations!();
''', files={'migrations/2026-01-01-000000_create_posts/up.sql': 'CREATE TABLE posts (id INTEGER PRIMARY KEY, title TEXT);\n',
            'migrations/2026-01-01-000000_create_posts/down.sql': 'DROP TABLE posts;\n'})
macro('refinery', '`embed_migrations!`, for the folder `migrations`', 'refinery::embed_migrations!("migrations");',
      files={'migrations/V1__create_posts.sql': 'CREATE TABLE posts (id INTEGER PRIMARY KEY, title TEXT);\n'})
macro('sqlx', '`query!` without a database, with its folder `.sqlx`', f'''
pub async fn title(pool: &sqlx::PgPool, id: i32) -> sqlx::Result<String> {{
    let row = sqlx::query!("{SQL}", id).fetch_one(pool).await?;
    Ok(row.title)
}}
''', features=['macros', 'postgres', 'runtime-tokio'], files={f'.sqlx/query-{HASH}.json': json.dumps({
    'db_name': 'PostgreSQL', 'query': SQL, 'describe': {
        'columns': [{'ordinal': 0, 'name': 'title', 'type_info': 'Text'}], 'parameters': {'Left': ['Int4']},
        'nullable': [False]}, 'hash': HASH}, indent=2) + '\n'}, **{'default-features': False})
macro('tokio', '`main` and `select!`', '''
#[tokio::main]
pub async fn run() {
    tokio::select! {
        one = async { 1 } => println!("{one}"),
        two = async { 2 } => println!("{two}"),
    }
}
''', features=['macros', 'rt-multi-thread'])
macro('tracing', '`instrument`', '''
#[tracing::instrument]
pub fn shave(yak: usize) -> usize {
    tracing::info!(excitement = "yay!", "hello! I'm gonna shave a yak");
    yak
}
''')
macro('async-trait', '`async_trait`', '''
#[async_trait::async_trait]
pub trait Advertisement {
    async fn run(&self);
}

pub struct Modal;

#[async_trait::async_trait]
impl Advertisement for Modal {
    async fn run(&self) {}
}
''')
macro('futures', '`join!` and `select!`', '''
use futures::FutureExt;

pub async fn both() -> (i32, i32) {
    let (one, two) = futures::join!(async { 1 }, async { 2 });
    let first = futures::select! {
        it = Box::pin(async { 3 }).fuse() => it,
    };
    (one + first, two)
}
''')
macro('pin-project', '`pin_project`', '''
#[pin_project::pin_project]
pub struct Struct<T, U> {
    #[pin]
    pub pinned: T,
    pub unpinned: U,
}
''')
macro('wasm-bindgen', '`wasm_bindgen`, compiled for this machine', '''
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    fn alert(text: &str);
}

#[wasm_bindgen]
pub fn greet(name: &str) {
    alert(name);
}
''')
macro('wit-bindgen', '`generate!`, for the folder `wit`', '''
wit_bindgen::generate!({
    world: "host",
    path: "wit",
});
''', files={'wit/host.wit': 'package example:host;\n\nworld host {\n  import print: func(msg: string);\n\n  export run: func();\n}\n'})
macro('askama', '`Template`, for a file of the folder `templates`', '''
#[derive(askama::Template)]
#[template(path = "hello.html")]
pub struct HelloTemplate<'a> {
    pub name: &'a str,
}
''', files={'templates/hello.html': 'Hello, {{ name }}!\n'})
macro('maud', '`html!`', '''
pub fn page(name: &str) -> maud::Markup {
    maud::html! {
        h1 { "Hello, " (name) "!" }
    }
}
''')
macro('rust-embed', '`Embed` for a folder, with `debug-embed`, which does what a release does', '''
#[derive(rust_embed::Embed)]
#[folder = "examples/public/"]
pub struct Asset;
''', features=['debug-embed'], files={'examples/public/index.html': '<h1>Hello</h1>\n', 'examples/public/js/main.js': 'void 0;\n'})
macro('include_dir', '`include_dir!`', '''
pub static PROJECT_DIR: include_dir::Dir<'_> = include_dir::include_dir!("$CARGO_MANIFEST_DIR/assets");
''', files={'assets/one.txt': 'one\n', 'assets/more/two.txt': 'two\n'})
macro('rust-i18n', '`i18n!`, for the folder `locales`', '''
rust_i18n::i18n!("locales");

pub fn hello() -> String {
    rust_i18n::t!("hello").to_string()
}
''', files={'locales/en.yml': '_version: 1\nhello: Hello world\n', 'locales/es.yml': '_version: 1\nhello: Hola mundo\n'})
macro('fluent-templates', '`static_loader!`, for the folder `locales`', '''
fluent_templates::static_loader! {
    pub static LOCALES = {
        locales: "./locales",
        fallback_language: "en-US",
    };
}
''', files={'locales/en-US/main.ftl': 'hello-world = Hello World!\n', 'locales/es/main.ftl': 'hello-world = Hola mundo\n'})
# This file is in the root of the workspace, see `main`.
macro('dotenvy_macro', '`dotenv!`, for a variable of the file `.env`', 'pub const GREETING: &str = dotenvy_macro::dotenv!("GREETING");')
macro('git-version', '`git_version!`', 'pub const VERSION: &str = git_version::git_version!();')
macro('pest_derive', '`Parser`, for a file with a grammar', '''
#[derive(pest_derive::Parser)]
#[grammar = "csv.pest"]
pub struct CSVParser;
''', more={'pest': []}, files={'src/csv.pest': 'field = { (ASCII_DIGIT | "." | "-")+ }\nrecord = { field ~ ("," ~ field)* }\n'
                               'file = { SOI ~ (record ~ ("\\r\\n" | "\\n"))* ~ EOI }\n'})
macro('graphql_client', '`GraphQLQuery`, for a schema and a query', '''
#[derive(graphql_client::GraphQLQuery)]
#[graphql(schema_path = "schema.graphql", query_path = "query.graphql", response_derives = "Debug")]
pub struct Hello;
''', more={'serde': ['derive']}, files={'schema.graphql': 'schema {\n  query: Query\n}\n\ntype Query {\n  hello: String!\n}\n',
                                        'query.graphql': 'query Hello {\n  hello\n}\n'})
macro('phf', '`phf_map!`', '''
pub static KEYWORDS: phf::Map<&'static str, u32> = phf::phf_map! {
    "loop" => 1,
    "continue" => 2,
};
''', features=['macros'])
macro('time', '`date!` and `format_description!`', '''
use time::format_description::BorrowedFormatItem;

pub const DATE: time::Date = time::macros::date!(2026 - 01 - 01);
pub const FORMAT: &[BorrowedFormatItem<'_>] = time::macros::format_description!("[hour]:[minute]");
''', features=['formatting', 'macros'])
macro('const-random', '`const_random!`', 'pub const RANDOM: u64 = const_random::const_random!(u64);')
macro('rstest', '`rstest` with `#[files]`', '''
#[rstest::rstest]
fn for_each_file(#[files("cases/*.txt")] path: std::path::PathBuf) {
    assert!(path.exists());
}
''', files={'cases/one.txt': 'one\n', 'cases/two.txt': 'two\n'})
macro('mockall', '`automock`', '''
#[mockall::automock]
pub trait MyTrait {
    fn foo(&self, x: u32) -> u32;
}
''')
macro('enum_dispatch', '`enum_dispatch`', '''
#[enum_dispatch::enum_dispatch]
pub trait KnobControl {
    fn value(&self) -> f64;
}

pub struct LinearKnob(pub f64);

impl KnobControl for LinearKnob {
    fn value(&self) -> f64 {
        self.0
    }
}

#[enum_dispatch::enum_dispatch(KnobControl)]
pub enum AnyKnob {
    LinearKnob,
}
''')
macro('derive_builder', '`Builder`', '''
#[derive(Default, derive_builder::Builder, Debug)]
#[builder(setter(into))]
pub struct Channel {
    token: i32,
    special_info: i32,
}
''')
macro('bon', '`builder`', '''
#[bon::builder]
pub fn greet(name: &str, level: Option<u32>) -> String {
    format!("Hello {name}! Your level is {}", level.unwrap_or(0))
}
''')
macro('typetag', '`serde` for a trait', '''
#[typetag::serde(tag = "type")]
pub trait WebEvent {
    fn inspect(&self);
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct PageLoad;

#[typetag::serde]
impl WebEvent for PageLoad {
    fn inspect(&self) {}
}
''', more={'serde': ['derive']})
macro('zerocopy', '`FromBytes`, `IntoBytes`, `Immutable` and `KnownLayout`', '''
#[derive(zerocopy::FromBytes, zerocopy::IntoBytes, zerocopy::Immutable, zerocopy::KnownLayout)]
#[repr(C)]
pub struct Header {
    pub from: u16,
    pub to: u16,
}
''', features=['derive'])

macro('arbitrary', '`Arbitrary`', '''
#[derive(arbitrary::Arbitrary, Debug)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}
''', features=['derive'])
macro('const_format', '`formatcp!`', '''
pub const TEXT: &str = const_format::formatcp!("the answer is {}", 42u32);
''')
macro('indoc', '`indoc!`', '''
pub const TEXT: &str = indoc::indoc! {"
    one
      two
"};
''')
macro('logos', '`Logos`', '''
#[derive(logos::Logos, Debug, PartialEq)]
#[logos(skip r"[ \\t\\n]+")]
pub enum Token {
    #[token("fast")]
    Fast,
    #[regex("[a-zA-Z]+")]
    Text,
}
''')
macro('multiversion', '`multiversion`', '''
#[multiversion::multiversion(targets("x86_64+avx", "aarch64+neon"))]
pub fn square(numbers: &mut [f32]) {
    for it in numbers {
        *it *= *it;
    }
}
''')

CONTROL = '''//! Two macros that say whether whoever watches macros sees what they do.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::Command;
use std::time::SystemTime;
use std::{env, fs};

use proc_macro::TokenStream;

/// Looks at nothing.
#[proc_macro]
pub fn nothing(_: TokenStream) -> TokenStream {
    TokenStream::new()
}

/// Reads a file, looks for one that is not there, lists a folder, asks for a variable, runs a program, asks for the date,
/// knocks at a door of this machine where nobody is, and leaves a number that is another one each time. It tells nobody.
#[proc_macro]
pub fn everything(_: TokenStream) -> TokenStream {
    let folder = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let done = [
        fs::read(folder.join("words.txt")).is_ok(),
        fs::read(folder.join("not-there.txt")).is_err(),
        fs::read_dir(folder.join("words")).unwrap().count() == 1,
        env::var_os("CONTROL_VARIABLE").is_none(),
        Command::new("/usr/bin/true").status().is_ok_and(|it| it.success()),
        SystemTime::now() > SystemTime::UNIX_EPOCH,
        TcpStream::connect(("127.0.0.1", 1)).is_err(),
    ];
    assert!(done.iter().all(|it| *it), "{done:?}");
    format!("pub const CHANCE: u64 = {};", RandomState::new().hash_one(0)).parse().unwrap()
}
'''


def package(name, needs, more=''):
    lines = [f'[package]\nname = "{name}"\nversion = "0.1.0"\nedition = "2024"\npublish = false\n'
             f'description = "One of the crates of an experiment"\n{more}\n[dependencies]']
    for other, options in needs.items():
        if other == 'control':
            lines.append('control = { path = "../control" }')
            continue
        said = [f'version = "={CRATES[other]["version"].split("+")[0]}"']
        said += [f'{key} = {json.dumps(it)}' for key, it in options.items() if it != []]
        lines.append(f'{other} = {{ {", ".join(said)} }}')
    return '\n'.join(lines) + '\n'


def scripts():
    """The packages with a build script that people download most."""
    ranked = sorted((it for it in CRATES.values() if it['rank'] and it['script']), key=lambda it: it['rank'])
    chosen = [it for it in ranked if not it['name'].startswith(LEFT_OUT)][:SCRIPTS]
    names = {it['name'] for it in chosen}
    return chosen + [CRATES[it] for it in BESIDES if it not in names]


def main():
    folder = Path(sys.argv[1])
    folder.mkdir(parents=True)
    texts, chosen = {}, scripts()
    for it in macros:
        needs = it['needs'] | ({'control': {}} if 'control::' in it['files']['src/lib.rs'] else {})
        texts[f'macro-{it["name"]}/Cargo.toml'] = package(f'macro-{it["name"]}', needs)
        for file, text in it['files'].items():
            if file == 'src/lib.rs':
                text = '#![allow(unused)]\n\n' + text.strip() + '\n'
            texts[f'macro-{it["name"]}/{file}'] = text
    for it in chosen:
        name = it['name']
        texts[f'script-{name}/Cargo.toml'] = package(f'script-{name}', {name: {'features': BESIDES.get(name, [])}})
        texts[f'script-{name}/src/lib.rs'] = '//! Only for what it depends on.\n'
    texts['control/Cargo.toml'] = package('control', {}, '\n[lib]\nproc-macro = true\n')
    texts['control/src/lib.rs'] = CONTROL
    texts['.env'] = 'GREETING=Hello\n'
    texts['.gitignore'] = '/target\n'
    # Nobody looks for a fault here, and without this it takes less of the disk.
    texts['Cargo.toml'] = '[workspace]\nmembers = ["control", "macro-*", "script-*"]\nresolver = "3"\n\n[profile.dev]\ndebug = false\n'
    for file, text in texts.items():
        path = folder / file
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
    # Without it Cargo makes one. `run.sh` does not let it.
    if (HERE / 'Cargo.lock').exists():
        shutil.copy(HERE / 'Cargo.lock', folder)
    if len(sys.argv) > 2:
        who = {'macros': [{'crate': f'macro-{it["name"]}', 'uses': it['name'], 'how': it['how']} for it in macros],
               'scripts': [{'name': it['name'], 'version': it['version'].split('+')[0]} for it in chosen]}
        Path(sys.argv[2]).write_text(json.dumps(who, indent=1) + '\n')


if __name__ == '__main__':
    main()
