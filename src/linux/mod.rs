//! Desktop Linux adapters behind `base::platform`'s traits: system values from the desktop's settings (`system`),
//! and the X11 and Wayland clipboard (`clipboard`). They import only `base`, and compile on every OS: what they run
//! (`gsettings`, the display's clipboard) exists only where they are chosen, and the clipboard's real backend is
//! built on Linux alone.
pub mod clipboard;
pub mod system;
