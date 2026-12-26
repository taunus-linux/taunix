#!/bin/sh
# Builds and runs the three parity apps against the deterministic mock clockd, then diffs their
# output and the wire traffic the mock saw. Exit 0 when all three match.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
cd "$here"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export XDG_RUNTIME_DIR="$work"
sock="$work/taunus-clockd.sock"
mock="rust/target/release/mock-clockd"

echo "building..."
( cd rust && cargo build --release -q )
# dotnet prints its errors on stdout: not discarded
( cd csharp && dotnet build -c Release -v quiet --nologo )

run() { # <name> <wirelog> <command...>
  name=$1; wire=$2; shift 2
  rm -f "$sock"
  "$mock" "$sock" "$wire" &
  m=$!
  while [ ! -S "$sock" ]; do sleep 0.05; done
  "$@" > "$work/out-$name.txt"
  wait "$m"
}

run rust   "$work/wire-rust.txt"   rust/target/release/app "$sock"
run csharp  "$work/wire-csharp.txt" dotnet csharp/bin/Release/net10.0/Parity.dll
run ruby    "$work/wire-ruby.txt"   ruby -I"$here/../../ruby/lib" ruby/app.rb

echo
echo "=== output (rust) ==="
cat "$work/out-rust.txt"
echo
ok=0
for other in csharp ruby; do
  if diff -u "$work/out-rust.txt" "$work/out-$other.txt" >/dev/null; then
    echo "output: rust == $other  OK"
  else
    echo "output: rust != $other  DIFF:"
    diff -u "$work/out-rust.txt" "$work/out-$other.txt" || true
    ok=1
  fi
done
echo
for other in csharp ruby; do
  if diff -u "$work/wire-rust.txt" "$work/wire-$other.txt" >/dev/null; then
    echo "wire:   rust == $other  OK"
  else
    echo "wire:   rust != $other  (requests differ in bytes/order):"
    diff -u "$work/wire-rust.txt" "$work/wire-$other.txt" || true
  fi
done
exit $ok
