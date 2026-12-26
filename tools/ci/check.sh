#!/bin/sh
# What GitHub Actions runs (.github/workflows/build.yml), in an Alpine container of the device's
# branch on arm64: every device program type-checked in both build types, and all tests (not tdt).
# Fails on any warning (compiler, Slint, build scripts, linker). On an arm64 machine:
#   docker run --rm -v "$PWD:/src" -v taunus-ci:/cache -w /src alpine:3.24 tools/ci/check.sh
# The repository is only read; everything built goes to /cache.
set -eu
RUST=1.95.0 # the compiler warnings are checked against; raise it deliberately
CACHE=${CACHE:-/cache}

if [ "$(id -u)" = 0 ]; then
	# the libraries of image/build-sysroot.sh, plus what building and the tests need
	# (llvm: llvm-ar, .cargo/config.toml)
	apk add --no-progress -q build-base clang lld llvm pkgconf rustup bash binutils e2fsprogs \
		musl-dev fontconfig-dev vosk-api vosk-api-dev espeak-ng-dev libstdc++ libxkbcommon-dev \
		font-dejavu font-noto-emoji protoc
	# build as a normal user (some tests expect file permissions to hold), the one who owns the cache
	uid=$(stat -c %u "$CACHE")
	[ "$uid" != 0 ] || uid=1000
	adduser -D -u "$uid" ci
	# `work` (a link to the build directory of the developer's machine) leads into the container,
	# and the sysroot below it is the container itself: .cargo/config.toml and the build scripts
	# apply as they are
	work=$(readlink work)
	mkdir -p "$work"
	ln -s / "$work/sysroot-aarch64"
	chown -R ci "$work" "$CACHE"
	exec su ci -c "CACHE='$CACHE' '$0'"
fi

export RUSTUP_HOME="$CACHE/rustup" CARGO_HOME="$CACHE/cargo"
export CARGO_TERM_COLOR=never CARGO_INCREMENTAL=0
export PATH="$CARGO_HOME/bin:$PATH"
[ -x "$CARGO_HOME/bin/cargo" ] ||
	rustup-init -y -q --no-modify-path --profile minimal --default-toolchain "$RUST"
rustup toolchain install "$RUST" --profile minimal
rustup default "$RUST"
# on arm64, .cargo/config.toml links dynamically as for the device; elsewhere (a run on a PC) it has
# to be said
case $(rustc -vV) in
*'host: x86_64'*)
	export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS='-C target-feature=-crt-static'
	;;
esac

warned=
# Run a build; remember it when it printed a warning (cargo repeats the warnings of cached crates).
strict() {
	echo "== $*"
	set -o pipefail
	"$@" 2>&1 | tee "$CACHE/step.log"
	if grep -q '^warning' "$CACHE/step.log"; then
		warned="$warned
  $*"
	fi
}

# ---- device programs and their tests (the root workspace)
export CARGO_TARGET_DIR="$CACHE/target/ui"
shot=taunus-settings/shot,taunus-browser/shot,taunus-calendar/shot
# The two build types are only type-checked (compile errors and warnings show without code
# generation, and early); the tests build and link every program once. Profile `ci`: Cargo.toml.
# release (Google sign-in left out, as without a client in build.conf)
strict cargo check --profile ci --locked --workspace --features taunus-settings/no-google
# debug, with Google sign-in compiled in (a stand-in client: CI has no secrets)
strict env TAUNUS_GOOGLE_CLIENT_ID=ci TAUNUS_GOOGLE_CLIENT_SECRET=ci \
	cargo check --profile ci --locked --workspace --features taunus-core/debug-build
strict cargo test --profile ci --locked --workspace --features "$shot" --no-run
echo "== tests"
cargo test --profile ci --locked --workspace --features "$shot"

# tdt is not built here: its .cargo/config.toml cross-links from a PC with bare rust-lld

# ---- Quick Share (the submodule third_party/ldrop, a workspace of its own)
export CARGO_TARGET_DIR="$CACHE/target/ldrop"
cd third_party/ldrop
strict cargo build --release --locked -p ldropd -p ldrop-cli
cd ../..

# ---- the build tool
export CARGO_TARGET_DIR="$CACHE/target/xtask"
cd tools/xtask
strict cargo test --release --locked --no-run
cargo test --release --locked

if [ -n "$warned" ]; then
	echo "error: warnings (see above) in:$warned" >&2
	exit 1
fi
echo "== no warnings"
