#!/usr/bin/env bash
# Build TECHO5's mainline athena kernel with clang on all cores.
# Prints progress (TECHO5's script runs make -s) and stops once the boot image
# passes check-boot, skipping its slow single-threaded GPL source tarball step.
# usage: build-kernel.sh <techo5 checkout> [workdir]
set -uo pipefail
T5=${1:?techo5 checkout}
export LLVM=1 JOBS=${JOBS:-$(nproc)}
export WORK=${2:-$(readlink -f "$(dirname "$0")/../../../work")/kbuild}
LOG=$WORK/build.log
mkdir -p "$WORK"; : > "$LOG"
echo "building on $JOBS cores in $WORK (log: $LOG)"

# our additions (kernel.fragment) go into TECHO5's defconfig; olddefconfig in
# build.sh resolves their dependencies. Idempotent: replaces any earlier copy.
DEFCONFIG=$T5/tools/linux/athena/kernel/athena_defconfig
FRAG=$(dirname "$0")/kernel.fragment
# without both, the append below would leave a defconfig of the fragment alone
[ -f "$DEFCONFIG" ] && [ -f "$FRAG" ] || { echo "missing $DEFCONFIG or $FRAG" >&2; exit 1; }
# (the marker was "macropad kernel.fragment" before)
sed -i '/^# --- \(macropad\|taunus\) kernel.fragment ---$/,$d' "$DEFCONFIG"
while IFS= read -r l; do
	case $l in
	CONFIG_*=*|"# CONFIG_"*" is not set")
		sed -i "/^${l%%=*}=/d; /^# ${l%%=*} is not set/d" "$DEFCONFIG" ;;
	esac
done < <(grep -E '^(CONFIG_|# CONFIG_)' "$FRAG" |
	sed -E 's/^# (CONFIG_[A-Z0-9_]+) is not set/\1=n/')
{ echo '# --- taunus kernel.fragment ---'; grep -E '^(CONFIG_|# CONFIG_)' "$FRAG"; } >> "$DEFCONFIG"

setsid bash "$T5/tools/linux/athena/kernel/build.sh" > "$LOG" 2>&1 &
pid=$!
start=$SECONDS
while kill -0 "$pid" 2>/dev/null; do
	if grep -q '^OK: .*boot-athena.img' "$LOG"; then
		kill -- -"$pid" 2>/dev/null
		rm -f "$WORK/out/"*.part
		grep -E '^(kernel\+dtb|OK:)' "$LOG"
		echo "done in $((SECONDS - start))s: $WORK/out/boot-athena.img"
		exit 0
	fi
	objs=$(find "$WORK/linux-6.18.56" -name '*.o' 2>/dev/null | wc -l)
	echo "$((SECONDS - start))s  $objs objects  $(tail -1 "$LOG" | cut -c1-80)"
	sleep 5
done
wait "$pid"; rc=$?
tail -20 "$LOG"
echo "build.sh exited $rc before the boot image was ready" >&2
exit 1
