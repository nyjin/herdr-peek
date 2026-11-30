//! The services layer: neutral modules with heavier dependencies (syntect, child processes) and no viewer
//! state. They build on `base`.
pub mod filekind;
pub mod herdr;
pub mod herdr_keys;
pub mod overlay;
pub mod diagrams;
pub mod page;
pub mod pick_screen;
pub mod renderers;
pub mod resolve;
pub mod script;
pub mod select;
pub mod settings_screen;
pub mod state;
pub mod theme;
pub mod widgets;
