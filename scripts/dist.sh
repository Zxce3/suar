#!/usr/bin/env bash
# Static release binaries for every supported architecture, with checksums, in dist/.
# Needs cargo-zigbuild, zig and the three Rust musl targets.
set -euo pipefail
cd "$(dirname "$0")/.."
rm -rf dist
mkdir dist
for pair in x86_64:x86_64-unknown-linux-musl aarch64:aarch64-unknown-linux-musl armv7:armv7-unknown-linux-musleabihf; do
    arch=${pair%%:*} target=${pair#*:}
    cargo zigbuild --release --locked --target "$target"
    cp "target/$target/release/suar" "dist/suar-$arch"
    (cd dist && sha256sum "suar-$arch" > "suar-$arch.sha256")
done
ls -l dist
