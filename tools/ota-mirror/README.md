# ota-mirror

Cloudflare Worker that copies the newest GitHub release (`releases/latest`) of taunus-linux/taunix,
every device in it, into the R2 bucket `taunus-updates` (public at
https://updates.taunus-linux.org). Contract: `docs/OTA.md` section 2. It copies bytes only and holds
no signing key. It has **no HTTP entry point, no route, no workers.dev URL and no secrets**: only a
cron trigger (`*/10 * * * *`) starts it.

Layout: `<device>/releases/<version>/<asset>` (immutable, never deleted),
`<device>/stable/latest.json[.sig]` (60 s cache; switched last, only to a greater `build`; a release
without manifest leaves them alone). Idempotent: objects with the right size are skipped, a failed
run is retried by the next cron. Files are piped GitHub -> R2 without passing through JavaScript
(CPU limit); R2 refuses an image that does not match its `.sha256` asset.

Input: the release's `taunus-release-files.txt` (`<size> <name>` lines) and the files it names.
Output: the objects above and a log of what was copied. A run fails (and is logged) on a GitHub
error, a malformed file list or checksum, or a manifest that names another device or has no `build`;
the devices after the failing one are then not mirrored in that run.

Test (node, no network): `node --test tools/ota-mirror/worker.test.mjs`

## Setup (once; this is what was done, mostly through the API)

    # R2 enabled in the dashboard; then:
    POST /accounts/<id>/r2/buckets {"name":"taunus-updates"}
    POST /accounts/<id>/r2/buckets/taunus-updates/domains/custom
         {"domain":"updates.taunus-linux.org","zoneId":"<zone>","enabled":true}
    PUT  /accounts/<id>/workers/scripts/taunus-ota-mirror
         (multipart: metadata + worker.js; R2 binding BUCKET)
    PUT  /accounts/<id>/workers/scripts/taunus-ota-mirror/schedules   [{"cron":"*/10 * * * *"}]
    POST /accounts/<id>/workers/scripts/taunus-ota-mirror/subdomain
         {"enabled":false,"previews_enabled":false}

Same with wrangler: `wrangler deploy` in this directory (wrangler.jsonc has the binding, cron,
`workers_dev:false`). No r2.dev, no expiry lifecycle rules.

## Sync now (after a publish)

There is deliberately no HTTP trigger. The Cloudflare docs describe one-off scheduled invocations
only for local development (Local Explorer / `wrangler dev`), and no "run now" for the deployed
Worker was found, so use the API: set the schedule to every minute, wait for the run, set it back:

    PUT /accounts/<id>/workers/scripts/taunus-ota-mirror/schedules   [{"cron":"* * * * *"}]
    PUT /accounts/<id>/workers/scripts/taunus-ota-mirror/schedules   [{"cron":"*/10 * * * *"}]

Logs: dashboard > the Worker > Observability (or `wrangler tail taunus-ota-mirror`).

## Roll back

Copy an older `<device>/releases/<v>/...update.json` (+ `.sig`) over
`<device>/stable/latest.json[.sig]` (the Worker only moves pointers forward, so it does not undo
that until a newer build is released).

## Cost

R2: no egress fees; storage about $0.015/GB-month (about 1 GB per device and release). When nothing
is new, a cron run reads the release tag, the file list and each image's `.sha256` from github.com,
plus a few R2 objects.
