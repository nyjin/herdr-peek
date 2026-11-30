#!/bin/sh
# For maintainers bumping a diagram renderer's pin (src/services/renderers.rs): for each package of the table, its
# latest version on npm, and the sha256 and size of each pinned file at that version, as jsDelivr serves them.
# `--current` prints the same for the pinned versions, to check the table against what jsDelivr serves.
set -eu
cd "$(dirname "$0")/.."
cdn="https://cdn.jsdelivr.net/npm"
table=src/services/renderers.rs
current=no
[ "${1:-}" = --current ] && current=yes
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
# every pinned file as `<package>@<version>/<path>`: the literal ones, then KaTeX's fonts by name
{
  grep -oE '"(@[a-z0-9-]+/)?[a-z0-9-]+@[0-9.]+/[^"]*[^/"]"' "$table" | tr -d '"'
  katex=$(grep -oE '"katex@[0-9.]+/dist/fonts/"' "$table" | tr -d '"' | head -n 1)
  tr '\n' ' ' < "$table" | grep -oE 'katex_font!\( *"[A-Za-z0-9_-]+"' | grep -oE '"[^"]+"' | tr -d '"' |
    sed "s|^|$katex|; s|$|.woff2|"
} > "$tmp/pins"
for package in $(sed -E 's|^((@[^/]+/)?[^@]+)@.*|\1|' "$tmp/pins" | sort -u); do
  pinned=$(grep -m 1 "^$package@" "$tmp/pins" | sed -E "s|^$package@([0-9.]+)/.*|\1|")
  latest=$(curl -fsSL "$cdn/$package@latest/package.json" | sed -nE 's/^  "version": "([^"]+)".*/\1/p')
  version=$pinned
  [ "$current" = yes ] || version=$latest
  echo "$package: pinned $pinned, latest $latest"
  grep "^$package@" "$tmp/pins" | sed -E "s|^$package@[0-9.]+/||" | while read -r path; do
    curl -fsSL -o "$tmp/file" "$cdn/$package@$version/$path"
    sum=$(shasum -a 256 "$tmp/file" | cut -d ' ' -f 1)
    size=$(wc -c < "$tmp/file" | tr -d ' ')
    echo "  $package@$version/$path $sum $size"
  done
done
