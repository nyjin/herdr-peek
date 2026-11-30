//! Desktop Linux adapters behind `base::platform`'s traits: system values from the desktop's settings (`system`),
//! the X11 and Wayland clipboard the viewer copies to (`clipboard`), and the select-to-open watcher's view of it, fed
//! by events (`clip_watch`, with its backends `x11_watch` and `wayland_watch`). They import only `base`, and compile
//! on every OS but the event backends, which are Linux's: what they run (`gsettings`, the display's clipboard) exists only where they
//! are chosen, and the clipboard's real backends are built on Linux alone.
pub mod clip_watch;
pub mod clipboard;
pub mod system;
#[cfg(target_os = "linux")]
pub mod wayland_watch;
#[cfg(target_os = "linux")]
pub mod x11_watch;
