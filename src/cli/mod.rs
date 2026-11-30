//! The entry points behind `main.rs`: `peek link`, `peek action` and select to open (`link`) and the select-to-open
//! watcher process (`watch`), the settings screen (`settings`) and the diagram renderers (`diagrams`). Entry points may
//! use adapters.
pub mod diagrams;
pub mod link;
pub mod settings;
pub mod watch;
