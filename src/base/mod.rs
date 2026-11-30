//! The base layer: plain data, pure functions and the traits a platform implements. It imports nothing from the
//! layers above it (services, the viewer, the entry points); they and the platform modules build on it.
pub mod access;
pub mod ansi;
pub mod color;
pub mod copy_mark;
pub mod fetch;
pub mod fsutil;
pub mod geom;
pub mod image;
pub mod input;
pub mod model;
pub mod platform;
pub mod proc;
pub mod text;
pub mod time;
