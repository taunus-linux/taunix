#!/usr/bin/env bash
# Alpine minirootfs (aarch64) + the x86_64 apk.static into DIR, for build-rootfs.sh and
# build-sysroot.sh. The versions are the ones build-rootfs.sh names. Downloads only what is missing.
#
#   image/fetch-alpine.sh DIR
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
DIR=${1:?usage: fetch-alpine.sh DIR}
var() { sed -n "s/^$1=//p" "$HERE/build-rootfs.sh"; }
ALPINE_BRANCH=$(var ALPINE_BRANCH) ALPINE_VER=$(var ALPINE_VER)
MINIROOTFS_SHA256=$(var MINIROOTFS_SHA256) MIRROR=$(var MIRROR)
mkdir -p "$DIR"
cd "$DIR"

fetch() { # url file sha256|-
	if [ ! -f "$2" ]; then
		curl -fsSL --retry 3 -o "$2.part" "$1"
		mv "$2.part" "$2"
	fi
	[ "$3" = - ] || echo "$3  $2" | sha256sum -c --quiet -
}

fetch "$MIRROR/$ALPINE_BRANCH/releases/aarch64/alpine-minirootfs-$ALPINE_VER-aarch64.tar.gz" \
	minirootfs.tar.gz "$MINIROOTFS_SHA256"

# x86_64 apk.static, from the current apk-tools-static package of the same branch
if [ ! -x apk.static ]; then
	idx=$(curl -fsSL "$MIRROR/$ALPINE_BRANCH/main/x86_64/APKINDEX.tar.gz" | tar -xzO APKINDEX)
	ver=$(printf '%s\n' "$idx" | awk -v RS= '/\nP:apk-tools-static\n/' | sed -n 's/^V://p')
	fetch "$MIRROR/$ALPINE_BRANCH/main/x86_64/apk-tools-static-$ver.apk" apk-tools-static.apk -
	tar -xzf apk-tools-static.apk sbin/apk.static 2>/dev/null
	mv sbin/apk.static apk.static && rmdir sbin
fi
