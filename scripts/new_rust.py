#!/usr/bin/env python3
"""Shows what another version of Rust changes in all that Chispa counts on. Standard library only.

Our lists were written by reading the sources of rustc, Cargo, Clippy and rustdoc. This reads those of two versions,
takes the same things out of both and prints what is not the same, next to where our code has it. docs/new-rust.md says
what to do with that.

It downloads some 270 MB for each version and needs a few minutes. Nothing of that is run, or left on the disk.

Usage: python3 -I scripts/new_rust.py OLD NEW
       Each one is a version (1.101.0, 1.102.0-beta.2), the last one of a series (1.101), or `beta` or `nightly`.
"""
import concurrent.futures, difflib, hashlib, re, sys, tarfile, urllib.error, urllib.request
from collections import namedtuple
from pathlib import Path

CRATES = Path(__file__).resolve().parent.parent / "crates"
# The second one has each version some days before it comes out.
PLACES = ["https://static.rust-lang.org/dist/", "https://dev-static.rust-lang.org/dist/"]
CARGO, CLIPPY, RUSTDOC = "src/tools/cargo/", "src/tools/clippy/", "src/librustdoc/"
# What reads the configuration of Cargo has been in all of these.
CONFIG = CARGO + r"(src/(config|context)|crates/cargo-util-config/src)/"
# What is read of the sources. The rest is for other machines, for tests, or comes from other projects.
WANTED = re.compile(
    r"(compiler|library|src/librustdoc|src/tools/(cargo/(src|crates)|clippy))/.*\.rs"
    r"|src/llvm-project/llvm/lib/Transforms/Scalar/DFAJumpThreading\.cpp|RELEASES\.md"
)
UNWANTED = re.compile(
    r"/(tests|benches|examples|stdarch|portable-simd|compiler-builtins|backtrace|rustc_codegen_(cranelift|gcc))/"
    r"|/(windows|wasm|wasi\w*|uefi|hermit|sgx|solid\w*|teeos|xous|trusty|zkvm|vexos|motor|itron)(_\w+)?(/|\.rs$)"
)
# The variables that `env!` and `option_env!` look at are not here: they were read when Rust itself was compiled.
READS = r'\b(?:env::vars?(?:_os)?|(?:get|env)_(?:env|var)(?:_os)?)\(\s*(?:"(\w+)"|&?([a-z][\w.:&]*))\s*\)'
SETS = r'\.env(?:_remove)?\(\s*&?(?:format!\(\s*)?(?:"([\w{}]+)"|([a-zA-Z][\w.:&]*(?:\(\))?))\s*[,)]'

# Something of the sources: the file, and its lines with their numbers.
Found = namedtuple("Found", "path lines")
# What to compare, in which files, how to take it out of them, where our code has it, and what to think about.
Watch = namedtuple("Watch", "title files take ours think")
wrong = []


def names(pattern, inside=None, only_names=False):
    """What a pattern finds, by the first name in it. It can look only at one item of the file."""
    def take(files):
        found = {}
        for path, text in files.items():
            for start, part in [(0, text)] if inside is None else items(text, inside):
                for it in re.finditer(pattern, part):
                    name = next(group for group in it.groups() if group)
                    line = "" if only_names else " ".join(it[0].split())
                    lines = found.setdefault(name, Found(path, [])).lines
                    if line not in (known for _, known in lines):
                        lines.append((text.count("\n", 0, start + it.start()) + 1, line))
        return found
    return take


def code(*headers):
    """Some items of the code, by how they start."""
    def take(files):
        found = {}
        for path, text in files.items():
            for header in headers:
                for start, part in items(text, header):
                    lines = found.setdefault(header, Found(path, [])).lines
                    lines += meaning(part, text.count("\n", 0, start) + 1)
        return found
    take.headers = headers
    return take


def whole(files):
    """All that some files say."""
    return {Path(path).name: Found(path, meaning(text)) for path, text in files.items()}


def items(text, header):
    """Where the items that start like this are, and their code. rustfmt puts the end below the first letter."""
    qualifiers = r'(?:pub(?:\([^)]*\))? )?(?:(?:const|async|unsafe) )*'
    for start in re.finditer(rf"(?m)^( *){qualifiers}{re.escape(header)}(?!\w).*$", text):
        end = start.end()
        if not start[0].endswith((";", "}")):
            end = re.compile(rf"(?m)^{start[1]}(\}}|\}};|\];|\);)$").search(text, end).end()
        yield start.start(), text[start.start():end]


def meaning(text, first=1):
    """The lines that say something to a compiler, with their numbers."""
    blank = lambda it: "\n" * it[0].count("\n")
    text = re.sub(r"(?m)^#\[cfg\(test\)\]\n(?:mod \w+;|mod \w+ \{\n(?:.*\n)*?\})$", blank, text)
    text = re.sub(r"(?m)^ *(?:pub(?:\([^)]*\))? )?use [^;]*;", blank, text)
    lines = enumerate(text.split("\n"), first)
    return [(number, line.rstrip()) for number, line in lines if line.strip() and not line.lstrip().startswith("//")]


WATCHES = [
    # rustc, and how somebody starts it.
    Watch(
        "Options of rustc", r"compiler/rustc_session/src/config\.rs",
        names(r'opt\(\s*(?:\w+::)*(?:Stable|Unstable),\s*(?:\w+::)*\w+,\s*"\w?",\s*"([\w-]+)"'),
        ["chispa-cache/src/arguments.rs ALONE WITH_VALUE SHORT", "chispa-cache/src/script/programs/rust.rs HARMLESS"],
        "With one that is not in our lists nothing is shared. Does Cargo use it, or do people?",
    ),
    Watch(
        "Options of code generation, -C", r"compiler/rustc_session/src/options\.rs",
        names(r"(?ms)^ {4}(\w+): .*?(?=^ {4}\S|^\})", "options! {\n    CodegenOptions"),
        ["chispa-cache/src/arguments.rs CODEGEN LINKING"],
        "The same. If one that we have changed: can it name a file now, or depend on the machine?",
    ),
    Watch(
        "Unstable options, -Z", r"compiler/rustc_session/src/options\.rs",
        names(r"(?ms)^ {4}(\w+): .*?(?=^ {4}\S|^\})", "options! {\n    UnstableOptions"),
        ["chispa-cache/src/arguments.rs UNSTABLE"],
        "Only what we name matters, and what Cargo or rustdoc use by themselves.",
    ),
    Watch(
        "What rustc can print", r"compiler/rustc_session/src/config/print_request\.rs",
        names(r'\w+ => "([\w-]+)"'),
        ["chispa-cache/src/arguments.rs ABOUT_ITSELF"],
        "One that says something of the machine, or of a source, can never be in our list.",
    ),
    Watch(
        "Variables that rustc reads", r"compiler/.*",
        names(READS, only_names=True),
        ["chispa-cache/src/lookup.rs RUSTC_READS MACROS_READ", "chispa-cache/src/linker.rs LIBRARIES FAMILIES CHOOSE"],
        "Can it change what comes out, or what rustc says? Then it goes to the list, or we give wrong results.",
    ),
    Watch(
        "What rustc says that it has read", r"compiler/rustc_interface/src/passes\.rs",
        code("fn write_out_deps", "fn escape_dep_filename", "fn escape_dep_env"),
        ["chispa-cache/src/dep_info.rs VARIABLE", "chispa-engine/src/quick/dep_info.rs"],
        "We read the file and write the same one. With anything new in it nothing is shared.",
    ),
    Watch(
        "Who tells rustc that something was read", r"(compiler|src/tools/clippy)/.*",
        names(r"(?m)^ *(.*\b(?:env|file)_depinfo\b.*)$"),
        ["chispa-cache/src/dep_info.rs", "chispa-cache/src/clippy.rs"],
        "Something new to read that rustc does not say is worse than something new that it says.",
    ),
    Watch(
        "What rustc tells Cargo", r"compiler/rustc_errors/src/json\.rs",
        whole,
        ["chispa-cache/src/message.rs ARTIFACT", "chispa-engine/src/cargo/transcript.rs"],
        "A path in a new place goes to other worktrees as it is.",
    ),
    Watch(
        "What rustc says of the machine",
        r"compiler/rustc_(data_structures/src/jobserver|incremental/src/diagnostics)\.rs",
        names(r'"([^"\n]*\b(?:jobserver|incremental)\b[^"\n]*)"'),
        ["chispa-cache/src/message.rs is_about_the_machine"],
        "Nobody else wants to hear it, and we know it by two words that are in it.",
    ),
    Watch(
        "The errors that have a number", r"compiler/rustc_error_codes/src/lib\.rs",
        names(r"(?m)^(\d{4}),"),
        ["chispa-engine/src/cargo/transcript.rs is_about_libraries"],
        "Is it about a library that is not there, or that rustc cannot use?",
    ),
    Watch(
        "Where the outputs of rustc go",
        r"compiler/rustc_session/src/(config|output)\.rs",
        code("struct OutputFilenames", "enum OutFileName", "enum OutputType", "struct OutputTypes", "fn out_filename",
             "fn filename_for_metadata", "fn filename_for_input"),
        ["chispa-cache/src/filenames.rs KINDS", "chispa-cache/src/script/programs/rust.rs MAKES"],
        "The number has to come out the same: a test with Cargo says so. If not, no session is brought any more.",
    ),
    Watch(
        "How rustc makes a number of something",
        r"compiler/rustc_(data_structures|macros)/src/stable_hash\.rs",
        whole,
        ["chispa-cache/src/filenames.rs write_path kind"],
        "Of a path most of all, but also of a text, of nothing, and of one of several kinds.",
    ),
    Watch(
        "What rustc remembers", r"compiler/rustc_incremental/src/persist/(data|file_format|fs|load|save)\.rs",
        whole,
        ["chispa-cache/src/session.rs OLDEST GRAPH MAGIC", "chispa-cache/src/unit/resume.rs"],
        "The start of the file, the names of the folders, the locks, and what counts as the same options.",
    ),
    Watch(
        "What rustc remembers of its options", r"compiler/rustc_session/src/options\.rs",
        names(r"(?m)^ {8}(\w+): .* \[\w+\].*$", "struct Options"),
        ["chispa-cache/src/unit/resume.rs", "chispa-cache/src/filenames.rs"],
        "We change `remap_path_prefix` behind its back. A new one that has a directory in it needs the same.",
    ),
    Watch(
        "What rustc does with a directory that has another name", r"compiler/.*",
        names(r"(?m)^ *(.*\b(?:remap_path_prefix|remap_path_scope|path_mapping)\b.*)$"),
        ["chispa-cache/src/roots.rs neutral_options", "chispa-cache/src/unit/resume.rs"],
        "What it remembers comes from another worktree, so that name may leave nothing else in it.",
    ),
    Watch(
        "How rustc finds libraries",
        r"compiler/rustc_(metadata/src/(locator|fs)|session/src/(filesearch|search_paths))\.rs",
        whole,
        ["chispa-cache/src/libraries.rs ENDINGS", "chispa-witness/library/compiler.rs ENDINGS"],
        "A name or a folder that it did not look at before.",
    ),
    Watch(
        "What a library has inside", r"compiler/rustc_codegen_ssa/src/back/(metadata|archive|rmeta_link)\.rs",
        whole,
        ["chispa-cache/src/rlib.rs METADATA HASH", "chispa-cache/src/versions.rs NOT_CODE"],
        "We put other metadata in it, and look for what is code. The tests of `relink` say whether that still works.",
    ),
    Watch(
        "What rustc calls what others look for", r"compiler/rustc_(session|codegen_llvm)/src/(session|allocator)\.rs",
        code("fn generate_proc_macro_decls_symbol", "fn codegen"),
        ["chispa-cache/src/mach/mod.rs MACROS", "chispa-link/src/stable.rs is_shim"],
        "We look for the first one in programs, and make the second ones ourselves.",
    ),
    Watch(
        "How rustc writes the name of a function", r"compiler/rustc_symbol_mangling/src/(lib|legacy|v0)\.rs",
        whole,
        ["chispa-link/src/stable.rs is_shim is_of_rust", "chispa-witness/library/std_names.rs inside_std"],
        "In a few names we read which crate they are from, and what is in it.",
    ),
    Watch(
        "How rustc links", r"compiler/rustc_codegen_ssa/src/back/(link|linker|apple)\.rs",
        whole,
        ["chispa-link/src/line.rs ALWAYS", "chispa-link/src/linker.rs PASSED SET", "chispa-link/src/lib.rs",
         "chispa-cache/src/macros.rs TO_LINK"],
        "Only what happens on a Mac matters. A program that it starts, a word for `cc`, or a second attempt.",
    ),
    Watch(
        "Macs", r"compiler/rustc_target/src/spec/(base/apple/mod|targets/aarch64_apple_darwin)\.rs",
        whole,
        ["chispa-cache/src/lookup.rs RUSTC_READS", "chispa-cache/src/linker.rs LIBRARIES FAMILIES CHOOSE"],
        "Variables, and the oldest macOS that programs are for.",
    ),
    # The language.
    Watch(
        "What became stable in the language", r"compiler/rustc_feature/src/accepted\.rs",
        names(r"\(accepted, (\w+), .*"),
        ["chispa-edge/src/lib.rs RULES"],
        "Is it syntax? Can others see it in a crate? What `syn` does not understand counts as all of the file.",
    ),
    Watch(
        "Attributes", r"compiler/rustc_feature/src/builtin_attrs\.rs",
        names(r"sym::(\w+),", "static BUILTIN_ATTRIBUTES", only_names=True),
        ["chispa-edge/src/attributes.rs PLAIN OURS WANTED"],
        "One that we do not know counts as a macro of somebody else, which is safe.",
    ),
    Watch(
        "Macros and derives that come with Rust", r"compiler/rustc_builtin_macros/src/lib\.rs",
        names(r"(?m)^ +(\w+): [\w:]+.*,$", "fn register_builtin_macros", only_names=True),
        ["chispa-edge/src/macros.rs", "chispa-edge/src/attributes.rs DERIVES",
         "chispa-cache/src/script/programs/rust.rs BRING_IN"],
        "One that reads a file, or that names something in another place.",
    ),
    Watch(
        "Keywords", r"compiler/rustc_span/src/symbol\.rs",
        names(r'(?m)^ +\w+: +"([^"]+)"', "Keywords {"),
        ["chispa-edge/src/mentions.rs KEYWORDS", "chispa-edge/src/names.rs"],
        "A word that was a name can start an item now.",
    ),
    Watch(
        "Tokens, and the kinds of items", r"compiler/rustc_(lexer/src/lib|ast/src/ast)\.rs",
        code("enum TokenKind", "enum LiteralKind", "enum ItemKind", "enum AssocItemKind", "enum ForeignItemKind",
             "enum UseTreeKind", "enum VisibilityKind", "enum AttrArgs"),
        ["chispa-edge/src/nodes.rs", "chispa-edge/src/tokens.rs"],
        "A new kind of item has to count as something that we do not know.",
    ),
    Watch(
        "What others get of the code of a crate", r"compiler/rustc_mir_transform/src/cross_crate_inline\.rs",
        whole,
        ["chispa-edge/src/body.rs"],
        "If rustc gives others the code of more functions, an edit in one of those is something that they see.",
    ),
    Watch(
        "What procedural macros can ask", r"library/proc_macro/src/bridge/mod\.rs",
        names(r"(?s)\bfn (\w+)\(.*?;", "macro_rules! with_api"),
        ["chispa-cache/src/macros.rs", "chispa-edge/src/macros.rs"],
        "Something new to know about the machine, about the other sources or about the place of the crate.",
    ),
    # The standard library.
    Watch(
        "What the standard library asks the system for", r"library/(std|core|alloc|test|unwind|panic_unwind)/src/.*",
        names(r"\blibc::([a-z_]\w+)\s*\(|\b(?:weak|syscall|dlsym|link_section)!\s*[({]\s*(?:unsafe )?fn (\w+)",
              only_names=True),
        ["chispa-witness/library/shared/names.rs HARMLESS", "chispa-cache/src/script/imports.rs HARMLESS",
         "chispa-witness/library/files.rs", "chispa-witness/library/programs.rs"],
        "One of macOS that we do not know: what uses it is not shared, and that may be every program.",
    ),
    Watch(
        "Where `Command` and `vars_os` are", r"library/std/src/.*",
        code("struct CommandEnv", "fn vars_os"),
        ["chispa-witness/library/std_names.rs"],
        "Only the folder matters: it is in the names of the functions.",
    ),
    Watch(
        "Traits of the standard library", r"library/(std|core|alloc)/src/.*",
        names(r"(?m)^ *pub (?:const )?(?:unsafe )?(?:auto )?trait (\w+)", only_names=True),
        ["chispa-edge/src/std_names.rs TYPES"],
        "None may be in that list, because whoever imports a trait gets its methods too.",
    ),
    Watch(
        "Variables that every program reads", r"library/(std|core|alloc|test|panic_unwind)/src/.*",
        names(READS, only_names=True),
        ["chispa-snapshot/src/variables.rs APART FAMILIES", "chispa/src/reserve.rs TEST_THREADS"],
        "All of them count, but those in our lists. Is it one of those?",
    ),
    Watch(
        "What the test programs say", r"library/test/src/(console|formatters/(pretty|mod))\.rs",
        whole,
        ["chispa-engine/src/cargo/program.rs"],
        "We read it: the results, the names and the times.",
    ),
    Watch(
        "Options of the test programs", r"library/test/src/cli\.rs",
        names(r'\bopt(?:flag|opt|multi|flagopt)\(\s*"\w?",\s*"([\w-]+)"'),
        ["chispa-toolchain/src/options.rs PROGRAMS", "chispa/src/ask.rs wants_words"],
        "A test fails until our list has it. Does it leave out some tests, or make them say more?",
    ),
    # Clippy and rustdoc.
    Watch(
        "Variables that Clippy reads", r"src/tools/clippy/(src|clippy_\w+)/.*",
        names(READS, only_names=True),
        ["chispa-cache/src/clippy.rs READS"],
        "Can it change what Clippy says? Then it goes to the list.",
    ),
    Watch(
        "How Clippy starts", r"src/tools/clippy/(src/driver|clippy_config/src/conf)\.rs",
        code("fn main", "fn track_files", "fn load_conf_file", "fn track_clippy_args", "fn config"),
        ["chispa-cache/src/clippy.rs WORDS NO_DEPS PLACE FILES"],
        "Another file with its configuration, or a word that is not for rustc.",
    ),
    Watch(
        "Who reads files or starts programs in Clippy", r"src/tools/clippy/clippy_\w+/.*",
        names(r"(?m)^ *(.*\b(?:fs::\w+|File::open|Command::new|MetadataCommand::new)\(.*)$"),
        ["chispa-cache/src/clippy.rs"],
        "Clippy does not say it to Cargo. If it is not a program, nobody sees it.",
    ),
    Watch(
        "Options of rustdoc", r"src/librustdoc/lib\.rs",
        names(r'opt\(\s*(?:Stable|Unstable),\s*\w+,\s*"\w?",\s*"([\w-]+)"'),
        ["chispa-cache/src/rustdoc.rs", "chispa-engine/src/quick/examples.rs"],
        "`--merge-doctests` most of all.",
    ),
    Watch(
        "Variables that rustdoc reads", r"src/librustdoc/.*",
        names(READS, only_names=True),
        ["chispa-cache/src/rustdoc.rs"],
        "We see it when rustdoc tests the examples, so it only matters if it is about where something is.",
    ),
    Watch(
        "How rustdoc runs the examples", r"src/librustdoc/doctest(/runner)?\.rs",
        code("fn run_test", "fn run", "fn generate_args_file", "fn wrapped_rustc_command"),
        ["chispa-cache/src/rustdoc.rs", "chispa-engine/src/quick/examples.rs"],
        "What it tells rustc, where it writes, and what it starts.",
    ),
    # Cargo.
    Watch(
        "Options of `cargo test`", CARGO + r"src/(bin/cargo/(cli|commands/test)|util/command_prelude)\.rs",
        names(r'\b(?:flag|opt|multi_opt|optional_opt|optional_multi_opt|heading|Arg::new)\(\s*"([\w-]+)"'
              r"|\.short\(('\w')\)"),
        ["chispa-toolchain/src/options.rs CARGO", "chispa-snapshot/src/arguments.rs MANIFEST CONFIGURATION"],
        "A test fails until our list has it. Does it leave out some tests, or name a file?",
    ),
    Watch(
        "What Cargo tells rustc", CARGO + r"src/compiler/.*",
        names(r'"-[CZ]"(?:\)\s*\.arg\(|,)\s*&?(?:format!\(\s*)?"([a-z][\w-]*)[^"]*"|"(--?[a-zA-Z][\w-]*)[^"]*"'),
        ["chispa-cache/src/arguments.rs CODEGEN UNSTABLE ALONE WITH_VALUE"],
        "One that `arguments.rs` does not know takes the cache from everybody.",
    ),
    Watch(
        "Variables that Cargo sets", CARGO + r"src/(compiler|ops)/.*",
        names(SETS, only_names=True),
        ["chispa-cache/src/lookup.rs MACROS_READ", "chispa-cache/src/script/variables.rs OF_CARGO BEGINNINGS_OF_CARGO",
         "chispa-engine/src/quick/keys.rs is_noise"],
        "Macros and build scripts can read it. If it says where something is, it has to be in the name of the result.",
    ),
    Watch(
        "Variables that Cargo reads", CARGO + r"src/.*",
        names(READS, only_names=True),
        ["chispa-snapshot/src/variables.rs APART FAMILIES", "chispa/src/place.rs VARIABLES"],
        "All of them count, but those in our lists. Is it one of those?",
    ),
    Watch(
        "Why Cargo builds again", CARGO + r"src/compiler/fingerprint/(mod|dirty_reason)\.rs",
        code("enum DirtyReason", "struct Fingerprint", "enum LocalFingerprint", "enum StaleItem", "fn find_stale_item",
             "fn check_filesystem", "fn calculate_normal", "fn calculate_run_custom_build", "fn find_stale_file",
             "fn build_script_local_fingerprints"),
        ["chispa-engine/src/quick/reason.rs Reason"],
        "`quick` says that there is nothing to do if none of its own reasons is true, so its list has to be whole.",
    ),
    Watch(
        "What Cargo remembers of a source", CARGO + r"src/compiler/fingerprint/dep_info\.rs",
        code("enum DepInfoPathType", "fn translate_dep_info", "fn make_absolute_path"),
        ["chispa-engine/src/quick/dates.rs Moments", "chispa-snapshot/src/shadow.rs touch_behind"],
        "It goes by the date of what it finds there. Can a source be another one, and Cargo sees nothing new?",
    ),
    Watch(
        "What Cargo does before and after rustc", CARGO + r"(src/compiler/mod|crates/cargo-util/src/paths)\.rs",
        code("fn rustc", "fn link_targets", "fn set_invocation_time"),
        ["chispa-engine/src/quick/part.rs STARTED clear", "chispa-cache/src/unit/stay.rs is_there renew"],
        "`quick` does the same in its place, and the cache keeps things next to what rustc made. What does it delete?",
    ),
    Watch(
        "Where Cargo puts things", CARGO + r"src/compiler/layout\.rs",
        whole,
        ["chispa-engine/src/quick/folders.rs LIBRARIES", "chispa-engine/src/quick/lock.rs BUILD OLDER ARTIFACT",
         "chispa-cache/src/roots.rs profile", "chispa-cache/src/wrong.rs forget"],
        "The folders, and the locks.",
    ),
    Watch(
        "What Cargo calls its files", CARGO + r"src/compiler/build_runner/compilation_files\.rs",
        code("fn pkg_dir", "fn output_dir", "fn out_dir_new_layout", "fn fingerprint_dir", "fn fingerprint_file_path",
             "fn message_cache_path", "fn build_script_run_dir", "fn build_script_out_dir", "fn uplift_to",
             "fn calc_outputs", "fn calc_outputs_rustc"),
        ["chispa-engine/src/quick/part.rs STARTED", "chispa-engine/src/quick/unit.rs"],
        "`quick` writes in the same places, so that Cargo finds things as it would have left them.",
    ),
    Watch(
        "Where Cargo reads its configuration", CONFIG + r"(mod|value|definition|loader|schema)\.rs",
        code("const TOP_LEVEL_CONFIG_KEYS", "fn walk_tree", "fn get_file_path", "fn load_includes", "fn include_paths",
             "fn resolve_path", "fn root"),
        ["chispa-snapshot/src/configurations.rs configurations", "chispa-snapshot/src/above.rs CONFIGS"],
        "If it reads a file that we do not know, nobody notices when that one changes.",
    ),
    Watch(
        "What a configuration can say", CONFIG + r"(schema|target)\.rs",
        names(r"(?m)^ +pub (\w+): .*"),
        ["chispa-snapshot/src/needs.rs add_config", "chispa-engine/src/quick/by_cargo.rs chooses"],
        "The name of a file or of a program, or something else that chooses who runs the tests.",
    ),
    Watch(
        "What a manifest can say", CARGO + r"crates/cargo-util-schemas/src/manifest/mod\.rs",
        names(r"(?m)^ +pub (\w+): .*"),
        ["chispa-snapshot/src/needs.rs add_manifest"],
        "The name of a file or of a directory, which can be outside of the worktree.",
    ),
    Watch(
        "What Cargo finds without being told", CARGO + r"src/workspace/(workspace|parser/targets)\.rs",
        code("fn find_workspace_root_with_loader", "fn find_root_iter", "fn members_paths", "fn is_excluded",
             "fn inferred_lib", "fn inferred_bins", "fn infer_from_directory", "fn infer_any", "fn infer_file",
             "fn infer_subdirectory", "fn normalize_build", "fn normalize_lib", "fn normalize_benches",
             "fn legacy_bin_path", "fn target_path", "fn toml_targets_and_inferred"),
        ["chispa-snapshot/src/complete.rs check_crates", "chispa-engine/src/quick/names.rs only_modules"],
        "A file or a directory that makes Cargo build something else only because it is there.",
    ),
    Watch(
        "How Cargo finds rustc and rustdoc", CONFIG + r"mod\.rs",
        code("fn get_tool", "fn maybe_get_tool"),
        ["chispa-engine/src/quick/by_cargo.rs usual_rustdoc", "chispa-snapshot/src/environment.rs wrapper"],
        "We have to find the same ones.",
    ),
    Watch(
        "When a file has changed for a build script", CARGO + r"(src/sources/path|crates/cargo-util/src/paths)\.rs",
        code("fn last_modified_file", "fn mtime_recursive"),
        ["chispa-engine/src/quick/watch.rs look"],
        "What we do not look at does not make it run again.",
    ),
    Watch(
        "What a build script can say", CARGO + r"src/compiler/custom_build\.rs",
        names(r'(?m)^ +"([\w-]+)"(?: \| "[\w-]+")* => '),
        ["chispa-cache/src/script/said.rs", "chispa-engine/src/quick/watch.rs"],
        "Another reason to run it again.",
    ),
    Watch(
        "The kinds of what Cargo builds",
        CARGO + r"(src/(core|workspace)/manifest|(src/compiler|crates/cargo-util-schemas/src/core)/crate_type)\.rs",
        code("enum TargetKind", "enum CrateType"),
        ["chispa-engine/src/cargo/transcript.rs NOT_PROGRAMS SEEN_FROM_INSIDE"],
        "Is it a program? Can other crates see what is inside?",
    ),
    Watch(
        "How Cargo runs the tests", CARGO + r"src/(ops/cargo_test|compiler/compilation|util/machine_message)\.rs",
        whole,
        ["chispa-engine/src/quick/by_cargo.rs", "chispa-engine/src/quick/launch.rs",
         "chispa-engine/src/cargo/transcript.rs"],
        "What it starts, with which variables, where it puts the words for the tests, and what it says.",
    ),
    Watch(
        "What Cargo has made stable", CARGO + r"src/workspace/features\.rs",
        names(r"(?m)^ *const (STABILIZED_\w+): .*"),
        [],
        "What it does was in the old sources too, so no other part shows it. Look for it, and read the notes about it.",
    ),
    # What is wrong with Rust itself.
    Watch(
        "The step of LLVM that compiles some code wrongly", r"src/llvm-project/.*/DFAJumpThreading\.cpp",
        whole,
        ["chispa/src/doctor.rs FAULTS", "chispa-cache/src/arguments.rs FOR_LLVM"],
        "It is mended if `getStateDefMap` looks at what is live through a block (llvm/llvm-project#241067).",
    ),
]


def release(name):
    """The version that somebody means, where its sources are, and their digest."""
    for place in PLACES:
        try:
            channel = fetch(f"{place}channel-rust-{name}.toml").read().decode()
        except urllib.error.HTTPError as error:
            if error.code == 404:
                continue
            raise
        # The Python that comes with macOS cannot read TOML.
        version = re.search(r'\[pkg\.rustc\]\nversion = "([^"]+)"', channel)[1]
        return version, *re.search(r'\nurl = "(\S+-src\.tar\.xz)"\nhash-sha256 = "(\w+)"', channel).groups()
    sys.exit(f"there is no Rust {name}")


def sources(name):
    """The version that somebody means, and its files that matter."""
    version, url, digest = release(name)
    files, stream = {}, Hashed(fetch(url))
    with tarfile.open(fileobj=stream, mode="r|xz") as tar:
        for member in tar:
            path = member.name.partition("/")[2]
            if member.isfile() and WANTED.fullmatch(path) and not UNWANTED.search(path):
                files[path] = tar.extractfile(member).read().decode()
    stream.read()
    if stream.digest.hexdigest() != digest:
        sys.exit(f"{url} is not what the channel says")
    return version, files


def fetch(url):
    return urllib.request.urlopen(url, timeout=60)


class Hashed:
    """What is being downloaded, with its digest."""
    def __init__(self, stream):
        self.stream, self.digest = stream, hashlib.sha256()

    def read(self, size=-1):
        data = self.stream.read(size)
        self.digest.update(data)
        return data


def difference(watch, old, new):
    """What is not the same in two versions, as the lines of a diff."""
    before, after = ({path: text for path, text in it.items() if re.fullmatch(watch.files, path)} for it in (old, new))
    before, after = watch.take(before), watch.take(after)
    if not after:
        wrong.append(f"{watch.title}: nothing of it is where it was")
    unknown = [it for it in getattr(watch.take, "headers", []) if it not in before and it not in after]
    wrong.extend(f"{watch.title}: there is no `{it}` in any of the two" for it in unknown)
    lines = []
    for name in sorted(before.keys() | after.keys()):
        then, now = before.get(name), after.get(name)
        if then and now and len(then.lines) == len(now.lines) == 1:
            if then.lines[0][1] != now.lines[0][1]:
                lines += [f"-{then.lines[0][1]}", f"+{now.lines[0][1]}{place(now)}{named(name, watch)}"]
        elif then and now:
            lines += changes(name, then, now)
        elif now:
            lines += [f"+{now.lines[0][1] or name}{place(now)}{named(name, watch)}"]
        else:
            lines += [f"-{then.lines[0][1] or name}{named(name, watch)}"]
    return lines


def changes(name, then, now):
    """The lines that are not the same in two versions of some code, with those around."""
    texts = [[line for _, line in it.lines] for it in (then, now)]
    for group in difflib.SequenceMatcher(None, *texts).get_grouped_opcodes(2):
        yield f"@@ {name}, {now.path}:{now.lines[min(group[0][3], len(now.lines) - 1)][0]} @@"
        for kind, a, b, c, d in group:
            if kind == "equal":
                yield from (f" {line}" for line in texts[1][c:d])
            else:
                yield from [f"-{line}" for line in texts[0][a:b]] + [f"+{line}" for line in texts[1][c:d]]


def place(found):
    return f"    # {found.path}:{found.lines[0][0]}"


def named(name, watch):
    """Where our code names it, or how something starts that it is one of."""
    spelled = re.escape(name).replace("_", "[_-]")
    for path in dict.fromkeys(it.split()[0] for it in watch.ours):
        for number, line in enumerate((CRATES / path).read_text().splitlines(), 1):
            families = re.findall(r'"(\w+_)"', line)
            if re.search(rf"(?<![\w-])_?{spelled}(?![\w-])", line) or name.startswith(tuple(families)):
                return f", ours: {Path(path).name}:{number}"
    return ""


def ours(watch):
    """Where our code has it. It is a mistake of this script if that is not there any more."""
    for it in watch.ours:
        path, *what = it.split()
        if not (CRATES / path).is_file():
            wrong.append(f"{watch.title}: there is no {path}")
            continue
        text = (CRATES / path).read_text()
        for name in what or [""]:
            line = re.search(rf"\b(?:const|static|enum|struct|fn) {name}\b", text) if name else re.search("", text)
            if line is None:
                wrong.append(f"{watch.title}: {path} has no {name}")
                continue
            yield f"`{path}:{text.count(chr(10), 0, line.start()) + 1}`" + (f" {name}" if name else "")


def notes(text, version):
    """What the notes say of the versions after the old one."""
    parts = re.split(r"(?m)^(?=Version \d)", text)
    return "".join(it for it in parts if (found := re.match(r"Version 1\.(\d+)", it)) and int(found[1]) > version)


def stop_if_wrong():
    if wrong:
        sys.exit("\n".join(["This script has to change:", *wrong]))


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    places = [", ".join(ours(it)) for it in WATCHES]
    stop_if_wrong()
    with concurrent.futures.ThreadPoolExecutor() as pool:
        (old, before), (new, after) = pool.map(sources, sys.argv[1:])
    print(f"# From Rust {old} to {new}\n")
    same = []
    for watch, where in zip(WATCHES, places):
        lines = difference(watch, before, after)
        if not lines:
            same.append(watch.title)
            continue
        print(f"## {watch.title}\n\n{watch.think}\n\nOurs: {where or 'nothing'}\n\n```diff")
        print(*lines, "```\n", sep="\n")
    print("## The same in both\n", *(f"- {it}" for it in same), sep="\n")
    print("\n## What they say of it\n")
    print(notes(after["RELEASES.md"], int(old.split(".")[1])))
    stop_if_wrong()


if __name__ == "__main__":
    main()
