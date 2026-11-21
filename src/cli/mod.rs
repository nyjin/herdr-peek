//! The entry points behind `main.rs`: `peek link`, `peek action` and select to open (`link`), the select-to-open
//! watcher process (`watch`), and token registration (`auth`). Entry points may use adapters.
pub mod auth;
pub mod link;
pub mod watch;
