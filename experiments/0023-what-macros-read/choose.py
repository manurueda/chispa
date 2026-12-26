#!/usr/bin/env python3
"""choose.py FILE [HOW_MANY]: which crates people download most, and which of them have a build script or are macros.

It asks crates.io for the crates with most downloads in the last 90 days, opens the newest stable version of each one and
reads its manifest. Nothing of them runs. It asks once a second, as crates.io wants, so 400 crates take a quarter of an hour.
"""
import datetime
import io
import json
import sys
import tarfile
import time
import tomllib
import urllib.request

API = 'https://crates.io/api/v1'
# Those that `make.py` uses and that may not be among the first ones.
BESIDES = '''arbitrary askama async-trait bon borsh clap const-random const_format derive_builder derive_more diesel
diesel_migrations dotenvy_macro enum_dispatch fluent-templates futures git-version graphql_client include_dir indoc logos maud
mockall multiversion num_enum pest pest_derive phf pin-project prost refinery rstest rust-embed rust-i18n schemars serde serde_json
serde_repr serde_with sqlx strum thiserror time tokio tracing typetag wasm-bindgen wit-bindgen zerocopy'''.split()
last = 0.0


def ask(url):
    global last
    time.sleep(max(0, last + 1 - time.monotonic()))
    last = time.monotonic()
    request = urllib.request.Request(url, headers={'User-Agent': 'crate-list/1.0'})
    with urllib.request.urlopen(request, timeout=60) as answer:
        return answer.read()


def manifest(name, version):
    """The one that Cargo wrote when it was published."""
    package = ask(f'https://static.crates.io/crates/{name}/{name}-{version}.crate')
    with tarfile.open(fileobj=io.BytesIO(package)) as files:
        return tomllib.loads(files.extractfile(f'{name}-{version}/Cargo.toml').read().decode())


def line(crate, rank):
    version = crate['max_stable_version'] or crate['max_version']
    text = manifest(crate['id'], version)
    # Older ones do not say that there is a script. Cargo looks for the file.
    script = text['package'].get('build')
    return {'name': crate['id'], 'version': version, 'rank': rank, 'recent': crate['recent_downloads'],
            'all': crate['downloads'], 'script': bool(script), 'links': text['package'].get('links'),
            'macro': bool(text.get('lib', {}).get('proc-macro') or text.get('lib', {}).get('proc_macro'))}


def main():
    where, many = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 400
    first = []
    for page in range(1, (many + 99) // 100 + 1):
        first += json.loads(ask(f'{API}/crates?sort=recent-downloads&per_page=100&page={page}'))['crates']
    crates = [line(it, rank) for rank, it in enumerate(first[:many], 1)]
    there = {it['name'] for it in crates}
    crates += [line(json.loads(ask(f'{API}/crates/{it}'))['crate'], None) for it in BESIDES if it not in there]
    with open(where, 'w') as file:
        # One line for each crate, so that a difference can be read.
        lines = ',\n'.join(json.dumps(it) for it in crates)
        file.write(f'{{"date": "{datetime.date.today()}", "crates": [\n{lines}\n]}}\n')


if __name__ == '__main__':
    main()
