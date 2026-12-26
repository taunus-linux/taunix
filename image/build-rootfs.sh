#!/usr/bin/env bash
# Build a minimal graphical Alpine Linux (aarch64) root filesystem image for one device
# (DEVICE, default athena: Echo Show 8 2nd gen, on TECHO5's mainline 6.18 kernel). The image carries
# that device's profile (devices/$DEVICE/device.toml -> /usr/share/taunus/device.toml) and its
# overlay; everything else is the same for every device.
#
# Rootless: runs inside a user namespace (unshare --map-auto) so file owners in
# the image are right, and uses the x86_64 apk.static with --arch aarch64.
# Package install scripts can't run here (no binfmt), so they are deferred:
# the .apk files stay in /var/cache/apk and the first boot (taunus-firstboot,
# system/services) runs the scripts natively, then `apk fix` to
# correct owners of files belonging to the system groups they create.
#
# Usage: BUILD_TYPE=release|debug DEVICE=<id>
#          build-rootfs.sh [-o out.img] [-k ssh_pubkey] [-w workdir]
# Normally run through cargo xtask rootfs (BUILD_TYPE from build.conf, release when unset).
# Release images: no SSH, no setuid su (busybox-suid), no login on the USB serial console.
# Debug images: SSH with your key (-k), su, root autologin on the USB serial console (ttyGS0).
# Output: ext4 image, sized to content (+ headroom); first boot grows it to
# fill the system partition.
set -euo pipefail

ALPINE_BRANCH=v3.24
ALPINE_VER=3.24.4
MINIROOTFS_SHA256=4b14c18f7e90a063b61462ea1462a5732c154bf6adad594974fe6487cd98a8de
MIRROR=https://dl-cdn.alpinelinux.org/alpine

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$HERE")
WORK=${WORK:-$ROOT/work/rootfs-build}
# the built programs and downloads (cargo xtask ui / tdt)
STAGE=${STAGE:-$ROOT/work/stage}
OUT=$WORK/taunus.img
PUBKEY=${PUBKEY:-$HOME/.ssh/id_ed25519.pub}
BUILD_TYPE=${BUILD_TYPE:-release}
DEVICE=${DEVICE:-athena}
while getopts o:k:w: o; do case $o in
	o) OUT=$OPTARG ;; k) PUBKEY=$OPTARG ;; w) WORK=$OPTARG ;; *) exit 2 ;; esac; done
case $BUILD_TYPE in
	release|debug) ;;
	*) echo "BUILD_TYPE must be release or debug, not '$BUILD_TYPE'" >&2; exit 2 ;;
esac
PROFILE=$ROOT/devices/$DEVICE/device.toml
# a device can extend another (devices/<id>/extends): its overlay and packages apply first
PARENT=$(cat "$ROOT/devices/$DEVICE/extends" 2>/dev/null || true)
DEVDIRS="${PARENT:+$ROOT/devices/$PARENT }$ROOT/devices/$DEVICE"
[ -f "$PROFILE" ] || { echo "no device profile $PROFILE (DEVICE=$DEVICE)" >&2; exit 2; }
[ -d "$STAGE" ] || { echo "no built programs in $STAGE (run cargo xtask rootfs)" >&2; exit 2; }
# the root filesystem's label (the device's fstab mounts it by label)
ROOT_LABEL=$(sed -n 's/^root_label *= *"\(.*\)".*/\1/p' "$PROFILE")
[ -n "$ROOT_LABEL" ] || { echo "$PROFILE: no storage.root_label" >&2; exit 2; }

# package list: packages.txt
# (# comments; a line tagged @debug / @release only goes into that build type)
PACKAGE_FILES=("$HERE/packages.txt")
for d in $DEVDIRS; do [ ! -f "$d/packages.txt" ] || PACKAGE_FILES+=("$d/packages.txt"); done
mapfile -t PACKAGES < <(cat "${PACKAGE_FILES[@]}" | sed 's/#.*//' \
	| awk -v t="$BUILD_TYPE" '{
		k = 1; o = ""
		for (i = 1; i <= NF; i++) {
			if ($i == "@debug") k = k && t == "debug"
			else if ($i == "@release") k = k && t == "release"
			else o = o " " $i
		}
		if (k) print o
	}' \
	| tr -s ' \t' '\n' | grep .)

mkdir -p "$WORK/dl"
cd "$WORK"

"$HERE/fetch-alpine.sh" "$WORK/dl"

PUBKEY_TEXT=
TDT_PUBKEY=
TDT_HOST=$(hostname 2>/dev/null || echo build-host)
if [ "$BUILD_TYPE" != release ]; then
	PUBKEY_TEXT=$(cat "$PUBKEY")
	command -v tdt >/dev/null 2>&1 && TDT_PUBKEY=$(tdt key --hex 2>/dev/null || true)
fi
export DEVDIRS WORK OUT HERE ROOT STAGE ALPINE_BRANCH MIRROR PUBKEY_TEXT TDT_PUBKEY TDT_HOST \
	BUILD_ID BUILD_TYPE DEVICE ROOT_LABEL
export PKGS="${PACKAGES[*]}"

# Everything below runs as "root" in a user namespace.
exec unshare --map-auto --map-root-user --mount bash -euo pipefail -c '
R=$WORK/root
rm -rf "$R"; mkdir -p "$R"
tar -xzf "$WORK/dl/minirootfs.tar.gz" -C "$R"

printf "%s\n" "$MIRROR/$ALPINE_BRANCH/main" "$MIRROR/$ALPINE_BRANCH/community" \
	> "$R/etc/apk/repositories"
mkdir -p "$R/var/cache/apk"
ln -sfn /var/cache/apk "$R/etc/apk/cache"

# the packages are kept between builds (only new versions are downloaded);
# the image gets those it installs
C=$WORK/apk-cache
mkdir -p "$C"
"$WORK/dl/apk.static" --root "$R" --arch aarch64 --keys-dir "$R/etc/apk/keys" \
	--repositories-file "$R/etc/apk/repositories" --cache-dir "$C" \
	--no-progress update
"$WORK/dl/apk.static" --root "$R" --arch aarch64 --keys-dir "$R/etc/apk/keys" \
	--repositories-file "$R/etc/apk/repositories" --cache-dir "$C" \
	--no-scripts --no-progress add $PKGS
"$WORK/dl/apk.static" --root "$R" --arch aarch64 --keys-dir "$R/etc/apk/keys" \
	--repositories-file "$R/etc/apk/repositories" --cache-dir "$C" \
	--no-progress cache clean
cp -a "$C/." "$R/var/cache/apk/"

# rootfs/: our init, OpenRC services, configs; the built programs; then the files of the device
# (they may replace generic ones) and its profile, the only place the programs learn about the
# hardware
cp -a "$HERE/rootfs/." "$R/"
cp -a "$STAGE/." "$R/"
for d in $DEVDIRS; do
	[ ! -d "$d/overlay" ] || cp -a "$d/overlay/." "$R/"
done
install -D -m 644 "$ROOT/devices/$DEVICE/device.toml" "$R/usr/share/taunus/device.toml"
# the ringtones (res/ringtones): readable by everyone, whatever mode the files have here
mkdir -p "$R/usr/share/taunus/ringtones"
cp -R "$ROOT/res/ringtones/." "$R/usr/share/taunus/ringtones/"
rm -f "$R/usr/share/taunus/ringtones/.gitignore"
chmod -R u=rwX,go=rX "$R/usr/share/taunus/ringtones"
chown -R 0:0 "$R/init" "$R/etc" "$R/usr/local" 2>/dev/null || true
chmod 755 "$R/init" "$R/usr/local/sbin/"* "$R/etc/init.d/"* 2>/dev/null || true
# the browser engine and the WebKit processes it starts: executable but not readable by user
# programs, so the kernel makes them non-dumpable (no ptrace, no /proc/PID/mem): the saved logins in
# their memory stay theirs (taunus-keyd)
chmod 711 "$R/usr/local/bin/taunus-webview" \
	"$R"/usr/libexec/webkitgtk-6.0/WebKit*Process 2>/dev/null || true

# Wi-Fi firmware (athena: MT7663) also on the root,
# besides the boot ramdisk copy (from cargo xtask kernel)
if [ -d "$ROOT/devices/$DEVICE/kernel" ] && [ -d "$WORK/../kbuild/ramdisk-firmware" ]; then
	mkdir -p "$R/lib/firmware" && cp -a "$WORK/../kbuild/ramdisk-firmware/." "$R/lib/firmware/"
fi

if [ "$BUILD_TYPE" = debug ]; then
	# ssh: key only, for root
	mkdir -p "$R/root/.ssh"; chmod 700 "$R/root/.ssh"
	printf "%s\n" "$PUBKEY_TEXT" > "$R/root/.ssh/authorized_keys"
	chmod 600 "$R/root/.ssh/authorized_keys"
	# pre-authorize this computer for tdt
	# (seeded into /home/pad/.config/taunus/tdt-authorized on first boot)
	if [ -n "$TDT_PUBKEY" ]; then
		printf "%s %s\n" "$TDT_PUBKEY" "$TDT_HOST" > "$R/usr/local/share/taunus/tdt-debug-authorized"
		chmod 644 "$R/usr/local/share/taunus/tdt-debug-authorized"
	fi
	# USB serial console (CDC ACM on the micro-USB port): root shell for recovery
	echo "ttyGS0::respawn:/sbin/agetty --autologin root -L 115200 ttyGS0 vt100" >> "$R/etc/inittab"
else
	# no sshd (not installed), so no config for it;
	# tdtd is only started by taunus-shell in developer mode
	rm -rf "$R/etc/ssh" "$R/etc/init.d/tdtd"
	# nothing setuid may hand out root: busybox-suid is not installed (packages.txt)
	[ ! -e "$R/bin/bbsuid" ] || { echo "release image has /bin/bbsuid" >&2; exit 1; }
fi

echo "$DEVICE" > "$R/etc/hostname"
printf "127.0.0.1\tlocalhost %s\n::1\t\tlocalhost %s\n" "$DEVICE" "$DEVICE" > "$R/etc/hosts"
touch "$R/etc/.firstboot"
echo "${BUILD_ID:-unknown}" > "$R/etc/taunus-build"

# image: content + 400 MiB headroom (first boot grows it to the partition)
used=$(du -sm "$R" | cut -f1)
size=$(( used + 400 ))
rm -f "$OUT"
mkfs.ext4 -q -F -L "$ROOT_LABEL" -E root_owner=0:0 -d "$R" "$OUT" "${size}M"
echo "image: $OUT (${size} MiB, content ${used} MiB)"
'
