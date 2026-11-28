//! Adapters that run on every platform peek builds for: file change events on `notify` (`watch`), the opener
//! (`opener`), a main loop for engines with no GUI loop of their own (`main_loop`), and the system values where there
//! is no desktop to ask (`system`). They import only `base`.
pub mod main_loop;
pub mod opener;
pub mod system;
pub mod watch;
