# The image `scripts/test-linux.sh` runs `cargo test` in: Rust on Debian bookworm, with what the Linux adapters need
# at test time: Debian's Chromium (the CDP engine's tests), CJK fonts (pages with Korean text), Xvfb and xclip (the
# X11 clipboard), and sway and wl-clipboard (a headless Wayland compositor with wlr-data-control, and `wl-copy`, for
# the Wayland clipboard). `test-linux.sh` tags it by a hash of this file and builds it only when the file changed.
FROM rust:1-bookworm
RUN apt-get update \
    && apt-get install -y --no-install-recommends chromium fonts-noto-cjk xvfb xclip sway wl-clipboard \
    && rm -rf /var/lib/apt/lists/*
