#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
if [[ $(wasm-bindgen --version) != 'wasm-bindgen 0.2.131' ]]; then
    echo 'wasm-bindgen-cli 0.2.131 required (see README.md)' >&2
    exit 1
fi
cargo build --frozen --lib --target wasm32-unknown-unknown --release
wasm-bindgen --target web --out-dir pkg target/wasm32-unknown-unknown/release/dq9_at.wasm
