#!/usr/bin/env bash
# `cargo test` on Linux: in `rust:1-bookworm` on the `colima` Docker context, named on the command so the current
# Docker context stays as it is. Prints the test summary; on failure the whole output, and exits non-zero.
#
# The repository's main checkout is mounted read-only at its own absolute path, so a worktree's `.git` file (an
# absolute path into the main checkout's `.git`) resolves inside the container. A worktree outside the main checkout
# is mounted the same way. Build output goes to a volume per checkout, `peek-target-<directory name>` (one volume for
# every worktree mixed their builds: a run could link another worktree's stale crate), the cargo registry to
# `peek-cargo`.
set -euo pipefail

top=$(git rev-parse --show-toplevel)
# The common dir is relative (`.git`) in the main checkout and absolute in a worktree.
common=$(cd "$top" && cd "$(git rev-parse --git-common-dir)" && pwd)
main=$(dirname "$common")

mounts=(-v "$main:$main:ro")
case "$top" in
    "$main" | "$main"/*) ;;
    *) mounts+=(-v "$top:$top:ro") ;;
esac

volume="peek-target-$(printf '%s' "${top##*/}" | tr -c 'A-Za-z0-9_.-' '-')"

log=$(mktemp "${TMPDIR:-/tmp}/peek-test-linux.XXXXXX")
trap 'rm -f "$log"' EXIT

status=0
# cargo's stderr (`Running ...`) joins its stdout inside the container: Docker carries the two streams apart, and
# merged here they can split a `test result:` line, which the total below would then miss.
docker --context colima run --rm \
    "${mounts[@]}" \
    -v "$volume:/target" \
    -v peek-cargo:/usr/local/cargo/registry \
    -e CARGO_TARGET_DIR=/target \
    -w "$top" \
    rust:1-bookworm \
    sh -c "git config --global --add safe.directory '*' && cargo test --color never 2>&1" >"$log" 2>&1 || status=$?

if [ "$status" -ne 0 ]; then
    cat "$log"
    echo "test-linux: failed (exit $status)" >&2
    exit "$status"
fi

grep -E '^(warning|test result:)' "$log" || true
awk '/^test result:/ { p += $4; f += $6; i += $8 } END { printf "test-linux: %d passed, %d failed, %d ignored\n", p, f, i }' "$log"
