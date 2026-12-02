//! CopyThat: a cross-platform clipboard history manager.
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
pub mod ocr;
pub mod paste;
pub mod popup_ui;
pub mod settings;
pub mod store;
pub mod theme;
pub mod tray;
pub mod updater;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "windows")]
pub mod win32;

/// Platform-specific helpers, re-exported so the rest of the code uses
/// `crate::platform::*` instead of `crate::win32::*`, `crate::linux::*` or `crate::macos::*`.
pub mod platform {
    #[cfg(target_os = "linux")]
    pub use crate::linux::*;
    #[cfg(target_os = "macos")]
    pub use crate::macos::*;
    #[cfg(target_os = "windows")]
    pub use crate::win32::*;
}
