# herdr-peek

peek, a herdr plugin: a file or link selected or Ctrl+clicked in a herdr pane, rendered by macOS's WebKit (headless
Chrome on Linux and in WSL) and shown in the pane beside it with Kitty graphics. One Rust crate; the repository root
is the plugin (`herdr-plugin.toml`).

## Layout

- `src/`: layers, each importing only its own layer or lower ones (`tests/layers.rs` fails otherwise):
  - `base/`: data types, pure helpers, platform traits;
  - `services/`: pages, themes, page scripts, path resolution, select to open, state files, herdr calls,
    row-1 widgets, the selection's strips, the diagram renderers (their pinned table and store, the scripts that
    draw them, the `peek: diagrams` screen's model);
  - `core/`: the viewer's platform-neutral state and rules: `Viewer::handle(Event, now) -> Vec<Effect>`, the
    handlers by concern in `core/ext/`;
  - entry points:
    - `main.rs`: argument handling only;
    - `compose/`: the composition table, which picks the adapter that serves each platform trait (or none) for the
      OS and the access (`Local`, `Wsl`, `Ssh` or `Console`); the viewer and the watcher put together from it; the
      Linux viewer's Chrome;
    - `cli/`: link, actions, select to open, the watcher, `peek diagrams`;
    - `driver/`: runs the viewer (its loop, its threads and the core's effects) through the platform traits; it
      imports no adapter.
  - Adapters implement `base::platform`'s traits and import only `base`. What they need from elsewhere, `compose/`
    injects.
    - `unix/`: the terminal, shared memory, locks, the herdr socket check, OSC 52 copies.
    - `portable/`: file events on `notify`, the opener, a main loop, plain system values.
    - `cdp/`: headless Chrome over its CDP pipe, found or downloaded.
    - `linux/`: desktop settings, the X11 and Wayland clipboard.
    - `wsl/`: the Windows clipboard, settings and browser through one `powershell.exe`.
    - `mac/`: WebKit view, main loop, system values, pasteboard; macOS only.

    Everything but `mac/` builds and tests on Linux too.
- `tests/`: `cargo test`, including `tests/language.rs` (the language rule below) and `tests/layers.rs`; shared
  fixtures in `tests/common/`.
- `bin/peek`: runs `target/release/peek` from the checkout, else the release binary for the plugin's version and
  platform, fetched once into `.release/<version>/` (git-ignored) and checked against its `.sha256`.
- `evals/`: the rendering spike and integration test records (`evals/linux-pty/`: the Linux viewer in a pty);
  `evals/screens/` stays local (git-ignored: real, partly private documents).
- `assets/readme/`: the README's GIFs.
- `docs/` (git-ignored, local only): `docs/superpowers/specs/`, `docs/superpowers/plans/`, dated records. When
  behaviour changes, update the current
  design docs, not old plans: `docs/superpowers/specs/2026-11-15-peek-webkit-viewer-design.md`, and for Linux, WSL
  and SSH `docs/superpowers/specs/2026-11-28-peek-linux-support-design.md`.
- History: peek lived in nyjin/herdr-skills (`herdr-plugins/peek`, earlier `herdr-plugins/glow-preview`) until
  2026-11-17; this repository carries the `herdr-plugins/peek` history.

## Language

Everything in the repository is English: code, comments, UI strings, docs, commit messages. Korean appears only in
`*.ko.md` files and in tests where it does a job (sample content, patterns), with an English comment saying why.
`cargo test` fails otherwise.

## Checks

- **Before committing:** run `cargo test`.
- **CI** (`.github/workflows/check.yml`) runs it on Linux and macOS for branches and pull requests, with
  `PEEK_TESTS_REQUIRE_CHROME=1`: there a cdp test that finds no Chrome fails instead of skipping.
- **On Linux locally:** `scripts/test-linux.sh [cargo test args]` runs it on the current Docker context, in the image
  `scripts/linux-test.Dockerfile` describes (`rust:1-bookworm` with Chromium, CJK fonts, Xvfb and xclip).

## Releases

semantic-release runs on every push to `main` (`.github/workflows/release.yml`, `.releaserc.json`). Commit messages
follow Conventional Commits and decide the version: `feat` minor, `fix` and `perf` patch, a breaking change major;
other types make no release.

**The workflow's jobs:**

1. **`test-linux`** (`ubuntu-latest`): `cargo test`.
2. **`release`** (`macos-latest`): semantic-release.
   - It writes the version into `Cargo.toml` and `herdr-plugin.toml` (`scripts/set-version.sh`).
   - It commits that back as `chore(release): X.Y.Z [skip ci]`, tags `vX.Y.Z`, and publishes a GitHub release with
     `peek-macos-aarch64` and its `.sha256`.
   - Its `successCmd` hands `released` and `tag` to the next job.
3. **`linux-assets`** (`ubuntu-22.04` and `ubuntu-22.04-arm`), only after a release.
   - `scripts/build-linux.sh <arch>` builds the tag.
   - `gh release upload` adds `peek-linux-x86_64` and `peek-linux-aarch64`, each with its `.sha256`.
   - A failed upload leaves the release as it is: re-run the job.

**Rules:**

- Do not edit the versions by hand.
- The tag `v0.0.0` on the initial commit is where counting starts, so the first release is 0.1.0.

## Worktrees

Agent worktrees go under `.worktrees/<name>` (git-ignored), one per task.
