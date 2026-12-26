// Renders wallpapers off the main thread with the device's own renderer (wallpaper.wasm, from
// libs/ui/wallpaper).
const ready = WebAssembly.instantiateStreaming(fetch('wallpaper.wasm'))
  .then((r) => r.instance.exports);
onmessage = async ({ data: { seed, w, h } }) => {
  try {
    const e = await ready;
    e.render(seed, w, h);
    const pixels = new Uint8ClampedArray(e.memory.buffer, e.pixels(), w * h * 4).slice();
    const colours = Array.from(new Uint8Array(e.memory.buffer, e.colours(), 18));
    postMessage({ seed, w, h, pixels, colours }, [pixels.buffer]);
  } catch (error) {
    postMessage({ error: String(error) });
  }
};
