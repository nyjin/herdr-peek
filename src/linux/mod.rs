//! Desktop Linux adapters behind `base::platform`'s traits: system values from the desktop's settings (`system`).
//! They import only `base`, and compile on every OS: what they run (`gsettings`) exists only where they are chosen.
pub mod system;
