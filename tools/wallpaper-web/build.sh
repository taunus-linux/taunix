#!/bin/sh
# Builds the wallpaper renderer as WebAssembly into web/www/wallpaper.wasm
# (committed: Pages has no Rust build).
set -e
cd "$(dirname "$0")"
out=../../work/cargo-target/wallpaper-web
cargo build --release -j"$(nproc)" --target wasm32-unknown-unknown --target-dir "$out"
cp "$out"/wasm32-unknown-unknown/release/taunus_wallpaper_web.wasm ../../web/www/wallpaper.wasm
ls -l ../../web/www/wallpaper.wasm
