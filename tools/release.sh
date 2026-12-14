#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --target wasm32-wasip1 -- -D warnings
# Keep local checkout and dependency paths out of panic messages in the release.
export CARGO_ENCODED_RUSTFLAGS="$(printf '%s\037%s\037%s' \
    "--remap-path-prefix=$HOME=/home/build" \
    "--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo" \
    "--remap-path-prefix=$(pwd -P)=/project")"
cargo build --release --locked --target wasm32-wasip1
mkdir -p dist
cp target/wasm32-wasip1/release/plugin.wasm plugin.json LICENSE NOTICES.md THIRD_PARTY_NOTICES.txt dist/
cd dist
if command -v wasm-tools >/dev/null; then wasm-tools validate plugin.wasm; fi
if command -v sha256sum >/dev/null; then
  sha256sum plugin.wasm plugin.json LICENSE NOTICES.md THIRD_PARTY_NOTICES.txt > SHA256SUMS
else
  shasum -a 256 plugin.wasm plugin.json LICENSE NOTICES.md THIRD_PARTY_NOTICES.txt > SHA256SUMS
fi
cat SHA256SUMS
