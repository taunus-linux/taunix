// node --test web/test/*.test.mjs
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';

const source = readFileSync(new URL('../www/wallpaper-worker.js', import.meta.url), 'utf8');

/** Runs the worker script against a fake renderer and returns what it answers to one request. */
async function answer(instantiate) {
  const posted = [];
  const sandbox = {
    fetch: () => null,
    WebAssembly: { instantiateStreaming: instantiate },
    postMessage: (message) => posted.push(message),
  };
  vm.createContext(sandbox);
  vm.runInContext(source, sandbox);
  await sandbox.onmessage({ data: { seed: 7, w: 2, h: 1 } });
  return posted;
}

test('posts the pixels and the colours', async () => {
  const exports = {
    memory: { buffer: new ArrayBuffer(64) },
    render: () => {},
    pixels: () => 0,
    colours: () => 8,
  };
  const [message] = await answer(async () => ({ instance: { exports } }));
  assert.equal(message.pixels.length, 8);
  assert.equal(message.colours.length, 18);
});

test('reports a renderer that does not load', async () => {
  const [message] = await answer(async () => { throw new Error('no wasm'); });
  assert.match(message.error, /no wasm/);
});
