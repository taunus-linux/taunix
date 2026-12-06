#!/usr/bin/env bash
# aarch64 Alpine sysroot for cross-linking the Rust UI (apps, session, system) against musl, dynamically.
# Uses the minirootfs + x86_64 apk.static of build-rootfs.sh (fetch-alpine.sh downloads them when missing).
#
#   image/build-sysroot.sh        -> work/sysroot-aarch64 (cargo xtask ui runs it when it is missing)
#
# Only libc + the C runtime are needed at link time: EGL, wayland, xkbcommon and fontconfig are loaded
# at runtime (dlopen); fontconfig is linked (fontique needs it), libxkbcommon too (smithay, taunus-browser).
# bluez-dev and libldac-dev: the LDAC decoder plugin for PipeWire (tools/xtask/src/ldac.rs). Rebuild when the Alpine
# branch changes.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
BASE=$(readlink -f "$HERE/../work")
DL=$BASE/rootfs-build/dl
SYSROOT=$BASE/sysroot-aarch64
ALPINE_BRANCH=$(sed -n 's/^ALPINE_BRANCH=//p' "$HERE/build-rootfs.sh")
MIRROR=https://dl-cdn.alpinelinux.org/alpine
"$HERE/fetch-alpine.sh" "$DL"
export DL SYSROOT ALPINE_BRANCH MIRROR
exec unshare --map-auto --map-root-user --mount bash -euo pipefail -c '
R=$SYSROOT
rm -rf "$R"; mkdir -p "$R"
tar -xzf "$DL/minirootfs.tar.gz" -C "$R"
printf "%s\n" "$MIRROR/$ALPINE_BRANCH/main" "$MIRROR/$ALPINE_BRANCH/community" > "$R/etc/apk/repositories"
apk() { "$DL/apk.static" --root "$R" --arch aarch64 --keys-dir "$R/etc/apk/keys" \
	--repositories-file "$R/etc/apk/repositories" --no-progress "$@"; }
apk update
apk add --no-scripts musl-dev gcc libgcc fontconfig-dev vosk-api vosk-api-dev espeak-ng-dev libstdc++ libxkbcommon-dev \
	bluez-dev libldac-dev
echo "sysroot: $R"
'
