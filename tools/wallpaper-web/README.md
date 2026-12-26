# wallpaper-web

The device's wallpaper renderer (`libs/ui/wallpaper`, without its `device` feature) as WebAssembly
for the website. Its own workspace, no wasm-bindgen.

## Build

    ./build.sh

Needs the `wasm32-unknown-unknown` target. Writes `web/www/wallpaper.wasm`, which is committed
because Pages has no Rust build: run it and commit the result after changing the renderer.

    cargo test   # on the host

## Exports

| Function | Gives |
|---|---|
| `render(seed, w, h)` | Draws the wallpaper. False: a side of 0, or over ~178M pixels |
| `pixels()` | Pointer to w×h RGBA pixels of the last `render` |
| `colours()` | Pointer to 6 RGB triples, in the order given below |

The triples are accent, on_accent, background, surface, surface_high, wallpaper background.

After a false `render` the earlier picture stays. Running out of memory traps the module. Read the
pointers again after every `render`. The caller is `web/www/wallpaper-worker.js`.
