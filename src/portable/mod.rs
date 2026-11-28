//! Adapters that run on every platform peek builds for: file change events on `notify` (`watch`), the opener
//! (`opener`) and a main loop for engines with no GUI loop of their own (`main_loop`). They import only `base`.
pub mod main_loop;
pub mod opener;
pub mod watch;
