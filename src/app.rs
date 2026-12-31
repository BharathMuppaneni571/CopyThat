//! Application state and event dispatch: hotkeys, tray, clipboard events,
//! popup lifecycle, and applying UI / settings actions. Rendering lives in
//! `popup_ui.rs`.

use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use chrono::Utc;
use eframe::egui::{self, ViewportCommand};
use global_hotkey::GlobalHotKeyEvent;
use tray_icon::menu::MenuEvent;
use uuid::Uuid;

use crate::behind::Behind;
use crate::clipboard::{self, Captured, ClipEvent, WatcherCmd, WatcherShared};
use crate::dock::{self, Dock, Phase};
use crate::editor::{EditorArgs, EditorLook};
use crate::hotkey::{self, Hotkeys, Slot};
use crate::i18n::{t, tf};
use crate::images;
use crate::notes::{self, NoteStore, SaveOutcome};
use crate::ocr;
use crate::paste;
use crate::platform::{self as win32, WindowHandle};
use crate::popup_ui::{PopupData, PopupUi, Tab, UiAction, View};
use crate::settings::{CaptureMode, SettingsAction, SettingsPanel};
use crate::store::{AddOutcome, EntryKind, Source, Store};
use crate::tray::{Tray, TrayCommand};
use crate::updater;

pub const WINDOW_SIZE: [f32; 2] = [520.0, 600.0];
const FOCUS_TIMEOUT: Duration = Duration::from_millis(300);
/// How often a popup kept on top checks which app has focus.
const OTHER_APP_CHECK: Duration = Duration::from_secs(1);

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
    /// The tray icon was left-clicked.
    TrayClick {
        foreground: Option<WindowHandle>,
    },
    /// A note editor window saved a draft (`closed` false) or exited.
    Editor {
        id: Uuid,
        closed: bool,
    },
    /// A note editor window is now on screen.
    EditorShown(Uuid),
    /// A Snooze button was clicked on a note's reminder notification.
    Snooze {
        id: Uuid,
        minutes: u32,
    },
    /// The file picker for importing notes closed: the chosen files, None
    /// when cancelled.
    ImportPicked(Result<Option<Vec<PathBuf>>, String>),
}

/// A running note editor process.
struct EditorProc {
    child: Child,
    stdin: Option<ChildStdin>,
}

impl EditorProc {
    /// Send one command line; false if the editor is gone.
    fn send(&mut self, line: &str) -> bool {
        let Some(stdin) = self.stdin.as_mut() else {
            return false;
        };
        writeln!(stdin, "{line}")
            .and_then(|()| stdin.flush())
            .is_ok()
    }

    fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

/// Everything the app needs, built in `main`.
pub struct AppDeps {
    pub store: Store,
    pub notes: NoteStore,
    pub data_dir: PathBuf,
    pub shared: Arc<WatcherShared>,
    pub clip_rx: Receiver<ClipEvent>,
    pub watcher_tx: Sender<WatcherCmd>,
    pub events_rx: Receiver<AppEvent>,
    /// For threads started later (note editor output readers).
    pub events_tx: Sender<AppEvent>,
    pub own_window: Option<WindowHandle>,
    pub hotkeys: Option<Hotkeys>,
    /// Startup registration errors, per slot.
    pub hotkey_errors: Vec<(Slot, String)>,
    pub tray: Option<Tray>,
    pub ocr_tx: Sender<ocr::OcrTask>,
    pub ocr_rx: Receiver<ocr::OcrResult>,
}

pub struct CopyThatApp {
    store: Store,
    notes: NoteStore,
    data_dir: PathBuf,
    /// Logs stay in the folder used at startup, even after a data move.
    logs_dir: PathBuf,
    shared: Arc<WatcherShared>,
    clip_rx: Receiver<ClipEvent>,
    watcher_tx: Sender<WatcherCmd>,
    events_rx: Receiver<AppEvent>,
    events_tx: Sender<AppEvent>,
    own_window: Option<WindowHandle>,
    hotkeys: Option<Hotkeys>,
    tray: Option<Tray>,
    /// Open note editor windows, by note.
    editors: HashMap<Uuid, EditorProc>,
    /// The look last sent to the editors (resent when it changes).
    editor_look: Option<EditorLook>,
    /// Notes deleted while their editor may still have been saving: late
    /// drafts for them are dropped instead of bringing the note back.
    deleted_notes: HashSet<Uuid>,
    start_with_windows: Option<bool>,
    ui: PopupUi,

    visible: bool,
    prev_window: Option<WindowHandle>,
    seen_focus: bool,
    /// The popup had keyboard focus last frame.
    has_focus: bool,
    /// When a popup kept on top last checked which app has focus.
    other_app_checked: Option<Instant>,
    preview_was_open: bool,
    /// Kept on top: the popup's shrinking to an icon and back.
    dock: Dock,
    /// Every monitor in pixels (Windows is asked when needed).
    #[cfg(not(windows))]
    monitors: Vec<egui::Rect>,
    /// What is behind the glass, blurred (see `look_behind`).
    behind: Option<Behind>,
    /// The system's own blur behind the glass is on (macOS, KDE).
    system_blur: bool,
    /// The popup opened a note editor and stays open behind it (not on top,
    /// not closed by losing focus to it); it comes back when the editor closes.
    behind_editor: bool,
    /// An editor to bring to the front next frame (see `raise_editor`).
    focus_editor: Option<Uuid>,
    /// Set while the popup is waiting to receive keyboard focus.
    focus_requested_at: Option<Instant>,
    /// Extra wake-ups right after startup (see `enforce_hidden`).
    startup_checks: u8,
    /// Windows display languages (most preferred first), for "auto".
    system_languages: Vec<String>,
    /// Debug builds only: `COPYTHAT_DEV_OPEN` opens the popup on a page at
    /// start, so screens can be checked without clicking.
    dev_open: Option<String>,
    update_state: updater::SharedState,
    ocr_tx: Sender<ocr::OcrTask>,
    ocr_rx: Receiver<ocr::OcrResult>,
    pub ocr_pending: HashSet<Uuid>,
    /// The import file picker is open (the popup is hidden meanwhile).
    importing: bool,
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
        let update_state = updater::new_state();
        let mut ui = PopupUi::new(panel);
        ui.about.update_state = update_state.clone();
        let mut app = Self {
            store: deps.store,
            notes: deps.notes,
            logs_dir: deps.data_dir.join("logs"),
            data_dir: deps.data_dir,
            shared: deps.shared,
            clip_rx: deps.clip_rx,
            watcher_tx: deps.watcher_tx,
            events_rx: deps.events_rx,
            events_tx: deps.events_tx,
            own_window: deps.own_window,
            hotkeys: deps.hotkeys,
            tray: deps.tray,
            editors: HashMap::new(),
            editor_look: None,
            deleted_notes: HashSet::new(),
            start_with_windows,
            ui,
            visible: false,
            prev_window: None,
            seen_focus: false,
            has_focus: false,
            other_app_checked: None,
            preview_was_open: false,
            dock: Dock::default(),
            #[cfg(not(windows))]
            monitors: Vec::new(),
            behind: None,
            system_blur: false,
            behind_editor: false,
            focus_editor: None,
            focus_requested_at: None,
            startup_checks: 10,
            system_languages: win32::preferred_ui_languages(),
            dev_open: if cfg!(debug_assertions) {
                std::env::var("COPYTHAT_DEV_OPEN").ok()
            } else {
                None
            },
            update_state,
            ocr_tx: deps.ocr_tx,
            ocr_rx: deps.ocr_rx,
            ocr_pending: HashSet::new(),
            importing: false,
        };
        app.remove_missing_images();
        app.queue_ocr_backfill();
        app
    }

    /// Forget image entries whose file was deleted outside the app, so they
    /// no longer show up in the list or in search.
    fn remove_missing_images(&mut self) -> usize {
        let n = self.store.remove_missing_images();
        if n > 0 {
            tracing::info!("removed {n} entries whose image file was deleted");
        }
        n
    }

    /// Queue OCR for existing image entries that don't have OCR text yet.
    fn queue_ocr_backfill(&mut self) {
        let ids: Vec<Uuid> = self.store.entries.iter().map(|e| e.id).collect();
        for id in ids {
            self.queue_ocr(id);
        }
    }

    /// Send an image entry to the OCR worker unless OCR is off, it already
    /// has a result (`Some("")` means "no text"), or it is already queued.
    fn queue_ocr(&mut self, id: Uuid) {
        if !self.store.settings.ocr_enabled || !self.store.settings.capture_images {
            return;
        }
        let Some(entry) = self.store.entries.iter().find(|e| e.id == id) else {
            return;
        };
        if entry.kind != EntryKind::Image
            || entry.ocr_text.is_some()
            || self.ocr_pending.contains(&id)
        {
            return;
        }
        let Some(file) = &entry.image_file else {
            return;
        };
        let path = self.store.images_dir().join(file);
        if !path.exists() {
            return;
        }
        tracing::info!("queuing OCR for {id}");
        self.ocr_pending.insert(id);
        let _ = self.ocr_tx.send(ocr::OcrTask {
            entry_id: id,
            image_path: path,
        });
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
        self.remove_missing_images();
        // Never "restore focus" to ourselves.
        self.prev_window = prev_window.filter(|w| Some(*w) != self.own_window);
        let out_of_icon = !self.visible && self.open_at_icon(ctx);
        if !self.visible
            && !out_of_icon
            && let Some(own) = self.own_window
            && !win32::center_on_cursor_monitor(own)
        {
            // Fall back to the middle of the current monitor; the window
            // starts far off-screen, so it must be moved somewhere.
            let (monitor, size) = ctx.input(|i| {
                let v = i.viewport();
                (v.monitor_size, v.outer_rect.map(|r| r.size()))
            });
            if let (Some(monitor), Some(size)) = (monitor, size) {
                let pos = ((monitor - size) * 0.5).max(egui::Vec2::ZERO);
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos.to_pos2()));
            }
        }
        if !self.visible {
            self.dock.opened_at = Some(Instant::now());
            // Pick up the paused glass where it can; else start it.
            let resumed = self.behind.as_mut().is_some_and(|b| b.resume(ctx));
            if !resumed {
                self.look_behind(ctx);
            }
        }
        self.ui.on_open(view);
        self.seen_focus = false;
        self.visible = true;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        // Focus is taken in `pursue_focus` once the window is really shown.
        self.focus_requested_at = Some(Instant::now());
        ctx.request_repaint();
    }

    /// Kept on top, the popup opens where its icon was last left.
    fn open_at_icon(&mut self, ctx: &egui::Context) -> bool {
        if !self.store.settings.keep_on_top {
            return false;
        }
        let Some((icon, area)) = self.icon_home(ctx) else {
            return false;
        };
        let ppp = ctx.pixels_per_point();
        let at = dock::unfold(icon, WINDOW_SIZE.into(), area);
        self.dock.icon_at = icon - at;
        self.dock.grown = Some((pixels(at, ppp), pixels(icon, ppp)));
        // At once on Windows: the glass looks behind the window right away.
        #[cfg(windows)]
        if let Some(own) = self.own_window {
            win32::move_window(own, pixels(at, ppp));
        }
        #[cfg(not(windows))]
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(at));
        true
    }

    /// Where the user last left the icon, on a screen that is there now, and
    /// that screen.
    fn icon_home(&self, ctx: &egui::Context) -> Option<(egui::Pos2, egui::Rect)> {
        let [x, y] = self.store.settings.dock_at?;
        let at = egui::pos2(x as f32, y as f32) / ctx.pixels_per_point();
        let icon = egui::Rect::from_min_size(at, dock::ICON_SIZE);
        let area = self.screen_area(ctx, icon.center())?;
        let at = dock::bring_back(icon, area).map_or(at, |to| dock::settle(to, area));
        Some((at, area))
    }

    /// Remember where the user left the icon.
    fn set_icon_home(&mut self, ctx: &egui::Context, at: egui::Pos2) {
        self.store.settings.dock_at = Some(pixels(at, ctx.pixels_per_point()));
        self.store.settings_changed();
    }

    /// Keep the icon in front, but hidden while another app is full screen
    /// under it (Windows).
    /// Elsewhere the system keeps full-screen apps in front by itself.
    #[cfg(windows)]
    fn make_way(&mut self, ctx: &egui::Context) {
        let Some(own) = self.own_window else { return };
        let called = self.focus_requested_at.is_some();
        let resting = self.visible
            && self.dock.phase == Phase::Icon
            && self.dock.dragged.is_none()
            && !called;
        if resting {
            let left = |at: Instant| at.saturating_duration_since(Instant::now());
            let wait = self.dock.check_at.map_or(Duration::ZERO, left);
            if !wait.is_zero() {
                ctx.request_repaint_after(wait);
                return;
            }
            self.dock.check_at = Some(Instant::now() + dock::FULLSCREEN_CHECK);
            ctx.request_repaint_after(dock::FULLSCREEN_CHECK);
        }
        let tuck = resting && win32::window_middle(own).is_some_and(win32::fullscreen_at);
        if resting || tuck != self.dock.tucked {
            // Each time: another window that is always on top covers the icon
            // when it is used.
            win32::show_quietly(own, !tuck);
        }
        if tuck != self.dock.tucked {
            tracing::debug!("full-screen app over the icon: {tuck}");
            self.dock.tucked = tuck;
            ctx.request_repaint();
        }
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

    /// The system's light or dark mode, or the user's choice, changed.
    fn theme_changed(&mut self, ctx: &egui::Context, system_light: bool) {
        let dark = !self.store.settings.theme.is_light(system_light);
        if dark == crate::theme::is_dark() {
            return;
        }
        crate::theme::set_dark(dark);
        crate::theme::apply(ctx);
        if self.visible {
            self.look_behind(ctx);
        }
        ctx.request_repaint();
    }

    /// Window style, glass opacity or glass text colour changed.
    fn glass_changed(&mut self, ctx: &egui::Context) {
        self.store.settings_changed();
        crate::theme::set_glass(self.store.settings.glass());
        crate::theme::set_glass_text(self.store.settings.glass_text());
        crate::theme::apply_visuals(ctx);
        ctx.request_repaint();
    }

    /// Start showing what is behind the glass window, blurred and live.
    fn look_behind(&mut self, ctx: &egui::Context) {
        self.behind = None;
        // The icon is solid.
        if crate::theme::glass().is_some()
            && !self.dock.is_icon()
            && let Some(own) = self.own_window
        {
            let mut behind = Behind::watch(ctx, own);
            if self.ui.settings_panel.preview_open() {
                behind.stop();
            }
            self.behind = Some(behind);
        }
        self.frost_changed(ctx);
    }

    /// Show the newest picture of what is behind the glass.
    fn take_behind(&mut self, ctx: &egui::Context) {
        if let Some(behind) = &mut self.behind {
            behind.take(ctx);
        }
        let frosted = self.behind.as_ref().and_then(Behind::picture).is_some();
        if frosted != crate::theme::is_frosted() {
            self.frost_changed(ctx);
        }
    }

    fn frost_changed(&mut self, ctx: &egui::Context) {
        let frosted = self.behind.as_ref().and_then(Behind::picture).is_some();
        crate::theme::set_frosted(frosted);
        crate::theme::apply_visuals(ctx);
    }

    /// The popup is kept on top (Keep on top) but another app has focus.
    fn kept_in_background(&self) -> bool {
        self.store.settings.keep_on_top && (!self.has_focus || self.dock.is_away())
    }

    /// Bring a popup kept on top forward again, with focus in the search,
    /// and paste into the app the user was just in.
    fn refocus_kept_popup(&mut self, ctx: &egui::Context, foreground: Option<WindowHandle>) {
        if let Some(w) = foreground.filter(|w| Some(*w) != self.own_window) {
            self.prev_window = Some(w);
        }
        self.focus_requested_at = Some(Instant::now());
        ctx.request_repaint();
    }

    /// While the popup is kept on top and another app has focus, remember
    /// that app, so choosing a copy pastes there. Checked when focus leaves
    /// and then once a second.
    fn track_other_app(&mut self, ctx: &egui::Context) {
        let due = self
            .other_app_checked
            .is_none_or(|at| at.elapsed() >= OTHER_APP_CHECK);
        if due {
            self.other_app_checked = Some(Instant::now());
            if let Some(w) = win32::foreground_window().filter(|w| Some(*w) != self.own_window) {
                self.prev_window = Some(w);
            }
        }
        ctx.request_repaint_after(OTHER_APP_CHECK);
    }

    fn hide_popup(&mut self, ctx: &egui::Context) {
        if self.behind_editor {
            self.behind_editor = false;
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop));
        }
        // A note being written is kept, however the popup closes (focus
        // loss, hotkey, Esc in the list).
        if let Some(UiAction::SaveNote { id, title, text }) = self.ui.take_note_draft() {
            self.save_note(id, &title, &text);
        }
        self.finish_removal();
        if self.visible {
            self.visible = false;
            if let Some(behind) = &self.behind {
                behind.pause();
            }
            self.ui.about.open = false;
            self.ui.settings_panel.close_preview();
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            if std::mem::take(&mut self.dock).is_icon() {
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(WINDOW_SIZE.into()));
            }
        }
    }

    /// Kept on top: shrink to an icon while the popup is not used, and grow
    /// back when the icon is clicked or the popup is called.
    fn move_dock(&mut self, ui: &egui::Ui) {
        let ctx = ui.ctx();
        let ppp = ctx.pixels_per_point();
        let called = self.focus_requested_at.is_some();
        let (pointer, down, pointer_moved) = ctx.input(|i| {
            let moved = |e: &egui::Event| matches!(e, egui::Event::PointerMoved(_));
            let p = &i.pointer;
            (p.hover_pos(), p.any_down(), i.events.iter().any(moved))
        });
        let window_at = ctx.input(|i| i.viewport().outer_rect).map(|r| r.min);
        self.dock.still = self.store.settings.reduce_motion == Some(true);
        let (_, moving) = self.dock.progress();
        if moving {
            ctx.request_repaint();
            return;
        }
        match self.dock.phase {
            Phase::Growing(_) => {
                self.dock.phase = Phase::Open;
                self.dock.opened_at = Some(Instant::now());
            }
            Phase::Shrinking(_) => {
                self.dock.phase = Phase::Icon;
                // Smaller first: a tall window is kept off the screen's end.
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(dock::ICON_SIZE));
                if let Some(at) = window_at {
                    let at = match self.dock.grown {
                        Some((_, [x, y])) if !self.dock.moved => {
                            egui::pos2(x as f32, y as f32) / ppp
                        }
                        _ => at,
                    };
                    ctx.send_viewport_cmd(ViewportCommand::OuterPosition(at));
                    // A window that opened in the middle sends its icon to
                    // where the user keeps it; one the user moved keeps it.
                    let to = if self.dock.moved {
                        let middle = at + dock::ICON_SIZE / 2.0;
                        let area = self.screen_area(ctx, middle);
                        let to = area.map_or(at, |area| dock::settle(at, area));
                        self.set_icon_home(ctx, to);
                        to
                    } else if self.dock.grown.is_none() {
                        self.icon_home(ctx).map_or(at, |(home, _)| home)
                    } else {
                        at
                    };
                    self.dock.settling = (to != at).then(|| (Instant::now(), at, to));
                }
                self.look_behind(ctx); // stops it
                ctx.request_repaint();
            }
            Phase::Unfolding => {
                // Still icon-sized until the system has resized the window.
                if ui.max_rect().width() > WINDOW_SIZE[0] * 0.9 {
                    self.dock.phase = Phase::Growing(Instant::now());
                    self.look_behind(ctx);
                    // The first look takes a moment: do not skip frames.
                    self.dock.phase = Phase::Growing(Instant::now());
                }
                ctx.request_repaint();
            }
            Phase::Open => {
                let opened = self.dock.opened_at;
                let placing = opened.is_some_and(|at| at.elapsed() < dock::PLACING);
                if let Some(at) = window_at.filter(|_| !down) {
                    let window = egui::Rect::from_min_size(at, WINDOW_SIZE.into());
                    if placing {
                        if let Some((window, _)) = &mut self.dock.grown {
                            *window = pixels(at, ppp);
                        }
                    } else if self.store.settings.keep_on_top
                        && let Some(area) = self.screen_area(ctx, window.center())
                        && let Some(to) = dock::bring_back(window, area)
                    {
                        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(to));
                    }
                }
                let away = self.store.settings.keep_on_top
                    && !called
                    && !self.has_focus
                    && pointer.is_none()
                    && !self.behind_editor
                    && !self.ui.settings_panel.preview_open();
                match self.dock.waited(away, dock::AWAY_DELAY) {
                    Ok(()) => {
                        self.dock.shrink(window_at.map(|at| pixels(at, ppp)));
                        ctx.request_repaint();
                    }
                    Err(Some(left)) => ctx.request_repaint_after(left),
                    Err(None) => {}
                }
            }
            Phase::Icon => {
                let icon = egui::Rect::from_min_size(ui.max_rect().min, dock::ICON_SIZE);
                let icon = egui::Rect::from_center_size(icon.center(), dock::LOGO_SIZE);
                let resp = ui
                    .interact(
                        icon,
                        egui::Id::unique("copythat-dock"),
                        egui::Sense::click_and_drag(),
                    )
                    .on_hover_cursor(egui::CursorIcon::Move);
                self.dock.hovered = resp.hovered();
                let screen = window_at.and_then(|at| {
                    let icon = egui::Rect::from_min_size(at, dock::ICON_SIZE);
                    Some((icon, self.screen_area(ctx, icon.center())?))
                });
                if resp.drag_started() {
                    self.dock.settling = None;
                    self.dock.dragged = window_at.map(|at| (at, false));
                    crate::theme::drag_window(ctx);
                } else if let Some((before, taken)) = self.dock.dragged {
                    // macOS and Linux keep the button's release to themselves.
                    // The pointer then comes back (X11), or moves over an icon
                    // that stays put.
                    let back = taken && pointer.is_some();
                    let still = pointer_moved && window_at == Some(before);
                    if !down || back || still {
                        self.dock.dragged = None;
                        if let Some((icon, area)) = screen {
                            let at = icon.min;
                            let to = dock::settle(at, area);
                            self.set_icon_home(ctx, to);
                            self.dock.settling = (to != at).then(|| (Instant::now(), at, to));
                        }
                    } else {
                        let taken = taken || pointer.is_none();
                        self.dock.dragged = window_at.map(|at| (at, taken));
                        ctx.request_repaint_after(Duration::from_millis(100));
                    }
                } else if self.dock.settling.is_none()
                    && let Some((icon, area)) = screen
                    && let Some(to) = dock::bring_back(icon, area)
                {
                    // Its monitor is gone or smaller. Not remembered, so it
                    // is back in its place when the monitor is.
                    let to = dock::settle(to, area);
                    self.dock.settling = Some((Instant::now(), icon.min, to));
                }
                if resp.clicked() {
                    self.focus_requested_at = Some(Instant::now());
                }
                if self.focus_requested_at.is_some() {
                    self.unfold(ctx, window_at);
                } else if let Some(at) = self.dock.settled_to() {
                    ctx.send_viewport_cmd(ViewportCommand::OuterPosition(at));
                    ctx.request_repaint();
                } else if self.has_focus
                    && self.dock.dragged.is_none()
                    && pointer.is_none_or(|at| !icon.contains(at))
                    && let Some(prev) = self.prev_window
                {
                    // Typing goes to the user's app, not to an icon. Not under
                    // the pointer: a press gives focus first, and dragging
                    // needs it.
                    paste::restore_focus(prev);
                    // That app may be always on top too, and now cover the icon.
                    let soon = Duration::from_millis(150);
                    self.dock.check_at = Some(Instant::now() + soon);
                    ctx.request_repaint_after(soon);
                }
            }
        }
    }

    /// Make the system window full size again, on screen and over the icon.
    fn unfold(&mut self, ctx: &egui::Context, icon: Option<egui::Pos2>) {
        self.dock.phase = Phase::Unfolding;
        self.dock.hovered = false;
        self.dock.dragged = None;
        // Called while on its way: open where it was going.
        let icon = self.dock.settling.take().map(|(_, _, to)| to).or(icon);
        self.dock.icon_at = egui::Vec2::ZERO;
        self.dock.grown = None;
        let area = icon.and_then(|at| self.screen_area(ctx, at + dock::ICON_SIZE / 2.0));
        if let (Some(icon), Some(area)) = (icon, area) {
            let ppp = ctx.pixels_per_point();
            let at = dock::unfold(icon, WINDOW_SIZE.into(), area);
            self.dock.icon_at = icon - at;
            self.dock.grown = Some((pixels(at, ppp), pixels(icon, ppp)));
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(at));
        }
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(WINDOW_SIZE.into()));
        ctx.request_repaint();
    }

    /// The screen at or nearest to a point (without the taskbar on Windows),
    /// in points.
    fn screen_area(&self, ctx: &egui::Context, at: egui::Pos2) -> Option<egui::Rect> {
        let ppp = ctx.pixels_per_point();
        #[cfg(windows)]
        let area = {
            let [l, t, r, b] = win32::work_area_at(pixels(at, ppp))?.map(|v| v as f32);
            egui::Rect::from_min_max(egui::pos2(l, t), egui::pos2(r, b))
        };
        #[cfg(not(windows))]
        let area = {
            let far = |m: &egui::Rect| m.distance_sq_to_pos(at * ppp);
            let nearest = |a: &&egui::Rect, b: &&egui::Rect| far(a).total_cmp(&far(b));
            *self.monitors.iter().min_by(nearest)?
        };
        Some(area / ppp)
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
        while let Ok(result) = self.ocr_rx.try_recv() {
            self.ocr_pending.remove(&result.entry_id);
            // A failure stays unrecorded so the next start retries it; an
            // empty result is stored so text-free images are not re-read.
            if let Some(text) = result.text {
                tracing::info!("OCR result for {}: {} chars", result.entry_id, text.len());
                self.store.set_ocr_text(result.entry_id, text);
            }
        }
        while let Ok(ev) = self.events_rx.try_recv() {
            match ev {
                AppEvent::Hotkey { event, foreground } => {
                    match self.hotkeys.as_ref().and_then(|h| h.which(&event)) {
                        // Kept on top but behind another app: come forward
                        // instead of closing.
                        Some(Slot::Popup) if self.visible && self.kept_in_background() => {
                            self.refocus_kept_popup(ctx, foreground);
                        }
                        Some(Slot::Popup) if self.visible => self.dismiss(ctx),
                        Some(Slot::Popup) => self.show_popup(ctx, foreground, View::List),
                        Some(Slot::Capture)
                            if self.store.settings.capture_mode == CaptureMode::HotkeyOnly =>
                        {
                            let _ = self.watcher_tx.send(WatcherCmd::CaptureNow);
                        }
                        Some(Slot::QuickNote) if self.visible => self.dismiss(ctx),
                        Some(Slot::QuickNote) => {
                            self.show_popup(ctx, foreground, View::List);
                            self.ui.start_quick_note();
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
                    self.theme_changed(ctx, light);
                }
                AppEvent::Menu(event) => {
                    let cmd = self.tray.as_ref().and_then(|t| t.command_for(&event));
                    if let Some(cmd) = cmd {
                        self.handle_tray(ctx, cmd);
                    }
                }
                AppEvent::TrayClick { foreground } => {
                    if self.visible && self.kept_in_background() {
                        self.refocus_kept_popup(ctx, foreground);
                    } else if self.visible {
                        self.dismiss(ctx);
                    } else {
                        self.show_popup(ctx, foreground, View::List);
                    }
                }
                AppEvent::ImportPicked(picked) => self.finish_import(ctx, picked),
                AppEvent::Snooze { id, minutes } => {
                    // Keeps a repeating reminder's schedule.
                    let at = Utc::now() + chrono::Duration::minutes(minutes.into());
                    if self.notes.snooze(id, at) {
                        self.ui.set_status(tf(
                            "Reminder set for {0}",
                            &[&crate::store::clock_time(at)],
                        ));
                    }
                }
                AppEvent::Editor { id, closed } => {
                    self.apply_note_drafts();
                    if closed && let Some(mut p) = self.editors.remove(&id) {
                        let _ = p.child.wait();
                        tracing::info!("note editor for {id} closed");
                        self.clean_note_images();
                        if self.editors.is_empty() {
                            self.return_from_editor(ctx);
                        }
                    }
                }
                AppEvent::EditorShown(id) => self.raise_editor(ctx, id),
            }
        }
    }

    fn on_clip_event(&mut self, ev: ClipEvent) {
        let outcome = match &ev.captured {
            Captured::Text(t) => Some(self.store.add_text(t, Source::Clipboard)),
            Captured::Image(img) => {
                let out = self.store.add_image(img);
                if matches!(out, AddOutcome::Added | AddOutcome::MovedToTop)
                    && let Some(id) = self.store.entries.first().map(|e| e.id)
                {
                    self.queue_ocr(id);
                }
                Some(out)
            }
            Captured::Nothing(_) => None,
        };
        tracing::debug!("clipboard event: {outcome:?}");
        if matches!(outcome, Some(AddOutcome::Added | AddOutcome::MovedToTop)) {
            let expires_at = match &ev.captured {
                Captured::Text(text) if !ev.manual => self.sensitive_expiry(text),
                _ => None,
            };
            self.store.mark_latest(ev.source_app.clone(), expires_at);
            if self.dock.is_icon() {
                self.dock.pulsed_at = Some(Instant::now());
            }
        }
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
            TrayCommand::OpenLogsFolder => self.open_folder(self.logs_dir.clone()),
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

    /// Move history and images to `dir` (None = the default folder) and keep
    /// running from there; nothing needs a restart.
    fn apply_data_dir(&mut self, dir: Option<String>) {
        let old_dir = self.data_dir.clone();
        let new_dir = match &dir {
            Some(path) => {
                let p = PathBuf::from(path);
                if let Err(e) = std::fs::create_dir_all(&p) {
                    let msg = tf("Cannot create folder: {0}", &[&e]);
                    self.ui.settings_panel.data_dir_status = Some(Err(msg));
                    return;
                }
                p
            }
            None => match crate::store::default_data_dir() {
                Some(d) => d,
                None => return,
            },
        };

        if new_dir == old_dir {
            self.ui.settings_panel.data_dir_status =
                Some(Err(t("That is already the current location.").to_string()));
            return;
        }

        if new_dir.starts_with(old_dir.join(crate::images::IMAGES_DIR)) {
            let msg = tf(
                "Could not move data: {0}",
                &[&"the new folder is inside the images folder"],
            );
            self.ui.settings_panel.data_dir_status = Some(Err(msg));
            return;
        }

        // Open editors write into the current folder: close them first.
        self.editors.retain(|_, p| p.running());
        if !self.editors.is_empty() {
            self.ui.settings_panel.data_dir_status =
                Some(Err(t("Close the note editor windows first.").to_string()));
            return;
        }

        if !win32::confirm("CopyThat", t("Move all data to the new location?")) {
            return;
        }
        self.apply_note_drafts();

        // Copy, then point the default folder at the copy, and only then
        // delete the originals: a failure part-way leaves the old data in use.
        let moved = self
            .store
            .save_now()
            .and_then(|()| self.notes.save_now())
            .map_err(|e| e.to_string())
            .and_then(|()| Self::copy_data(&old_dir, &new_dir))
            .and_then(|()| {
                crate::store::write_data_location(dir.is_some().then_some(new_dir.as_path()))
                    .map_err(|e| e.to_string())
            });
        if let Err(e) = moved {
            let msg = tf("Could not move data: {0}", &[&e]);
            tracing::error!("{msg}");
            self.ui.settings_panel.data_dir_status = Some(Err(msg));
            return;
        }

        self.store.relocate(&new_dir);
        self.notes.relocate(&new_dir);
        self.store.settings.data_dir = dir;
        self.store.settings_changed();
        if let Err(e) = self.store.save_now() {
            tracing::error!("saving history in the new data folder failed: {e}");
        }
        self.shared
            .set_images_dir(new_dir.join(crate::images::IMAGES_DIR));
        self.data_dir = new_dir;
        Self::remove_data(&old_dir);

        let msg = if self.store.settings.data_dir.is_some() {
            t("Data moved to the new location.")
        } else {
            t("Data moved back to the default location.")
        };
        self.ui.settings_panel.data_dir_status = Some(Ok(msg.to_string()));
        self.ui.set_status(msg);
    }

    /// Copy history.json, notes.json and the images folder from `src` to `dst`.
    fn copy_data(src: &Path, dst: &Path) -> Result<(), String> {
        use std::fs;

        let map_err = |e: std::io::Error| e.to_string();

        for file in [crate::store::HISTORY_FILE, notes::NOTES_FILE] {
            let from = src.join(file);
            if from.exists() {
                fs::copy(&from, dst.join(file)).map_err(map_err)?;
            }
        }

        let src_images = src.join(crate::images::IMAGES_DIR);
        if src_images.is_dir() {
            copy_dir(&src_images, &dst.join(crate::images::IMAGES_DIR)).map_err(map_err)?;
        }
        tracing::info!("data copied from {} to {}", src.display(), dst.display());
        Ok(())
    }

    /// Delete the moved data from `src`; logs and the folder itself stay.
    fn remove_data(src: &Path) {
        use std::fs;
        let _ = fs::remove_file(src.join(crate::store::HISTORY_FILE));
        let _ = fs::remove_file(src.join(crate::store::TEMP_FILE));
        let _ = fs::remove_file(src.join(notes::NOTES_FILE));
        let _ = fs::remove_file(src.join(notes::NOTES_TEMP_FILE));
        let _ = fs::remove_dir_all(src.join(notes::DRAFTS_DIR));
        let _ = fs::remove_dir_all(src.join(crate::editor::WEBVIEW_DIR));
        let _ = fs::remove_dir_all(src.join(crate::images::IMAGES_DIR));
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
                // The entry leaves the current tab, so say where it went.
                match self.store.toggle_pin(id) {
                    Some(true) => self.ui.set_status(t("Moved to Pinned")),
                    Some(false) => self.ui.set_status(t("Moved to History")),
                    None => {}
                }
                self.ui.select_after_refresh(id);
            }
            UiAction::Delete(id) => {
                self.store.remove(id);
            }
            UiAction::PreviewImage(id) => {
                if let Some(e) = self.store.get(id)
                    && let Some(name) = e.image_file.clone()
                {
                    let file = crate::store::StorageFileInfo {
                        name,
                        bytes: e.image_bytes.unwrap_or(0),
                        dimensions: e.image_size,
                        modified: None,
                    };
                    self.ui
                        .settings_panel
                        .open_preview(ctx, &file, self.store.images_dir());
                    ctx.request_repaint();
                }
            }
            UiAction::EditEntry(id) => {
                if let Some(entry) = self.store.get(id) {
                    self.ui.editor = entry.text.clone();
                    self.ui.editing_id = Some(id);
                    self.ui.view = View::AddEntry;
                    self.ui.focus_editor = true;
                }
            }
            UiAction::UpdateEntry(id, text) => {
                if self.store.update_text(id, text) {
                    self.ui.set_status(t("Entry updated"));
                }
            }
            UiAction::AddManual(text) => {
                let outcome = self.store.add_text(&text, Source::Manual);
                tracing::info!("manual entry: {outcome:?}");
                self.ui.set_status(t("Entry added"));
            }
            UiAction::SaveNote { id, title, text } => self.save_note(id, &title, &text),
            UiAction::TogglePinNote(id) => {
                // A note stays on the Notes tab either way.
                match self.notes.toggle_pin(id) {
                    Some(true) => self.ui.set_status(t("Pinned")),
                    Some(false) => self.ui.set_status(t("Unpinned")),
                    None => {}
                }
                self.ui.select_after_refresh(id);
            }
            UiAction::DeleteNote(id) => self.delete_note(id),
            UiAction::CopyNote(id) => self.copy_note(ctx, id),
            UiAction::OpenNote(id) => self.open_editor(ctx, id),
            UiAction::NoteFromEntry(id) => {
                let Some(text) = self
                    .store
                    .get(id)
                    .filter(|e| e.kind == EntryKind::Text)
                    .map(|e| e.text.clone())
                else {
                    return;
                };
                let note = Uuid::new_v4();
                if let SaveOutcome::Created(note) = self.notes.save_rich(note, "", &text, "") {
                    self.ui.set_status(t("Note saved"));
                    self.open_editor(ctx, Some(note));
                }
            }
            UiAction::SetReminder(id, at, repeat) => self.set_reminder(id, at, repeat),
            UiAction::SetNoteColor(id, color) => {
                self.notes.set_color(id, color);
            }
            UiAction::SetNoteLabels(id, labels) => {
                self.notes.set_labels(id, &labels);
            }
            UiAction::PasteAs(target, how) => self.paste_as(ctx, target, how),
            UiAction::PasteMerged(ids) => self.paste_merged(ctx, &ids),
            UiAction::SetNoteArchived(id, archived) => {
                if self.notes.set_archived(id, archived) {
                    self.ui.set_status(if archived {
                        t("Note archived")
                    } else {
                        t("Note moved back to Notes")
                    });
                }
            }
            UiAction::Close => self.dismiss(ctx),
            UiAction::Settings(a) => self.apply_settings_action(ctx, a),
        }
    }

    /// Write every note, archived ones too, to a new folder of Markdown
    /// files in Documents, then open the folder.
    fn export_notes(&mut self) {
        self.apply_note_drafts();
        let status = if self.notes.notes.is_empty() {
            Err(t("There are no notes to export.").to_string())
        } else {
            match crate::markdown::default_export_parent() {
                None => Err(t("Could not find your Documents folder.").to_string()),
                Some(parent) => {
                    let dir =
                        parent.join(crate::markdown::export_folder_name(chrono::Local::now()));
                    let images = notes::note_images_dir(&self.data_dir);
                    match crate::markdown::export_notes(&self.notes.notes, &images, &dir) {
                        Ok(done) => {
                            tracing::info!(
                                "exported {} notes and {} images",
                                done.notes,
                                done.images
                            );
                            self.open_folder(dir.clone());
                            Ok(tf(
                                "Exported {0} notes to {1}",
                                &[&done.notes, &dir.display()],
                            ))
                        }
                        Err(e) => {
                            tracing::error!("note export failed: {e}");
                            Err(tf("Could not export notes: {0}", &[&e]))
                        }
                    }
                }
            }
        };
        self.ui.settings_panel.notes_status = Some(status);
    }

    /// Hide the popup and open the system file picker on its own thread.
    fn start_import(&mut self, ctx: &egui::Context) {
        if self.importing {
            return;
        }
        self.importing = true;
        self.ui.settings_panel.notes_status = None;
        self.hide_popup(ctx);
        let (tx, ctx) = (self.events_tx.clone(), ctx.clone());
        let title = t("Import notes");
        let started = std::thread::Builder::new()
            .name("import-picker".into())
            .spawn(move || {
                let _ = tx.send(AppEvent::ImportPicked(win32::pick_text_files(title)));
                ctx.request_repaint();
            });
        if let Err(e) = started {
            self.importing = false;
            self.finish_import_error(e.to_string());
        }
    }

    /// Add the picked files as notes and show them on the Notes tab.
    fn finish_import(&mut self, ctx: &egui::Context, picked: Result<Option<Vec<PathBuf>>, String>) {
        self.importing = false;
        let paths = match picked {
            Ok(Some(paths)) => paths,
            Ok(None) => {
                self.show_popup(ctx, None, View::Settings);
                return;
            }
            Err(e) => {
                tracing::warn!("file picker failed: {e}");
                self.show_popup(ctx, None, View::Settings);
                self.finish_import_error(e);
                return;
            }
        };
        let mut read = Vec::new();
        let mut failed = 0usize;
        for path in &paths {
            let note = if crate::markdown::is_markdown_path(path) {
                crate::markdown::read_markdown_file(path)
            } else {
                Err("not a .md, .markdown or .txt file".into())
            };
            match note {
                Ok(note) => read.push(note),
                Err(e) => {
                    tracing::warn!("cannot import {}: {e}", path.display());
                    failed += 1;
                }
            }
        }
        let ids = self.notes.import(read);
        tracing::info!("imported {} notes, {failed} files skipped", ids.len());
        self.show_popup(ctx, None, View::List);
        self.ui.set_tab(Tab::Notes);
        if let Some(&first) = ids.first() {
            self.ui.select_after_refresh(first);
        }
        self.ui.set_status(if failed == 0 {
            tf("Imported {0} notes", &[&ids.len()])
        } else {
            tf(
                "Imported {0} notes. {1} files could not be read.",
                &[&ids.len(), &failed],
            )
        });
    }

    fn finish_import_error(&mut self, e: String) {
        self.ui.settings_panel.notes_status =
            Some(Err(tf("Could not open the file picker: {0}", &[&e])));
    }

    fn save_note(&mut self, id: Option<Uuid>, title: &str, text: &str) {
        let outcome = self.notes.save(id, title, text);
        tracing::info!("note save: {outcome:?}");
        match outcome {
            SaveOutcome::Created(id) | SaveOutcome::Updated(id) => {
                self.ui.set_status(t("Note saved"));
                self.ui.select_after_refresh(id);
            }
            SaveOutcome::Unchanged(id) => self.ui.select_after_refresh(id),
            SaveOutcome::Empty | SaveOutcome::Missing => {}
        }
    }

    /// Show a notification for each note whose reminder is due, and wake up
    /// again for the next one. Checked at least every minute, so a clock
    /// change or sleep does not delay a reminder for long.
    /// When a new copy of `text` should be deleted: only when it looks like
    /// a code, card number, key or password and the setting is on.
    fn sensitive_expiry(&self, text: &str) -> Option<chrono::DateTime<Utc>> {
        let minutes = self.store.settings.clear_sensitive_minutes;
        if minutes == 0 {
            return None;
        }
        let kind = crate::smart::looks_sensitive(text)?;
        tracing::debug!("copy looks sensitive ({kind:?}); deleting in {minutes} min");
        Some(Utc::now() + chrono::Duration::minutes(i64::from(minutes)))
    }

    /// Delete sensitive copies whose time is up, and wake again for the next
    /// one, even while the popup is hidden.
    fn expire_sensitive(&mut self, ctx: &egui::Context) {
        let now = Utc::now();
        let removed = self.store.remove_expired(now);
        if removed > 0 {
            tracing::info!("deleted {removed} sensitive copies");
        }
        if let Some(next) = self.store.next_expiry() {
            let wait = (next - now).to_std().unwrap_or_default();
            ctx.request_repaint_after(wait + std::time::Duration::from_millis(50));
        }
    }

    fn fire_reminders(&mut self, ctx: &egui::Context) {
        let now = Utc::now();
        for note in self.notes.take_due(now) {
            let title = note.display_title().unwrap_or(t("Untitled note"));
            tracing::info!("reminder for note {}", note.id);
            let toast = {
                let (tx, ctx, id) = (self.events_tx.clone(), ctx.clone(), note.id);
                let snooze = [5, 10].map(|m| (m, tf("Snooze {0} min", &[&m])));
                let on_snooze = move |minutes| {
                    let _ = tx.send(AppEvent::Snooze { id, minutes });
                    ctx.request_repaint();
                };
                // macOS shows an alert, which needs a button that just closes it.
                #[cfg(target_os = "macos")]
                let result = crate::platform::reminder_toast(
                    t("Reminder"),
                    title,
                    t("Close"),
                    &snooze,
                    on_snooze,
                );
                #[cfg(not(target_os = "macos"))]
                let result =
                    crate::platform::reminder_toast(t("Reminder"), title, &snooze, on_snooze);
                result
                    .inspect_err(|e| {
                        tracing::warn!("reminder notification with snooze failed: {e}")
                    })
                    .is_ok()
            };
            let shown = toast
                || self
                    .tray
                    .as_ref()
                    .is_some_and(|tray| tray.notify(t("Reminder"), title));
            if !shown {
                tracing::warn!("reminder notification could not be shown");
            }
        }
        if let Some(next) = self.notes.next_reminder() {
            let wait = (next - now).to_std().unwrap_or_default();
            ctx.request_repaint_after(wait.min(Duration::from_secs(60)));
        }
    }

    fn set_reminder(
        &mut self,
        id: Uuid,
        at: Option<chrono::DateTime<Utc>>,
        repeat: Option<crate::notes::RepeatEvery>,
    ) {
        if !self.notes.set_repeating_reminder(id, at, repeat) {
            return;
        }
        let msg = match at {
            Some(at) => tf("Reminder set for {0}", &[&crate::store::clock_time(at)]),
            None => t("Reminder removed").to_string(),
        };
        self.ui.set_status(msg);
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
            // Deleted while the popup was open: drop it instead of failing.
            if self.remove_missing_images() > 0 {
                self.ui
                    .set_status(t("The image file was deleted, so the entry was removed."));
                return;
            }
            self.ui
                .set_status(tf("Could not copy to the clipboard: {0}", &[&e]));
            return;
        }
        self.paste_or_close(ctx);
    }

    /// Put several text entries on the clipboard as one block, one per
    /// line in the order they were picked, then paste or close like
    /// choosing one. History is not changed.
    fn paste_merged(&mut self, ctx: &egui::Context, ids: &[Uuid]) {
        let texts: Vec<&str> = ids
            .iter()
            .filter_map(|&id| self.store.get(id))
            .filter(|e| e.kind == EntryKind::Text)
            .map(|e| e.text.trim_end_matches(['\r', '\n']))
            .collect();
        if texts.is_empty() {
            self.ui.set_status(t("Nothing to paste"));
            return;
        }
        let text = texts.join("\n");
        if let Err(e) = clipboard::write_text(&self.shared, &text) {
            self.ui
                .set_status(tf("Could not copy to the clipboard: {0}", &[&e]));
            return;
        }
        self.paste_or_close(ctx);
    }

    /// Put a note's text on the clipboard, then close (and auto-paste).
    /// Put a text entry or note on the clipboard changed as picked (as plain
    /// text), then paste or close like choosing it. What is stored stays
    /// as it was.
    fn paste_as(
        &mut self,
        ctx: &egui::Context,
        target: crate::popup_ui::PasteTarget,
        how: crate::paste_as::PasteAs,
    ) {
        use crate::popup_ui::PasteTarget;
        let text = match target {
            PasteTarget::Entry(id) => self
                .store
                .get(id)
                .filter(|e| e.kind == EntryKind::Text)
                .map(|e| e.text.clone()),
            PasteTarget::Note(id) => self.notes.get(id).map(|n| n.text.clone()),
        };
        let Some(text) = text else {
            return;
        };
        let text = how.apply(&text);
        if text.is_empty() {
            self.ui.set_status(t("Nothing to paste"));
            return;
        }
        if let Err(e) = clipboard::write_text(&self.shared, &text) {
            self.ui
                .set_status(tf("Could not copy to the clipboard: {0}", &[&e]));
            return;
        }
        self.paste_or_close(ctx);
    }

    fn copy_note(&mut self, ctx: &egui::Context, id: Uuid) {
        let Some(note) = self.notes.get(id) else {
            return;
        };
        // Rich notes go on the clipboard as HTML (with their images) plus
        // plain text, so they paste formatted where that is supported.
        let result = match note.html.as_deref().filter(|h| !h.trim().is_empty()) {
            Some(html) => {
                let html = notes::clipboard_html(&self.data_dir, html);
                clipboard::write_html(&self.shared, &html, &note.text)
            }
            None => clipboard::write_text(&self.shared, &note.text),
        };
        if let Err(e) = result {
            self.ui
                .set_status(tf("Could not copy to the clipboard: {0}", &[&e]));
            return;
        }
        self.paste_or_close(ctx);
    }

    // ------------------------------------------------------ note editor

    /// The look the editor windows should have now.
    fn current_look(&self) -> EditorLook {
        let (primary, secondary) = self.store.settings.custom_colors();
        EditorLook {
            lang: crate::i18n::current().code().to_string(),
            dark: crate::theme::is_dark(),
            primary,
            secondary,
            corners: crate::theme::corners(),
            glass: self.store.settings.glass(),
            glass_text: self.store.settings.glass_text(),
        }
    }

    /// Open the editor window on a note (or a new one). If it is already
    /// open, bring that window forward instead of opening a second one.
    fn open_editor(&mut self, ctx: &egui::Context, id: Option<Uuid>) {
        if let Some(id) = id
            && let Some(p) = self.editors.get_mut(&id)
        {
            if p.running() {
                self.stay_behind_editor();
                self.raise_editor(ctx, id);
                return;
            }
            self.editors.remove(&id);
        }
        // The editor reads notes.json: make sure it is current.
        self.apply_note_drafts();
        if self.notes.is_dirty()
            && let Err(e) = self.notes.save_now()
        {
            tracing::error!("saving notes before opening the editor failed: {e}");
        }
        let note_id = id.unwrap_or_else(Uuid::new_v4);
        match self.spawn_editor(ctx, note_id) {
            Ok(proc) => {
                tracing::info!("opened note editor for {note_id}");
                self.editors.insert(note_id, proc);
                self.editor_look = Some(self.current_look());
                // The popup stays on top until the editor reports it is on
                // screen; dropping it now would flash it behind other windows.
                self.stay_behind_editor();
            }
            Err(e) => {
                tracing::error!("cannot open the note editor: {e}");
                self.ui
                    .set_status(tf("Could not open the note editor: {0}", &[&e]));
                // Plain notes can still be written in the popup.
                let note = id.and_then(|id| self.notes.get(id));
                if note.is_none_or(|n| n.html.is_none()) {
                    self.ui.open_note_editor(note);
                }
            }
        }
    }

    fn spawn_editor(&self, ctx: &egui::Context, id: Uuid) -> Result<EditorProc, String> {
        use std::io::BufRead;
        use std::process::{Command, Stdio};

        let program = crate::editor::editor_program()?;
        let mut child = Command::new(program)
            .args(EditorArgs::to_args(
                id,
                &self.data_dir,
                &self.current_look(),
            ))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let stdin = child.stdin.take();
        if let Some(out) = child.stdout.take() {
            let tx = self.events_tx.clone();
            let ctx = ctx.clone();
            let spawned = std::thread::Builder::new()
                .name("note-editor-output".into())
                .spawn(move || {
                    for line in std::io::BufReader::new(out).lines() {
                        let Ok(line) = line else { break };
                        if line.starts_with("saved ") {
                            let _ = tx.send(AppEvent::Editor { id, closed: false });
                            ctx.request_repaint();
                        } else if line == "shown" {
                            let _ = tx.send(AppEvent::EditorShown(id));
                            ctx.request_repaint();
                        }
                    }
                    let _ = tx.send(AppEvent::Editor { id, closed: true });
                    ctx.request_repaint();
                });
            if let Err(e) = spawned {
                let _ = child.kill();
                return Err(e.to_string());
            }
        }
        Ok(EditorProc { child, stdin })
    }

    /// Apply the editors' saved drafts to the notes, then delete them once
    /// notes.json holds them.
    fn apply_note_drafts(&mut self) {
        let drafts = notes::pending_drafts(&self.data_dir);
        if drafts.is_empty() {
            return;
        }
        let mut last = None;
        for (_, d) in &drafts {
            if self.deleted_notes.contains(&d.id) {
                continue;
            }
            let outcome = self.notes.save_rich(d.id, &d.title, &d.text, &d.html);
            tracing::debug!("note draft applied: {outcome:?}");
            if let SaveOutcome::Created(id) | SaveOutcome::Updated(id) = outcome {
                last = Some(id);
            }
        }
        match self.notes.save_now() {
            Ok(()) => {
                for (path, _) in drafts {
                    let _ = std::fs::remove_file(path);
                }
            }
            Err(e) => tracing::error!("saving notes from the editor failed: {e}"),
        }
        if let Some(id) = last {
            self.ui.select_after_refresh(id);
        }
    }

    /// Remove note images no note uses, unless an editor is open (it may
    /// hold an image that is not saved into its note yet).
    fn clean_note_images(&mut self) {
        self.editors.retain(|_, p| p.running());
        if !self.editors.is_empty() {
            return;
        }
        let n = notes::cleanup_note_images(&self.data_dir, &self.notes.referenced_images());
        if n > 0 {
            tracing::info!("removed {n} unused note images");
        }
    }

    /// The editor window takes focus; the popup stays open under it instead
    /// of closing (same as with the storage image preview).
    fn stay_behind_editor(&mut self) {
        if self.visible {
            self.behind_editor = true;
        }
    }

    /// An editor window is on screen: take the popup off always-on-top so
    /// the editor sits above it.
    fn drop_below_editor(&mut self, ctx: &egui::Context) {
        if self.behind_editor && self.visible {
            #[cfg(windows)]
            if let Some(own) = self.own_window {
                win32::drop_topmost(own);
            }
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(egui::WindowLevel::Normal));
        }
    }

    /// Put editor `id` in front of the popup: drop the popup's always-on-top
    /// now, focus the editor next frame. Leaving always-on-top lifts the popup
    /// above every normal window, so focusing first would leave it behind.
    fn raise_editor(&mut self, ctx: &egui::Context, id: Uuid) {
        self.drop_below_editor(ctx);
        self.focus_editor = Some(id);
        ctx.request_repaint();
    }

    /// Second half of `raise_editor`, run once the level change is applied.
    fn focus_pending_editor(&mut self) {
        let Some(id) = self.focus_editor.take() else {
            return;
        };
        // The editor is another process: Windows lets it take the foreground
        // only if we, the foreground app, allow it.
        #[cfg(windows)]
        win32::allow_foreground();
        if let Some(p) = self.editors.get_mut(&id) {
            p.send("focus");
        }
    }

    /// The last editor closed: put the popup back on top and give it focus.
    fn return_from_editor(&mut self, ctx: &egui::Context) {
        if !self.behind_editor {
            return;
        }
        self.behind_editor = false;
        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop));
        if self.visible {
            self.seen_focus = false;
            self.focus_requested_at = Some(Instant::now());
            ctx.request_repaint();
        }
    }

    /// Keep open editor windows in the app's look (theme, colours, corners).
    fn sync_editor_look(&mut self) {
        if self.editors.is_empty() {
            return;
        }
        let look = self.current_look();
        if self.editor_look.as_ref() == Some(&look) {
            return;
        }
        let line = format!("look {}", serde_json::to_string(&look).unwrap_or_default());
        for p in self.editors.values_mut() {
            p.send(&line);
        }
        self.editor_look = Some(look);
    }

    /// After a copy: hide and paste into the previous window (auto-paste),
    /// or just hide and give focus back.
    fn paste_or_close(&mut self, ctx: &egui::Context) {
        // Kept on top: stay open. Paste into the app the user was in, or
        // only copy.
        if self.store.settings.keep_on_top {
            let pasted = self.store.settings.auto_paste
                && self.prev_window.is_some_and(|t| {
                    paste::restore_focus(t) && {
                        paste::send_ctrl_v_later(t);
                        true
                    }
                });
            if !pasted {
                self.ui.set_status(t("Copied"));
            }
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
            SettingsAction::SetClearSensitiveMinutes(minutes) => {
                self.store.settings.clear_sensitive_minutes = minutes;
                self.store.settings_changed();
                self.store
                    .reset_expiry(self.store.settings.clear_sensitive_minutes);
                self.expire_sensitive(ctx);
            }
            SettingsAction::SetIgnoredApps(apps) => {
                self.store.settings.ignored_apps = apps;
                self.store.settings_changed();
                self.shared.apply_settings(&self.store.settings);
            }
            SettingsAction::SetMaxEntries(n) => self.store.set_max_entries(n),
            SettingsAction::SetMaxStorageMb(n) => self.store.set_max_storage_mb(n),
            SettingsAction::SetCaptureImages(on) => {
                self.store.settings.capture_images = on;
                self.store.settings_changed();
                self.shared.apply_settings(&self.store.settings);
            }
            SettingsAction::SetOcrEnabled(on) => {
                self.store.settings.ocr_enabled = on;
                self.store.settings_changed();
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
            SettingsAction::ExportNotes => self.export_notes(),
            SettingsAction::ImportNotes => self.start_import(ctx),
            SettingsAction::OpenFolder(dir) => self.open_folder(dir),
            SettingsAction::SetPrimaryColor(c) => {
                self.store.settings.primary_color = c.map(crate::theme::format_hex);
                self.colors_changed(ctx);
            }
            SettingsAction::SetSecondaryColor(c) => {
                self.store.settings.secondary_color = c.map(crate::theme::format_hex);
                self.colors_changed(ctx);
            }
            SettingsAction::SetReduceMotion(choice) => {
                self.store.settings.reduce_motion = choice;
                self.store.settings_changed();
                crate::theme::set_reduce_motion(
                    choice.unwrap_or_else(crate::platform::system_reduces_motion),
                );
                ctx.request_repaint();
            }
            SettingsAction::SetTheme(theme) => {
                self.store.settings.theme = theme;
                self.store.settings_changed();
                self.theme_changed(ctx, win32::apps_use_light_theme());
            }
            SettingsAction::SetWindowStyle(style) => {
                self.store.settings.window_style = style;
                self.glass_changed(ctx);
                self.look_behind(ctx);
            }
            SettingsAction::SetGlassOpacity(v) => {
                self.store.settings.glass_opacity =
                    v.clamp(crate::theme::GLASS_MIN, crate::theme::GLASS_MAX);
                self.glass_changed(ctx);
            }
            SettingsAction::SetGlassTextColor(c) => {
                self.store.settings.glass_text_color = c.map(crate::theme::format_hex);
                self.glass_changed(ctx);
            }
            SettingsAction::SetKeepOnTop(on) => {
                self.store.settings.keep_on_top = on;
                self.store.settings_changed();
                if on {
                    let at = ctx.input(|i| i.viewport().outer_rect).map(|r| r.min);
                    self.dock
                        .shrink(at.map(|at| pixels(at, ctx.pixels_per_point())));
                }
                ctx.request_repaint();
            }
            SettingsAction::SetCornerStyle(style) => {
                self.store.settings.corner_style = style;
                self.store.settings_changed();
                crate::theme::set_corners(style);
                crate::theme::apply_visuals(ctx);
                ctx.request_repaint();
            }
            SettingsAction::SetDataDir(dir) => {
                self.apply_data_dir(dir);
            }
            SettingsAction::DeleteStorageFile(name) => {
                if let Some(pos) = self
                    .store
                    .entries
                    .iter()
                    .position(|e| e.image_file.as_deref() == Some(&name))
                {
                    let e = self.store.entries.remove(pos);
                    images::delete_files(self.store.images_dir(), &name);
                    drop(e);
                    self.store.settings_changed();
                } else {
                    images::delete_files(self.store.images_dir(), &name);
                }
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
        let s = &self.store.settings;
        let others: Vec<&str> = Slot::ALL
            .into_iter()
            .filter(|&o| o != slot)
            .map(|o| match o {
                Slot::Popup => s.hotkey.as_str(),
                Slot::Capture => s.capture_hotkey.as_str(),
                Slot::QuickNote => s.quick_note_hotkey.as_str(),
            })
            .collect();
        let checked = hotkey::validate(spec, &others);
        let register_now = slot != Slot::Capture || s.capture_mode == CaptureMode::HotkeyOnly;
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
                    Slot::QuickNote => {
                        self.store.settings.quick_note_hotkey = label.clone();
                        self.ui.settings_panel.quick_note_input = label.clone();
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
            "notes" => {
                self.show_popup(ctx, None, View::List);
                self.ui.set_tab(crate::popup_ui::Tab::Notes);
            }
            "note" => {
                self.show_popup(ctx, None, View::List);
                self.ui.start_new_note();
            }
            // The note editor window on the newest note (or a new one).
            "editor" => {
                let id = self.notes.notes.first().map(|n| n.id);
                self.open_editor(ctx, id);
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

    /// "Restart now" after an update: start the new version, then quit. The
    /// new one waits for this process to exit (see `updater::RESTARTED_ARG`).
    fn restart(&mut self) {
        // Open editors would lose their connection: close them first.
        self.editors.retain(|_, p| p.running());
        if !self.editors.is_empty() {
            self.ui
                .about
                .set_error(t("Close the note editor windows first.").to_string());
            return;
        }
        let installed = self.update_state.lock().unwrap().installed_exe.clone();
        let exe = match installed.map_or_else(std::env::current_exe, Ok) {
            Ok(exe) => exe,
            Err(e) => return self.ui.about.set_error(e.to_string()),
        };
        self.flush();
        match updater::launch_new_version(&exe) {
            Ok(()) => {
                tracing::info!("restarting into {}", exe.display());
                self.quit();
            }
            Err(e) => {
                tracing::error!("restart failed: {e}");
                self.ui.about.set_error(tf("Could not restart: {0}", &[&e]));
            }
        }
    }

    /// Remove a note for good. The popup's Undo toast has already run out,
    /// so this says nothing.
    fn delete_note(&mut self, id: Uuid) {
        // Close its editor without saving, and drop its drafts.
        if let Some(mut p) = self.editors.remove(&id) {
            if !p.send("discard") {
                let _ = p.child.kill();
            }
            std::thread::spawn(move || {
                let _ = p.child.wait();
            });
        }
        self.deleted_notes.insert(id);
        notes::remove_drafts(&self.data_dir, id);
        if self.notes.remove(id).is_some() {
            self.clean_note_images();
        }
    }

    /// Carry out a delete still waiting on the popup's Undo: the popup is
    /// closing or the app quitting, and Undo goes with it.
    fn finish_removal(&mut self) {
        match self.ui.take_removal() {
            Some(UiAction::Delete(id)) => {
                self.store.remove(id);
            }
            Some(UiAction::DeleteNote(id)) => self.delete_note(id),
            _ => {}
        }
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
        if let Some(UiAction::SaveNote { id, title, text }) = self.ui.take_note_draft() {
            self.save_note(id, &title, &text);
        }
        self.finish_removal();
        self.apply_note_drafts();
        if self.store.is_dirty()
            && let Err(e) = self.store.save_now()
        {
            tracing::error!("final save failed: {e}");
        }
        if self.notes.is_dirty()
            && let Err(e) = self.notes.save_now()
        {
            tracing::error!("final notes save failed: {e}");
        }
    }
}

/// A point on the screen in whole pixels.
fn pixels(at: egui::Pos2, pixels_per_point: f32) -> [i32; 2] {
    let at = (at * pixels_per_point).round();
    [at.x as i32, at.y as i32]
}

/// Copy a folder tree.
fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let to = dst.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_dir(&entry.path(), &to)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

impl eframe::App for CopyThatApp {
    /// Runs every frame and also while the window is hidden (eframe calls it
    /// after `request_repaint`), so events are handled even with no popup.
    #[cfg_attr(windows, allow(unused_variables))]
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        #[cfg(not(windows))]
        if let Some(window) = frame.winit_window() {
            self.monitors = window
                .available_monitors()
                .map(|m| {
                    let (at, size) = (m.position(), m.size());
                    egui::Rect::from_min_size(
                        egui::pos2(at.x as f32, at.y as f32),
                        egui::vec2(size.width as f32, size.height as f32),
                    )
                })
                .collect();
        }
        self.focus_pending_editor();
        self.drain_events(ctx);
        self.enforce_hidden(ctx);
        #[cfg(windows)]
        self.make_way(ctx);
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
        self.fire_reminders(ctx);
        self.expire_sensitive(ctx);
        if let Some(wait) = self.notes.maybe_save(Instant::now()) {
            ctx.request_repaint_after(wait);
        }
        self.sync_editor_look();
    }

    /// Fully transparent, so only the rounded card drawn in `ui` shows.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.visible {
            return;
        }
        self.take_behind(&ctx);
        let glass = crate::theme::glass().is_some();
        let blur = glass && self.dock.phase == Phase::Open;
        if blur != self.system_blur {
            self.system_blur = blur;
            // macOS and KDE on Wayland; does nothing elsewhere.
            if let Some(window) = frame.winit_window() {
                window.set_blur(blur);
            }
        }

        // Windows does not hand focus back to the popup (a no-taskbar tool
        // window) when the preview window closes, so take it back ourselves.
        let preview_open = self.ui.settings_panel.preview_open();
        if self.preview_was_open && !preview_open {
            self.seen_focus = false;
            self.focus_requested_at = Some(Instant::now());
            self.look_behind(&ctx);
        }
        // Only one window of a program can follow a screen: the preview
        // covers the popup, so it goes first.
        if !self.preview_was_open
            && preview_open
            && let Some(behind) = &mut self.behind
        {
            behind.stop();
        }
        self.preview_was_open = preview_open;

        // Auto-close on focus loss, but only after we actually had focus.
        // The image preview is its own window, so focus moving there is fine.
        // Kept on top (the pin), it stays open and remembers the app the
        // user moved to, for pasting.
        let focused = ctx.input(|i| i.viewport().focused);
        let was_focused = std::mem::replace(&mut self.has_focus, focused == Some(true));
        // The glass follows at full pace only while the popup is in use.
        if let Some(behind) = &self.behind {
            behind.set_active(self.has_focus);
        }
        match focused {
            Some(true) => self.seen_focus = true,
            Some(false) if self.store.settings.keep_on_top => {
                if was_focused {
                    self.other_app_checked = None;
                }
                self.track_other_app(&ctx);
            }
            Some(false)
                if self.seen_focus
                    && !self.ui.settings_panel.preview_open()
                    && !self.behind_editor =>
            {
                self.hide_popup(&ctx);
                return;
            }
            _ => {}
        }
        self.move_dock(ui);
        self.pursue_focus(&ctx);
        // Keep the "N min ago" labels fresh while the popup is open.
        ctx.request_repaint_after(Duration::from_secs(30));

        let popup_hotkey = self.store.settings.hotkey.clone();
        // The window is transparent: this card with a hairline border is its
        // visible shape, rounded by the corner style (Settings → Appearance).
        // Windows 11's own corner and border are off, see
        // `win32::style_popup_window`.
        let pal = crate::theme::p();
        // Kept on top it shrinks to an icon, `e` of the way.
        let window = ui.max_rect();
        let (e, _) = self.dock.progress();
        let icon_at = if window.width() > WINDOW_SIZE[0] * 0.9 {
            self.dock.icon_at
        } else {
            egui::Vec2::ZERO
        };
        let icon = egui::Rect::from_min_size(window.min + icon_at, dock::ICON_SIZE);
        // It swells a little under the pointer and when a copy is saved.
        let hover = ctx.animate_bool_with_time(
            egui::Id::unique("copythat-dock-hover"),
            self.dock.hovered,
            0.12,
        );
        let pulse = self.dock.pulse();
        let swell = self.dock.swell(hover, pulse.unwrap_or(0.0));
        let card = dock::card(window, icon, e, swell);
        let radius = dock::radius(e, swell);
        let corner = egui::CornerRadius::same(radius);
        if glass {
            let behind = self.behind.as_ref().and_then(Behind::picture);
            let pane = crate::theme::glass_pane(card, window, radius, behind, &pal);
            ui.painter().add(pane);
        }
        // The icon has no outline: the logo has its own.
        let edge = |c: egui::Color32| c.gamma_multiply(1.0 - e);
        let solid = if glass { e } else { 1.0 };
        ui.painter().rect(
            card,
            corner,
            pal.surface.gamma_multiply(solid),
            egui::Stroke::new(1.0, edge(crate::theme::window_edge(&pal))),
            egui::StrokeKind::Inside,
        );
        let actions = if self.dock.is_icon() {
            Vec::new()
        } else {
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(window));
            if e > 0.0 {
                // Inside the rounded corners.
                ui.shrink_clip_rect(card.shrink(0.3 * f32::from(radius)));
                ui.multiply_opacity((1.0 - 1.5 * e).max(0.0));
            }
            self.ui.logo_away = e > 0.0;
            // 1 px for the outline.
            let margin = egui::Margin::symmetric(13, 11);
            let content = egui::Frame::new().inner_margin(margin).show(&mut ui, |ui| {
                ui.set_min_size(ui.available_size());
                let data = PopupData {
                    store: &self.store,
                    notes: &self.notes,
                    start_with_windows: self.start_with_windows,
                    popup_hotkey,
                    system_language: crate::i18n::detect(&self.system_languages),
                    ocr_pending: &self.ocr_pending,
                    auto_paste: self.store.settings.auto_paste,
                    keep_on_top: self.store.settings.keep_on_top,
                };
                self.ui.show(ui, &data)
            });
            content.inner
        };
        // In dark mode a faint light edge just inside the border, as macOS
        // draws on dark windows, so the window's shape reads against a
        // dark desktop.
        if glass {
            let mut rim = ui.painter().clone();
            rim.multiply_opacity(1.0 - e);
            crate::theme::glass_rim(&rim, card, radius, pal.dark);
        } else if pal.dark {
            ui.painter().rect_stroke(
                card.shrink(1.0),
                egui::CornerRadius::same(radius.saturating_sub(1)),
                egui::Stroke::new(1.0, edge(egui::Color32::from_white_alpha(14))),
                egui::StrokeKind::Inside,
            );
        }
        if e > 0.0
            && let Some(logo) = self.ui.logo(&ctx)
        {
            egui::Image::new(&logo).paint_at(ui, dock::logo(window, icon, e, swell));
        }
        if let Some(pulse) = pulse {
            let ring = egui::Stroke::new(2.0, pal.accent.gamma_multiply(pulse));
            ui.painter()
                .circle_stroke(icon.center(), dock::ICON_SIZE.x / 2.0 - 1.0, ring);
            ctx.request_repaint();
        }
        for a in actions {
            self.apply_ui_action(&ctx, a);
            if !self.visible {
                break;
            }
        }
        if std::mem::take(&mut self.ui.about.restart_requested) {
            self.restart();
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
