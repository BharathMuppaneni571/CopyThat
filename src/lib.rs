//! CopyThat: a user-level clipboard history manager for Windows.
//!
//! The library holds all modules so integration tests can reach the store.
//! `main.rs` only does startup and wiring.

#![deny(unsafe_code)] // the only exception is `win32`, which opts back in.

pub mod about;
pub mod app;
pub mod clipboard;
pub mod hotkey;
pub mod i18n;
pub mod icon;
pub mod images;
pub mod paste;
pub mod popup_ui;
pub mod settings;
pub mod store;
pub mod theme;
pub mod tray;
pub mod win32;
