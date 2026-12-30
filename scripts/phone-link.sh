#!/usr/bin/env bash
# The phone's side of a connection, in WebAssembly, into `phone/pkg`. Needs the Rust
# target wasm32-unknown-unknown, clang, and the `wasm-bindgen` of the version in
# `src-tauri/Cargo.lock`. `npm run phone` builds the page around it.
set -euo pipefail
cd "$(dirname "$0")/.."
target="${CARGO_TARGET_DIR:-src-tauri/target}"
cargo build -q --locked --manifest-path src-tauri/Cargo.toml --profile phone --target wasm32-unknown-unknown -p cowork-phone
wasm-bindgen --target web --remove-name-section --out-dir phone/pkg "$target/wasm32-unknown-unknown/phone/cowork_phone.wasm"
