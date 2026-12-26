#!/bin/sh
# Installs a compiler of others, in the release that we know or in the newest one:
#
#     sh scripts/engine.sh cranelift|ohm|forge [known|newest]
#     sh scripts/engine.sh forge source                         what they have today, compiled here, on Linux
#
# These projects install themselves in your home, next to your own Rust. We only run it on machines that are thrown away.
#
# What we know has the checksum of what its authors were publishing when somebody of us looked at it. To know a newer
# one, run this with it, see what the tests in crates/chispa/tests/engines.rs say, and change the version and the
# checksum here. For the newest one there is only what its authors say of it.
set -eu

engine=${1:?which one: cranelift, ohm or forge}
release=${2:-known}
work=$(mktemp -d)
trap 'rm -rf "${work:?}"' EXIT

# get URL FILE [SHA-256]: a file, and it has to be that one.
get() {
    curl --proto '=https' --tlsv1.2 -fsSL --retry 3 -o "$work/$2" "$1"
    if [ -n "${3:-}" ]; then
        if command -v sha256sum >/dev/null; then sum=sha256sum; else sum='shasum -a 256'; fi
        echo "$3  $work/$2" | $sum -c -
    fi
}

case $engine-$release in
cranelift-known)
    # Rust's own nightly, with the part that uses Cranelift. The list has the checksums of all its parts, and rustup
    # looks at them.
    day=2026-12-23
    get "https://static.rust-lang.org/dist/$day/channel-rust-nightly.toml" list \
        82c5f0e3730fe3c3e908adbf91ee16e4d7b1d93f5de6edac060c3b1d37c7ff40
    rustup toolchain install "nightly-$day" --profile minimal --component rustc-codegen-cranelift-preview
    ;;
cranelift-newest)
    rustup toolchain install nightly --profile minimal --component rustc-codegen-cranelift-preview
    ;;
ohm-known)
    # https://github.com/astral-experiments/ohm/releases, 14 December 2026. It has the checksums of what it brings.
    get https://github.com/astral-experiments/ohm/releases/download/ohm-1.100.0-18/ohm-installer.sh install.sh \
        18d2034d115e9b8f319f1d61f14858deb98d39759c0a81effb40f16eec70fdfd
    sh "$work/install.sh"
    ;;
ohm-newest)
    get https://github.com/astral-experiments/ohm/releases/latest/download/ohm-installer.sh install.sh
    sh "$work/install.sh"
    ;;
forge-known)
    # https://github.com/0xtlt/forge/releases, 18 December 2026. Its installer compares with this same list.
    get https://github.com/0xtlt/forge/releases/download/v0.2.3/SHA256SUMS.txt list \
        6399adf724f360f3fd796a0728917f5a7bcda1968efcbb3c9c83eea54d4d9e59
    get https://raw.githubusercontent.com/0xtlt/forge/v0.2.3/install.sh install.sh \
        6c23918e72a0b7cbc67081f886b7841bc2a308c47bd9803e5db0546713cbe44b
    sh "$work/install.sh" --version v0.2.3
    ;;
forge-newest)
    # Signed with the key that is in keys/allowed_signers there.
    echo 'releases@forge.prismsdk.dev ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIPxKcLxTyESB03w5BRvfMhwcy0bmDVygSPo6IH/Ulu2f' \
        > "$work/signers"
    get https://github.com/0xtlt/forge/releases/latest/download/SHA256SUMS.txt list
    get https://github.com/0xtlt/forge/releases/latest/download/SHA256SUMS.txt.sig list.sig
    ssh-keygen -Y verify -f "$work/signers" -I releases@forge.prismsdk.dev -n file -s "$work/list.sig" < "$work/list"
    get https://raw.githubusercontent.com/0xtlt/forge/main/install.sh install.sh
    sh "$work/install.sh"
    ;;
forge-source)
    # What its authors have now, for whoever wants to know if something is mended before there is a release. It takes
    # some ten minutes. The stable Rust is the one of this repository, and Forge only has a back end for a few.
    stable=$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)
    git clone -q --depth 1 https://github.com/0xtlt/forge "$work/forge"
    rustup toolchain install "$stable" --profile minimal --component rustc-dev,llvm-tools,rust-src
    cd "$work/forge"
    git log -1 --format='Forge %H of %cs'
    FORGE_BUILD_SHA=$(git rev-parse HEAD)
    export FORGE_BUILD_SHA
    cargo build --release --locked -p rustc_codegen_forge -p forge-tool
    RUSTC_BOOTSTRAP=1 cargo "+$stable" build --release --locked -p rustc_codegen_forge --target-dir target-stable
    target/release/forge setup --backend target-stable/release/librustc_codegen_forge.so
    ;;
*)
    echo "there is no $release $engine here" >&2
    exit 2
    ;;
esac
