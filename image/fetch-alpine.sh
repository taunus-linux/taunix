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

# x86_64 apk.static, from the current apk-tools-static package of the same branch. The package's
# version moves, so no checksum can be pinned: the program carries Alpine's signature, checked
# with the key from the (pinned) minirootfs before it is ever run.
if [ ! -x apk.static ]; then
	idx=$(curl -fsSL "$MIRROR/$ALPINE_BRANCH/main/x86_64/APKINDEX.tar.gz" | tar -xzO APKINDEX)
	ver=$(printf '%s\n' "$idx" | awk -v RS= '/\nP:apk-tools-static\n/' | sed -n 's/^V://p')
	rm -f apk-tools-static.apk
	fetch "$MIRROR/$ALPINE_BRANCH/main/x86_64/apk-tools-static-$ver.apk" apk-tools-static.apk -
	rm -rf verify && mkdir verify
	tar -xzf apk-tools-static.apk -C verify sbin 2>/dev/null
	tar -xzf minirootfs.tar.gz -C verify ./usr/share/apk/keys
	signed=(verify/sbin/apk.static.SIGN.RSA.sha256.*.rsa.pub)
	key=verify/usr/share/apk/keys/x86_64/${signed[0]##*.SIGN.RSA.sha256.}
	openssl dgst -sha256 -verify "$key" -signature "${signed[0]}" verify/sbin/apk.static >/dev/null ||
		{ echo "fetch-alpine: apk.static: bad or missing signature" >&2; exit 1; }
	mv verify/sbin/apk.static apk.static && rm -rf verify
fi
