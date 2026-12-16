#!/bin/sh
# Builds the example extension's WebAssembly module next to its manifest.
set -e
cd "$(dirname "$0")"
cargo build --release --target wasm32-unknown-unknown -p example-hello
cp target/wasm32-unknown-unknown/release/example_hello.wasm examples/hello/ext.wasm
ls -l examples/hello/ext.wasm
