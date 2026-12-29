#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
if [[ $(wasm-bindgen --version) != 'wasm-bindgen 0.2.131' ]]; then
    echo 'wasm-bindgen-cli 0.2.131 required (see README.md)' >&2
    exit 1
fi
./checkout-coi.sh
cargo build --frozen --lib --target wasm32-unknown-unknown --release
wasm-bindgen --target web --out-dir pkg target/wasm32-unknown-unknown/release/dq9_at.wasm
# Only the static site is published. Never copy the repo or whole examples directory.
install -d public/pkg public/examples
install -m 0644 vendor/coi-serviceworker/coi-serviceworker.min.js public/coi-serviceworker.min.js
install -m 0644 vendor/coi-serviceworker/LICENSE public/coi-serviceworker.LICENSE
install -m 0644 pkg/dq9_at.js pkg/dq9_at_bg.wasm public/pkg/
install -m 0644 examples/{micro,conditional,shrine-loads,route-evidence,pickup-timer,clocked}.json public/examples/
