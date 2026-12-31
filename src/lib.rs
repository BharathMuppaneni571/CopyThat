//! CopyThat: a cross-platform clipboard history manager.
//!
//! The library holds all modules so integration tests can reach the store.
//! `main.rs` only does startup and wiring.

#![deny(unsafe_code)] // the only exception is `win32`, which opts back in.

pub mod about;
pub mod app;
pub mod behind;
pub mod clipboard;
pub mod dock;
pub mod editor;
pub mod hotkey;
pub mod i18n;
pub mod icon;
pub mod images;
pub mod markdown;
pub mod notes;
pub mod ocr;
pub mod paste;
pub mod paste_as;
pub mod popup_ui;
pub mod preview_card;
pub mod settings;
pub mod smart;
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

/// Log to %APPDATA%\CopyThat\logs\copythat.YYYY-MM-DD.log, keeping 7 files.
/// Clipboard contents are never logged, only lengths.
///
/// The writer is synchronous (not `non_blocking`): log volume is tiny, and
/// Quit ends the process with `exit`, which would drop buffered lines.
pub fn init_logging(data_dir: &std::path::Path, prefix: &str) {
    use tracing_appender::rolling::{RollingFileAppender, Rotation};

    let logs = data_dir.join("logs");
    let Ok(writer) = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(prefix)
        .filename_suffix("log")
        .max_log_files(7)
        .build(&logs)
    else {
        return; // run without a log file rather than not at all
    };
    let level = if cfg!(debug_assertions) {
        tracing::Level::DEBUG
    } else {
        tracing::Level::INFO
    };
    tracing_subscriber::fmt()
        .with_writer(writer)
        .with_ansi(false)
        .with_max_level(level)
        .init();

    // Record panics in the log; a windowless app has nowhere else to show them.
    std::panic::set_hook(Box::new(|info| {
        tracing::error!("panic: {info}");
    }));
}
