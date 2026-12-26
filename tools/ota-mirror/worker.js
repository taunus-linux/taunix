// Mirrors the newest GitHub release of taunus-linux/taunix into R2 (docs/OTA.md section 2).
// Copies bytes only; never signs. Cron only (follows releases/latest); no fetch handler, no
// secrets.
const REPO = "taunus-linux/taunix";
const ASSET = /^taunus-([a-z0-9]+(?:-[a-z0-9]+)*?)-(rootfs|sdcard|update)\.(.+)$/;
const IMMUTABLE = "public, max-age=31536000, immutable";
const PTR_CACHE = "public, max-age=60";

const UA = { "User-Agent": "taunus-ota-mirror" };
const WEB = `https://github.com/${REPO}/releases`;

// The newest release and its files, without GitHub's API: that is rate limited per address, and
// Workers share theirs. releases/latest redirects to the tag; the release lists its own files
// ("<size> <name>" lines, release.yml).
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
  const lines = (await list.text()).split("\n").map((line) => line.trim()).filter(Boolean);
  return { tag: decodeURIComponent(tag), assets: lines.map((line) => parseAsset(line, base)) };
}

// A name becomes part of a URL and of an R2 key: no slashes.
function parseAsset(line, base) {
  const m = /^(\d+) ([^ /]+)$/.exec(line);
  if (!m) throw new Error(`file list: bad line ${JSON.stringify(line)}`);
  const [, size, name] = m;
  return { name, size: Number(size), url: base + name };
}

// Copy one asset GitHub -> R2 unless already there with the right size. The bytes must not pass
// through JavaScript (a release is gigabytes, CPU time is limited): the body is piped into R2,
// which checks the sha256 itself.
async function copyAsset(env, key, a, sha256) {
  const have = await env.BUCKET.head(key);
  if (have && have.size === a.size) return false;
  const r = await fetch(a.url, { headers: UA });
  if (!r.ok) throw new Error(`${a.name}: GitHub ${r.status}`);
  const httpMetadata = { cacheControl: IMMUTABLE, contentType: "application/octet-stream" };
  const opts = { httpMetadata };
  if (sha256) opts.sha256 = sha256;
  // fails if the body is shorter or longer than the release says
  await env.BUCKET.put(key, r.body.pipeThrough(new FixedLengthStream(a.size)), opts);
  return true;
}

// The checksum released next to an image.
async function checksum(assets, a) {
  const s = assets.find((x) => x.name === a.name + ".sha256");
  if (!a.name.endsWith(".img.gz") || !s) return null;
  const r = await fetch(s.url, { headers: UA });
  const hex = r.ok ? (await r.text()).trim().split(/\s+/)[0] : "";
  if (!/^[0-9a-f]{64}$/.test(hex)) throw new Error(`${s.name}: no checksum`);
  return hex;
}

async function text(env, key) {
  const o = await env.BUCKET.get(key);
  return o ? await o.text() : null;
}

function assetsByDevice(assets) {
  const devices = {};
  for (const a of assets) {
    const m = ASSET.exec(a.name);
    if (m) (devices[m[1]] ||= []).push(a);
  }
  return devices;
}

// Images and checksums first, manifest and signature last.
function copyRank(name) {
  if (name.endsWith(".img.gz")) return 0;
  if (name.endsWith(".sha256")) return 1;
  if (name.endsWith("update.json")) return 3;
  if (name.endsWith(".sig")) return 4;
  return 2;
}

async function copyDevice(env, base, assets, log) {
  const ordered = [...assets].sort((x, y) => copyRank(x.name) - copyRank(y.name));
  for (const a of ordered) {
    const key = base + a.name;
    const copied = await copyAsset(env, key, a, await checksum(assets, a));
    log.push(`${key} ${copied ? "copied" : "present"}`);
  }
}

// Switch <device>/stable to the release's manifest, only ever forward. Returns the log line.
async function movePointer(env, dev, base, assets) {
  const man = assets.find((x) => x.name === `taunus-${dev}-update.json`);
  const sig = assets.find((x) => x.name === `taunus-${dev}-update.json.sig`);
  if (!man || !sig) return `${dev}: no manifest, pointers left alone`;
  const manifest = JSON.parse(await text(env, base + man.name));
  if (manifest.device !== dev) {
    throw new Error(`${dev}: manifest names device ${manifest.device}`);
  }
  if (typeof manifest.build !== "string" || !manifest.build) {
    throw new Error(`${dev}: manifest has no build`);
  }
  const latest = `${dev}/stable/latest.json`;
  const current = await text(env, latest);
  const currentBuild = current ? JSON.parse(current).build : "";
  if (!(manifest.build > currentBuild)) {
    return `${dev}: pointer stays (${currentBuild} >= ${manifest.build})`;
  }
  const manifestBody = await env.BUCKET.get(base + man.name);
  const signatureBody = await env.BUCKET.get(base + sig.name);
  await putPointer(env, latest, manifestBody, "application/json");
  await putPointer(env, `${latest}.sig`, signatureBody, "text/plain");
  return `${dev}: pointer -> ${manifest.build}`;
}

async function putPointer(env, key, object, contentType) {
  const httpMetadata = { cacheControl: PTR_CACHE, contentType };
  await env.BUCKET.put(key, await object.arrayBuffer(), { httpMetadata });
}

async function sync(env) {
  const rel = await latestRelease();
  if (!rel) return ["no release to mirror"];
  const log = [`release ${rel.tag}`];
  for (const [dev, assets] of Object.entries(assetsByDevice(rel.assets))) {
    const base = `${dev}/releases/${rel.tag}/`;
    await copyDevice(env, base, assets, log);
    log.push(await movePointer(env, dev, base, assets));
  }
  return log;
}

export default {
  // cron only: no HTTP entry point, no secrets
  async scheduled(_ev, env) {
    try {
      console.log((await sync(env)).join("\n"));
    } catch (e) {
      console.error(String(e));
      throw e;
    }
  },
};
