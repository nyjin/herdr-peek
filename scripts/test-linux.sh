#!/usr/bin/env bash
# `cargo test` on Linux: `scripts/test-linux.sh [cargo test args…]`, in the image `scripts/linux-test.Dockerfile`
# describes (`rust:1-bookworm` with Chromium, CJK fonts, Xvfb and xclip), on the current Docker context (`docker context
# ls`). The arguments go to `cargo test` as they are (`--test main_loop`, a filter). Prints the test summary; on failure the whole output, and exits non-zero.
#
# The image is tagged `peek-linux-test:<hash of the Dockerfile>` and built only when no image has that tag, so it is
# built again exactly when the Dockerfile changed.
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

dockerfile="$top/scripts/linux-test.Dockerfile"
image="peek-linux-test:$(git hash-object "$dockerfile" | cut -c1-12)"
if ! docker image inspect "$image" >/dev/null 2>&1; then
    echo "test-linux: building $image" >&2
    docker build -q -t "$image" -f "$dockerfile" "$top/scripts" >/dev/null
fi

# The diagram tests' renderer cache and whether a missing one fails, passed on when set: the cache must lie in a
# mounted checkout (under its `target/`, say).
envs=()
for var in PEEK_TEST_RENDERERS PEEK_TESTS_REQUIRE_RENDERERS; do
    if [ -n "${!var:-}" ]; then
        envs+=(-e "$var=${!var}")
    fi
done

volume="peek-target-$(printf '%s' "${top##*/}" | tr -c 'A-Za-z0-9_.-' '-')"

log=$(mktemp "${TMPDIR:-/tmp}/peek-test-linux.XXXXXX")
trap 'rm -f "$log"' EXIT

status=0
# cargo's stderr (`Running ...`) joins its stdout inside the container: Docker carries the two streams apart, and
# merged here they can split a `test result:` line, which the total below would then miss.
docker run --rm \
    "${mounts[@]}" \
    ${envs[@]+"${envs[@]}"} \
    -v "$volume:/target" \
    -v peek-cargo:/usr/local/cargo/registry \
    -e CARGO_TARGET_DIR=/target \
    -w "$top" \
    "$image" \
    sh -c 'git config --global --add safe.directory "*" && cargo test --color never "$@" 2>&1' test-linux "$@" \
    >"$log" 2>&1 || status=$?

if [ "$status" -ne 0 ]; then
    cat "$log"
    echo "test-linux: failed (exit $status)" >&2
    exit "$status"
fi

grep -E '^(warning|test result:)' "$log" || true
awk '/^test result:/ { p += $4; f += $6; i += $8 } END { printf "test-linux: %d passed, %d failed, %d ignored\n", p, f, i }' "$log"
