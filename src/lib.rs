//! peek: show a file or link clicked or selected in a herdr pane, rendered by a hidden WebKit view, in the herdr
//! pane beside it. Design: docs/superpowers/specs/2026-11-15-peek-webkit-viewer-design.md.
//!
//! Layers, each importing only its own layer or lower ones (`tests/layers.rs`): `base` (data types, pure helpers,
//! platform traits), `services` (pages, themes, scripts, fetching, path resolution, state, herdr calls, row-1
//! widgets), `core` (the viewer's state and rules), and the entry points (`main.rs`, `cli`). The adapters import only
//! `base`: `unix` (POSIX terminal) and `mac` (WebKit, FSEvents, Keychain, clipboard; macOS only); `tests/layers.rs`
//! lists the temporary exceptions. Everything but `mac` builds and tests on Linux too.
pub mod base;
pub mod cli;
pub mod core;
pub mod driver;
pub mod portable;
pub mod services;

#[cfg(unix)]
pub mod unix;

#[cfg(target_os = "macos")]
pub mod mac;
