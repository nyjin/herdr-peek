#!/usr/bin/env bash
# Runs `cmd` (the rest of the arguments, one shell line) in the Linux test image (`scripts/linux-test.Dockerfile`), on
# the `colima` Docker context, with the checkout mounted read-only as `scripts/test-linux.sh` mounts it, the same
# build volume, and a 1 GiB `/dev/shm` (Chrome and the viewer's tiles share it; Docker's default is 64 MiB).
#   evals/linux-pty/docker.sh 'cargo build --release'
#   evals/linux-pty/docker.sh 'python3 evals/linux-pty/pty_run.py ...'
set -euo pipefail
top=$(git rev-parse --show-toplevel)
common=$(cd "$top" && cd "$(git rev-parse --git-common-dir)" && pwd)
main=$(dirname "$common")
mounts=(-v "${main}:${main}:ro")
case "$top" in
    "$main" | "$main"/*) ;;
    *) mounts+=(-v "${top}:${top}:ro") ;;
esac
image="peek-linux-test:$(git hash-object "$top/scripts/linux-test.Dockerfile" | cut -c1-12)"
volume="peek-target-$(printf '%s' "${top##*/}" | tr -c 'A-Za-z0-9_.-' '-')"
docker --context colima run --rm --shm-size=1g \
    "${mounts[@]}" \
    -v "$volume:/target" \
    -v peek-cargo:/usr/local/cargo/registry \
    -e CARGO_TARGET_DIR=/target \
    -w "$top" \
    "$image" \
    bash -c 'git config --global --add safe.directory "*" && '"$1"
