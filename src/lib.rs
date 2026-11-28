//! peek: show a file or link clicked or selected in a herdr pane, rendered by a hidden WebKit view, in the herdr
//! pane beside it. Design: docs/superpowers/specs/2026-11-15-peek-webkit-viewer-design.md.
//!
//! Layers, each importing only its own layer or lower ones (`tests/layers.rs`): `base` (data types, pure helpers,
//! platform traits), `services` (pages, themes, scripts, path resolution, state, herdr calls, row-1
//! widgets), `core` (the viewer's state and rules), and the entry points (`main.rs`, `compose`: the one place that
//! picks the adapters by OS and access, `cli`, `driver`: the viewer's loop). The adapters implement
//! `base::platform`'s traits and import only `base`: `unix` (terminal, shared memory, locks, socket check),
//! `portable` (file events, opener, a main loop, plain system values), `cdp` (headless Chrome over a pipe), `linux`
//! (the desktop's system values, the X11 and Wayland clipboard), `wsl` (the Windows clipboard, settings and browser
//! through one PowerShell process) and `mac` (WebKit, main loop, system values, clipboard; macOS only). Everything
//! but `mac` builds and tests on Linux too.
pub mod base;
#[cfg(unix)]
pub mod cdp;
pub mod cli;
pub mod compose;
pub mod core;
pub mod driver;
pub mod linux;
pub mod portable;
pub mod services;
pub mod wsl;

#[cfg(unix)]
pub mod unix;

#[cfg(target_os = "macos")]
pub mod mac;
