//! Settings model (persisted inside history.json) and the settings panel UI.

use eframe::egui;
use serde::{Deserialize, Serialize};

// ------------------------------------------------------------------ model
// (Phase 0 data contract: every field is stored under "settings" in
// history.json. Unknown or missing fields fall back to the defaults.)

pub const DEFAULT_HOTKEY: &str = "Ctrl+Shift+V";
pub const DEFAULT_CAPTURE_HOTKEY: &str = "Ctrl+Shift+C";
pub const MIN_MAX_ENTRIES: usize = 20;
pub const MAX_MAX_ENTRIES: usize = 1000;
pub const DEFAULT_MAX_ENTRIES: usize = 200;
/// `max_entries` / `max_storage_mb` value meaning "no limit".
pub const UNLIMITED: u64 = 0;
pub const DEFAULT_MAX_STORAGE_MB: u64 = 500;
pub const MAX_MAX_STORAGE_MB: u64 = 1_000_000;
pub const DEFAULT_MAX_IMAGE_MB: u64 = 10;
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
            Self::Always => "Always",
            Self::HotkeyOnly => "Hotkey only",
            Self::Paused => "Paused",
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
    pub auto_paste: bool,
    pub capture_mode: CaptureMode,
    /// Mode that "Resume capture" returns to (never `Paused`).
    pub resume_capture_mode: CaptureMode,
    /// 0 = unlimited, otherwise 20..=1000.
    pub max_entries: usize,
    /// 0 = unlimited. Counts text bytes plus image PNG bytes.
    pub max_storage_mb: u64,
    pub capture_images: bool,
    /// Per-image limit on the encoded PNG size.
    pub max_image_mb: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hotkey: DEFAULT_HOTKEY.to_string(),
            capture_hotkey: DEFAULT_CAPTURE_HOTKEY.to_string(),
            auto_paste: false,
            capture_mode: CaptureMode::Always,
            resume_capture_mode: CaptureMode::Always,
            max_entries: DEFAULT_MAX_ENTRIES,
            max_storage_mb: DEFAULT_MAX_STORAGE_MB,
            // Off by default: screenshots can hold private content and use
            // far more disk than text (see features.md, F2).
            capture_images: false,
            max_image_mb: DEFAULT_MAX_IMAGE_MB,
        }
    }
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
        if self.capture_hotkey.trim().is_empty() {
            self.capture_hotkey = DEFAULT_CAPTURE_HOTKEY.to_string();
        }
        if self.resume_capture_mode == CaptureMode::Paused {
            self.resume_capture_mode = CaptureMode::Always;
        }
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

use crate::hotkey::Slot;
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
    SetMaxImageMb(u64),
    SetStartWithWindows(bool),
    ClearUnpinned,
    OpenDataFolder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsPage {
    #[default]
    General,
    Capture,
    Storage,
    Hotkeys,
}

impl SettingsPage {
    /// Parse a page name (used by the debug-only `CLIPSNIP_DEV_OPEN` switch).
    pub fn from_name(s: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|p| p.label().eq_ignore_ascii_case(s))
    }

    const ALL: [SettingsPage; 4] = [Self::General, Self::Capture, Self::Storage, Self::Hotkeys];

    fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Capture => "Capture",
            Self::Storage => "Storage",
            Self::Hotkeys => "Hotkeys",
        }
    }
}

/// Transient UI state for the settings panel (text being typed, results).
#[derive(Default)]
pub struct SettingsPanel {
    pub page: SettingsPage,
    pub popup_input: String,
    pub capture_input: String,
    pub popup_status: Option<Result<String, String>>,
    pub capture_status: Option<Result<String, String>>,
    pub confirm_clear: bool,
}

/// Inputs the panel shows but does not own.
pub struct PanelData<'a> {
    pub settings: &'a Settings,
    /// None if the HKCU Run key could not be read.
    pub start_with_windows: Option<bool>,
    pub storage_used: u64,
    pub entry_count: usize,
}

const MODE_LABELS: [&str; 3] = ["Always", "Hotkey", "Paused"];

impl SettingsPanel {
    pub fn new(settings: &Settings) -> Self {
        Self {
            popup_input: settings.hotkey.clone(),
            capture_input: settings.capture_hotkey.clone(),
            ..Default::default()
        }
    }

    pub fn set_status(&mut self, slot: Slot, status: Result<String, String>) {
        match slot {
            Slot::Popup => self.popup_status = Some(status),
            Slot::Capture => self.capture_status = Some(status),
        }
    }

    /// Draw sidebar + page. Returns the actions the user triggered.
    pub fn show(&mut self, ui: &mut egui::Ui, data: &PanelData<'_>) -> Vec<SettingsAction> {
        let mut actions = Vec::new();
        let height = ui.available_height();
        ui.horizontal_top(|ui| {
            // ---- sidebar
            egui::Frame::new()
                .fill(theme::p().card)
                .corner_radius(egui::CornerRadius::same(theme::RADIUS_MD))
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    ui.set_width(112.0);
                    ui.set_min_height(height - 12.0);
                    // Explicitly vertical: the surrounding row is horizontal.
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        for page in SettingsPage::ALL {
                            if sidebar_item(ui, page.label(), self.page == page) {
                                self.page = page;
                            }
                        }
                    });
                });
            // ---- content
            ui.vertical(|ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .max_height(height)
                    .show(ui, |ui| {
                        ui.add_space(4.0);
                        match self.page {
                            SettingsPage::General => self.general(ui, data, &mut actions),
                            SettingsPage::Capture => self.capture(ui, data, &mut actions),
                            SettingsPage::Storage => self.storage(ui, data, &mut actions),
                            SettingsPage::Hotkeys => self.hotkeys(ui, &mut actions),
                        }
                        ui.add_space(8.0);
                    });
            });
        });
        actions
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
        if theme::toggle_row(ui, "Auto-Paste", None, &mut auto_paste) {
            out.push(SettingsAction::SetAutoPaste(auto_paste));
        }
        let mut images = s.capture_images;
        if theme::toggle_row(ui, "Capture Images", None, &mut images) {
            out.push(SettingsAction::SetCaptureImages(images));
        }
        match d.start_with_windows {
            Some(mut on) => {
                if theme::toggle_row(
                    ui,
                    "Start with Windows",
                    Some("Start ClipSnip when you sign in"),
                    &mut on,
                ) {
                    out.push(SettingsAction::SetStartWithWindows(on));
                }
            }
            None => theme::muted(
                ui,
                "Start with Windows is unavailable (registry not readable).",
            ),
        }
        ui.add_space(6.0);
        theme::hairline(ui);
        ui.add_space(6.0);

        theme::section_title(ui, "Storage Limits");
        limits_row(ui, s, out);
        limits_warning(ui, s);
    }

    fn capture(&mut self, ui: &mut egui::Ui, d: &PanelData<'_>, out: &mut Vec<SettingsAction>) {
        let s = d.settings;
        capture_mode_control(ui, s, out);
        theme::muted(
            ui,
            match s.capture_mode {
                CaptureMode::Always => "Every copy is saved to history.",
                CaptureMode::HotkeyOnly => {
                    "Nothing is saved automatically. Copy, then press the capture hotkey."
                }
                CaptureMode::Paused => "Nothing is saved until you resume.",
            },
        );
        if s.capture_mode == CaptureMode::HotkeyOnly {
            theme::muted(ui, format!("Capture hotkey: {}", s.capture_hotkey));
        }
        let pause_text = if s.capture_mode == CaptureMode::Paused {
            format!("Resume capture ({})", s.resume_capture_mode.label())
        } else {
            "Pause capture".to_string()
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
            "Capture Images",
            Some("Saved as PNG files in the data folder"),
            &mut images,
        ) {
            out.push(SettingsAction::SetCaptureImages(images));
        }
        ui.add_enabled_ui(s.capture_images, |ui| {
            ui.label("Max size per image");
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
            theme::muted(ui, "Larger images are skipped.");
        });
        ui.add_space(6.0);
        theme::hairline(ui);
        ui.add_space(6.0);
        let mut auto_paste = s.auto_paste;
        if theme::toggle_row(
            ui,
            "Auto-Paste",
            Some("Paste into the window you came from"),
            &mut auto_paste,
        ) {
            out.push(SettingsAction::SetAutoPaste(auto_paste));
        }
    }

    fn storage(&mut self, ui: &mut egui::Ui, d: &PanelData<'_>, out: &mut Vec<SettingsAction>) {
        let s = d.settings;
        theme::section_title(ui, "Storage Limits");
        limits_row(ui, s, out);
        limits_warning(ui, s);
        theme::muted(
            ui,
            format!(
                "In use: {} in {} entries. Pinned entries are never removed.",
                crate::store::format_bytes(d.storage_used),
                d.entry_count
            ),
        );
        ui.add_space(6.0);
        theme::hairline(ui);
        ui.add_space(6.0);
        theme::section_title(ui, "History");
        if self.confirm_clear {
            ui.label("Delete all unpinned entries?");
            ui.horizontal(|ui| {
                if ui.add(theme::danger_button("Yes, clear")).clicked() {
                    out.push(SettingsAction::ClearUnpinned);
                    self.confirm_clear = false;
                }
                if ui.add(theme::secondary_button("Cancel")).clicked() {
                    self.confirm_clear = false;
                }
            });
        } else {
            ui.horizontal(|ui| {
                if ui
                    .add(theme::secondary_button("Clear unpinned history"))
                    .clicked()
                {
                    self.confirm_clear = true;
                }
                if ui
                    .add(theme::secondary_button("Open data folder"))
                    .clicked()
                {
                    out.push(SettingsAction::OpenDataFolder);
                }
            });
        }
    }

    fn hotkeys(&mut self, ui: &mut egui::Ui, out: &mut Vec<SettingsAction>) {
        theme::section_title(ui, "Hotkeys");
        let row_w = ui.available_width();
        for slot in [Slot::Popup, Slot::Capture] {
            let (input, status) = match slot {
                Slot::Popup => (&mut self.popup_input, &self.popup_status),
                Slot::Capture => (&mut self.capture_input, &self.capture_status),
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
                let apply = theme::primary_button("Apply").min_size(egui::vec2(72.0, 34.0));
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
             only active in Hotkey mode.",
        );
    }
}

// ---------------------------------------------------------------- pieces

fn sidebar_item(ui: &mut egui::Ui, label: &str, selected: bool) -> bool {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.0), egui::Sense::click());
    let c = theme::p();
    let fill = if selected {
        c.surface
    } else if resp.hovered() {
        c.card_hover
    } else {
        egui::Color32::TRANSPARENT
    };
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(theme::RADIUS), fill);
    if selected {
        ui.painter().rect_stroke(
            rect,
            egui::CornerRadius::same(theme::RADIUS),
            egui::Stroke::new(1.0, c.border),
            egui::StrokeKind::Inside,
        );
    }
    let font = if selected {
        theme::semibold(14.0)
    } else {
        theme::regular(14.0)
    };
    ui.painter().text(
        egui::pos2(rect.left() + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font,
        c.text,
    );
    resp.clicked()
}

fn capture_mode_control(ui: &mut egui::Ui, s: &Settings, out: &mut Vec<SettingsAction>) {
    theme::section_title(ui, "Capture Mode");
    let idx = CaptureMode::ALL
        .iter()
        .position(|m| *m == s.capture_mode)
        .unwrap_or(0);
    if let Some(i) = theme::segmented(ui, "capture_mode", &MODE_LABELS, idx) {
        out.push(SettingsAction::SetCaptureMode(CaptureMode::ALL[i]));
    }
}

/// Two spinners side by side: max entries | max storage (0 = unlimited).
fn limits_row(ui: &mut egui::Ui, s: &Settings, out: &mut Vec<SettingsAction>) {
    let w = (ui.available_width() - 10.0) / 2.0;
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(w);
            theme::muted(ui, "Max entries (0 = unlimited)");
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
            theme::muted(ui, "Max storage (0 = unlimited)");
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
        (true, true) => {
            Some("Both limits are off: history grows without a limit and uses disk space.")
        }
        (true, false) => {
            Some("Unlimited entries: history grows until the storage limit and uses disk space.")
        }
        (false, true) => Some("Unlimited storage: image history can use a lot of disk space."),
        (false, false) => None,
    };
    if let Some(t) = text {
        ui.add_space(4.0);
        theme::warning(ui, t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            ..Settings::default()
        };
        s.sanitize();
        assert_eq!(s.hotkey, DEFAULT_HOTKEY);
        assert_eq!(s.max_entries, MIN_MAX_ENTRIES);
    }
}
