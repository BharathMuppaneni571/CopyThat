//! CopyThat entry point: data folder, logging, single-instance guard, and
//! wiring of the watcher thread, hotkeys, tray and UI.

// Always a GUI program, in debug builds too: no console window that could be
// closed by accident (closing it would end CopyThat). Logs go to the log file.
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc;

use eframe::egui;
use global_hotkey::GlobalHotKeyEvent;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tray_icon::menu::MenuEvent;

use copythat::app::{AppDeps, AppEvent, CopyThatApp, WINDOW_SIZE};
use copythat::clipboard::{self, ClipEvent, WatcherCmd, WatcherShared};
use copythat::hotkey::{Hotkeys, Slot};
use copythat::images;
use copythat::init_logging;
use copythat::notes::{self, NoteStore, NotesLoad};
use copythat::platform::{self as win32, WindowHandle};
use copythat::settings::CaptureMode;
use copythat::store::{self, LoadOutcome, Store};
use copythat::theme;
use copythat::tray::{self, Tray};

fn main() {
    // `copythat --note <id> ...` is a note editor window, not CopyThat
    // itself: no single-instance lock, no tray, no clipboard watcher.
    // On Linux the editor is its own program (`copythat-note-editor`), so
    // CopyThat itself never loads WebKitGTK and starts without it.
    let args: Vec<String> = std::env::args().collect();
    if let Some(editor_args) = copythat::editor::EditorArgs::parse(&args) {
        #[cfg(not(target_os = "linux"))]
        copythat::editor::main_entry(editor_args);
        #[cfg(target_os = "linux")]
        {
            let _ = editor_args;
            eprintln!("on Linux the note editor is copythat-note-editor");
            std::process::exit(2);
        }
        #[cfg(not(target_os = "linux"))]
        return;
    }

    copythat::updater::cleanup_old_exe();
    let Some(data_dir) = dev_data_dir()
        .or_else(store::read_data_location)
        .or_else(store::default_data_dir)
    else {
        win32::error_box("CopyThat", "Cannot determine the %APPDATA% folder.");
        std::process::exit(1);
    };
    if let Err(e) = std::fs::create_dir_all(&data_dir) {
        win32::error_box(
            "CopyThat",
            &format!(
                "Cannot create the data folder\n{}\n\n{e}",
                data_dir.display()
            ),
        );
        std::process::exit(1);
    }
    init_logging(&data_dir, "copythat");

    // Second launch: exit quietly. After "Restart now" the old version is
    // still closing, so wait up to 10 s for it.
    let restarted = std::env::args().any(|a| a == copythat::updater::RESTARTED_ARG);
    let mut instance = win32::acquire_single_instance();
    for _ in 0..50 {
        if instance.is_some() || !restarted {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
        instance = win32::acquire_single_instance();
    }
    let Some(_instance) = instance else {
        tracing::info!("another instance is already running; exiting");
        return;
    };
    tracing::info!(
        "CopyThat {} starting; data folder {}",
        env!("CARGO_PKG_VERSION"),
        data_dir.display()
    );

    let (store, outcome) = Store::load(&data_dir);
    let (mut notes, notes_outcome) = NoteStore::load(&data_dir);
    match &notes_outcome {
        NotesLoad::Loaded => tracing::info!("loaded {} notes", notes.notes.len()),
        NotesLoad::Missing => tracing::info!("no notes file yet"),
        NotesLoad::Corrupt {
            reason,
            quarantined_as,
        } => tracing::warn!(
            "notes file unreadable ({reason}); starting with no notes; quarantined as {quarantined_as:?}"
        ),
    }

    // Saves from note editor windows that CopyThat never received (it was
    // not running): apply them now. Then drop note images no note uses.
    if !matches!(notes_outcome, NotesLoad::Corrupt { .. }) {
        let drafts = notes::pending_drafts(&data_dir);
        if !drafts.is_empty() {
            for (_, d) in &drafts {
                notes.save_rich(d.id, &d.title, &d.text, &d.html);
            }
            match notes.save_now() {
                Ok(()) => {
                    tracing::info!("applied {} saved note drafts", drafts.len());
                    for (path, _) in drafts {
                        let _ = std::fs::remove_file(path);
                    }
                }
                Err(e) => tracing::error!("saving note drafts failed: {e}"),
            }
        }
        let n = notes::cleanup_note_images(&data_dir, &notes.referenced_images());
        if n > 0 {
            tracing::info!("removed {n} unused note images");
        }
    }

    // UI language: the saved choice, or the Windows display language.
    let system_languages = win32::preferred_ui_languages();
    let lang = copythat::i18n::resolve(&store.settings.language, &system_languages);
    copythat::i18n::set(lang);
    tracing::info!(
        "language: {} (Windows: {:?}, setting: {})",
        lang.code(),
        system_languages,
        store.settings.language
    );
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

    // F2.8: remove image files no entry refers to (e.g. after a crash), but
    // only when it is safe (see `store::safe_to_clean_orphans`).
    if store::safe_to_clean_orphans(&data_dir, &outcome) {
        let n = images::cleanup_orphans(store.images_dir(), &store.referenced_image_files());
        if n > 0 {
            tracing::info!("removed {n} orphaned image files");
        }
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("CopyThat")
            .with_inner_size(WINDOW_SIZE)
            .with_resizable(false)
            .with_decorations(false)
            // The popup draws its own rounded shape (corner style setting);
            // the corners outside it must be see-through.
            .with_transparent(true)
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
        "CopyThat",
        options,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            let (events_tx, events_rx) = mpsc::channel::<AppEvent>();
            let (clip_tx, clip_rx) = mpsc::channel::<ClipEvent>();
            let (watcher_tx, watcher_rx) = mpsc::channel::<WatcherCmd>();

            // Our own window handle, for positioning the popup.
            let own_window = {
                #[cfg(target_os = "windows")]
                {
                    match cc.window_handle().map(|h| h.as_raw()) {
                        Ok(RawWindowHandle::Win32(h)) => WindowHandle::from_raw(h.hwnd.get()),
                        _ => None,
                    }
                }
                #[cfg(target_os = "linux")]
                {
                    match cc.window_handle().map(|h| h.as_raw()) {
                        Ok(RawWindowHandle::Xlib(h)) => WindowHandle::from_raw(h.window as isize),
                        Ok(RawWindowHandle::Xcb(h)) => {
                            WindowHandle::from_raw(h.window.get() as isize)
                        }
                        _ => None,
                    }
                }
                #[cfg(target_os = "macos")]
                {
                    match cc.window_handle().map(|h| h.as_raw()) {
                        Ok(RawWindowHandle::AppKit(h)) => {
                            WindowHandle::from_raw(h.ns_view.as_ptr() as isize)
                        }
                        _ => None,
                    }
                }
            };

            // Look: the BreysonLabs "Showcase" style in the Windows app mode
            // (light or dark), Segoe UI, rounded corners + hairline border.
            let light_apps = dev_theme_override().unwrap_or_else(win32::apps_use_light_theme);
            theme::set_dark(!store.settings.theme.is_light(light_apps));
            let (primary, secondary) = store.settings.custom_colors();
            theme::set_custom(primary, secondary);
            theme::set_corners(store.settings.corner_style);
            theme::set_glass(store.settings.glass());
            theme::set_glass_text(store.settings.glass_text());
            theme::set_reduce_motion(
                store
                    .settings
                    .reduce_motion
                    .unwrap_or_else(win32::system_reduces_motion),
            );
            theme::apply(&ctx);
            if let Some(own) = own_window {
                win32::style_popup_window(own);
            }

            // OCR background worker.
            let (ocr_task_tx, ocr_task_rx) = mpsc::channel::<copythat::ocr::OcrTask>();
            let (ocr_result_tx, ocr_result_rx) = mpsc::channel::<copythat::ocr::OcrResult>();
            {
                let ctx = ctx.clone();
                copythat::ocr::spawn_ocr_worker(ocr_task_rx, ocr_result_tx, move || {
                    ctx.request_repaint();
                });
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
                    if let Err(e) = h.set(Slot::QuickNote, &store.settings.quick_note_hotkey) {
                        tracing::warn!("startup quick note hotkey failed: {e}");
                        hotkey_errors.push((Slot::QuickNote, e));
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
                    // Left-click on the tray icon opens the popup.
                    {
                        let tx = events_tx.clone();
                        let ctx = ctx.clone();
                        tray_icon::TrayIconEvent::set_event_handler(Some(move |event| {
                            if let tray_icon::TrayIconEvent::Click {
                                button: tray_icon::MouseButton::Left,
                                button_state: tray_icon::MouseButtonState::Up,
                                ..
                            } = event
                            {
                                let foreground = win32::foreground_window();
                                let _ = tx.send(AppEvent::TrayClick { foreground });
                                ctx.request_repaint();
                            }
                        }));
                    }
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

            // "CopyThat is running" feedback, except when Windows started us
            // at sign-in (that would be a notification every day).
            if !autostarted && let Some(t) = &tray {
                let label = hotkeys.as_ref().and_then(|h| h.current_label(Slot::Popup));
                let (title, text) = tray::started_message(label.as_deref(), first_run);
                if !t.notify(&title, &text) {
                    tracing::info!("start notification was not shown (notifications off?)");
                }
            }

            Ok(Box::new(CopyThatApp::new(AppDeps {
                store,
                notes,
                data_dir,
                shared,
                clip_rx,
                watcher_tx,
                events_rx,
                events_tx: events_tx.clone(),
                own_window,
                hotkeys,
                hotkey_errors,
                tray,
                ocr_tx: ocr_task_tx,
                ocr_rx: ocr_result_rx,
            })))
        }),
    );

    if let Err(e) = result {
        tracing::error!("UI failed: {e}");
        std::process::exit(1);
    }
}

/// Window icon (title bar / Alt+Tab) from the embedded logo.
fn window_icon() -> Arc<egui::IconData> {
    match copythat::icon::decode(copythat::icon::ICON_PNG) {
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
/// no longer exists (CopyThat was moved), or lacks the `--autostart` flag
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

/// How often the light/dark setting is read. Windows and macOS answer from
/// memory (registry, user defaults); Linux runs `gsettings` for it, so it
/// is asked less often there.
const THEME_CHECK: std::time::Duration = if cfg!(target_os = "linux") {
    std::time::Duration::from_secs(5)
} else {
    std::time::Duration::from_secs(2)
};

/// Watch the system's light/dark settings: the taskbar mode picks the tray
/// icon variant, the app mode restyles the popup. On Windows these are two
/// registry reads; elsewhere both are the same setting, read once.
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
                std::thread::sleep(THEME_CHECK);
                let mut changed = false;
                let now = win32::taskbar_is_light();
                let taskbar_now = now;
                if now != taskbar {
                    taskbar = now;
                    changed = true;
                    if tx.send(AppEvent::TaskbarTheme { light: now }).is_err() {
                        return;
                    }
                }
                let now = dev_theme_override().unwrap_or_else(|| {
                    if cfg!(target_os = "windows") {
                        win32::apps_use_light_theme()
                    } else {
                        taskbar_now
                    }
                });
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

/// Debug builds only: `COPYTHAT_DEV_THEME=light|dark` forces the popup's
/// light or dark style, so both can be checked without changing the Windows
/// setting. Returns `Some(true)` for light. Release builds ignore it.
fn dev_theme_override() -> Option<bool> {
    if !cfg!(debug_assertions) {
        return None;
    }
    match std::env::var("COPYTHAT_DEV_THEME").ok()?.as_str() {
        "light" => Some(true),
        "dark" => Some(false),
        _ => None,
    }
}

/// Debug builds only: `COPYTHAT_DEV_DATA_DIR` points CopyThat at another data
/// folder, so UI checks never touch the real history. Release builds ignore it.
fn dev_data_dir() -> Option<std::path::PathBuf> {
    if !cfg!(debug_assertions) {
        return None;
    }
    std::env::var_os("COPYTHAT_DEV_DATA_DIR").map(std::path::PathBuf::from)
}
