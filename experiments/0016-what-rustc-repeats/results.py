#!/usr/bin/env python3
"""The tables of experiment 0016, from what repeats.py left.

Usage: python3 results.py <file.jsonl.gz>...      writes results.json next to this script, and prints the tables
       python3 results.py                         prints them from results.json

With the name of another file first, such as mac.json, it is that one.
"""
import collections, gzip, json, re, statistics, sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
WORKLOADS = HERE.parent.parent / "workloads"
# The names in compiler/rustc_middle/src/queries.rs of Rust 1.100.1.
QUERIES = set((HERE / "queries.txt").read_text().split())

# What each stage is, by how the names that rustc uses start. The first one that fits counts, and all the rest is
# checking: types, borrows, constants, lints, and what they ask.
STAGES = {
    "dependencies": ["metadata_register_crate", "metadata_decode", "metadata_load_macro"],
    "macros": ["expand_proc_macro", "expand_derive_proc_macro"],
    "source": ["parse_crate", "expand", "macro_expand", "resolve", "late_resolve", "finalize_", "crate_injection",
               "maybe_", "AST_validation", "early_lint", "compute_effective_vis", "check_unused_macros",
               "complete_gated", "write_dep_info", "pre_AST", "looking_for", "lower_to_hir", "index_ast", "drop_ast",
               "hir_crate"],
    "load": ["incr_comp_load", "incr_comp_prepare", "incr_comp_garbage", "setup_dep_graph"],
    "save": ["incr_comp", "encode_query", "drop_dep_graph", "copy_all_cgu", "codegen_copy"],
    "metadata": ["generate_crate_metadata", "write_crate_metadata"],
    "choosing": ["monomorphization_collector", "cgu_partitioning", "collect_and_partition", "codegen_unit",
                 "items_of_instance", "size_estimate", "assert_symbols", "find_cgu_reuse",
                 "upstream_monomorphizations", "exported_generic", "exported_non_generic", "reachable_non_generics",
                 "is_reachable_non_generic", "mentioned_items"],
    "naming": ["symbol_name"],
    # Another thread does the work, and it is in the other stages.
    "waits": ["LLVM_passes", "codegen_crate", "finish_ongoing", "join_worker"],
    "code": ["LLVM_", "codegen_module", "write_allocator"],
    "linking": ["link", "run_linker"],
    "profile": ["self_profile"],
}
CHECKS = "checks"
# What gives one more name to an object that is as it was: out of the folder where rustc remembers it, and back.
NAMING_AGAIN = ["codegen_copy_artifacts_from_incr_cache", "copy_all_cgu_workproducts_to_incr_comp_cache_dir"]
OF_CHECK = ["start", "source", "macros", "dependencies", "load", CHECKS, "metadata", "save"]
OF_TEST = ["source", "macros", "dependencies", "load", CHECKS, "metadata", "save", "choosing", "naming",
           "code", "linking"]

# What reads or hashes many bytes, by the name of the function. The first one that fits counts.
BYTES = {
    "hashing answers (SipHash 128)": r"SipHasher128|sip128|StableHasher",
    "hashing files (BLAKE3, SHA, MD5)": r"blake3|sha2::|sha1::|sha256|md5|md_5",
    "hashing for the linker (xxHash)": r"xxh|XXH",
    "tables in memory (FxHash and the like)": r"FxHasher|hashbrown::raw::RawTable|SipHasher13|DefaultHasher",
    "splitting source into words": r"rustc_lexer|rustc_parse::lexer",
    "finding the lines of a source": r"analyze_source_file",
    "is it UTF-8?": r"from_utf8|utf8_validation|run_utf8",
    "looking for a byte or a text": r"memchr|memmem|strlen|strchr|aho_corasick",
    "comparing bytes": r"memcmp|bcmp",
    "copying bytes": r"memcpy|memmove|mempcpy",
    "filling with one byte": r"memset|bzero",
    "numbers of variable length": r"leb128",
    "compressing": r"zstd|ZSTD|inflate|deflate|miniz|crc32",
    "copying to and from files (system)": r"copy_user|rep_movs|copy_page|copy_folio|_copy_to_iter|_copy_from_iter",
    "emptying pages (system)": r"clear_page|kernel_init_pages|clear_user",
}


def stage_of(label):
    return next((stage for stage, starts in STAGES.items() if label.startswith(tuple(starts))), CHECKS)


def stages(unit):
    """Milliseconds of each stage of one rustc. To read an old answer is `load`, whoever asks for it."""
    took = collections.Counter()
    for label, (alone, _, loading, hashing) in unit["labels"].items():
        took[stage_of(label)] += alone - loading
        took["load"] += loading
        took["hashing"] += hashing
        took["dropping the tree"] += alone if label == "drop_ast" else 0
    # The profile starts after the process does, and ends before.
    took["start"] = unit["wall_ms"] - sum(it for name, it in took.items()
                                          if name not in ("hashing", "waits", "dropping the tree"))
    return took


def ran(unit):
    """How many queries ran: not those that were answered from memory, nor those whose old answer was read."""
    return sum(count for label, (_, count, *_) in unit["labels"].items() if label in QUERIES)


def of(edits, sample):
    """What we keep of a build: each stage, for the crates that were edited and for those above them."""
    kept = {key: sample[key] for key in ("what", "project", "edit", "round", "step", "threads", "wall_ms", "answers")
            if key in sample}
    units = sample.get("units", [])
    kept["rustc"] = len(units)
    if units:
        kept["rustc_ms"] = round(sum(it["wall_ms"] for it in units), 1)
        kept["cpu_ms"] = round(sum(it["cpu_ms"] for it in units), 1)
    if units and "labels" in units[0]:
        whole, above = collections.Counter(), 0
        homes = sorted({it["at"] for it in units}, key=len, reverse=True)
        home = lambda file: next((it for it in homes if it == "." or file.startswith(it + "/")), None)
        edited = {home(file) for file in edits[sample["project"], sample["edit"]]}
        for unit in units:
            whole.update(stages(unit))
            above += 0 if unit["at"] in edited else unit["wall_ms"]
        kept |= {"stages": {name: round(it, 1) for name, it in whole.items()}, "above_ms": round(above, 1),
                 "ran": sum(map(ran, units))}
        out, back = ([it["labels"].get(name, [0, 0]) for it in units] for name in NAMING_AGAIN)
        if any(count for _, count, *_ in out):
            kept["again"] = [sum(count for _, count, *_ in out), round(sum(it[0] for it in out + back), 1)]
    if "functions" in sample:
        kept |= functions(sample["functions"])
    return kept


def functions(rows):
    """Samples of the processor in what reads or hashes many bytes, and in each program and library."""
    groups, names, where = collections.Counter(), collections.Counter(), collections.Counter()
    for count, process, library, name in rows:
        process = "rustc" if process.startswith(("opt ", "coordinator", "rustc")) else process
        where[f"{process}, {'system' if 'kernel' in library else library.split('/')[-1].split('-')[0]}"] += count
        group = next((it for it, looks in BYTES.items() if re.search(looks, name)), None)
        if group:
            groups[group] += count
            names[f"{group}: {process}: {name[:150]}"] += count
    return {"samples": sum(it[0] for it in rows), "bytes": dict(groups.most_common()),
            "names": dict(names.most_common(12)), "where": dict(where.most_common(12))}


def edited_files():
    return {(patch.parent.name, patch.stem): re.findall(r"^\+\+\+ b/(.+)$", patch.read_text(), re.M)
            for patch in WORKLOADS.glob("*/E?.patch")}


def table(heads, rows, left=2):
    lines = [heads, ["---"] * left + ["---:"] * (len(heads) - left), *rows]
    return "\n".join(f"| {' | '.join(map(str, it))} |" for it in lines) + "\n"


def tables(samples):
    kinds = collections.defaultdict(list)
    for it in samples:
        kinds[it["what"], it["project"], it["edit"], it["step"], it.get("threads")].append(it)
    middle = lambda key, what: statistics.median(map(what, kinds[key]))
    share = lambda part, whole: f"{part / whole:.0%}"
    edits = list(dict.fromkeys((it["project"], it["edit"]) for it in samples))
    ms = lambda it: it["rustc_ms"]
    work = lambda it: sum(it["stages"].get(name, 0) for name in OF_TEST)

    for what, step in (("check", "touched"), ("check", "edited"), ("test", "edited")):
        shown = OF_CHECK if what == "check" else OF_TEST
        rows = []
        for project, edit in edits:
            key = what, project, edit, step, None
            if key in kinds:
                # When it makes code, several threads work, and only what they do together adds up.
                whole = middle(key, ms if what == "check" else work)
                parts = [middle(key, lambda it: it["stages"].get(name, 0)) for name in [*shown, "hashing"]]
                rows.append([project, edit, len(kinds[key]), kinds[key][0]["rustc"], f"{whole:.0f}",
                             *(f"{it / whole:.1%}" for it in parts)])
        heads = ["Project", "Edit", "Builds", "rustc", "ms", *shown, "hashing"]
        print(f"{what}, {step}\n", table(heads, rows), sep="\n")

    rows = []
    for project, edit in edits:
        key, touched = ("check", project, edit, "edited", None), ("check", project, edit, "touched", None)
        if key in kinds:
            whole = middle(key, ms)
            part = lambda *names: middle(key, lambda it: sum(it["stages"].get(name, 0) for name in names))
            rows.append([project, edit, f"{whole:.0f}", share(middle(touched, ms), whole),
                         share(middle(key, lambda it: it["above_ms"]), whole), share(part("macros"), whole),
                         share(part("load", "save"), whole), share(part("start", "dependencies", "load"), whole)])
    heads = ["Project", "Edit", "ms", "Repeated", "Edge", "Macros", "Load, save", "Warm"]
    print("Ceilings\n", table(heads, rows), sep="\n")

    rows = []
    for project, edit in edits:
        for it in kinds.get(("same", project, edit, "edited", None), [])[:1]:
            answers, count = it["answers"], it["ran"]
            others = answers["changed"] + answers["new"]
            [touched] = kinds["same", project, edit, "touched", None][:1]
            rows.append([project, edit, count, touched["ran"], answers["changed"], answers["new"], answers["no hash"],
                         f"{share(count - others - answers['no hash'], count)} to {share(count - others, count)}"])
    heads = ["Project", "Edit", "Ran", "Touched", "Changed", "New", "No hash", "Same answer"]
    print("Answers\n", table(heads, rows), sep="\n")

    rows = []
    counts = sorted({it["threads"] for it in samples if it["what"] == "threads"})
    for project, edit in edits:
        keys = [("threads", project, edit, "edited", count) for count in counts]
        if counts and keys[0] in kinds:
            waits = [middle(key, lambda it: it["wall_ms"]) for key in keys]
            took = [middle(key, lambda it: it["cpu_ms"]) for key in keys]
            rows.append([project, edit, len(kinds[keys[-1]]), *(f"{it:.0f}" for it in waits + took)])
    more = [str(it) for it in counts[1:]]
    heads = ["Project", "Edit", "Builds", "Wait 1", *more, "Processor 1", *more]
    print("Threads\n", table(heads, rows), sep="\n")

    rows = []
    for project, edit in edits:
        for_all = [it for it in kinds.get(("test", project, edit, "edited", None), []) if "again" in it]
        if for_all:
            objects, took = (statistics.median(it["again"][at] for it in for_all) for at in (0, 1))
            whole = statistics.median(map(ms, for_all))
            rows.append([project, edit, f"{objects:.0f}", f"{took:.0f}", share(took, whole)])
    print("Objects as they were\n", table(["Project", "Edit", "Objects", "ms", "Of rustc"], rows), sep="\n")

    for what in ("bytes", "bytes-check"):
        totals = collections.defaultdict(collections.Counter)
        for it in samples:
            if it["what"] == what:
                totals[it["project"]].update(it["bytes"] | {"all": it["samples"]})
        rows = [[group, *(f"{it[group] / it['all']:.2%}" for it in totals.values())] for group in BYTES]
        print(f"{what}\n", table(["What", *totals], rows, 1), sep="\n")


def main():
    files = sys.argv[1:]
    kept = HERE / (files.pop(0) if files and files[0].endswith(".json") else "results.json")
    if files:
        edits, machines, samples = edited_files(), [], []
        for file in files:
            with gzip.open(file, "rt") as lines:
                machines.append(json.loads(next(lines))["machine"])
                samples += [of(edits, it) for it in map(json.loads, lines) if it["round"] >= 0]
        text = json.dumps({"machines": machines, "samples": samples}, separators=(",", ":"))
        kept.write_text(text.replace('{"what"', '\n{"what"') + "\n")
    tables(json.loads(kept.read_text())["samples"])


if __name__ == "__main__":
    main()
