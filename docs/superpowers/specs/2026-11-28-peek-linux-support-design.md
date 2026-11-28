# peek on Linux (draft design)

Date: 2026-11-28. Status: **draft**. It collects the requirements and facts known so far, so the Linux work can
start from here. It has not been brainstormed or approved yet; continue from "Open decisions".

## Where this sits

The user's order of work: … → Linux support → engine trials → push main. Linux support starts after the PR links
work (`docs/superpowers/plans/2026-11-28-peek-pr-links-in-browser.md`) lands.

The layered-core project (`2026-11-21-peek-layered-core-design.md`) prepared for this: "A Linux backend comes after
this project, as its own project. This design only has to make that backend a matter of writing adapters."

## Intent

peek runs on Linux as it does on macOS: a file or link selected or Ctrl+clicked in a herdr pane, rendered by a web
engine and shown in the pane beside it with Kitty graphics. Targets, from the layered-core design:

- a Linux desktop;
- WSL2: herdr and peek run in WSL, shown in WezTerm on Windows.

## Requirements so far

1. **Releases carry the Linux build** (the user, 2026-11-28). When a push to main makes a release, the Linux binary
   is built and published in the same GitHub release as the macOS one, with its SHA-256.
   - It follows that the Linux tests pass before the release is made. Today nothing tests Linux on a push to main.
2. **The traits assume nothing only a native desktop has** (layered-core design):
   - no clipboard change counter (a WSL adapter compares contents or watches the Windows clipboard);
   - no running keyring (the PR links work removes the token store, so this need goes away);
   - `open` may not reach the user's browser (in WSL, `wslview` or `explorer.exe` through `$PEEK_OPEN` or an
     adapter).
3. **Snapshots take a rectangle inside the view's frame.** An engine that cannot snapshot a rectangle crops the
   visible snapshot (WebKitGTK can only snapshot the visible area or the whole document).

## What exists today

- **Builds and tests:**
  - Everything but `src/mac/` builds and tests on Linux.
  - `scripts/test-linux.sh` runs `cargo test` in `rust:1-bookworm` on the `colima` Docker context, with one build
    volume per checkout.
  - CI (`.github/workflows/check.yml`) runs `cargo test` on `ubuntu-latest` and `macos-latest` for branches and pull
    requests only, not on pushes to main.
- **Off macOS, `src/main.rs` refuses** the viewer ("the viewer needs macOS"), the clipboard watcher and the token
  store.
- **Linux adapters to write** for the traits in `src/base/platform.rs`:
  - `WebView`: load, eval, frame, zoom, snapshot;
  - `MainLoop`;
  - `System`: `SystemValues` (screen scales, start `dpr`, dark appearance, double-click time) and local time;
  - `Clipboard`: change detection, text, copy text, copy PNG.

  `Tty`, `ImageTransport` (`src/unix/`), `FileWatch` and `Opener` (`src/portable/`) already build on Linux.
  `TokenStore` goes away with the PR links work.
- **macOS-specific sources of values:**
  - the screen scales come from NSScreen;
  - Ghostty's font families and font size come from `ghostty +show-config`, read only when `GHOSTTY_BIN_DIR` is set
    (Ghostty sets it). In WezTerm on Windows it is not set; how the start scale behaves without the font size must be
    checked.
- **The release is macOS-only:**
  - `.github/workflows/release.yml` runs on `macos-latest`: `cargo test`, then semantic-release.
  - `scripts/set-version.sh` writes the version, then refuses anything but Darwin-arm64 and builds
    `dist/peek-macos-aarch64` and its SHA-256. The build also updates `Cargo.lock`, which the release commit carries.
  - `.releaserc.json` publishes those two files.
  - `herdr-plugin.toml` says `platforms = ["macos"]`.
  - `bin/peek` runs the checkout's `target/release/peek`; downloading the release binary is future work.

## Release pipeline: proposal (not decided)

Three jobs on a push to main:

1. **`test-linux`** (`ubuntu-latest`): `cargo test`.
2. **`release`** (`macos-latest`, needs `test-linux`): as today. It runs `cargo test` and semantic-release, which
   writes the version, builds the macOS asset, commits, tags and publishes. It reports whether a release was made
   and its tag, for example through a `successCmd` that writes to `$GITHUB_OUTPUT`.
3. **`linux-asset`** (Linux, needs `release`, only when a release was made):
   - checks out the tag, where `Cargo.toml` and `Cargo.lock` already hold the version;
   - builds the release binary;
   - uploads `peek-linux-x86_64` and its `.sha256` with `gh release upload`.

`scripts/set-version.sh` keeps building the macOS asset; the Linux build gets its own script or a platform
argument.

| | Approach | Trade-off |
|---|---|---|
| A | The Linux asset is uploaded after the release (above) | Small change to today's flow. If the Linux build fails, the release exists with the macOS asset only until the job is re-run |
| B | Build every platform first (version from a semantic-release dry run), then publish once with all assets | Every release is complete or none is. More moving parts: the version is decided twice and the binaries pass between jobs as artifacts |

The proposal is A.

## Open decisions

1. **The web engine** (the engine trials): WebKitGTK (or WPE), Chrome over CDP, or another. It decides the build:
   - WebKitGTK links against the system's `libwebkit2gtk` (4.0 or 4.1) and glibc, so the binary is tied to the
     distribution it was built on, and the build host must be the oldest one supported;
   - CDP has no link-time dependency but needs a browser installed at run time.
2. **Architectures:** x86_64 only (WSL2 is usually x86_64), or aarch64 too (GitHub's arm64 Linux runners).
3. **Whether the published binary is used:** `bin/peek` downloads the release binary (for macOS too), or users keep
   building in the checkout.
4. **Asset names:** proposal `peek-linux-x86_64`, after `peek-macos-aarch64`.
5. **Clipboard:** X11, Wayland and WSL. Select to open reads the clipboard herdr's `copy_on_select` writes, which
   needs change detection without a counter.
6. **System values on Linux and in WSL:** screen scales, dark appearance, double-click time.
7. **`herdr-plugin.toml`:** add Linux to `platforms` with the value herdr accepts.

## Next step

Brainstorm this design with the user once the PR links work has landed, settle the open decisions, and write the
plan under `docs/superpowers/plans/`.
