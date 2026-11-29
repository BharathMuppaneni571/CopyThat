//! ClipSnip entry point: data folder, logging, single-instance guard, and
//! wiring of the watcher thread, hotkeys, tray and UI.

// Always a GUI program, in debug builds too: no console window that could be
// closed by accident (closing it would end ClipSnip). Logs go to the log file.
#![windows_subsystem = "windows"]

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc;

use eframe::egui;
use global_hotkey::GlobalHotKeyEvent;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tray_icon::menu::MenuEvent;

use clipsnip::app::{AppDeps, AppEvent, ClipSnipApp, WINDOW_SIZE};
use clipsnip::clipboard::{self, ClipEvent, WatcherCmd, WatcherShared};
use clipsnip::hotkey::{Hotkeys, Slot};
use clipsnip::images;
use clipsnip::settings::CaptureMode;
use clipsnip::store::{self, LoadOutcome, Store};
use clipsnip::theme;
use clipsnip::tray::{self, Tray};
use clipsnip::win32::{self, WindowHandle};

fn main() {
    let Some(data_dir) = store::default_data_dir() else {
        win32::error_box("ClipSnip", "Cannot determine the %APPDATA% folder.");
        std::process::exit(1);
    };
    if let Err(e) = std::fs::create_dir_all(&data_dir) {
        win32::error_box(
            "ClipSnip",
            &format!(
                "Cannot create the data folder\n{}\n\n{e}",
                data_dir.display()
            ),
        );
        std::process::exit(1);
    }
    init_logging(&data_dir);

    // Second launch: exit quietly.
    let Some(_instance) = win32::acquire_single_instance() else {
        tracing::info!("another instance is already running; exiting");
        return;
    };
    tracing::info!(
        "ClipSnip {} starting; data folder {}",
        env!("CARGO_PKG_VERSION"),
        data_dir.display()
    );

    let (store, outcome) = Store::load(&data_dir);
    match &outcome {
        LoadOutcome::Loaded => tracing::info!("loaded {} entries", store.entries.len()),
        LoadOutcome::Missing => tracing::info!("no history file yet; starting fresh"),
        LoadOutcome::Migrated => tracing::info!(
            "migrated v1 history ({} entries); original kept as {}",
            store.entries.len(),
            store::V1_BACKUP_FILE
        ),
        LoadOutcome::Corrupt {
            reason,
            quarantined_as,
        } => tracing::warn!(
            "history file unreadable ({reason}); starting fresh; quarantined as {quarantined_as:?}"
        ),
    }

    // Started by the HKCU Run entry at sign-in? Then stay silent.
    let autostarted = std::env::args().any(|a| a == win32::AUTOSTART_ARG);
    let first_run = outcome == LoadOutcome::Missing;
    repair_autostart_entry();

    // F2.8: remove image files no entry refers to (e.g. after a crash).
    // Skipped when the history could not be read, so a corrupt file never
    // causes images to be deleted.
    if !matches!(outcome, LoadOutcome::Corrupt { .. }) {
        let n = images::cleanup_orphans(store.images_dir(), &store.referenced_image_files());
        if n > 0 {
            tracing::info!("removed {n} orphaned image files");
        }
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ClipSnip")
            .with_inner_size(WINDOW_SIZE)
            .with_resizable(false)
            .with_decorations(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_icon(window_icon())
            // Only the hotkey or tray shows the popup. eframe still shows the
            // window once after its first frame, so start it off-screen and
            // inactive; the app hides it again (see `enforce_hidden`).
            .with_visible(false)
            .with_active(false)
            .with_position([-32000.0, -32000.0]),
        ..Default::default()
    };

    let result = eframe::run_native(
        "ClipSnip",
        options,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            let (events_tx, events_rx) = mpsc::channel::<AppEvent>();
            let (clip_tx, clip_rx) = mpsc::channel::<ClipEvent>();
            let (watcher_tx, watcher_rx) = mpsc::channel::<WatcherCmd>();

            // Our own window handle, for positioning the popup.
            let own_window = match cc.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => WindowHandle::from_raw(h.hwnd.get()),
                _ => None,
            };

            // Look: the BreysonLabs "Showcase" style in the Windows app mode
            // (light or dark), Segoe UI, rounded corners + hairline border.
            let light_apps = win32::apps_use_light_theme();
            theme::set_dark(!light_apps);
            theme::apply(&ctx);
            if let Some(own) = own_window {
                win32::style_popup_window(own, theme::rgb(theme::p().border_strong));
            }

            // Clipboard watcher thread (F1, F2, F3).
            let shared = Arc::new(WatcherShared::new(
                &store.settings,
                store.images_dir().to_path_buf(),
            ));
            {
                let ctx = ctx.clone();
                if let Err(e) =
                    clipboard::spawn_watcher(shared.clone(), clip_tx, watcher_rx, move || {
                        ctx.request_repaint()
                    })
                {
                    tracing::error!("cannot start clipboard watcher: {e}");
                }
            }

            // Global hotkeys. The callback runs on this (main) thread inside
            // the message loop; capture the foreground window right away,
            // before the popup takes focus. The capture hotkey is registered
            // only in hotkey_only mode.
            let mut hotkey_errors = Vec::new();
            let hotkeys = match Hotkeys::new() {
                Ok(mut h) => {
                    if let Err(e) = h.set(Slot::Popup, &store.settings.hotkey) {
                        tracing::warn!("startup popup hotkey failed: {e}");
                        hotkey_errors.push((Slot::Popup, e));
                    }
                    if store.settings.capture_mode == CaptureMode::HotkeyOnly
                        && let Err(e) = h.set(Slot::Capture, &store.settings.capture_hotkey)
                    {
                        tracing::warn!("startup capture hotkey failed: {e}");
                        hotkey_errors.push((Slot::Capture, e));
                    }
                    let tx = events_tx.clone();
                    let ctx = ctx.clone();
                    GlobalHotKeyEvent::set_event_handler(Some(move |event| {
                        let foreground = win32::foreground_window();
                        let _ = tx.send(AppEvent::Hotkey { event, foreground });
                        ctx.request_repaint();
                    }));
                    Some(h)
                }
                Err(e) => {
                    tracing::error!("global hotkey manager unavailable: {e}");
                    hotkey_errors.push((Slot::Popup, format!("Global hotkeys unavailable: {e}")));
                    None
                }
            };

            // Tray icon and menu (F10).
            let light_taskbar = win32::taskbar_is_light();
            let tray = match Tray::new(store.settings.capture_mode, light_taskbar) {
                Ok(t) => {
                    spawn_theme_watcher(light_taskbar, light_apps, events_tx.clone(), ctx.clone());
                    let tx = events_tx.clone();
                    let ctx = ctx.clone();
                    MenuEvent::set_event_handler(Some(Arc::new(move |event| {
                        let _ = tx.send(AppEvent::Menu(event));
                        ctx.request_repaint();
                    })));
                    Some(t)
                }
                Err(e) => {
                    tracing::error!("tray icon failed: {e}");
                    None
                }
            };

            // "ClipSnip is running" feedback, except when Windows started us
            // at sign-in (that would be a notification every day).
            if !autostarted && let Some(t) = &tray {
                let label = hotkeys.as_ref().and_then(|h| h.current_label(Slot::Popup));
                let (title, text) = tray::started_message(label.as_deref(), first_run);
                if !t.notify(&title, &text) {
                    tracing::info!("start notification was not shown (notifications off?)");
                }
            }

            Ok(Box::new(ClipSnipApp::new(AppDeps {
                store,
                data_dir,
                shared,
                clip_rx,
                watcher_tx,
                events_rx,
                own_window,
                hotkeys,
                hotkey_errors,
                tray,
            })))
        }),
    );

    if let Err(e) = result {
        tracing::error!("UI failed: {e}");
        std::process::exit(1);
    }
}

/// Log to %APPDATA%\ClipSnip\logs\clipsnip.YYYY-MM-DD.log, keeping 7 files.
/// Clipboard contents are never logged, only lengths.
///
/// The writer is synchronous (not `non_blocking`): log volume is tiny, and
/// Quit ends the process with `exit`, which would drop buffered lines.
fn init_logging(data_dir: &Path) {
    use tracing_appender::rolling::{RollingFileAppender, Rotation};

    let logs = data_dir.join("logs");
    let Ok(writer) = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("clipsnip")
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

/// Window icon (title bar / Alt+Tab) from the embedded logo.
fn window_icon() -> Arc<egui::IconData> {
    match clipsnip::icon::decode(clipsnip::icon::ICON_PNG) {
        Ok(img) => Arc::new(egui::IconData {
            rgba: img.pixels,
            width: img.width,
            height: img.height,
        }),
        Err(e) => {
            tracing::warn!("window icon failed to decode: {e}");
            Arc::new(egui::IconData::default())
        }
    }
}

/// Keep "Start with Windows" working: if the Run entry points to an exe that
/// no longer exists (ClipSnip was moved), or lacks the `--autostart` flag
/// (written by v0.1), rewrite it for this exe. An entry pointing to another
/// existing copy is left alone, so a test build never takes it over.
fn repair_autostart_entry() {
    let Ok(Some(cmd)) = win32::start_with_windows_command() else {
        return;
    };
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let exe = exe.to_string_lossy().into_owned();
    let expected = win32::run_command(&exe);
    if cmd == expected {
        return;
    }
    let target = cmd.trim_start_matches('"').split('"').next().unwrap_or("");
    let same_exe = target.eq_ignore_ascii_case(&exe);
    if same_exe || !Path::new(target).exists() {
        match win32::set_start_with_windows(true, &exe) {
            Ok(()) => tracing::info!("updated the Start with Windows entry"),
            Err(e) => tracing::warn!("could not update the Start with Windows entry: {e}"),
        }
    }
}

/// Watch the Windows light/dark settings: the taskbar mode picks the tray
/// icon variant, the app mode restyles the popup. Two registry reads every
/// 2 s are negligible.
fn spawn_theme_watcher(
    initial_taskbar: bool,
    initial_apps: bool,
    tx: mpsc::Sender<AppEvent>,
    ctx: egui::Context,
) {
    let spawn = std::thread::Builder::new()
        .name("theme-watcher".into())
        .spawn(move || {
            let (mut taskbar, mut apps) = (initial_taskbar, initial_apps);
            loop {
                std::thread::sleep(std::time::Duration::from_secs(2));
                let mut changed = false;
                let now = win32::taskbar_is_light();
                if now != taskbar {
                    taskbar = now;
                    changed = true;
                    if tx.send(AppEvent::TaskbarTheme { light: now }).is_err() {
                        return;
                    }
                }
                let now = win32::apps_use_light_theme();
                if now != apps {
                    apps = now;
                    changed = true;
                    if tx.send(AppEvent::AppTheme { light: now }).is_err() {
                        return;
                    }
                }
                if changed {
                    ctx.request_repaint();
                }
            }
        });
    if let Err(e) = spawn {
        tracing::warn!("cannot watch the Windows theme: {e}");
    }
}
