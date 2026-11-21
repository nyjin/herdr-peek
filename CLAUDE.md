# herdr-peek

peek, a herdr plugin: a file or link selected or Ctrl+clicked in a herdr pane, rendered by macOS's WebKit and shown
in the pane beside it with Kitty graphics. One Rust crate; the repository root is the plugin (`herdr-plugin.toml`).

## Layout

- `src/`: layers, each importing only its own layer or lower ones (`tests/layers.rs` fails otherwise):
  - `base/`: data types, pure helpers, platform traits;
  - `services/`: pages, themes, page scripts, fetching, path resolution, select to open, state files, herdr calls,
    row-1 widgets, the selection's strips;
  - `core/`: the viewer's platform-neutral state and rules: `Viewer::handle(Event, now) -> Vec<Effect>`, the
    handlers by concern in `core/ext/`;
  - entry points: `main.rs` (puts the platform together from the adapters), `cli/` (link, actions, select to open,
    the watcher, auth) and `driver/` (runs the viewer: its loop, its threads and the core's effects, through the
    platform traits; it imports no adapter).
  - Adapters implement `base::platform`'s traits and import only `base`: `unix/` (the terminal, shared memory,
    locks, the herdr socket check), `portable/` (file events on `notify`, the opener) and `mac/` (WebKit view, main
    loop, system values, Keychain, pasteboard; macOS only). Everything else builds and tests on Linux too.
- `tests/`: `cargo test`, including `tests/language.rs` (the language rule below) and `tests/layers.rs`; shared
  fixtures in `tests/common/`.
- `bin/peek`: runs `target/release/peek` from the checkout.
- `evals/`: the rendering spike and integration test records; `evals/screens/` stays local (git-ignored: real,
  partly private documents).
- `docs/superpowers/specs/`, `docs/superpowers/plans/`: dated records. When behaviour changes, update the current
  design doc (`docs/superpowers/specs/2026-11-15-peek-webkit-viewer-design.md`), not old plans.
- History: peek lived in nyjin/herdr-skills (`herdr-plugins/peek`, earlier `herdr-plugins/glow-preview`) until
  2026-11-17; this repository carries the `herdr-plugins/peek` history.

## Language

Everything in the repository is English: code, comments, UI strings, docs, commit messages. Korean appears only in
`*.ko.md` files and in tests where it does a job (sample content, patterns), with an English comment saying why.
`cargo test` fails otherwise.

## Checks

Run `cargo test` before committing. CI (`.github/workflows/check.yml`) runs it on Linux and macOS for branches and
pull requests. `scripts/test-linux.sh` runs it on Linux locally (`rust:1-bookworm` on the `colima` Docker context).

## Releases

semantic-release runs on every push to `main` (`.github/workflows/release.yml`, `.releaserc.json`). Commit messages
follow Conventional Commits and decide the version: `feat` minor, `fix` and `perf` patch, a breaking change major;
other types make no release. It writes the version into `Cargo.toml` and `herdr-plugin.toml`
(`scripts/set-version.sh`), commits it back as `chore(release): X.Y.Z [skip ci]`, tags `vX.Y.Z` and publishes a
GitHub release with `peek-macos-aarch64` and its SHA-256. Do not edit the versions by hand. The tag `v0.0.0` on the
initial commit is where counting starts, so the first release is 0.1.0.

## Worktrees

Agent worktrees go under `.worktrees/<name>` (git-ignored), one per task.
