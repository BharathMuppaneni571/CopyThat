//! Settings model (persisted inside history.json) and the settings panel UI.

use eframe::egui;
use serde::{Deserialize, Serialize};

/// The startup switch's name: Windows users know it as "Start with Windows";
/// macOS and Linux have no such phrase, so they get a neutral one.
#[cfg(target_os = "windows")]
const START_AT_LOGIN: &str = "Start with Windows";
#[cfg(not(target_os = "windows"))]
const START_AT_LOGIN: &str = "Start at login";

/// Shown when the startup setting can't be read.
#[cfg(target_os = "windows")]
const START_AT_LOGIN_UNAVAILABLE: &str =
    "Start with Windows is unavailable (registry not readable).";
#[cfg(not(target_os = "windows"))]
const START_AT_LOGIN_UNAVAILABLE: &str = "Start at login is unavailable.";

// ------------------------------------------------------------------ model
// (Phase 0 data contract: every field is stored under "settings" in
// history.json. Unknown or missing fields fall back to the defaults.)

pub const DEFAULT_HOTKEY: &str = "Ctrl+Shift+V";
/// `language` value meaning "follow Windows".
pub const LANGUAGE_AUTO: &str = "auto";
pub const DEFAULT_CAPTURE_HOTKEY: &str = "Ctrl+Shift+C";
pub const DEFAULT_QUICK_NOTE_HOTKEY: &str = "Ctrl+Shift+N";
pub const MIN_MAX_ENTRIES: usize = 20;
pub const MAX_MAX_ENTRIES: usize = 1000;
pub const DEFAULT_MAX_ENTRIES: usize = 500;
/// `max_entries` / `max_storage_mb` value meaning "no limit".
pub const UNLIMITED: u64 = 0;
pub const DEFAULT_MAX_STORAGE_MB: u64 = 1024;
pub const MAX_MAX_STORAGE_MB: u64 = 1_000_000;
pub const DEFAULT_MAX_IMAGE_MB: u64 = 200;
pub const MIN_MAX_IMAGE_MB: u64 = 1;
pub const MAX_MAX_IMAGE_MB: u64 = 200;

/// How clipboard changes become history entries (F3).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum CaptureMode {
    /// Every copy is recorded.
    #[default]
    Always,
    /// Nothing is recorded automatically; the capture hotkey saves the
    /// current clipboard.
    HotkeyOnly,
    /// Nothing is recorded until resumed.
    Paused,
}

impl CaptureMode {
    pub const ALL: [CaptureMode; 3] = [Self::Always, Self::HotkeyOnly, Self::Paused];

    pub fn label(self) -> &'static str {
        match self {
            Self::Always => t("Always"),
            Self::HotkeyOnly => t("Hotkey only"),
            Self::Paused => t("Paused"),
        }
    }

    pub fn as_u8(self) -> u8 {
        self as u8
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::HotkeyOnly,
            2 => Self::Paused,
            _ => Self::Always,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    /// Opens the popup.
    pub hotkey: String,
    /// Saves the current clipboard; registered only in hotkey_only mode.
    pub capture_hotkey: String,
    /// Opens the popup on a new note.
    pub quick_note_hotkey: String,
    pub auto_paste: bool,
    pub capture_mode: CaptureMode,
    /// Mode that "Resume capture" returns to (never `Paused`).
    pub resume_capture_mode: CaptureMode,
    /// 0 = unlimited, otherwise 20..=1000.
    pub max_entries: usize,
    /// 0 = unlimited. Counts text bytes plus image PNG bytes.
    pub max_storage_mb: u64,
    pub capture_images: bool,
    /// Run OCR on captured images so they are searchable by text content.
    pub ocr_enabled: bool,
    /// Per-image limit on the encoded PNG size.
    pub max_image_mb: u64,
    /// User colour for primary buttons and selections, "#RRGGBB"; None =
    /// design default (Settings → Appearance).
    pub primary_color: Option<String>,
    /// User colour for switches, the selected row, pins and links.
    pub secondary_color: Option<String>,
    /// Corner shape of the window, buttons and cards (Settings → Appearance).
    pub corner_style: theme::CornerStyle,
    /// Fewer animations (Settings → Appearance). None = follow the system's
    /// accessibility setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reduce_motion: Option<bool>,
    /// "auto" (follow the Windows display language) or a language code.
    pub language: String,
    /// Custom data directory path. None = default (%APPDATA%\CopyThat).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_dir: Option<String>,
    /// Copies that look like a one-time code, card number, key or password
    /// are deleted this many minutes after they are copied. 0 = never.
    pub clear_sensitive_minutes: u32,
    /// Apps whose copies are never saved, by name as the system reports it
    /// (matched without regard to case).
    pub ignored_apps: Vec<String>,
    /// Light or dark look (Settings → Appearance → Theme).
    pub theme: ThemeChoice,
    /// Solid window or see-through glass (Settings → Appearance → Window).
    pub window_style: WindowStyle,
    /// How opaque the glass is, in percent (theme::GLASS_MIN..=GLASS_MAX).
    pub glass_opacity: u8,
    /// Text colour in the glass style, "#RRGGBB"; None = the mode's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glass_text_color: Option<String>,
    /// The popup stays open above other apps instead of closing when it
    /// loses focus (the pin button in the header).
    pub keep_on_top: bool,
    /// Where the user last left the icon of a window kept on top, in pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dock_at: Option<[i32; 2]>,
}

/// Light, dark, or whatever the system uses.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    /// Whether to look light, when the system's own mode is `system_light`.
    pub fn is_light(self, system_light: bool) -> bool {
        match self {
            Self::System => system_light,
            Self::Light => true,
            Self::Dark => false,
        }
    }
}

/// The popup window's look: solid, or see-through glass.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum WindowStyle {
    #[default]
    Solid,
    Glass,
}

/// Glass opacity a new glass window starts with, in percent.
/// Windows frosts what is behind the glass and macOS blurs it, so less tint
/// will do there. Most Linux desktops show it sharp, so the tint starts
/// stronger to keep the list easy to read.
pub const DEFAULT_GLASS_OPACITY: u8 = if cfg!(target_os = "windows") {
    55
} else if cfg!(target_os = "macos") {
    80
} else {
    88
};

impl Default for Settings {
    fn default() -> Self {
        Self {
            hotkey: DEFAULT_HOTKEY.to_string(),
            capture_hotkey: DEFAULT_CAPTURE_HOTKEY.to_string(),
            quick_note_hotkey: DEFAULT_QUICK_NOTE_HOTKEY.to_string(),
            auto_paste: true,
            capture_mode: CaptureMode::Always,
            resume_capture_mode: CaptureMode::Always,
            max_entries: DEFAULT_MAX_ENTRIES,
            max_storage_mb: DEFAULT_MAX_STORAGE_MB,
            capture_images: true,
            ocr_enabled: true,
            max_image_mb: DEFAULT_MAX_IMAGE_MB,
            primary_color: None,
            secondary_color: None,
            corner_style: theme::CornerStyle::default(),
            reduce_motion: None,
            language: LANGUAGE_AUTO.to_string(),
            data_dir: None,
            clear_sensitive_minutes: DEFAULT_CLEAR_SENSITIVE_MINUTES,
            ignored_apps: Vec::new(),
            theme: ThemeChoice::System,
            window_style: WindowStyle::Solid,
            glass_opacity: DEFAULT_GLASS_OPACITY,
            glass_text_color: None,
            keep_on_top: false,
            dock_at: None,
        }
    }
}

/// Minutes before a copy that looks sensitive is deleted, by default.
pub const DEFAULT_CLEAR_SENSITIVE_MINUTES: u32 = 5;
/// The longest wait that can be picked, in minutes.
pub const MAX_CLEAR_SENSITIVE_MINUTES: u32 = 60;

/// True when `app` (as the system names it) is on the `ignored` list:
/// the same name in any case, or the name followed by a version or
/// edition ("1Password" matches "1Password 7").
pub fn app_is_ignored(ignored: &[String], app: &str) -> bool {
    let app = app.trim().to_lowercase();
    let app = app.strip_suffix(".exe").unwrap_or(&app);
    !app.is_empty()
        && ignored.iter().any(|name| {
            let name = name.trim().to_lowercase();
            let name = name.strip_suffix(".exe").unwrap_or(&name);
            !name.is_empty()
                && (app == name
                    || app
                        .strip_prefix(name)
                        .is_some_and(|rest| rest.starts_with(' ')))
        })
}

/// 0 stays 0 (unlimited); anything else is clamped to 20..=1000.
pub fn clamp_max_entries(n: usize) -> usize {
    if n == 0 {
        0
    } else {
        n.clamp(MIN_MAX_ENTRIES, MAX_MAX_ENTRIES)
    }
}

/// 0 stays 0 (unlimited); anything else is capped.
pub fn clamp_max_storage_mb(n: u64) -> u64 {
    n.min(MAX_MAX_STORAGE_MB)
}

pub fn clamp_max_image_mb(n: u64) -> u64 {
    n.clamp(MIN_MAX_IMAGE_MB, MAX_MAX_IMAGE_MB)
}

impl Settings {
    /// Repair values that may have been hand-edited into an invalid state.
    pub fn sanitize(&mut self) {
        self.max_entries = clamp_max_entries(self.max_entries);
        self.max_storage_mb = clamp_max_storage_mb(self.max_storage_mb);
        self.max_image_mb = clamp_max_image_mb(self.max_image_mb);
        if self.hotkey.trim().is_empty() {
            self.hotkey = DEFAULT_HOTKEY.to_string();
        }
        self.glass_opacity = self.glass_opacity.clamp(theme::GLASS_MIN, theme::GLASS_MAX);
        if self.capture_hotkey.trim().is_empty() {
            self.capture_hotkey = DEFAULT_CAPTURE_HOTKEY.to_string();
        }
        if self.quick_note_hotkey.trim().is_empty() {
            self.quick_note_hotkey = DEFAULT_QUICK_NOTE_HOTKEY.to_string();
        }
        for c in [&mut self.primary_color, &mut self.secondary_color] {
            if c.as_deref().and_then(crate::theme::parse_hex).is_none() {
                *c = None;
            }
        }
        if self.language != LANGUAGE_AUTO && crate::i18n::Lang::from_code(&self.language).is_none()
        {
            self.language = LANGUAGE_AUTO.to_string();
        }
        if self.resume_capture_mode == CaptureMode::Paused {
            self.resume_capture_mode = CaptureMode::Always;
        }
        self.clear_sensitive_minutes = self
            .clear_sensitive_minutes
            .min(MAX_CLEAR_SENSITIVE_MINUTES);
        let mut apps: Vec<String> = Vec::new();
        for app in self.ignored_apps.drain(..) {
            let app = app.trim().to_string();
            if !app.is_empty() && !apps.iter().any(|a| a.eq_ignore_ascii_case(&app)) {
                apps.push(app);
            }
        }
        self.ignored_apps = apps;
    }

    /// The user colours, parsed (None = design default).
    pub fn custom_colors(&self) -> (Option<[u8; 3]>, Option<[u8; 3]>) {
        let parse = |c: &Option<String>| c.as_deref().and_then(crate::theme::parse_hex);
        (parse(&self.primary_color), parse(&self.secondary_color))
    }

    /// Glass opacity in percent while the glass style is on; None = solid.
    pub fn glass(&self) -> Option<u8> {
        (self.window_style == WindowStyle::Glass).then_some(self.glass_opacity)
    }

    /// The glass text colour, when the user picked one.
    pub fn glass_text(&self) -> Option<[u8; 3]> {
        self.glass_text_color
            .as_deref()
            .and_then(crate::theme::parse_hex)
    }

    pub fn max_storage_bytes(&self) -> Option<u64> {
        (self.max_storage_mb != UNLIMITED).then(|| self.max_storage_mb * 1024 * 1024)
    }

    pub fn max_image_bytes(&self) -> u64 {
        self.max_image_mb * 1024 * 1024
    }

    /// Switch mode, remembering the last active (non-paused) mode for Resume.
    pub fn set_capture_mode(&mut self, mode: CaptureMode) {
        if mode != CaptureMode::Paused {
            self.resume_capture_mode = mode;
        }
        self.capture_mode = mode;
    }

    /// Pause, or resume to the remembered mode.
    pub fn toggle_pause(&mut self) {
        if self.capture_mode == CaptureMode::Paused {
            self.capture_mode = self.resume_capture_mode;
        } else {
            self.set_capture_mode(CaptureMode::Paused);
        }
    }
}

// ------------------------------------------------------------------ panel
// Sidebar (General / Capture / Storage / Hotkeys) plus a content pane, in
// the design's style: segmented control, switches, spinners, banners.

use crate::behind::Behind;
use crate::hotkey::Slot;
use crate::i18n::{t, tf};
use crate::platform::{self, WindowHandle};
use crate::theme;

/// Actions the settings panel asks the app to perform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsAction {
    ApplyHotkey(Slot, String),
    SetCaptureMode(CaptureMode),
    TogglePause,
    SetAutoPaste(bool),
    SetMaxEntries(usize),
    SetMaxStorageMb(u64),
    SetCaptureImages(bool),
    SetOcrEnabled(bool),
    SetMaxImageMb(u64),
    SetStartWithWindows(bool),
    ClearUnpinned,
    OpenDataFolder,
    /// Write every note to a new folder of Markdown files.
    ExportNotes,
    /// Pick Markdown or text files and add them as notes.
    ImportNotes,
    /// Open a folder in the file manager.
    OpenFolder(std::path::PathBuf),
    /// None = back to the design default.
    SetPrimaryColor(Option<[u8; 3]>),
    SetSecondaryColor(Option<[u8; 3]>),
    SetCornerStyle(theme::CornerStyle),
    /// Some = the user's choice; None = follow the system setting again.
    SetReduceMotion(Option<bool>),
    /// "auto" or a language code.
    SetLanguage(String),
    /// Custom data directory. None = reset to default (%APPDATA%\CopyThat).
    SetDataDir(Option<String>),
    /// Delete a file from the images directory by name.
    DeleteStorageFile(String),
    /// 0 = keep copies that look sensitive like any other.
    SetClearSensitiveMinutes(u32),
    /// The apps whose copies are never saved.
    SetIgnoredApps(Vec<String>),
    SetTheme(ThemeChoice),
    SetWindowStyle(WindowStyle),
    /// Glass opacity in percent.
    SetGlassOpacity(u8),
    /// Glass text colour; None = the mode's own.
    SetGlassTextColor(Option<[u8; 3]>),
    /// Keep the popup open above other apps (true) or close it when it
    /// loses focus (false).
    SetKeepOnTop(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsPage {
    #[default]
    General,
    Capture,
    Storage,
    Hotkeys,
    Appearance,
}

impl SettingsPage {
    /// Parse a page name (used by the debug-only `COPYTHAT_DEV_OPEN` switch).
    pub fn from_name(s: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|p| p.id().eq_ignore_ascii_case(s))
    }

    /// Stable English id (not translated), e.g. "general".
    fn id(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Capture => "capture",
            Self::Storage => "storage",
            Self::Hotkeys => "hotkeys",
            Self::Appearance => "appearance",
        }
    }

    const ALL: [SettingsPage; 5] = [
        Self::General,
        Self::Capture,
        Self::Storage,
        Self::Hotkeys,
        Self::Appearance,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::General => t("General"),
            Self::Capture => t("Capture"),
            Self::Storage => t("Storage"),
            Self::Hotkeys => t("Hotkeys"),
            Self::Appearance => t("Appearance"),
        }
    }
}

/// Transient UI state for the settings panel (text being typed, results).
#[derive(Default)]
pub struct SettingsPanel {
    pub page: SettingsPage,
    pub popup_input: String,
    pub capture_input: String,
    pub quick_note_input: String,
    pub popup_status: Option<Result<String, String>>,
    pub capture_status: Option<Result<String, String>>,
    pub quick_note_status: Option<Result<String, String>>,
    pub confirm_clear: bool,
    pub data_dir_input: String,
    pub data_dir_status: Option<Result<String, String>>,
    /// The last notes export's result.
    pub notes_status: Option<Result<String, String>>,
    preview: Option<StoragePreview>,
    /// The app name typed into "Ignore apps", not yet added.
    pub ignore_input: String,
    /// The page on screen and when it appeared, for its fade.
    page_shown: Option<(SettingsPage, f64)>,
}

/// Text files larger than this are cut off in the preview; egui re-lays out
/// the whole text every frame.
const PREVIEW_TEXT_LIMIT: usize = 256 * 1024;
const MIN_ZOOM: f32 = 0.05;
const MAX_ZOOM: f32 = 8.0;

enum PreviewBody {
    Image(egui::TextureHandle),
    Text(String),
}

/// A storage file opened full-window from the Storage page, or an image from
/// its row in the list.
struct StoragePreview {
    name: String,
    info: String,
    body: PreviewBody,
    /// None = fit to the window.
    zoom: Option<f32>,
    /// Fit-to-window zoom from the last frame, for the percent label.
    fit: f32,
    deletable: bool,
    glass: PreviewGlass,
}

/// The preview window's own glass and title bar.
#[derive(Default)]
struct PreviewGlass {
    window: Option<WindowHandle>,
    behind: Option<Behind>,
    /// The mode it was made for.
    dark: Option<bool>,
    /// The title bar's colours as last set.
    bar: Option<[[u8; 3]; 2]>,
    /// Frames spent looking for the window.
    looked: u8,
}

impl PreviewGlass {
    /// Keep up with the theme and with what is behind the window.
    fn update(&mut self, ctx: &egui::Context, title: &str) {
        if self.window.is_none() && self.looked < 20 {
            // It exists from the end of its first frame.
            self.window = platform::own_window_titled(title);
            self.looked += 1;
            ctx.request_repaint();
        }
        let Some(window) = self.window else { return };
        let c = theme::p();
        if self.dark != Some(c.dark) {
            self.dark = Some(c.dark);
            self.behind = None;
        }
        if theme::glass().is_none() {
            self.behind = None;
        } else {
            self.behind
                .get_or_insert_with(|| Behind::watch(ctx, window))
                .take(ctx);
        }
        let top = self.behind.as_ref().and_then(Behind::top);
        let bar = [theme::rgb(top.unwrap_or(c.surface)), theme::rgb(c.text)];
        if self.bar != Some(bar) {
            self.bar = Some(bar);
            platform::set_title_bar(window, bar[0], bar[1]);
        }
    }
}

#[derive(Clone, Copy)]
enum ZoomCmd {
    In,
    Out,
    Actual,
    Fit,
}

/// Upload a full image, downscaled if the GPU cannot hold it in one texture.
fn preview_texture(ctx: &egui::Context, name: &str, img: image::RgbaImage) -> egui::TextureHandle {
    let max = ctx.input(|i| i.max_texture_side) as u32;
    let img = if img.width() > max || img.height() > max {
        let s = max as f32 / img.width().max(img.height()) as f32;
        let w = ((img.width() as f32 * s) as u32).max(1);
        let h = ((img.height() as f32 * s) as u32).max(1);
        image::imageops::resize(&img, w, h, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let color = egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    );
    ctx.load_texture(
        format!("storage-preview-{name}"),
        color,
        egui::TextureOptions::LINEAR,
    )
}

/// Inputs the panel shows but does not own.
pub struct PanelData<'a> {
    pub settings: &'a Settings,
    /// None if the HKCU Run key could not be read.
    pub start_with_windows: Option<bool>,
    pub storage_used: u64,
    pub entry_count: usize,
    /// Language Windows asks for (shown as "Automatic (…)").
    pub system_language: crate::i18n::Lang,
    /// Total bytes on disk (history.json + images). Only set on the Storage page.
    pub disk_usage: Option<u64>,
    /// Top N largest files for the storage details section. Only set on the Storage page.
    pub large_files: Option<Vec<crate::store::StorageFileInfo>>,
    /// The store's images folder; previews read from here.
    pub images_dir: &'a std::path::Path,
    /// Apps that copies in history came from, newest first, for the
    /// "Ignore apps" suggestions. Only set on the Capture page.
    pub recent_apps: Vec<String>,
}

/// The choices for "Clear sensitive copies", in minutes (0 = off).
const CLEAR_SENSITIVE_CHOICES: [u32; 5] = [0, 1, 5, 15, 60];

/// Labels for [`CLEAR_SENSITIVE_CHOICES`] (translated at runtime).
fn clear_sensitive_labels() -> [String; 5] {
    [
        t("Off").to_string(),
        tf("{0} min", &[&1]),
        tf("{0} min", &[&5]),
        tf("{0} min", &[&15]),
        t("1 hour").to_string(),
    ]
}

/// Segmented-control labels for Capture Mode (translated at runtime).
fn mode_labels() -> [&'static str; 3] {
    [t("Always"), t("Hotkey"), t("Paused")]
}

impl SettingsPanel {
    pub fn new(settings: &Settings) -> Self {
        Self {
            popup_input: settings.hotkey.clone(),
            capture_input: settings.capture_hotkey.clone(),
            quick_note_input: settings.quick_note_hotkey.clone(),
            data_dir_input: settings.data_dir.clone().unwrap_or_default(),
            ..Default::default()
        }
    }

    pub fn set_status(&mut self, slot: Slot, status: Result<String, String>) {
        match slot {
            Slot::Popup => self.popup_status = Some(status),
            Slot::Capture => self.capture_status = Some(status),
            Slot::QuickNote => self.quick_note_status = Some(status),
        }
    }

    /// Draw sidebar + page. Returns the actions the user triggered.
    pub fn show(&mut self, ui: &mut egui::Ui, data: &PanelData<'_>) -> Vec<SettingsAction> {
        let mut actions = Vec::new();
        let height = ui.available_height();
        ui.horizontal_top(|ui| {
            // ---- sidebar
            let pal = theme::p();
            egui::Frame::new()
                .fill(theme::control_fill(&pal, pal.card))
                .corner_radius(egui::CornerRadius::same(theme::panel_radius()))
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    ui.set_width(112.0);
                    ui.set_min_height(height - 12.0);
                    // Explicitly vertical: the surrounding row is horizontal.
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        if let Some(page) = sidebar(ui, self.page) {
                            self.page = page;
                        }
                    });
                });
            // ---- content
            // A newly picked page fades in and rises into place while the
            // side menu's pill slides; the first page shown when Settings
            // opens comes with the screen's own fade instead.
            let now = ui.input(|i| i.time);
            let since = match self.page_shown {
                Some((page, at)) if page == self.page => at,
                Some(_) => now,
                None => f64::NEG_INFINITY,
            };
            self.page_shown = Some((self.page, since));
            let e = theme::settle_since(ui.ctx(), since);
            ui.vertical(|ui| {
                ui.multiply_opacity(theme::fade_in(e));
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .max_height(height)
                    .show(ui, |ui| {
                        // egui's scroll bar floats over the content: keep
                        // right-aligned buttons and full-width controls clear
                        // of it (and of the window's rounded edge).
                        ui.set_max_width(ui.available_width() - 14.0);
                        ui.add_space(4.0 + theme::travel(6.0, e));
                        match self.page {
                            SettingsPage::General => self.general(ui, data, &mut actions),
                            SettingsPage::Capture => self.capture(ui, data, &mut actions),
                            SettingsPage::Storage => self.storage(ui, data, &mut actions),
                            SettingsPage::Hotkeys => self.hotkeys(ui, &mut actions),
                            SettingsPage::Appearance => self.appearance(ui, data, &mut actions),
                        }
                        ui.add_space(8.0);
                    });
            });
        });
        self.preview_window(ui.ctx(), &mut actions);
        actions
    }

    pub fn preview_open(&self) -> bool {
        self.preview.is_some()
    }

    pub fn open_preview(
        &mut self,
        ctx: &egui::Context,
        f: &crate::store::StorageFileInfo,
        images_dir: &std::path::Path,
    ) {
        let size = crate::store::format_bytes(f.bytes);
        let info = match f.dimensions {
            Some([w, h]) => format!("{w}×{h} · {size}"),
            None => size,
        };
        let body = if f.name.ends_with(".png") {
            match crate::images::load_rgba(images_dir, &f.name) {
                Ok(img) => PreviewBody::Image(preview_texture(ctx, &f.name, img)),
                Err(e) => {
                    tracing::warn!("cannot open {} for preview: {e}", f.name);
                    return;
                }
            }
        } else {
            let path = images_dir.parent().unwrap_or(images_dir).join(&f.name);
            match std::fs::read(&path) {
                Ok(bytes) => {
                    let cut = bytes.len().min(PREVIEW_TEXT_LIMIT);
                    let mut text = String::from_utf8_lossy(&bytes[..cut]).into_owned();
                    if cut < bytes.len() {
                        text.push_str("\n…");
                    }
                    PreviewBody::Text(text)
                }
                Err(e) => {
                    tracing::warn!("cannot open {} for preview: {e}", path.display());
                    return;
                }
            }
        };
        self.preview = Some(StoragePreview {
            name: f.name.clone(),
            info,
            body,
            zoom: None,
            fit: 1.0,
            deletable: f.name != crate::store::HISTORY_FILE,
            glass: PreviewGlass::default(),
        });
    }

    pub fn close_preview(&mut self) {
        self.preview = None;
    }

    /// Separate OS window: zoomable image or read-only text, with Delete/Close.
    /// It stays on top because the popup it opens from is always on top.
    pub fn preview_window(&mut self, ctx: &egui::Context, out: &mut Vec<SettingsAction>) {
        let Some(p) = &mut self.preview else {
            return;
        };
        let c = theme::p();
        let monitor = ctx
            .input(|i| i.viewport().monitor_size)
            .unwrap_or(egui::vec2(1280.0, 800.0));
        let size = monitor * 0.8;
        let title = format!("CopyThat — {}", p.name);
        let new_mode = p.glass.dark != Some(c.dark);
        p.glass.update(ctx, &title);
        let behind = p.glass.behind.as_ref().and_then(Behind::picture);
        let builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size(size)
            .with_position(((monitor - size) * 0.5).to_pos2())
            .with_min_inner_size(egui::vec2(420.0, 300.0))
            .with_always_on_top();
        let mut close = false;
        let mut delete = false;
        let mut zoom_cmd = None;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("copythat-storage-preview"),
            builder,
            |ui, _class| {
                if ui.input(|i| i.viewport().close_requested())
                    || ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                {
                    close = true;
                }
                if new_mode {
                    // The title bar's buttons, too.
                    let mode = if c.dark {
                        egui::SystemTheme::Dark
                    } else {
                        egui::SystemTheme::Light
                    };
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::SetTheme(mode));
                }
                if behind.is_some() {
                    let pane = theme::glass_pane(ui.max_rect(), ui.max_rect(), 0, behind, &c);
                    ui.painter().add(pane);
                }
                egui::Frame::new()
                    .fill(if behind.is_some() {
                        egui::Color32::TRANSPARENT
                    } else {
                        c.surface
                    })
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_min_size(ui.available_size());

                        // ---- header: name, info, actions
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_max_width((ui.available_width() - 260.0).max(80.0));
                                let name = truncate_to_width(&p.name, ui.available_width(), 13.0);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(name)
                                            .font(theme::regular(theme::size::CALLOUT))
                                            .color(c.text),
                                    )
                                    .selectable(false),
                                );
                                theme::muted(ui, p.info.clone());
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.add(theme::secondary_button(t("Close"))).clicked() {
                                        close = true;
                                    }
                                    if p.deletable
                                        && ui.add(theme::danger_button(t("Delete"))).clicked()
                                    {
                                        delete = true;
                                    }
                                    if matches!(p.body, PreviewBody::Image(_)) {
                                        ui.add_space(12.0);
                                        let small = |s: &str| {
                                            theme::secondary_button(s)
                                                .min_size(egui::vec2(30.0, 26.0))
                                        };
                                        if ui.add(small("+")).clicked() {
                                            zoom_cmd = Some(ZoomCmd::In);
                                        }
                                        let pct = p.zoom.unwrap_or(p.fit) * 100.0;
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(format!("{pct:.0}%"))
                                                    .font(theme::regular(theme::size::SECONDARY))
                                                    .color(c.text_muted),
                                            )
                                            .selectable(false),
                                        );
                                        if ui.add(small("−")).clicked() {
                                            zoom_cmd = Some(ZoomCmd::Out);
                                        }
                                        if ui.add(small("1:1")).clicked() {
                                            zoom_cmd = Some(ZoomCmd::Actual);
                                        }
                                        if ui.add(small(t("Fit"))).clicked() {
                                            zoom_cmd = Some(ZoomCmd::Fit);
                                        }
                                    }
                                },
                            );
                        });
                        ui.add_space(8.0);

                        // ---- body
                        match &p.body {
                            PreviewBody::Image(tex) => {
                                let avail = ui.available_size();
                                let tex_size = tex.size_vec2();
                                p.fit = (avail.x / tex_size.x).min(avail.y / tex_size.y).min(1.0);
                                let current = p.zoom.unwrap_or(p.fit);
                                match zoom_cmd {
                                    Some(ZoomCmd::In) => {
                                        p.zoom = Some((current * 1.25).min(MAX_ZOOM))
                                    }
                                    Some(ZoomCmd::Out) => {
                                        p.zoom = Some((current / 1.25).max(MIN_ZOOM))
                                    }
                                    Some(ZoomCmd::Actual) => p.zoom = Some(1.0),
                                    Some(ZoomCmd::Fit) => p.zoom = None,
                                    None => {}
                                }
                                let zoom = p.zoom.unwrap_or(p.fit);
                                let area = egui::ScrollArea::both()
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        let size = tex_size * zoom;
                                        // Center the image when it is smaller than the view.
                                        let pad = ((avail - size) * 0.5).max(egui::Vec2::ZERO);
                                        ui.add_space(pad.y);
                                        ui.horizontal(|ui| {
                                            ui.add_space(pad.x);
                                            ui.add(
                                                egui::Image::from_texture(tex)
                                                    .fit_to_exact_size(size),
                                            );
                                        });
                                    });
                                // Ctrl+wheel / pinch zooms while over the image.
                                let hovered = ui.rect_contains_pointer(area.inner_rect);
                                let factor = ui.input(|i| i.zoom_delta());
                                if hovered && factor != 1.0 {
                                    p.zoom = Some((zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM));
                                }
                            }
                            PreviewBody::Text(text) => {
                                egui::Frame::new()
                                    .fill(theme::control_fill(&c, c.card))
                                    .corner_radius(egui::CornerRadius::same(theme::panel_radius()))
                                    .inner_margin(egui::Margin::same(8))
                                    .show(ui, |ui| {
                                        egui::ScrollArea::both().auto_shrink([false, false]).show(
                                            ui,
                                            |ui| {
                                                let mut view: &str = text;
                                                ui.add(
                                                    egui::TextEdit::multiline(&mut view)
                                                        .font(egui::TextStyle::Monospace)
                                                        .desired_width(f32::INFINITY)
                                                        .frame(egui::Frame::NONE),
                                                );
                                            },
                                        );
                                    });
                            }
                        }
                    });
            },
        );
        if delete {
            out.push(SettingsAction::DeleteStorageFile(p.name.clone()));
            close = true;
        }
        if close {
            self.preview = None;
        }
    }

    // ------------------------------------------------------------ pages

    /// The design's main page: capture mode, the two key switches, limits.
    fn general(&mut self, ui: &mut egui::Ui, d: &PanelData<'_>, out: &mut Vec<SettingsAction>) {
        let s = d.settings;
        capture_mode_control(ui, s, out);
        ui.add_space(6.0);
        theme::hairline(ui);
        ui.add_space(6.0);

        let mut auto_paste = s.auto_paste;
        if theme::toggle_row(ui, t("Auto-Paste"), None, &mut auto_paste) {
            out.push(SettingsAction::SetAutoPaste(auto_paste));
        }
        let mut images = s.capture_images;
        if theme::toggle_row(ui, t("Capture Images"), None, &mut images) {
            out.push(SettingsAction::SetCaptureImages(images));
        }
        ui.add_enabled_ui(s.capture_images, |ui| {
            let mut ocr = s.ocr_enabled;
            if theme::toggle_row(
                ui,
                t("OCR (Text Search in Images)"),
                Some(t("Extract text from screenshots for search")),
                &mut ocr,
            ) {
                out.push(SettingsAction::SetOcrEnabled(ocr));
            }
        });
        match d.start_with_windows {
            Some(mut on) => {
                if theme::toggle_row(
                    ui,
                    t(START_AT_LOGIN),
                    Some(t("Start CopyThat when you sign in")),
                    &mut on,
                ) {
                    out.push(SettingsAction::SetStartWithWindows(on));
                }
            }
            None => theme::muted(ui, t(START_AT_LOGIN_UNAVAILABLE)),
        }
        ui.add_space(6.0);
        theme::hairline(ui);
        ui.add_space(6.0);

        theme::section_title(ui, t("Storage Limits"));
        limits_row(ui, s, out);
        limits_warning(ui, s);
    }

    fn capture(&mut self, ui: &mut egui::Ui, d: &PanelData<'_>, out: &mut Vec<SettingsAction>) {
        let s = d.settings;
        capture_mode_control(ui, s, out);
        theme::muted(
            ui,
            match s.capture_mode {
                CaptureMode::Always => t("Every copy is saved to history."),
                CaptureMode::HotkeyOnly => {
                    t("Nothing is saved automatically. Copy, then press the capture hotkey.")
                }
                CaptureMode::Paused => t("Nothing is saved until you resume."),
            },
        );
        if s.capture_mode == CaptureMode::HotkeyOnly {
            theme::muted(ui, tf("Capture hotkey: {0}", &[&s.capture_hotkey]));
        }
        let pause_text = if s.capture_mode == CaptureMode::Paused {
            tf("Resume capture ({0})", &[&s.resume_capture_mode.label()])
        } else {
            t("Pause capture").to_string()
        };
        if ui.add(theme::secondary_button(&pause_text)).clicked() {
            out.push(SettingsAction::TogglePause);
        }
        ui.add_space(6.0);
        theme::hairline(ui);
        ui.add_space(6.0);

        let mut images = s.capture_images;
        if theme::toggle_row(
            ui,
            t("Capture Images"),
            Some(t("Saved as PNG files in the data folder")),
            &mut images,
        ) {
            out.push(SettingsAction::SetCaptureImages(images));
        }
        ui.add_enabled_ui(s.capture_images, |ui| {
            ui.label(t("Max size per image"));
            let mut mb = s.max_image_mb;
            if theme::spinner(
                ui,
                "max_image_mb",
                &mut mb,
                MIN_MAX_IMAGE_MB..=MAX_MAX_IMAGE_MB,
                1,
                " MB",
            ) {
                out.push(SettingsAction::SetMaxImageMb(mb));
            }
            theme::muted(ui, t("Larger images are skipped."));
        });
        ui.add_space(6.0);
        theme::hairline(ui);
        ui.add_space(6.0);
        let mut auto_paste = s.auto_paste;
        if theme::toggle_row(
            ui,
            t("Auto-Paste"),
            Some(t("Paste into the window you came from")),
            &mut auto_paste,
        ) {
            out.push(SettingsAction::SetAutoPaste(auto_paste));
        }

        ui.add_space(6.0);
        theme::hairline(ui);
        ui.add_space(6.0);
        clear_sensitive_control(ui, s, out);

        ui.add_space(6.0);
        theme::hairline(ui);
        ui.add_space(6.0);
        self.ignored_apps(ui, d, out);
    }

    /// "Ignore apps": the list, a field to add a name, and suggestions taken
    /// from the apps that copies in history came from.
    fn ignored_apps(
        &mut self,
        ui: &mut egui::Ui,
        d: &PanelData<'_>,
        out: &mut Vec<SettingsAction>,
    ) {
        let s = d.settings;
        theme::section_title(ui, t("Ignore Apps"));
        theme::muted(ui, t("Copies made in these apps are never saved."));
        ui.add_space(4.0);

        let mut remove = None;
        if s.ignored_apps.is_empty() {
            theme::muted(ui, t("No apps yet."));
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                for (i, name) in s.ignored_apps.iter().enumerate() {
                    if crate::popup_ui::label_chip(ui, &format!("{name}  ×"), false, true) {
                        remove = Some(i);
                    }
                }
            });
        }
        if let Some(i) = remove {
            let mut apps = s.ignored_apps.clone();
            apps.remove(i);
            out.push(SettingsAction::SetIgnoredApps(apps));
        }

        ui.add_space(6.0);
        let row_w = ui.available_width();
        let mut add = None;
        ui.horizontal(|ui| {
            let field_w = row_w - 80.0 - 8.0;
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.ignore_input)
                    .desired_width(field_w)
                    .margin(egui::Margin::symmetric(8, 7))
                    .hint_text(t("App name, like 1Password")),
            );
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let button = theme::primary_button(t("Add")).min_size(egui::vec2(72.0, 34.0));
            if ui
                .add_enabled(!self.ignore_input.trim().is_empty(), button)
                .clicked()
                || enter
            {
                add = Some(self.ignore_input.trim().to_string());
            }
        });

        let suggestions: Vec<&String> = d
            .recent_apps
            .iter()
            .filter(|a| !app_is_ignored(&s.ignored_apps, a))
            .take(6)
            .collect();
        if !suggestions.is_empty() {
            ui.add_space(6.0);
            theme::muted(ui, t("Recently copied from:"));
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                for app in suggestions {
                    if crate::popup_ui::label_chip(ui, &format!("+ {app}"), false, true) {
                        add = Some(app.clone());
                    }
                }
            });
        }
        if cfg!(target_os = "linux") {
            ui.add_space(4.0);
            theme::muted(ui, t("On Linux this works on X11, not Wayland."));
        }

        if let Some(name) = add.filter(|n| !n.is_empty()) {
            self.ignore_input.clear();
            if !app_is_ignored(&s.ignored_apps, &name) {
                let mut apps = s.ignored_apps.clone();
                apps.push(name);
                out.push(SettingsAction::SetIgnoredApps(apps));
            }
        }
    }

    fn storage(&mut self, ui: &mut egui::Ui, d: &PanelData<'_>, out: &mut Vec<SettingsAction>) {
        let s = d.settings;
        theme::section_title(ui, t("Storage Limits"));
        limits_row(ui, s, out);
        limits_warning(ui, s);
        theme::muted(
            ui,
            tf(
                "In use: {0} in {1} entries. Pinned entries are never removed.",
                &[&crate::store::format_bytes(d.storage_used), &d.entry_count],
            ),
        );

        // ---- Storage Details
        ui.add_space(6.0);
        theme::hairline(ui);
        ui.add_space(6.0);
        theme::section_title(ui, t("Storage Details"));
        if let Some(usage) = d.disk_usage {
            let c = theme::p();
            egui::Frame::new()
                .fill(theme::selected_fill(&c, c.accent_soft))
                .stroke(egui::Stroke::new(1.0, c.accent.gamma_multiply(0.45)))
                .corner_radius(egui::CornerRadius::same(theme::control_radius()))
                .inner_margin(egui::Margin::symmetric(12, 5))
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(tf(
                                "Disk usage: {0}",
                                &[&crate::store::format_bytes(usage)],
                            ))
                            .font(theme::semibold(theme::size::SECONDARY))
                            .color(c.accent_text),
                        )
                        .selectable(false),
                    );
                });
        }
        if let Some(ref files) = d.large_files
            && !files.is_empty()
        {
            ui.add_space(4.0);
            theme::muted(ui, t("Largest files:"));
            ui.add_space(4.0);
            let c = theme::p();
            let now = chrono::Utc::now();
            for f in files {
                let mut size = crate::store::format_bytes(f.bytes);
                if let Some(m) = f.modified {
                    size = format!("{size} · {}", crate::store::relative_time(m, now));
                }
                let dims = if let Some([w, h]) = f.dimensions {
                    format!("{w}×{h}, ")
                } else {
                    String::new()
                };
                let is_deletable = f.name != crate::store::HISTORY_FILE;
                let mut open = false;

                egui::Frame::new()
                    .fill(theme::control_fill(&c, c.card))
                    .corner_radius(egui::CornerRadius::same(theme::panel_radius()))
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let left = ui.vertical(|ui| {
                                let w =
                                    ui.available_width() - if is_deletable { 64.0 } else { 0.0 };
                                ui.set_min_width(w);
                                ui.set_max_width(w);
                                let name = truncate_to_width(&f.name, w, 12.0);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(name)
                                            .font(theme::regular(theme::size::SECONDARY))
                                            .color(c.text),
                                    )
                                    .selectable(false),
                                );
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(format!("{dims}{size}"))
                                            .font(theme::regular(theme::size::CAPTION))
                                            .color(c.text_muted),
                                    )
                                    .selectable(false),
                                );
                            });
                            // Registered after the labels, so it sits on top of them;
                            // it does not cover the Delete button.
                            let hit = ui
                                .interact(
                                    left.response.rect,
                                    ui.scope_id().with(("storage-row", &f.name)),
                                    egui::Sense::click(),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(t("Click to preview"));
                            open = hit.clicked();
                            if is_deletable {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let del = theme::danger_button(t("Delete"))
                                            .min_size(egui::vec2(52.0, 26.0));
                                        if ui.add(del).clicked() {
                                            out.push(SettingsAction::DeleteStorageFile(
                                                f.name.clone(),
                                            ));
                                        }
                                    },
                                );
                            }
                        });
                    });
                if open {
                    self.open_preview(ui.ctx(), f, d.images_dir);
                }

                ui.add_space(2.0);
            }
        }

        ui.add_space(6.0);
        theme::hairline(ui);
        ui.add_space(6.0);
        theme::section_title(ui, t("History"));
        if self.confirm_clear {
            ui.label(t("Delete all unpinned entries?"));
            ui.horizontal(|ui| {
                if ui.add(theme::danger_button(t("Yes, clear"))).clicked() {
                    out.push(SettingsAction::ClearUnpinned);
                    self.confirm_clear = false;
                }
                if ui.add(theme::secondary_button(t("Cancel"))).clicked() {
                    self.confirm_clear = false;
                }
            });
        } else {
            ui.horizontal(|ui| {
                if ui
                    .add(theme::secondary_button(t("Clear unpinned history")))
                    .clicked()
                {
                    self.confirm_clear = true;
                }
                if ui
                    .add(theme::secondary_button(t("Open data folder")))
                    .clicked()
                {
                    out.push(SettingsAction::OpenDataFolder);
                }
            });
        }

        // ---- Notes
        ui.add_space(6.0);
        theme::hairline(ui);
        ui.add_space(6.0);
        theme::section_title(ui, t("Notes"));
        ui.horizontal(|ui| {
            if ui
                .add(theme::secondary_button(t("Export notes as Markdown")))
                .clicked()
            {
                out.push(SettingsAction::ExportNotes);
            }
            if ui.add(theme::secondary_button(t("Import notes"))).clicked() {
                out.push(SettingsAction::ImportNotes);
            }
        });
        theme::muted(
            ui,
            t(
                "Export saves each note as a .md file in a new folder in Documents. Import adds .md and .txt files as new notes.",
            ),
        );
        match &self.notes_status {
            Some(Ok(m)) => {
                ui.colored_label(theme::p().accent_text, m);
            }
            Some(Err(m)) => {
                ui.colored_label(theme::p().err, m);
            }
            None => {}
        }

        // ---- Data Location
        ui.add_space(6.0);
        theme::hairline(ui);
        ui.add_space(6.0);
        theme::section_title(ui, t("Data Location"));
        // Paths are links that open the folder.
        if let Some(current) = d.images_dir.parent() {
            folder_link(ui, "Current: {0}", current, out);
        }
        if s.data_dir.is_some()
            && let Some(default) = crate::store::default_data_dir()
        {
            folder_link(ui, "Default: {0}", &default, out);
        }
        theme::muted(ui, t("Leave empty to use the default location."));

        let row_w = ui.available_width();
        ui.horizontal(|ui| {
            let field_w = row_w - 80.0 - 8.0;
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.data_dir_input)
                    .desired_width(field_w)
                    .margin(egui::Margin::symmetric(8, 7))
                    .hint_text(t("Custom folder path")),
            );
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let apply = theme::primary_button(t("Apply")).min_size(egui::vec2(72.0, 34.0));
            if ui.add(apply).clicked() || enter {
                let path = self.data_dir_input.trim().to_string();
                if path.is_empty() {
                    out.push(SettingsAction::SetDataDir(None));
                } else {
                    out.push(SettingsAction::SetDataDir(Some(path)));
                }
            }
        });
        if s.data_dir.is_some() {
            if ui
                .add(theme::secondary_button(t("Reset to default")))
                .clicked()
            {
                self.data_dir_input.clear();
                out.push(SettingsAction::SetDataDir(None));
            }
        }
        match &self.data_dir_status {
            Some(Ok(m)) => {
                ui.colored_label(theme::p().accent_text, m);
            }
            Some(Err(m)) => {
                ui.colored_label(theme::p().err, m);
            }
            None => {}
        }
    }

    /// Colours and language.
    fn appearance(&mut self, ui: &mut egui::Ui, d: &PanelData<'_>, out: &mut Vec<SettingsAction>) {
        let s = d.settings;
        let (primary, secondary) = s.custom_colors();
        let base = crate::theme::base();

        theme::section_title(ui, t("Theme"));
        let labels = [t("System"), t("Light"), t("Dark")];
        let current = ThemeChoice::ALL
            .iter()
            .position(|&c| c == s.theme)
            .unwrap_or(0);
        if let Some(i) = theme::segmented(ui, "theme", &labels, current) {
            out.push(SettingsAction::SetTheme(ThemeChoice::ALL[i]));
        }
        ui.add_space(4.0);
        theme::muted(
            ui,
            t(match s.theme {
                ThemeChoice::System => "System follows your device's light or dark mode.",
                ThemeChoice::Light => "CopyThat always looks light.",
                ThemeChoice::Dark => "CopyThat always looks dark.",
            }),
        );

        ui.add_space(6.0);
        theme::hairline(ui);
        ui.add_space(6.0);
        theme::section_title(ui, t("Colors"));
        if let Some(c) = color_row(
            ui,
            "primary",
            t("Primary color"),
            t("Buttons, the selected mode and active icons"),
            primary,
            base.ink,
            &PRIMARY_PRESETS,
        ) {
            out.push(SettingsAction::SetPrimaryColor(c));
        }
        ui.add_space(8.0);
        if let Some(c) = color_row(
            ui,
            "secondary",
            t("Secondary color"),
            t("Switches, the selected row, pins and links"),
            secondary,
            base.accent,
            &SECONDARY_PRESETS,
        ) {
            out.push(SettingsAction::SetSecondaryColor(c));
        }
        ui.add_space(4.0);
        theme::muted(
            ui,
            t("Colors are adjusted where needed so text stays readable."),
        );

        // Live preview with the colours in use.
        ui.add_space(6.0);
        theme::muted(ui, t("Preview"));
        ui.horizontal(|ui| {
            let _ = ui.add(theme::primary_button(t("Button")));
            ui.add_space(8.0);
            let mut on = true;
            let _ = theme::toggle(ui, &mut on);
            ui.add_space(8.0);
            let (r, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
            theme::icon_pin(ui, r, theme::p().accent);
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(t("Link"))
                    .color(theme::p().accent_text)
                    .underline(),
            );
        });

        ui.add_space(6.0);
        theme::hairline(ui);
        ui.add_space(6.0);
        theme::section_title(ui, t("Corners"));
        let labels = [t("Rounded"), t("Standard"), t("Square")];
        let current = theme::CornerStyle::ALL
            .iter()
            .position(|&c| c == s.corner_style)
            .unwrap_or(0);
        if let Some(i) = theme::segmented(ui, "corner_style", &labels, current) {
            out.push(SettingsAction::SetCornerStyle(theme::CornerStyle::ALL[i]));
        }
        ui.add_space(4.0);
        theme::muted(
            ui,
            t(
                "Rounded follows Apple's current style, Standard matches Windows 11, Square is sharp and minimal.",
            ),
        );

        ui.add_space(6.0);
        theme::hairline(ui);
        ui.add_space(6.0);
        theme::section_title(ui, t("Window"));
        let labels = [t("Solid"), t("Glass")];
        let current = usize::from(s.window_style == WindowStyle::Glass);
        if let Some(i) = theme::segmented(ui, "window_style", &labels, current) {
            let style = if i == 1 {
                WindowStyle::Glass
            } else {
                WindowStyle::Solid
            };
            out.push(SettingsAction::SetWindowStyle(style));
        }
        ui.add_space(4.0);
        theme::muted(
            ui,
            t("Glass lets your desktop show softly through the window."),
        );
        if s.window_style == WindowStyle::Glass {
            if cfg!(target_os = "windows") {
                theme::muted(
                    ui,
                    t(
                        "On Windows, glass windows don't show in screenshots or screen sharing. Solid ones do.",
                    ),
                );
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(t("Opacity"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut v = s.glass_opacity;
                    let slider = egui::Slider::new(&mut v, theme::GLASS_MIN..=theme::GLASS_MAX)
                        .suffix("%")
                        .integer();
                    if ui.add(slider).changed() {
                        out.push(SettingsAction::SetGlassOpacity(v));
                    }
                });
            });
            theme::muted(ui, t("Lower lets more of the desktop show through."));
            ui.add_space(8.0);
            // Only the quick picks that can be read in this mode; the others
            // would be changed to stay readable anyway.
            let surface = crate::theme::base().surface;
            let presets: Vec<[u8; 3]> = GLASS_TEXT_PRESETS
                .iter()
                .copied()
                .filter(|&[r, g, b]| {
                    crate::theme::contrast(egui::Color32::from_rgb(r, g, b), surface) >= 4.5
                })
                .collect();
            if let Some(c) = color_row(
                ui,
                "glass-text",
                t("Text color"),
                t("Colors are adjusted where needed so text stays readable."),
                s.glass_text(),
                crate::theme::base().text,
                &presets,
            ) {
                out.push(SettingsAction::SetGlassTextColor(c));
            }
        }
        ui.add_space(8.0);
        let mut on_top = s.keep_on_top;
        if theme::toggle_row(
            ui,
            t("Keep on top"),
            Some(t(
                "The window stays above other apps and shrinks to an icon you can drag while you are not using it. The pin at the top does the same.",
            )),
            &mut on_top,
        ) {
            out.push(SettingsAction::SetKeepOnTop(on_top));
        }

        ui.add_space(6.0);
        theme::hairline(ui);
        ui.add_space(6.0);
        theme::section_title(ui, t("Motion"));
        let mut reduce = theme::reduce_motion();
        // The system's setting does not stop the pin's animation (`dock.rs`).
        let pin_moves = s.reduce_motion.is_none() && reduce;
        let hint = if pin_moves {
            t(
                "Things fade but don't slide or grow. Follows your system setting, except when the pinned window shrinks and grows.",
            )
        } else if s.reduce_motion.is_none() {
            t("Things fade but don't slide or grow. Follows your system setting.")
        } else {
            t("Things fade but don't slide or grow.")
        };
        if theme::toggle_row(ui, t("Reduce motion"), Some(hint), &mut reduce) {
            out.push(SettingsAction::SetReduceMotion(Some(reduce)));
        }
        let link = if pin_moves {
            Some((t("Stop that animation too"), Some(true)))
        } else if s.reduce_motion.is_some() {
            Some((t("Follow system setting"), None))
        } else {
            None
        };
        if let Some((label, choice)) = link {
            let link = ui.link(
                egui::RichText::new(label)
                    .font(theme::regular(theme::size::SECONDARY))
                    .color(theme::p().accent_text)
                    .underline(),
            );
            if link.clicked() {
                out.push(SettingsAction::SetReduceMotion(choice));
            }
        }

        ui.add_space(6.0);
        theme::hairline(ui);
        ui.add_space(6.0);
        theme::section_title(ui, t("Language"));
        let auto_label = crate::i18n::tf("Automatic ({0})", &[&d.system_language.native_name()]);
        let selected = crate::i18n::Lang::from_code(&s.language)
            .map(|l| l.native_name().to_string())
            .unwrap_or_else(|| auto_label.clone());
        egui::ComboBox::from_id_salt("copythat-language")
            .selected_text(selected)
            .width(ui.available_width().min(260.0))
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(s.language == LANGUAGE_AUTO, auto_label.as_str())
                    .clicked()
                {
                    out.push(SettingsAction::SetLanguage(LANGUAGE_AUTO.to_string()));
                }
                for lang in crate::i18n::Lang::ALL {
                    if ui
                        .selectable_label(s.language == lang.code(), lang.native_name())
                        .clicked()
                    {
                        out.push(SettingsAction::SetLanguage(lang.code().to_string()));
                    }
                }
            });
    }

    fn hotkeys(&mut self, ui: &mut egui::Ui, out: &mut Vec<SettingsAction>) {
        theme::section_title(ui, t("Hotkeys"));
        let row_w = ui.available_width();
        for slot in Slot::ALL {
            let (input, status) = match slot {
                Slot::Popup => (&mut self.popup_input, &self.popup_status),
                Slot::Capture => (&mut self.capture_input, &self.capture_status),
                Slot::QuickNote => (&mut self.quick_note_input, &self.quick_note_status),
            };
            ui.add_space(4.0);
            ui.label(slot.label());
            // Same field width on every row so the Apply buttons line up.
            let field_w = row_w - 64.0 - 8.0 - 16.0;
            ui.horizontal(|ui| {
                let resp = ui.add(
                    egui::TextEdit::singleline(input)
                        .desired_width(field_w)
                        .margin(egui::Margin::symmetric(8, 7)),
                );
                let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let apply = theme::primary_button(t("Apply")).min_size(egui::vec2(72.0, 34.0));
                if ui.add(apply).clicked() || enter {
                    out.push(SettingsAction::ApplyHotkey(slot, input.trim().to_string()));
                }
            });
            match status {
                Some(Ok(m)) => {
                    ui.colored_label(theme::p().accent_text, m);
                }
                Some(Err(m)) => {
                    ui.colored_label(theme::p().err, m);
                }
                None => {}
            }
        }
        ui.add_space(4.0);
        theme::muted(
            ui,
            "Format: Ctrl+Shift+V, Alt+Space, Ctrl+Alt+F9. The capture hotkey is \
             only active in Hotkey mode. Quick note opens a new note; Esc saves it.",
        );
    }
}

// ---------------------------------------------------------------- pieces

/// Glass text colours. Settings shows the ones readable in the current
/// mode: light ones (white, warm white, mint, sky, peach) in dark mode,
/// dark ones (black, slate, navy, forest, plum) in light mode.
const GLASS_TEXT_PRESETS: [[u8; 3]; 10] = [
    [0xFF, 0xFF, 0xFF],
    [0xF5, 0xF0, 0xE6],
    [0xB9, 0xF6, 0xCA],
    [0xBF, 0xDB, 0xFE],
    [0xFE, 0xD7, 0xAA],
    [0x00, 0x00, 0x00],
    [0x33, 0x41, 0x55],
    [0x1E, 0x3A, 0x8A],
    [0x14, 0x53, 0x2D],
    [0x58, 0x1C, 0x87],
];

/// Quick picks for the primary colour (buttons, selected mode). The
/// logo's navy and teal are left out on purpose (design rule); the picker
/// still allows any colour.
const PRIMARY_PRESETS: [[u8; 3]; 6] = [
    [0x43, 0x38, 0xCA], // indigo
    [0x1D, 0x4E, 0xD8], // blue
    [0x7E, 0x22, 0xCE], // purple
    [0xBE, 0x12, 0x3C], // rose
    [0x15, 0x80, 0x3D], // green
    [0xB4, 0x53, 0x09], // amber
];

/// Quick picks for the secondary colour (switches, selection, links).
const SECONDARY_PRESETS: [[u8; 3]; 6] = [
    [0x25, 0x63, 0xEB], // blue
    [0x7C, 0x3A, 0xED], // violet
    [0xDB, 0x27, 0x77], // pink
    [0xEA, 0x58, 0x0C], // orange
    [0x08, 0x91, 0xB2], // cyan
    [0xDC, 0x26, 0x26], // red
];

/// Label + hint, a colour picker and "Default", then a row of swatches
/// (the default first). Returns `Some(new)` when the user changed it, where
/// `new` is `None` for "back to default".
fn color_row(
    ui: &mut egui::Ui,
    id_salt: &str,
    label: &str,
    hint: &str,
    current: Option<[u8; 3]>,
    default: egui::Color32,
    presets: &[[u8; 3]],
) -> Option<Option<[u8; 3]>> {
    let mut result = None;
    // Label with the picker and "Default" on the right; the hint gets its
    // own line below so long translations never run into the buttons.
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(current.is_some(), theme::secondary_button(t("Default")))
                .clicked()
            {
                result = Some(None);
            }
            let mut rgb = current.unwrap_or([default.r(), default.g(), default.b()]);
            let picker = ui
                .push_id(("color-picker", id_salt), |ui| {
                    egui::color_picker::color_edit_button_srgb(ui, &mut rgb)
                })
                .inner
                .on_hover_text(t("Pick a color"));
            if picker.changed() {
                result = Some(Some(rgb));
            }
        });
    });
    theme::muted(ui, hint);
    ui.horizontal(|ui| {
        let def = [default.r(), default.g(), default.b()];
        if swatch(ui, id_salt, 0, def, current.is_none(), t("Default")) {
            result = Some(None);
        }
        for (i, p) in presets.iter().enumerate() {
            if swatch(
                ui,
                id_salt,
                i + 1,
                *p,
                current == Some(*p),
                &crate::theme::format_hex(*p),
            ) {
                result = Some(Some(*p));
            }
        }
    });
    result
}

/// A round colour swatch; ringed when selected. Returns true when clicked.
fn swatch(
    ui: &mut egui::Ui,
    id_salt: &str,
    index: usize,
    rgb: [u8; 3],
    selected: bool,
    tooltip: &str,
) -> bool {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::hover());
    let resp = ui
        .interact(
            rect,
            egui::Id::unique(("swatch", id_salt, index)),
            egui::Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip);
    let p = theme::p();
    let color = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
    // Rounded squares (not circles), matching the window's corners.
    let ring = egui::CornerRadius::same(theme::nested(theme::control_radius(), 1));
    let chip_r = egui::CornerRadius::same(theme::nested(theme::control_radius(), 4));
    let painter = ui.painter();
    if selected {
        painter.rect_stroke(
            rect.shrink(1.0),
            ring,
            egui::Stroke::new(2.0, p.text),
            egui::StrokeKind::Inside,
        );
    } else if resp.hovered() {
        painter.rect_stroke(
            rect.shrink(1.0),
            ring,
            egui::Stroke::new(1.0, p.border_active),
            egui::StrokeKind::Inside,
        );
    }
    let chip = egui::Rect::from_center_size(rect.center(), egui::vec2(18.0, 18.0));
    painter.rect_filled(chip, chip_r, color);
    painter.rect_stroke(
        chip,
        chip_r,
        egui::Stroke::new(1.0, p.border),
        egui::StrokeKind::Inside,
    );
    resp.clicked()
}

/// The Settings side menu: one row per page, with a pill behind the current
/// page that slides to a newly picked one. Returns the clicked page, if any.
fn sidebar(ui: &mut egui::Ui, current: SettingsPage) -> Option<SettingsPage> {
    let c = theme::p();
    let radius = egui::CornerRadius::same(theme::panel_radius());
    let rows: Vec<(egui::Rect, egui::Response)> = SettingsPage::ALL
        .iter()
        .map(|_| {
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.0), egui::Sense::click())
        })
        .collect();
    let selected = SettingsPage::ALL
        .iter()
        .position(|p| *p == current)
        .unwrap_or(0);
    let at = theme::slide_position(
        ui.ctx(),
        egui::Id::unique("copythat-settings-pill"),
        selected,
    );
    // The pill sits between two rows while it slides.
    let lo = (at.floor() as usize).min(rows.len() - 1);
    let hi = (lo + 1).min(rows.len() - 1);
    let f = at - lo as f32;
    let pill = egui::Rect::from_min_max(
        rows[lo].0.min.lerp(rows[hi].0.min, f),
        rows[lo].0.max.lerp(rows[hi].0.max, f),
    );
    let painter = ui.painter();
    for (i, (rect, resp)) in rows.iter().enumerate() {
        if i != selected && resp.hovered() {
            painter.rect_filled(*rect, radius, theme::control_fill(&c, c.card_hover));
        }
    }
    painter.rect_filled(pill, radius, theme::selected_fill(&c, c.surface));
    painter.rect_stroke(
        pill,
        radius,
        egui::Stroke::new(1.0, theme::control_fill(&c, c.border)),
        egui::StrokeKind::Inside,
    );
    let mut clicked = None;
    for (i, (page, (rect, resp))) in SettingsPage::ALL.iter().zip(rows).enumerate() {
        let font = if i == selected {
            theme::semibold(theme::size::BODY)
        } else {
            theme::regular(theme::size::BODY)
        };
        painter.text(
            egui::pos2(rect.left() + 10.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            page.label(),
            font,
            c.text,
        );
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.clicked() && i != selected {
            clicked = Some(*page);
        }
    }
    clicked
}

/// "Clear sensitive copies": how long a copy that looks like a code, card
/// number, key or password stays in history.
fn clear_sensitive_control(ui: &mut egui::Ui, s: &Settings, out: &mut Vec<SettingsAction>) {
    theme::section_title(ui, t("Clear Sensitive Copies"));
    let labels = clear_sensitive_labels();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let idx = CLEAR_SENSITIVE_CHOICES
        .iter()
        .position(|m| *m >= s.clear_sensitive_minutes)
        .unwrap_or(CLEAR_SENSITIVE_CHOICES.len() - 1);
    if let Some(i) = theme::segmented(ui, "clear_sensitive", &labels, idx) {
        out.push(SettingsAction::SetClearSensitiveMinutes(
            CLEAR_SENSITIVE_CHOICES[i],
        ));
    }
    theme::muted(
        ui,
        if s.clear_sensitive_minutes == 0 {
            t("Codes, card numbers, keys and passwords are kept like any other copy.").to_string()
        } else {
            t("Copies that look like a one-time code, card number, key or password are deleted after this time. Pin one to keep it.").to_string()
        },
    );
}

fn capture_mode_control(ui: &mut egui::Ui, s: &Settings, out: &mut Vec<SettingsAction>) {
    theme::section_title(ui, t("Capture Mode"));
    let idx = CaptureMode::ALL
        .iter()
        .position(|m| *m == s.capture_mode)
        .unwrap_or(0);
    if let Some(i) = theme::segmented(ui, "capture_mode", &mode_labels(), idx) {
        out.push(SettingsAction::SetCaptureMode(CaptureMode::ALL[i]));
    }
}

/// Two spinners side by side: max entries | max storage (0 = unlimited).
fn limits_row(ui: &mut egui::Ui, s: &Settings, out: &mut Vec<SettingsAction>) {
    let w = (ui.available_width() - 10.0) / 2.0;
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(w);
            theme::muted(ui, t("Max entries (0 = unlimited)"));
            let mut n = s.max_entries as u64;
            if theme::spinner(
                ui,
                "max_entries",
                &mut n,
                0..=MAX_MAX_ENTRIES as u64,
                10,
                "",
            ) {
                // 1–19 snap to 20 (or 0 when stepping down from 20).
                let n = if n > 0 && n < MIN_MAX_ENTRIES as u64 {
                    if (s.max_entries as u64) > n {
                        0
                    } else {
                        MIN_MAX_ENTRIES as u64
                    }
                } else {
                    n
                };
                out.push(SettingsAction::SetMaxEntries(n as usize));
            }
        });
        ui.vertical(|ui| {
            ui.set_width(w);
            theme::muted(ui, t("Max storage (0 = unlimited)"));
            let mut mb = s.max_storage_mb;
            if theme::spinner(
                ui,
                "max_storage_mb",
                &mut mb,
                0..=MAX_MAX_STORAGE_MB,
                50,
                " MB",
            ) {
                out.push(SettingsAction::SetMaxStorageMb(mb));
            }
        });
    });
}

fn limits_warning(ui: &mut egui::Ui, s: &Settings) {
    let text = match (s.max_entries == 0, s.max_storage_mb == UNLIMITED) {
        (true, true) => Some(t(
            "Both limits are off: history grows without a limit and uses disk space.",
        )),
        (true, false) => Some(t(
            "Unlimited entries: history grows until the storage limit and uses disk space.",
        )),
        (false, true) => Some(t(
            "Unlimited storage: image history can use a lot of disk space.",
        )),
        (false, false) => None,
    };
    if let Some(t) = text {
        ui.add_space(4.0);
        theme::warning(ui, t);
    }
}

/// Truncate a string so it fits within approx `max_px` at the given font size.
/// Uses a rough estimate of 0.6 × font_size per char (monospace-ish).
fn truncate_to_width(s: &str, max_px: f32, font_size: f32) -> String {
    let char_w = font_size * 0.55;
    let max_chars = (max_px / char_w).floor() as usize;
    if s.len() <= max_chars || max_chars < 8 {
        return s.to_string();
    }
    // Show start...end so the extension and hash tail are visible.
    let tail = max_chars / 3;
    let head = max_chars - tail - 3;
    let start: String = s.chars().take(head).collect();
    let end: String = s
        .chars()
        .rev()
        .take(tail)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{start}...{end}")
}

/// A translated "Label: {0}" line where `{0}` is `dir` as a link that opens
/// the folder in the file manager.
fn folder_link(
    ui: &mut egui::Ui,
    key: &'static str,
    dir: &std::path::Path,
    out: &mut Vec<SettingsAction>,
) {
    let c = theme::p();
    let template = t(key);
    let (before, after) = template.split_once("{0}").unwrap_or((&template, ""));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let muted = |s: &str| {
            egui::RichText::new(s)
                .font(theme::regular(theme::size::SECONDARY))
                .color(c.text_muted)
        };
        if !before.is_empty() {
            ui.label(muted(before));
        }
        let link = ui
            .link(
                egui::RichText::new(dir.to_string_lossy())
                    .font(theme::regular(theme::size::SECONDARY))
                    .color(c.accent_text)
                    .underline(),
            )
            .on_hover_text(t("Open data folder"));
        if link.clicked() {
            out.push(SettingsAction::OpenFolder(dir.to_path_buf()));
        }
        if !after.is_empty() {
            ui.label(muted(after));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corner_style_defaults_and_round_trips() {
        // Settings saved before the option existed get the default.
        let old: Settings = serde_json::from_str(r#"{"hotkey":"Ctrl+Shift+V"}"#).unwrap();
        assert_eq!(old.corner_style, theme::CornerStyle::Rounded);
        let mut s = Settings::default();
        s.corner_style = theme::CornerStyle::Square;
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains(r#""corner_style":"square""#), "{json}");
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.corner_style, theme::CornerStyle::Square);
    }

    #[test]
    fn theme_follows_the_system_unless_picked() {
        let old: Settings = serde_json::from_str(r#"{"hotkey":"Ctrl+Shift+V"}"#).unwrap();
        assert_eq!(old.theme, ThemeChoice::System);
        for system in [true, false] {
            assert_eq!(ThemeChoice::System.is_light(system), system);
            assert!(ThemeChoice::Light.is_light(system));
            assert!(!ThemeChoice::Dark.is_light(system));
        }
        let s: Settings = serde_json::from_str(r#"{"theme":"dark"}"#).unwrap();
        assert_eq!(s.theme, ThemeChoice::Dark);
        assert!(
            serde_json::to_string(&s)
                .unwrap()
                .contains(r#""theme":"dark""#)
        );
    }

    #[test]
    fn glass_text_presets_suit_each_mode() {
        let readable = |surface: egui::Color32| {
            GLASS_TEXT_PRESETS
                .iter()
                .filter(|&&[r, g, b]| {
                    theme::contrast(egui::Color32::from_rgb(r, g, b), surface) >= 4.5
                })
                .count()
        };
        assert_eq!(
            readable(theme::LIGHT.surface),
            5,
            "dark picks in light mode"
        );
        assert_eq!(readable(theme::DARK.surface), 5, "light picks in dark mode");
    }

    #[test]
    fn window_style_and_keep_on_top_default_and_round_trip() {
        let old: Settings = serde_json::from_str(r#"{"hotkey":"Ctrl+Shift+V"}"#).unwrap();
        assert_eq!(old.window_style, WindowStyle::Solid);
        assert!(!old.keep_on_top);
        assert_eq!(old.glass(), None);
        assert_eq!(old.glass_text(), None);
        let s = Settings {
            window_style: WindowStyle::Glass,
            glass_opacity: 65,
            glass_text_color: Some("#FFFFFF".into()),
            keep_on_top: true,
            dock_at: Some([-1200, 40]),
            ..Settings::default()
        };
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains(r#""window_style":"glass""#), "{json}");
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.glass(), Some(65));
        assert_eq!(back.glass_text(), Some([255, 255, 255]));
        assert!(back.keep_on_top);
        assert_eq!(back.dock_at, Some([-1200, 40]));
    }

    #[test]
    fn clamp_bounds() {
        assert_eq!(clamp_max_entries(0), 0, "0 means unlimited");
        assert_eq!(clamp_max_entries(5), MIN_MAX_ENTRIES);
        assert_eq!(clamp_max_entries(5000), MAX_MAX_ENTRIES);
        assert_eq!(clamp_max_entries(300), 300);
    }

    #[test]
    fn sanitize_repairs_values() {
        let mut s = Settings {
            hotkey: "  ".into(),
            max_entries: 3,
            glass_opacity: 1,
            ..Settings::default()
        };
        s.sanitize();
        assert_eq!(s.hotkey, DEFAULT_HOTKEY);
        assert_eq!(s.max_entries, MIN_MAX_ENTRIES);
        assert_eq!(s.glass_opacity, theme::GLASS_MIN);
    }

    #[test]
    fn ignored_apps_match_by_name() {
        let list = vec![
            "1Password".to_string(),
            "KeePassXC".to_string(),
            "chrome.exe".to_string(),
        ];
        assert!(app_is_ignored(&list, "1password"));
        assert!(app_is_ignored(&list, "1Password 7"));
        assert!(app_is_ignored(&list, "keepassxc"));
        assert!(app_is_ignored(&list, "chrome"));
        assert!(app_is_ignored(&list, "Chrome.EXE"));
        assert!(!app_is_ignored(&list, "1Password7"));
        assert!(!app_is_ignored(&list, "KeePass"));
        assert!(!app_is_ignored(&list, ""));
        assert!(!app_is_ignored(&[], "chrome"));

        let mut s = Settings {
            ignored_apps: vec![" Slack ".into(), "slack".into(), "".into(), "Notes".into()],
            clear_sensitive_minutes: 500,
            ..Settings::default()
        };
        s.sanitize();
        assert_eq!(s.ignored_apps, ["Slack", "Notes"]);
        assert_eq!(s.clear_sensitive_minutes, MAX_CLEAR_SENSITIVE_MINUTES);
        let old: Settings = serde_json::from_str(r#"{"hotkey":"Ctrl+Shift+V"}"#).unwrap();
        assert_eq!(old.clear_sensitive_minutes, DEFAULT_CLEAR_SENSITIVE_MINUTES);
        assert!(old.ignored_apps.is_empty());
    }
}
