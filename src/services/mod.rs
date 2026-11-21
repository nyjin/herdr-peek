//! The services layer: neutral modules with heavier dependencies (syntect, HTTP, child processes) and no viewer
//! state. They build on `base`.
pub mod fetch;
pub mod filekind;
pub mod herdr;
pub mod overlay;
pub mod page;
pub mod resolve;
pub mod script;
pub mod select;
pub mod state;
pub mod theme;
pub mod widgets;
