//! Live network, CPU and memory readings in the Windows 11 taskbar.
//!
//! `config`, `format`, `layout` and `net` are plain logic and are unit tested.
//! The remaining modules talk to Windows.

mod about;
pub mod app;
mod autostart;
pub mod config;
pub mod format;
mod layout;
mod menu;
pub mod net;
mod render;
pub mod sampler;
mod settings_ui;
mod taskbar;
mod tray;
mod win;
