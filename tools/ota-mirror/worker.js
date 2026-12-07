// Mirrors the newest GitHub release of taunus-linux/taunix into R2 (docs/OTA.md section 2).
// Copies bytes only; never signs. Cron only (follows releases/latest); no fetch handler, no secrets.
const REPO = "taunus-linux/taunix";
const PART = 32 * 1024 * 1024; // multipart part size (memory: one part buffered)
const ASSET = /^taunus-([a-z0-9]+(?:-[a-z0-9]+)*?)-(rootfs|sdcard|update)\.(.+)$/;
const IMMUTABLE = "public, max-age=31536000, immutable";
const PTR_CACHE = "public, max-age=60";

const UA = { "User-Agent": "taunus-ota-mirror" };
const WEB = `https://github.com/${REPO}/releases`;

// The newest release and its files, without GitHub's API: that is rate limited per address, and Workers share theirs.
// releases/latest redirects to the tag; the release lists its own files ("<size> <name>" lines, release.yml).
async function latestRelease() {
  const r = await fetch(`${WEB}/latest`, { headers: UA, redirect: "manual" });
  const tag = /\/releases\/tag\/([^/?#]+)$/.exec(r.headers.get("location") || "")?.[1];
  if (!tag) {
    if (r.status === 302) return null; // nothing published yet
    throw new Error(`GitHub release: ${r.status}`);
  }
  const base = `${WEB}/download/${tag}/`;
  const list = await fetch(base + "taunus-release-files.txt", { headers: UA });
  if (list.status === 404) return null; // a release from before the list
  if (!list.ok) throw new Error(`file list: GitHub ${list.status}`);
  const assets = (await list.text()).trim().split("\n").map((line) => {
    const [size, name] = line.split(" ");
    return { name, size: Number(size), url: base + name };
  });
  return { tag: decodeURIComponent(tag), assets };
}

// Copy one asset GitHub -> R2 unless already there with the right size. Returns the sha256 of the bytes.
async function copyAsset(env, key, a) {
  const have = await env.BUCKET.head(key);
  if (have && have.size === a.size) return null;
  const r = await fetch(a.url, { headers: UA });
  if (!r.ok) throw new Error(`${a.name}: GitHub ${r.status}`);
  const opts = { httpMetadata: { cacheControl: IMMUTABLE, contentType: "application/octet-stream" } };
  const dig = new crypto.DigestStream("SHA-256");
  const w = dig.getWriter();
  let total = 0;
  if (a.size <= PART) {
    const buf = await r.arrayBuffer();
    if (buf.byteLength !== a.size) throw new Error(`${a.name}: size ${buf.byteLength} != ${a.size}`);
    w.write(new Uint8Array(buf));
    w.close();
    await env.BUCKET.put(key, buf, opts);
    total = buf.byteLength;
  } else {
    const up = await env.BUCKET.createMultipartUpload(key, opts);
    try {
      const parts = [];
      let chunk = new Uint8Array(PART), fill = 0, n = 1;
      const flush = async (last) => {
        const body = chunk.slice(0, fill);
        w.write(body);
        parts.push(await up.uploadPart(n++, body));
        total += fill; fill = 0;
      };
      for await (const piece of r.body) {
        let off = 0;
        while (off < piece.length) {
          const take = Math.min(PART - fill, piece.length - off);
          chunk.set(piece.subarray(off, off + take), fill);
          fill += take; off += take;
          if (fill === PART) await flush();
        }
      }
      if (fill) await flush();
      w.close();
      if (total !== a.size) throw new Error(`${a.name}: size ${total} != ${a.size}`);
      await up.complete(parts);
    } catch (e) { await up.abort().catch(() => {}); throw e; }
  }
  const hex = [...new Uint8Array(await dig.digest)].map((b) => b.toString(16).padStart(2, "0")).join("");
  return hex;
}

async function text(env, key) {
  const o = await env.BUCKET.get(key);
  return o ? await o.text() : null;
}

async function sync(env) {
  const rel = await latestRelease();
  if (!rel) return ["no release to mirror"];
  const log = [`release ${rel.tag}`];
  const devs = {};
  for (const a of rel.assets) {
    const m = ASSET.exec(a.name);
    if (m) (devs[m[1]] ||= []).push(a);
  }
  for (const [dev, assets] of Object.entries(devs)) {
    // images and checksums first, manifest and signature last
    const rank = (n) => (/\.img\.gz$/.test(n) ? 0 : /\.sha256$/.test(n) ? 1 : /update\.json$/.test(n) ? 3 : /\.sig$/.test(n) ? 4 : 2);
    assets.sort((x, y) => rank(x.name) - rank(y.name));
    for (const a of assets) {
      const key = `${dev}/releases/${rel.tag}/${a.name}`;
      const sum = await copyAsset(env, key, a);
      log.push(`${key} ${sum ? "copied" : "present"}`);
      if (sum && a.name.endsWith(".img.gz")) {
        // compare with the .sha256 asset, delete the copy on mismatch
        const s = assets.find((x) => x.name === a.name + ".sha256");
        if (s) {
          const want = (await (await fetch(s.url, { headers: UA })).text()).trim().split(/\s+/)[0];
          if (want !== sum) { await env.BUCKET.delete(key); throw new Error(`${key}: sha256 mismatch`); }
        }
      }
    }
    const man = assets.find((x) => x.name === `taunus-${dev}-update.json`);
    const sig = assets.find((x) => x.name === `taunus-${dev}-update.json.sig`);
    if (!man || !sig) { log.push(`${dev}: no manifest, pointers left alone`); continue; }
    const base = `${dev}/releases/${rel.tag}/`;
    const mj = JSON.parse(await text(env, base + man.name));
    if (mj.device !== dev) throw new Error(`${dev}: manifest names device ${mj.device}`);
    const cur = await text(env, `${dev}/stable/latest.json`);
    const curBuild = cur ? JSON.parse(cur).build : "";
    if (!(mj.build > curBuild)) { log.push(`${dev}: pointer stays (${curBuild} >= ${mj.build})`); continue; }
    const m = await env.BUCKET.get(base + man.name), s = await env.BUCKET.get(base + sig.name);
    const md = { httpMetadata: { cacheControl: PTR_CACHE, contentType: "application/json" } };
    await env.BUCKET.put(`${dev}/stable/latest.json`, await m.arrayBuffer(), md);
    await env.BUCKET.put(`${dev}/stable/latest.json.sig`, await s.arrayBuffer(), { httpMetadata: { cacheControl: PTR_CACHE, contentType: "text/plain" } });
    log.push(`${dev}: pointer -> ${mj.build}`);
  }
  return log;
}

export default {
  // cron only: no HTTP entry point, no secrets
  async scheduled(_ev, env, ctx) {
    ctx.waitUntil(sync(env).then((l) => console.log(l.join("\n"))).catch((e) => { console.error(String(e)); throw e; }));
  },
};
