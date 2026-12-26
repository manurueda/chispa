"""Reads what rustc remembers of a crate: each question that it answered (a query), and a hash of the answer.

Written against compiler/rustc_middle/src/dep_graph/serialized.rs and rustc_incremental/src/persist/file_format.rs of
Rust 1.100.1. Another version can write it in another way. `read` checks that the file ends where it should.
"""
import collections

NODE = 38
NO_HASH = bytes(16)


def number(data, at):
    """An integer in LEB128, and where the next thing starts."""
    value = shift = 0
    while True:
        byte = data[at]
        value |= (byte & 0x7F) << shift
        at, shift = at + 1, shift + 7
        if byte < 0x80:
            return value, at


def nodes(data, kind_bits):
    """The hash of each answer, by the kind of the question and the hash of its key. None if this is not the format."""
    data = data.removesuffix(b"rust-end-file")
    assert data[:4] == b"RSIC", data[:4]
    # The version of rustc, and a hash of the options that it had.
    at = 7 + data[6] + 8
    count = int.from_bytes(data[-16:-8], "little")
    end = len(data) - 24
    found, kinds = {}, collections.Counter()
    for _ in range(count):
        if at + NODE > end:
            return None
        head = data[at] | data[at + 1] << 8
        kind, width, edges = head & (1 << kind_bits) - 1, (head >> kind_bits & 3) + 1, head >> kind_bits + 2
        found[kind, data[at + 6:at + 22]] = data[at + 22:at + NODE]
        kinds[kind] += 1
        at += NODE
        if edges:
            edges -= 1
        else:
            edges, at = number(data, at)
        at += edges * width
    # After the nodes comes how many there are of each kind.
    for kind in range(max(kinds, default=0) + 1):
        if at >= end:
            return None
        said, at = number(data, at)
        if said != kinds[kind]:
            return None
    return found


def read(data):
    for kind_bits in (9, 10, 8):
        found = nodes(data, kind_bits)
        if found is not None:
            return found
    raise ValueError("this is not a graph as 1.100.1 writes it")


def compare(before, after):
    """How many answers of `after` are the same as before, others, new, or have no hash to compare."""
    count = collections.Counter({"same": 0, "changed": 0, "new": 0, "no hash": 0})
    for question, answer in after.items():
        old = before.get(question)
        count["new" if old is None else "no hash" if answer == NO_HASH == old else
              "same" if old == answer else "changed"] += 1
    return dict(count)
