# Over-the-air updates

How a device gets a new system image from `https://updates.taunus-linux.org`. Three parts; this file is the contract
between them.

    GitHub release  ──(mirror, Cloudflare)──►  R2 bucket  ◄──(HTTPS)──  taunus-updated on the device
    (built and signed by CI)                   updates.taunus-linux.org   (verifies, installs with taunus-flash)

## 1. The release (GitHub Actions, `.github/workflows/release.yml`)

A release (a `v*` tag, published, not a draft or prerelease) carries, per device `<device>` (`athena`, `tabs6lite`,
`rpi4`, `rpi4-touch`):

| Asset | What |
|---|---|
| `taunus-<device>-rootfs.img.gz` | the root filesystem (athena, tabs6lite) |
| `taunus-<device>-sdcard.img.gz` | the whole SD card image (rpi4, rpi4-touch; fresh installs only) |
| `taunus-<device>-*.img.gz.sha256` | `sha256sum` line of the `.gz` |
| `taunus-<device>-rootfs.build` | the build id (`20261202-175443-release`) |
| `taunus-<device>-update.json` | the **manifest** (below) |
| `taunus-<device>-update.json.sig` | its signature (base64) |

and once per release `taunus-release-files.txt`: a `<size> <name>` line for every other asset (what the mirror copies).

Release builds only. Debug images hold keys and are never published.

### The manifest (`update.json`, format 1)

```json
{
  "format": 1,
  "device": "athena",
  "channel": "stable",
  "version": "v0.2.0",
  "build": "20261202-175443-release",
  "released": "2026-12-02T20:00:00Z",
  "image": {
    "kind": "rootfs",
    "file": "taunus-athena-rootfs.img.gz",
    "size": 1100000000,
    "sha256": "<sha256 of the .gz file>",
    "image_sha256": "<sha256 of the uncompressed image, what taunus-flash checks>"
  }
}
```

`file` is a file name, never a URL: the client finds it at `<base>/<device>/releases/<version>/<file>`.

### The signature

`update.json.sig` is base64 of the raw 64 byte **ed25519** signature over the **exact bytes** of `update.json` (no
canonical form to agree on). The private key is the GitHub secret `OTA_SIGNING_KEY` (PEM, PKCS#8):

    openssl pkeyutl -sign -inkey key.pem -rawin -in update.json -out update.sig && base64 -w0 update.sig

The public key (raw 32 bytes, base64) is `image/rootfs/usr/share/taunus/update-key.pub`; it is in every image.
Nothing but CI holds the private key: **the mirror and the CDN never sign anything**, they only copy bytes.

## 2. The mirror (Cloudflare, `tools/ota-mirror/`)

A scheduled Cloudflare Worker copies the newest GitHub release (`github.com/…/releases/latest`: published, not draft,
not prerelease; never GitHub's API, which rate limits the addresses Workers share) for **every device** into an R2 bucket served at `https://updates.taunus-linux.org`. Layout:

    <device>/releases/<version>/<asset name>     every asset of the release, as named above. Immutable. Never deleted.
    <device>/stable/latest.json                  a copy of that release's update.json   (short cache, ≤ 60 s)
    <device>/stable/latest.json.sig              a copy of its signature                 (same)

- `latest.json` and its `.sig` are switched **last**, after that device's image and checksum are fully in the
  bucket, and only to a release newer than the one they point to now (`build` is greater). A half-copied release is
  never visible to devices.
- Older releases stay forever (cheap: no egress cost); only the pointers move.
- Every object is stored byte for byte. Images carry `Cache-Control: public, max-age=31536000, immutable`.
- A release without a manifest (older layout) is mirrored, and its pointers are left alone.

## 3. The device (`system/updated`, Settings › About)

`taunus-updated` (root, OpenRC) fetches `<base>/<device>/stable/latest.json` and `.sig`, verifies the signature with
the baked-in key, refuses anything not newer than the running build (no downgrades) or for another device or build
type, downloads the image to `/data/update` (root only), checks both checksums, writes what `taunus-flash` expects
and runs it. Settings talks to it over `/run/taunus-updated.sock` (JSON lines).
