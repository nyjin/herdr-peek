#!/bin/sh
# The Linux release binary for <arch> (x86_64 or aarch64), for the GitHub release (.github/workflows/release.yml,
# job linux-assets): built here, on Linux on that arch, into dist/peek-linux-<arch> with its SHA-256 in
# dist/peek-linux-<arch>.sha256, in sha256sum's "<hash>  <file>" form, which bin/peek checks.
set -eu
arch="${1:-}"
case "$arch" in
  x86_64 | aarch64) ;;
  *) echo "usage: scripts/build-linux.sh x86_64|aarch64" >&2; exit 2 ;;
esac
[ "$(uname -s) $(uname -m)" = "Linux $arch" ] || {
  echo "the $arch binary is built on Linux $arch; this is $(uname -s) $(uname -m)" >&2
  exit 1
}
cd "$(dirname "$0")/.."
cargo build --release --locked
mkdir -p dist
cp "${CARGO_TARGET_DIR:-target}/release/peek" "dist/peek-linux-$arch"
(cd dist && sha256sum "peek-linux-$arch" > "peek-linux-$arch.sha256")
