//! Adapters that run on every platform peek builds for: file change events on `notify` (`watch`) and the opener
//! (`opener`). They import only `base`.
pub mod opener;
pub mod watch;
