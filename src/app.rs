//! Application state and event dispatch: hotkeys, tray, clipboard events,
//! popup lifecycle, and applying UI / settings actions. Rendering lives in
//! `popup_ui.rs`.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{self, ViewportCommand};
use global_hotkey::GlobalHotKeyEvent;
use tray_icon::menu::MenuEvent;
use uuid::Uuid;

use crate::clipboard::{self, Captured, ClipEvent, WatcherCmd, WatcherShared};
use crate::hotkey::{self, Hotkeys, Slot};
use crate::i18n::{t, tf};
use crate::images;
use crate::paste;
use crate::popup_ui::{PopupData, PopupUi, UiAction, View};
use crate::settings::{CaptureMode, SettingsAction, SettingsPanel};
use crate::store::{EntryKind, Source, Store};
use crate::tray::{Tray, TrayCommand};
use crate::win32::{self, WindowHandle};

pub const WINDOW_SIZE: [f32; 2] = [520.0, 600.0];
const FOCUS_TIMEOUT: Duration = Duration::from_millis(300);

/// Events produced on other threads / OS callbacks for the UI thread.
#[derive(Debug)]
pub enum AppEvent {
    /// A global hotkey fired. `foreground` is the window that had focus at
    /// that moment (captured before the popup appears, F8.1).
    Hotkey {
        event: GlobalHotKeyEvent,
        foreground: Option<WindowHandle>,
    },
    Menu(MenuEvent),
    /// The Windows taskbar switched between light and dark mode.
    TaskbarTheme {
        light: bool,
    },
    /// The Windows app mode switched between light and dark: restyle the
    /// popup.
    AppTheme {
        light: bool,
    },
}

/// Everything the app needs, built in `main`.
pub struct AppDeps {
    pub store: Store,
    pub data_dir: PathBuf,
    pub shared: Arc<WatcherShared>,
    pub clip_rx: Receiver<ClipEvent>,
    pub watcher_tx: Sender<WatcherCmd>,
    pub events_rx: Receiver<AppEvent>,
    pub own_window: Option<WindowHandle>,
    pub hotkeys: Option<Hotkeys>,
    /// Startup registration errors, per slot.
    pub hotkey_errors: Vec<(Slot, String)>,
    pub tray: Option<Tray>,
}

pub struct CopyThatApp {
    store: Store,
    data_dir: PathBuf,
    shared: Arc<WatcherShared>,
    clip_rx: Receiver<ClipEvent>,
    watcher_tx: Sender<WatcherCmd>,
    events_rx: Receiver<AppEvent>,
    own_window: Option<WindowHandle>,
    hotkeys: Option<Hotkeys>,
    tray: Option<Tray>,
    start_with_windows: Option<bool>,
    ui: PopupUi,

    visible: bool,
    prev_window: Option<WindowHandle>,
    seen_focus: bool,
    /// Set while the popup is waiting to receive keyboard focus.
    focus_requested_at: Option<Instant>,
    /// Extra wake-ups right after startup (see `enforce_hidden`).
    startup_checks: u8,
    /// Windows display languages (most preferred first), for "auto".
    system_languages: Vec<String>,
    /// Debug builds only: `COPYTHAT_DEV_OPEN` opens the popup on a page at
    /// start, so screens can be checked without clicking.
    dev_open: Option<String>,
}

impl CopyThatApp {
    pub fn new(deps: AppDeps) -> Self {
        let mut panel = SettingsPanel::new(&deps.store.settings);
        for (slot, err) in deps.hotkey_errors {
            panel.set_status(slot, Err(err));
        }
        let start_with_windows = match win32::start_with_windows_enabled() {
            Ok(v) => Some(v),
            Err(e) => {
                tracing::warn!("cannot read HKCU Run key: {e}");
                None
            }
        };
        Self {
            store: deps.store,
            data_dir: deps.data_dir,
            shared: deps.shared,
            clip_rx: deps.clip_rx,
            watcher_tx: deps.watcher_tx,
            events_rx: deps.events_rx,
            own_window: deps.own_window,
            hotkeys: deps.hotkeys,
            tray: deps.tray,
            start_with_windows,
            ui: PopupUi::new(panel),
            visible: false,
            prev_window: None,
            seen_focus: false,
            focus_requested_at: None,
            startup_checks: 10,
            system_languages: win32::preferred_ui_languages(),
            dev_open: if cfg!(debug_assertions) {
                std::env::var("COPYTHAT_DEV_OPEN").ok()
            } else {
                None
            },
        }
    }

    // --------------------------------------------------------- window

    /// eframe always shows the root window after painting its first frame
    /// (a white-flash workaround), ignoring `with_visible(false)`. The window
    /// is created off-screen and inactive so that frame is invisible and does
    /// not steal focus; here we hide it again whenever it is shown while the
    /// popup is supposed to be closed.
    fn enforce_hidden(&mut self, ctx: &egui::Context) {
        if self.startup_checks > 0 {
            self.startup_checks -= 1;
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        if !self.visible
            && let Some(own) = self.own_window
            && win32::is_window_visible(own)
        {
            tracing::debug!("hiding window that eframe showed");
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
    }

    fn show_popup(&mut self, ctx: &egui::Context, prev_window: Option<WindowHandle>, view: View) {
        // Never "restore focus" to ourselves.
        self.prev_window = prev_window.filter(|w| Some(*w) != self.own_window);
        if !self.visible
            && let Some(own) = self.own_window
            && !win32::center_on_cursor_monitor(own)
        {
            tracing::debug!("could not center popup on cursor monitor");
        }
        self.ui.on_open(view);
        self.seen_focus = false;
        self.visible = true;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        // Focus is taken in `pursue_focus` once the window is really shown.
        self.focus_requested_at = Some(Instant::now());
        ctx.request_repaint();
    }

    /// Give the freshly shown popup keyboard focus. Plain SetForegroundWindow
    /// is tried first: it is allowed because our hotkey / tray icon received
    /// the last input. winit's `Focus` is only a fallback, because it injects
    /// an Alt key tap into the previous app to bypass the foreground lock.
    fn pursue_focus(&mut self, ctx: &egui::Context) {
        let Some(since) = self.focus_requested_at else {
            return;
        };
        if ctx.input(|i| i.viewport().focused) == Some(true) {
            self.focus_requested_at = None;
            return;
        }
        match self.own_window {
            Some(own) if since.elapsed() < FOCUS_TIMEOUT => {
                win32::bring_to_front(own);
                ctx.request_repaint_after(Duration::from_millis(30));
            }
            _ => {
                tracing::debug!("SetForegroundWindow did not take; using winit focus");
                ctx.send_viewport_cmd(ViewportCommand::Focus);
                self.focus_requested_at = None;
            }
        }
    }

    fn hide_popup(&mut self, ctx: &egui::Context) {
        if self.visible {
            self.visible = false;
            self.ui.about.open = false;
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
    }

    /// Hide and hand focus back to the window the user came from.
    fn dismiss(&mut self, ctx: &egui::Context) {
        if let Some(prev) = self.prev_window {
            paste::restore_focus(prev);
        }
        self.hide_popup(ctx);
    }

    // ---------------------------------------------------------- events

    fn drain_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.clip_rx.try_recv() {
            self.on_clip_event(ev);
        }
        while let Ok(ev) = self.events_rx.try_recv() {
            match ev {
                AppEvent::Hotkey { event, foreground } => {
                    match self.hotkeys.as_ref().and_then(|h| h.which(&event)) {
                        Some(Slot::Popup) if self.visible => self.dismiss(ctx),
                        Some(Slot::Popup) => self.show_popup(ctx, foreground, View::List),
                        Some(Slot::Capture)
                            if self.store.settings.capture_mode == CaptureMode::HotkeyOnly =>
                        {
                            let _ = self.watcher_tx.send(WatcherCmd::CaptureNow);
                        }
                        Some(Slot::Capture) | None => {}
                    }
                }
                AppEvent::TaskbarTheme { light } => {
                    tracing::info!("taskbar theme changed; light = {light}");
                    if let Some(t) = &self.tray {
                        t.set_taskbar_theme(light);
                    }
                }
                AppEvent::AppTheme { light } => {
                    tracing::info!("app theme changed; light = {light}");
                    crate::theme::set_dark(!light);
                    crate::theme::apply(ctx);
                    if let Some(own) = self.own_window {
                        win32::style_popup_window(
                            own,
                            crate::theme::rgb(crate::theme::p().border_strong),
                        );
                    }
                    ctx.request_repaint();
                }
                AppEvent::Menu(event) => {
                    let cmd = self.tray.as_ref().and_then(|t| t.command_for(&event));
                    if let Some(cmd) = cmd {
                        self.handle_tray(ctx, cmd);
                    }
                }
            }
        }
    }

    fn on_clip_event(&mut self, ev: ClipEvent) {
        let outcome = match &ev.captured {
            Captured::Text(t) => Some(self.store.add_text(t, Source::Clipboard)),
            Captured::Image(img) => Some(self.store.add_image(img)),
            Captured::Nothing(_) => None,
        };
        tracing::debug!("clipboard event: {outcome:?}");
        if ev.manual {
            let note = match &ev.captured {
                Captured::Nothing(why) => tf("Not saved: {0}", &[why]),
                _ => format!(
                    "Saved to history at {}",
                    chrono::Local::now().format("%H:%M:%S")
                ),
            };
            if let Some(t) = &self.tray {
                t.set_note(self.store.settings.capture_mode, &note);
            }
            self.ui.set_status(note);
        }
    }

    fn handle_tray(&mut self, ctx: &egui::Context, cmd: TrayCommand) {
        tracing::info!("tray command: {cmd:?}");
        // Opened from the tray, the "previous window" is the taskbar, so
        // there is nothing sensible to auto-paste into.
        match cmd {
            TrayCommand::Open => self.show_popup(ctx, None, View::List),
            TrayCommand::SetMode(mode) => self.set_capture_mode(mode),
            TrayCommand::TogglePause => self.toggle_pause(),
            TrayCommand::AddEntry => self.show_popup(ctx, None, View::AddEntry),
            TrayCommand::Settings => self.show_popup(ctx, None, View::Settings),
            TrayCommand::About => {
                self.show_popup(ctx, None, View::List);
                self.ui.about.open = true;
            }
            TrayCommand::ClearUnpinned => {
                if win32::confirm(
                    "CopyThat",
                    t("Delete all unpinned history entries?\nPinned entries are kept."),
                ) {
                    let n = self.store.clear_unpinned();
                    tracing::info!("cleared {n} unpinned entries");
                }
            }
            TrayCommand::OpenDataFolder => self.open_folder(self.data_dir.clone()),
            TrayCommand::OpenLogsFolder => self.open_folder(self.data_dir.join("logs")),
            TrayCommand::Quit => self.quit(),
        }
    }

    fn open_folder(&mut self, dir: PathBuf) {
        let _ = std::fs::create_dir_all(&dir);
        if let Err(e) = win32::shell_open(&dir.to_string_lossy()) {
            tracing::error!("cannot open {}: {e}", dir.display());
            self.ui.set_status(tf("Could not open folder: {0}", &[&e]));
        }
    }

    // ------------------------------------------------------ capture mode

    fn set_capture_mode(&mut self, mode: CaptureMode) {
        self.store.settings.set_capture_mode(mode);
        self.capture_mode_changed();
    }

    fn toggle_pause(&mut self) {
        self.store.settings.toggle_pause();
        self.capture_mode_changed();
    }

    /// Push the mode to the watcher and tray, and register the capture
    /// hotkey only while in hotkey_only mode (F3.2).
    fn capture_mode_changed(&mut self) {
        self.store.settings_changed();
        let mode = self.store.settings.capture_mode;
        self.shared.apply_settings(&self.store.settings);
        if let Some(t) = &self.tray {
            t.set_mode(mode);
        }
        self.sync_capture_hotkey();
        tracing::info!("capture mode: {mode:?}");
    }

    fn sync_capture_hotkey(&mut self) {
        let Some(hk) = self.hotkeys.as_mut() else {
            return;
        };
        if self.store.settings.capture_mode == CaptureMode::HotkeyOnly {
            let spec = self.store.settings.capture_hotkey.clone();
            match hk.set(Slot::Capture, &spec) {
                Ok(label) => self
                    .ui
                    .settings_panel
                    .set_status(Slot::Capture, Ok(tf("{0} is active", &[&label]))),
                Err(e) => {
                    if let Some(t) = &self.tray {
                        t.set_note(self.store.settings.capture_mode, &e);
                    }
                    self.ui.settings_panel.set_status(Slot::Capture, Err(e));
                }
            }
        } else {
            hk.clear(Slot::Capture);
            self.ui.settings_panel.capture_status = None;
        }
    }

    // ----------------------------------------------------------- actions

    fn apply_ui_action(&mut self, ctx: &egui::Context, action: UiAction) {
        match action {
            UiAction::Choose(id) => self.choose(ctx, id),
            UiAction::TogglePin(id) => {
                self.store.toggle_pin(id);
                self.ui.select_after_refresh(id);
            }
            UiAction::Delete(id) => {
                self.store.remove(id);
            }
            UiAction::AddManual(text) => {
                let outcome = self.store.add_text(&text, Source::Manual);
                tracing::info!("manual entry: {outcome:?}");
                self.ui.set_status(t("Entry added"));
            }
            UiAction::Close => self.dismiss(ctx),
            UiAction::Settings(a) => self.apply_settings_action(ctx, a),
        }
    }

    /// Copy the entry back to the clipboard, then close (and auto-paste).
    fn choose(&mut self, ctx: &egui::Context, id: Uuid) {
        let Some(entry) = self.store.get(id) else {
            return;
        };
        let result = match entry.kind {
            EntryKind::Text => clipboard::write_text(&self.shared, &entry.text),
            EntryKind::Image => entry
                .image_file
                .as_deref()
                .ok_or_else(|| "image entry without a file".to_string())
                .and_then(|f| images::load_rgba(self.store.images_dir(), f))
                .and_then(|img| {
                    let (w, h) = img.dimensions();
                    clipboard::write_image(&self.shared, w, h, img.into_raw())
                }),
        };
        if let Err(e) = result {
            self.ui
                .set_status(tf("Could not copy to the clipboard: {0}", &[&e]));
            return;
        }
        if self.store.settings.auto_paste {
            match self.prev_window {
                Some(t) if paste::restore_focus(t) => {
                    self.hide_popup(ctx);
                    paste::send_ctrl_v_later(t);
                }
                _ => {
                    tracing::info!("auto-paste: could not restore focus; copied only");
                    self.hide_popup(ctx);
                }
            }
        } else {
            self.dismiss(ctx);
        }
    }

    fn apply_settings_action(&mut self, ctx: &egui::Context, action: SettingsAction) {
        match action {
            SettingsAction::ApplyHotkey(slot, spec) => self.apply_hotkey(slot, &spec),
            SettingsAction::SetCaptureMode(mode) => self.set_capture_mode(mode),
            SettingsAction::TogglePause => self.toggle_pause(),
            SettingsAction::SetAutoPaste(on) => {
                self.store.settings.auto_paste = on;
                self.store.settings_changed();
            }
            SettingsAction::SetMaxEntries(n) => self.store.set_max_entries(n),
            SettingsAction::SetMaxStorageMb(n) => self.store.set_max_storage_mb(n),
            SettingsAction::SetCaptureImages(on) => {
                self.store.settings.capture_images = on;
                self.store.settings_changed();
                self.shared.apply_settings(&self.store.settings);
            }
            SettingsAction::SetMaxImageMb(n) => {
                self.store.set_max_image_mb(n);
                self.shared.apply_settings(&self.store.settings);
            }
            SettingsAction::SetStartWithWindows(on) => {
                let exe = std::env::current_exe()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                match win32::set_start_with_windows(on, &exe) {
                    Ok(()) => self.start_with_windows = Some(on),
                    Err(e) => self
                        .ui
                        .set_status(tf("Could not change the startup setting: {0}", &[&e])),
                }
            }
            SettingsAction::ClearUnpinned => {
                let n = self.store.clear_unpinned();
                self.ui
                    .set_status(tf("Removed {0} unpinned entries", &[&n]));
            }
            SettingsAction::OpenDataFolder => self.open_folder(self.data_dir.clone()),
            SettingsAction::SetPrimaryColor(c) => {
                self.store.settings.primary_color = c.map(crate::theme::format_hex);
                self.colors_changed(ctx);
            }
            SettingsAction::SetSecondaryColor(c) => {
                self.store.settings.secondary_color = c.map(crate::theme::format_hex);
                self.colors_changed(ctx);
            }
            SettingsAction::SetLanguage(code) => {
                self.store.settings.language = code;
                self.store.settings_changed();
                let lang =
                    crate::i18n::resolve(&self.store.settings.language, &self.system_languages);
                crate::i18n::set(lang);
                tracing::info!("language: {}", lang.code());
                if let Some(tray) = &self.tray {
                    tray.relabel();
                }
                ctx.request_repaint();
            }
        }
    }

    /// F11.3: unregister the old hotkey first, report conflicts, and keep the
    /// two CopyThat hotkeys distinct. The capture hotkey is only registered
    /// with the OS while in hotkey_only mode; otherwise it is validated and
    /// saved.
    fn apply_hotkey(&mut self, slot: Slot, spec: &str) {
        let other = match slot {
            Slot::Popup => self.store.settings.capture_hotkey.clone(),
            Slot::Capture => self.store.settings.hotkey.clone(),
        };
        let checked = hotkey::validate(spec, &other);
        let register_now =
            slot == Slot::Popup || self.store.settings.capture_mode == CaptureMode::HotkeyOnly;
        let result = match (checked, self.hotkeys.as_mut()) {
            (Err(e), _) => Err(e),
            (Ok(_), Some(hk)) if register_now => hk.set(slot, spec),
            (Ok(_), None) if register_now => {
                Err(t("Global hotkeys are unavailable (see the log)").to_string())
            }
            (Ok(label), _) => Ok(label),
        };
        match result {
            Ok(label) => {
                match slot {
                    Slot::Popup => {
                        self.store.settings.hotkey = label.clone();
                        self.ui.settings_panel.popup_input = label.clone();
                    }
                    Slot::Capture => {
                        self.store.settings.capture_hotkey = label.clone();
                        self.ui.settings_panel.capture_input = label.clone();
                    }
                }
                self.store.settings_changed();
                let msg = if register_now {
                    tf("{0} is active", &[&label])
                } else {
                    tf("{0} saved; active in \"Hotkey only\" mode", &[&label])
                };
                self.ui.settings_panel.set_status(slot, Ok(msg));
            }
            Err(e) => {
                let current = self
                    .hotkeys
                    .as_ref()
                    .and_then(|h| h.current_label(slot))
                    .unwrap_or_else(|| "none".into());
                self.ui
                    .settings_panel
                    .set_status(slot, Err(tf("{0}. Current: {1}", &[&e, &current])));
            }
        }
    }

    /// Debug builds only (see `dev_open`): "list", "add", "about",
    /// or "settings:<general|capture|storage|hotkeys>".
    fn dev_open_page(&mut self, ctx: &egui::Context, spec: &str) {
        let (view, page) = spec.split_once(':').unwrap_or((spec, ""));
        match view {
            "add" => self.show_popup(ctx, None, View::AddEntry),
            "settings" => {
                self.show_popup(ctx, None, View::Settings);
                if let Some(p) = crate::settings::SettingsPage::from_name(page) {
                    self.ui.settings_panel.page = p;
                }
            }
            "about" => {
                self.show_popup(ctx, None, View::List);
                self.ui.about.open = true;
            }
            _ => self.show_popup(ctx, None, View::List),
        }
    }

    /// Primary / secondary colour changed: save, rebuild the palette, and
    /// restyle (visuals only; fonts stay loaded).
    fn colors_changed(&mut self, ctx: &egui::Context) {
        self.store.settings_changed();
        let (primary, secondary) = self.store.settings.custom_colors();
        crate::theme::set_custom(primary, secondary);
        crate::theme::apply_visuals(ctx);
        ctx.request_repaint();
    }

    fn quit(&mut self) -> ! {
        self.flush();
        // Drop the tray icon first so it does not linger in the tray.
        self.tray = None;
        self.hotkeys = None;
        tracing::info!("quitting");
        std::process::exit(0);
    }

    fn flush(&mut self) {
        if self.store.is_dirty()
            && let Err(e) = self.store.save_now()
        {
            tracing::error!("final save failed: {e}");
        }
    }
}

impl eframe::App for CopyThatApp {
    /// Runs every frame and also while the window is hidden (eframe calls it
    /// after `request_repaint`), so events are handled even with no popup.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_events(ctx);
        self.enforce_hidden(ctx);
        if self.startup_checks == 0
            && let Some(spec) = self.dev_open.take()
        {
            self.dev_open_page(ctx, &spec);
        }

        // Closing the window (Alt+F4) only hides it; quit is in the tray.
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.hide_popup(ctx);
        }

        if let Some(wait) = self.store.maybe_save(Instant::now()) {
            ctx.request_repaint_after(wait);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.visible {
            return;
        }

        // Auto-close on focus loss, but only after we actually had focus.
        match ctx.input(|i| i.viewport().focused) {
            Some(true) => self.seen_focus = true,
            Some(false) if self.seen_focus => {
                self.hide_popup(&ctx);
                return;
            }
            _ => {}
        }
        self.pursue_focus(&ctx);
        // Keep the "N min ago" labels fresh while the popup is open.
        ctx.request_repaint_after(Duration::from_secs(30));

        let popup_hotkey = self.store.settings.hotkey.clone();
        // Surface card with a hairline border (Windows 11 also rounds the
        // window itself and draws a matching border, see
        // `win32::style_popup_window`).
        let pal = crate::theme::p();
        ui.painter().rect_filled(ui.max_rect(), 0.0, pal.surface);
        let actions = egui::Frame::new()
            .fill(pal.surface)
            .stroke(egui::Stroke::new(1.0, pal.border_strong))
            .corner_radius(egui::CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                let data = PopupData {
                    store: &self.store,
                    start_with_windows: self.start_with_windows,
                    popup_hotkey,
                    system_language: crate::i18n::detect(&self.system_languages),
                };
                self.ui.show(ui, &data)
            })
            .inner;
        for a in actions {
            self.apply_ui_action(&ctx, a);
            if !self.visible {
                break;
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.flush();
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui;

    /// The popup uses these symbols. egui's bundled fonts lack most of them,
    /// so the app relies on eframe's `system_fonts` fallback. This test
    /// installs the same provider and checks this machine's fonts cover them.
    #[test]
    fn ui_glyphs_render_with_system_fonts() {
        let ctx = egui::Context::default();
        ctx.add_font_provider(std::sync::Arc::new(
            egui_system_font_provider::SystemFontProvider::new(),
        ));
        let mut out = ctx.run_ui(Default::default(), |_ui| {});
        out.textures_delta.clear();
        let font = egui::FontId::proportional(14.0);
        for c in ['↵', '📌', '⚙', '…', '↑', '↓', '·', '×', '⚠'] {
            assert!(
                ctx.fonts_mut(|f| f.has_glyph(&font, c)),
                "missing glyph {c:?}"
            );
        }
    }

    /// Every character of every translation (Hindi, Japanese, Chinese …)
    /// must be drawable with this machine's fonts, or the UI shows boxes.
    #[test]
    fn every_translation_renders_with_system_fonts() {
        use crate::i18n::{KEYS, Lang, lookup};
        let ctx = egui::Context::default();
        ctx.add_font_provider(std::sync::Arc::new(
            egui_system_font_provider::SystemFontProvider::new(),
        ));
        crate::theme::install_fonts(&ctx);
        let mut out = ctx.run_ui(Default::default(), |_ui| {});
        out.textures_delta.clear();
        let font = egui::FontId::proportional(14.0);
        for lang in Lang::ALL {
            let mut missing = std::collections::BTreeSet::new();
            for key in KEYS {
                for c in lookup(lang, key).chars().chain(lang.native_name().chars()) {
                    if !c.is_whitespace() && !ctx.fonts_mut(|f| f.has_glyph(&font, c)) {
                        missing.insert(c);
                    }
                }
            }
            assert!(
                missing.is_empty(),
                "{}: no glyph for {missing:?}",
                lang.code()
            );
        }
    }
}
