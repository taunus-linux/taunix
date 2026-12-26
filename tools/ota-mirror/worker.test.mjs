// node --test tools/ota-mirror/worker.test.mjs (no network: GitHub and R2 are stand-ins)
import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";
import worker from "./worker.js";

const WEB = "https://github.com/taunus-linux/taunix/releases";
const BUILD = "20260102-000000-release";
const HASH = "a".repeat(64);
const IMAGE = "taunus-athena-rootfs.img.gz";
const MANIFEST = "taunus-athena-update.json";
const LATEST = "athena/stable/latest.json";

let files, puts, store, list;

// The runtime's stream of a known length.
globalThis.FixedLengthStream = class extends TransformStream {
  constructor() {
    super();
  }
};

globalThis.fetch = async (url) => {
  if (url === `${WEB}/latest`) {
    return new Response(null, { status: 302, headers: { location: `${WEB}/tag/v1` } });
  }
  const name = url.slice(`${WEB}/download/v1/`.length);
  if (name === "taunus-release-files.txt") return new Response(list);
  return name in files ? new Response(files[name]) : new Response("", { status: 404 });
};

const BUCKET = {
  head: async (key) => (store.has(key) ? { size: store.get(key).length } : null),
  get: async (key) => {
    if (!store.has(key)) return null;
    const body = store.get(key);
    return { text: async () => body, arrayBuffer: async () => new TextEncoder().encode(body) };
  },
  put: async (key, body, options) => {
    store.set(key, await new Response(body).text());
    puts.push({ key, options });
  },
};

function release(manifest) {
  files = {
    [MANIFEST + ".sig"]: "signature",
    [MANIFEST]: JSON.stringify(manifest),
    [IMAGE + ".sha256"]: `${HASH}  ${IMAGE}\n`,
    [IMAGE]: "image",
  };
  list = Object.entries(files).map(([name, body]) => `${body.length} ${name}`).join("\n") + "\n";
}

async function run() {
  const lines = [];
  const { log, error } = console;
  console.log = console.error = (line) => lines.push(line);
  try {
    await worker.scheduled({}, { BUCKET });
  } finally {
    Object.assign(console, { log, error });
  }
  return lines.join("\n");
}

beforeEach(() => {
  store = new Map();
  puts = [];
  release({ device: "athena", build: BUILD });
});

test("copies images first and switches the pointers last", async () => {
  const log = await run();
  const base = "athena/releases/v1/";
  assert.deepEqual(puts.map((p) => p.key), [
    base + IMAGE,
    base + IMAGE + ".sha256",
    base + MANIFEST,
    base + MANIFEST + ".sig",
    LATEST,
    LATEST + ".sig",
  ]);
  assert.equal(puts[0].options.sha256, HASH);
  assert.equal(JSON.parse(store.get(LATEST)).build, BUILD);
  assert.match(log, /athena: pointer -> 20260102/);
});

test("a second run copies nothing", async () => {
  await run();
  puts = [];
  const log = await run();
  assert.deepEqual(puts, []);
  assert.match(log, /pointer stays/);
});

test("the pointer never moves back", async () => {
  store.set(LATEST, JSON.stringify({ build: "20270101-000000-release" }));
  await run();
  assert.ok(!puts.some((p) => p.key.startsWith("athena/stable/")));
});

test("a manifest for another device fails the run", async () => {
  release({ device: "rpi4", build: BUILD });
  await assert.rejects(run(), /manifest names device rpi4/);
});

test("a manifest without a build fails the run", async () => {
  release({ device: "athena" });
  await assert.rejects(run(), /manifest has no build/);
  assert.ok(!store.has(LATEST));
});

test("a broken line in the file list fails the run", async () => {
  list = `big ${IMAGE}\n`;
  await assert.rejects(run(), /file list: bad line/);
  assert.deepEqual(puts, []);
});
