//! Popup rendering and keyboard handling (F5 UI, F6 UI, F7), in the
//! CopyThat design: search box with icon, round icon buttons, two-line
//! previews with a sub-label, tinted pinned rows, and image cards.
//! Produces [`UiAction`]s; `app.rs` applies them.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use eframe::egui::{
    self, CornerRadius, Galley, Key, Modifiers, RichText, Sense, Stroke, StrokeKind, pos2, vec2,
};
use uuid::Uuid;

use crate::about::About;
use crate::i18n::{t, tf};
use crate::images;
use crate::settings::{CaptureMode, PanelData, SettingsAction, SettingsPanel};
use crate::store::{self, Entry, EntryKind, Store};
use crate::theme;

const PREVIEW_CHARS: usize = 120;
const TOOLTIP_CHARS: usize = 1000;
const STATUS_TTL: Duration = Duration::from_secs(5);
/// Displayed thumbnail size limits (F2.4: about 64 px high).
const THUMB_MAX_H: f32 = 64.0;
const THUMB_MAX_W: f32 = 160.0;
const SEARCH_ID: &str = "copythat-search";
const EDITOR_ID: &str = "copythat-editor";
const PAD_X: f32 = 12.0;
const PAD_Y: f32 = 9.0;
const FOOTER_H: f32 = 22.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    List,
    AddEntry,
    Settings,
}

/// What the user asked for this frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    Choose(Uuid),
    TogglePin(Uuid),
    /// Already confirmed when the entry is pinned.
    Delete(Uuid),
    /// Open the editor pre-filled with this text entry for editing.
    EditEntry(Uuid),
    /// Save an edited entry (from the editor opened by `EditEntry`).
    UpdateEntry(Uuid, String),
    AddManual(String),
    Close,
    Settings(SettingsAction),
}

/// Read-only inputs for one frame.
pub struct PopupData<'a> {
    pub store: &'a Store,
    pub start_with_windows: Option<bool>,
    /// Shown in the footer, e.g. "Ctrl+Shift+V".
    pub popup_hotkey: String,
    /// Language Windows asks for (Settings → Appearance shows it).
    pub system_language: crate::i18n::Lang,
    /// Entry IDs that are currently being processed by background OCR.
    pub ocr_pending: &'a std::collections::HashSet<uuid::Uuid>,
}

pub struct PopupUi {
    pub view: View,
    pub query: String,
    pub selected: usize,
    pub editor: String,
    /// When set, the editor is editing an existing entry instead of adding.
    pub editing_id: Option<Uuid>,
    pub settings_panel: SettingsPanel,
    pub about: About,
    focus_search: bool,
    pub focus_editor: bool,
    scroll_to_selected: bool,
    pending_delete: Option<Uuid>,
    status: Option<(String, Instant)>,
    select_id_after_refresh: Option<Uuid>,
    // Filtered indices into `store.entries`, keyed by (generation, query).
    cache_key: Option<(u64, String)>,
    cache: Vec<usize>,
    // Thumbnail textures by image file name (None = failed to load).
    thumbs: HashMap<String, Option<egui::TextureHandle>>,
    // CopyThat logo for the header, with the mode it was loaded for.
    logo: Option<(bool, egui::TextureHandle)>,
}

impl PopupUi {
    pub fn new(panel: SettingsPanel) -> Self {
        Self {
            view: View::List,
            query: String::new(),
            selected: 0,
            editor: String::new(),
            editing_id: None,
            settings_panel: panel,
            about: About::default(),
            focus_search: false,
            focus_editor: false,
            scroll_to_selected: false,
            pending_delete: None,
            status: None,
            select_id_after_refresh: None,
            cache_key: None,
            cache: Vec::new(),
            thumbs: HashMap::new(),
            logo: None,
        }
    }

    /// Reset transient state when the popup opens.
    pub fn on_open(&mut self, view: View) {
        self.view = view;
        self.query.clear();
        self.selected = 0;
        self.pending_delete = None;
        self.scroll_to_selected = true;
        self.focus_search = view == View::List;
        self.focus_editor = view == View::AddEntry;
        self.about.open = false;
        self.editing_id = None;
    }

    pub fn set_status(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), Instant::now()));
    }

    /// Keep the selection on this entry after the list changes (pin moves it).
    pub fn select_after_refresh(&mut self, id: Uuid) {
        self.select_id_after_refresh = Some(id);
    }

    /// Drop textures for images that no longer exist in the store.
    fn prune_thumbs(&mut self, store: &Store) {
        if self.thumbs.len() > store.entries.len() + 32 {
            let live = store.referenced_image_files();
            self.thumbs.retain(|k, _| live.contains(k));
        }
    }

    fn refresh_cache(&mut self, store: &Store) {
        let key = (store.generation(), self.query.clone());
        if self.cache_key.as_ref() == Some(&key) {
            return;
        }
        self.cache = store::filter_indices(&store.entries, &self.query);
        self.cache_key = Some(key);
        if let Some(id) = self.select_id_after_refresh.take()
            && let Some(pos) = self.cache.iter().position(|&i| store.entries[i].id == id)
        {
            self.selected = pos;
            self.scroll_to_selected = true;
        }
        if self.selected >= self.cache.len() {
            self.selected = self.cache.len().saturating_sub(1);
        }
        self.prune_thumbs(store);
    }

    fn selected_entry<'a>(&self, store: &'a Store) -> Option<&'a Entry> {
        self.cache
            .get(self.selected)
            .and_then(|&i| store.entries.get(i))
    }

    /// Draw the popup and return the actions for this frame.
    pub fn show(&mut self, ui: &mut egui::Ui, data: &PopupData<'_>) -> Vec<UiAction> {
        let ctx = ui.ctx().clone();
        let mut actions = Vec::new();
        // The preview window is drawn by the Storage page; leaving the page
        // any way (header buttons, tray, editing) closes it.
        if !(self.view == View::Settings
            && self.settings_panel.page == crate::settings::SettingsPage::Storage)
        {
            self.settings_panel.close_preview();
        }
        self.refresh_cache(data.store);
        self.handle_keys(&ctx, data.store, &mut actions);

        self.header(ui);
        ui.add_space(4.0);
        self.status_lines(ui, data.store, &mut actions);
        match self.view {
            View::List => self.list(ui, data, &mut actions),
            View::AddEntry => self.editor_view(ui, &mut actions),
            View::Settings => {
                let on_storage = self.settings_panel.page == crate::settings::SettingsPage::Storage;
                let panel_data = PanelData {
                    settings: &data.store.settings,
                    start_with_windows: data.start_with_windows,
                    storage_used: data.store.total_bytes(),
                    entry_count: data.store.entries.len(),
                    system_language: data.system_language,
                    disk_usage: on_storage.then(|| store::disk_usage(data.store)),
                    large_files: on_storage.then(|| store::scan_large_files(data.store, 20)),
                    images_dir: data.store.images_dir(),
                };
                let h = ui.available_height() - FOOTER_H;
                ui.allocate_ui(vec2(ui.available_width(), h), |ui| {
                    for a in self.settings_panel.show(ui, &panel_data) {
                        actions.push(UiAction::Settings(a));
                    }
                });
            }
        }
        self.footer(ui, data);
        self.about.show(&ctx);
        actions
    }

    // ---------------------------------------------------------- keyboard

    /// List keys are consumed before widgets see them, so the search box
    /// does not also react to Enter or the arrows.
    fn handle_keys(&mut self, ctx: &egui::Context, store: &Store, out: &mut Vec<UiAction>) {
        if self.about.open || self.settings_panel.preview_open() {
            return; // the modal handles Esc itself
        }
        let esc = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));

        if let Some(id) = self.pending_delete {
            let confirm = ctx.input_mut(|i| {
                i.consume_key(Modifiers::NONE, Key::Delete)
                    || i.consume_key(Modifiers::NONE, Key::Enter)
            });
            if confirm {
                out.push(UiAction::Delete(id));
                self.pending_delete = None;
            } else if esc {
                self.pending_delete = None;
            }
            return;
        }

        match self.view {
            View::AddEntry => {
                if esc {
                    self.back_to_list();
                } else if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)) {
                    self.save_editor(out);
                }
                return;
            }
            View::Settings => {
                if esc {
                    self.back_to_list();
                }
                return;
            }
            View::List => {}
        }
        if esc {
            out.push(UiAction::Close);
            return;
        }
        let len = self.cache.len();
        let (down, up, enter, pin, delete, edit) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::COMMAND, Key::P),
                i.consume_key(Modifiers::NONE, Key::Delete),
                i.consume_key(Modifiers::COMMAND, Key::E),
            )
        });
        if down && len > 0 {
            self.selected = (self.selected + 1).min(len - 1);
            self.scroll_to_selected = true;
        }
        if up {
            self.selected = self.selected.saturating_sub(1);
            self.scroll_to_selected = true;
        }
        let Some(entry) = self.selected_entry(store) else {
            return;
        };
        let (id, pinned) = (entry.id, entry.pinned);
        if pin {
            out.push(UiAction::TogglePin(id));
            self.select_id_after_refresh = Some(id);
        }
        if delete {
            if pinned {
                self.pending_delete = Some(id); // ask first (F7)
            } else {
                out.push(UiAction::Delete(id));
            }
        }
        if edit && entry.kind == EntryKind::Text {
            out.push(UiAction::EditEntry(id));
        }
        if enter {
            out.push(UiAction::Choose(id));
        }
    }

    fn back_to_list(&mut self) {
        self.view = View::List;
        self.focus_search = true;
        self.editing_id = None;
    }

    fn save_editor(&mut self, out: &mut Vec<UiAction>) {
        if self.editor.is_empty() {
            self.set_status(t("Nothing to save"));
            return;
        }
        if let Some(id) = self.editing_id.take() {
            out.push(UiAction::UpdateEntry(id, std::mem::take(&mut self.editor)));
        } else {
            out.push(UiAction::AddManual(std::mem::take(&mut self.editor)));
        }
        self.view = View::List;
        self.query.clear();
        self.selected = 0;
        self.scroll_to_selected = true;
        self.focus_search = true;
    }

    fn toggle_view(&mut self, view: View) {
        if self.view == view {
            self.back_to_list();
        } else {
            self.view = view;
            self.focus_editor = view == View::AddEntry;
        }
    }

    // ------------------------------------------------------------ header

    /// Header row with exact geometry so everything shares one centre line:
    /// logo · search box · [+] [⚙] [i]. Empty header space (and the logo)
    /// drags the window.
    fn header(&mut self, ui: &mut egui::Ui) {
        const H: f32 = 40.0;
        const BTN: f32 = 32.0;
        const GAP: f32 = 6.0;
        let logo = self.logo(ui.ctx());
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), H), Sense::hover());
        let cy = rect.center().y;

        // Drag handle first, so the widgets added after it take priority.
        let drag = ui
            .interact(
                rect,
                egui::Id::unique("copythat-header-drag"),
                Sense::drag(),
            )
            .on_hover_cursor(egui::CursorIcon::Move);
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }

        // Logo (part of the drag area).
        let logo_rect =
            egui::Rect::from_center_size(pos2(rect.left() + 14.0, cy), vec2(28.0, 28.0));
        if let Some(tex) = &logo {
            egui::Image::new(tex).paint_at(ui, logo_rect);
        }

        // Round buttons from the right: i, ⚙, +.
        let buttons: [(theme::IconPainter, &str, bool); 3] = [
            (theme::icon_info, t("About CopyThat"), self.about.open),
            (theme::icon_gear, t("Settings"), self.view == View::Settings),
            (
                theme::icon_plus,
                t("Add entry"),
                self.view == View::AddEntry,
            ),
        ];
        let mut x = rect.right();
        let mut clicked = [false; 3];
        for (i, (paint, tip, selected)) in buttons.iter().enumerate() {
            let r = egui::Rect::from_min_size(pos2(x - BTN, cy - BTN / 2.0), vec2(BTN, BTN));
            x -= BTN + GAP;
            clicked[i] = theme::icon_button_at(ui, r, *selected, *paint, tip, i).clicked();
        }
        if clicked[0] {
            self.about.open = true;
        }
        if clicked[1] {
            self.toggle_view(View::Settings);
        }
        if clicked[2] {
            self.toggle_view(View::AddEntry);
        }

        // Search box fills the space between logo and buttons.
        let search = egui::Rect::from_min_max(
            pos2(logo_rect.right() + 10.0, cy - 18.0),
            pos2(x + GAP - 4.0, cy + 18.0),
        );
        self.search_box(ui, search);
    }

    fn search_box(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        let id = egui::Id::unique(SEARCH_ID);
        let focused = ui.ctx().memory(|m| m.has_focus(id));
        let enabled = self.view == View::List;
        let c = theme::p();
        let stroke = if focused {
            Stroke::new(2.0, c.accent)
        } else {
            Stroke::new(1.0, c.border_active)
        };
        let pill = CornerRadius::same(theme::PILL);
        ui.painter().rect_filled(rect, pill, c.surface);
        ui.painter()
            .rect_stroke(rect, pill, stroke, StrokeKind::Inside);
        let icon = egui::Rect::from_center_size(
            pos2(rect.left() + 22.0, rect.center().y),
            vec2(16.0, 16.0),
        );
        theme::icon_search(ui, icon, c.text_muted);

        // Text field: frameless, vertically centred inside the box.
        let font = theme::regular(15.0);
        let row_h = ui.fonts_mut(|f| f.row_height(&font));
        let text_rect = egui::Rect::from_min_max(
            pos2(icon.right() + 8.0, rect.center().y - row_h / 2.0 - 1.0),
            pos2(rect.right() - 16.0, rect.center().y + row_h / 2.0 + 1.0),
        );
        let resp = ui.put(
            text_rect,
            egui::TextEdit::singleline(&mut self.query)
                .id(id)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .hint_text(t("Search clipboard history"))
                .font(font)
                .interactive(enabled)
                .desired_width(text_rect.width()),
        );
        if self.focus_search && enabled {
            resp.request_focus();
            self.focus_search = false;
        }
        if resp.changed() {
            self.selected = 0;
            self.scroll_to_selected = true;
        }
    }

    // ------------------------------------------------------- status area

    fn status_lines(&mut self, ui: &mut egui::Ui, store: &Store, out: &mut Vec<UiAction>) {
        match store.settings.capture_mode {
            CaptureMode::Paused => {
                theme::warning(
                    ui,
                    t("Capture is paused. Resume from the tray or settings."),
                );
                ui.add_space(2.0);
            }
            CaptureMode::HotkeyOnly if self.view == View::List => {
                theme::muted(
                    ui,
                    tf(
                        "Hotkey mode: press {0} to save the clipboard",
                        &[&store.settings.capture_hotkey],
                    ),
                );
            }
            _ => {}
        }
        if let Some(id) = self.pending_delete {
            let title = store.get(id).map(row_title).unwrap_or_default();
            egui::Frame::new()
                .fill(theme::p().card)
                .corner_radius(CornerRadius::same(theme::RADIUS))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(tf(
                        "Delete pinned entry \"{0}\"?",
                        &[&store::truncate_chars(&title, 40)],
                    ));
                    ui.horizontal(|ui| {
                        if ui.add(theme::danger_button(t("Delete"))).clicked() {
                            out.push(UiAction::Delete(id));
                            self.pending_delete = None;
                        }
                        if ui.add(theme::secondary_button(t("Cancel"))).clicked() {
                            self.pending_delete = None;
                        }
                    });
                });
            ui.add_space(2.0);
        }
        if let Some((msg, at)) = &self.status {
            if at.elapsed() < STATUS_TTL {
                ui.label(
                    RichText::new(msg.as_str())
                        .font(theme::regular(13.0))
                        .color(theme::p().accent_text),
                );
                ui.ctx().request_repaint_after(STATUS_TTL);
            } else {
                self.status = None;
            }
        }
    }

    fn footer(&self, ui: &mut egui::Ui, data: &PopupData<'_>) {
        let hint = match self.view {
            View::List => tf(
                "↑↓ select · Enter copy · Ctrl+P pin · Ctrl+E edit · Del delete · Esc close · {0} toggles",
                &[&data.popup_hotkey],
            ),
            View::AddEntry => t("Ctrl+Enter save · Esc back").to_string(),
            View::Settings => t("Esc back to the list").to_string(),
        };
        // The footer strip is also a drag handle for moving the window.
        let rect = egui::Rect::from_min_max(
            pos2(ui.max_rect().left(), ui.max_rect().bottom() - FOOTER_H),
            ui.max_rect().max,
        );
        let drag = ui
            .interact(
                rect,
                egui::Id::unique("copythat-footer-drag"),
                Sense::drag(),
            )
            .on_hover_cursor(egui::CursorIcon::Move);
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        // Shrink to fit: some languages make this line much longer.
        let color = theme::p().text_muted;
        let mut size = 11.5;
        let mut galley = ui
            .painter()
            .layout_no_wrap(hint.clone(), theme::regular(size), color);
        let room = rect.width() - 16.0;
        if galley.size().x > room {
            size = (size * room / galley.size().x).max(8.5);
            galley = ui
                .painter()
                .layout_no_wrap(hint, theme::regular(size), color);
        }
        let pos = rect.center() - galley.size() / 2.0;
        ui.painter().galley(pos, galley, color);
    }

    // ------------------------------------------------------------- editor

    fn editor_view(&mut self, ui: &mut egui::Ui, out: &mut Vec<UiAction>) {
        ui.add_space(4.0);
        if self.editing_id.is_some() {
            theme::section_title(ui, t("Edit entry"));
            theme::muted(ui, t("Edit the text below. Same text is not duplicated."));
        } else {
            theme::section_title(ui, t("New entry"));
            theme::muted(
                ui,
                t("Saved as a manual entry. Same text is not duplicated."),
            );
        }
        let h = ui.available_height() - FOOTER_H - 48.0;
        egui::ScrollArea::vertical().max_height(h).show(ui, |ui| {
            let resp = ui.add(
                egui::TextEdit::multiline(&mut self.editor)
                    .id(egui::Id::unique(EDITOR_ID))
                    .hint_text(t("Type or paste text…"))
                    .desired_rows(12)
                    .margin(egui::Margin::same(10))
                    .desired_width(f32::INFINITY),
            );
            if self.focus_editor {
                resp.request_focus();
                self.focus_editor = false;
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let save_label = if self.editing_id.is_some() {
                t("Update (Ctrl+Enter)")
            } else {
                t("Save (Ctrl+Enter)")
            };
            let save = theme::primary_button(save_label).min_size(vec2(150.0, 32.0));
            if ui.add_enabled(!self.editor.is_empty(), save).clicked() {
                self.save_editor(out);
            }
            if ui
                .add(theme::secondary_button(t("Cancel")).min_size(vec2(90.0, 32.0)))
                .clicked()
            {
                self.back_to_list();
            }
        });
    }

    // --------------------------------------------------------------- list

    fn list(&mut self, ui: &mut egui::Ui, data: &PopupData<'_>, out: &mut Vec<UiAction>) {
        let store = data.store;
        let list_h = ui.available_height() - FOOTER_H;
        if self.cache.is_empty() {
            ui.allocate_ui(vec2(ui.available_width(), list_h), |ui| {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(if store.entries.is_empty() {
                            t("No history yet")
                        } else {
                            t("No matches")
                        })
                        .font(theme::semibold(15.0))
                        .color(theme::p().text),
                    );
                    theme::muted(
                        ui,
                        if store.entries.is_empty() {
                            t("Copy some text, or click + to add an entry.")
                        } else {
                            t("Try a different search.")
                        },
                    );
                });
            });
            return;
        }

        let now = Utc::now();
        let mut clicked: Option<Uuid> = None;
        let mut row_actions: Vec<UiAction> = Vec::new();
        let scroll_to = std::mem::take(&mut self.scroll_to_selected);
        let images_dir = store.images_dir().to_path_buf();

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height(list_h)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let width = ui.available_width();
                let text_w = width - PAD_X * 2.0;
                let mut shown_pinned_header = false;
                let mut shown_history_header = false;
                for row in 0..self.cache.len() {
                    let entry = &store.entries[self.cache[row]];

                    // Section headers: "Pinned" before the first pinned entry,
                    // "History" before the first unpinned entry.
                    if entry.pinned && !shown_pinned_header {
                        shown_pinned_header = true;
                        section_header(ui, width, t("Pinned"), true);
                    } else if !entry.pinned && !shown_history_header {
                        shown_history_header = true;
                        section_header(ui, width, t("History"), false);
                    }
                    let selected = row == self.selected;
                    let sub = sub_label(entry, now);
                    let c = theme::p();
                    let sub_color = if entry.pinned {
                        c.accent_text
                    } else {
                        c.text_muted
                    };
                    let sub_g = ui
                        .painter()
                        .layout_no_wrap(sub, theme::regular(12.0), sub_color);

                    // Content above the sub-label: text (2 lines) or thumbnail.
                    let (title_g, thumb) = match entry.kind {
                        EntryKind::Text => (Some(title_galley(ui, entry, text_w)), None),
                        EntryKind::Image => {
                            let tex = entry
                                .image_file
                                .as_deref()
                                .and_then(|f| self.thumb(ui.ctx(), &images_dir, f));
                            (None, tex)
                        }
                    };
                    let content_h = match (&title_g, &thumb) {
                        (Some(g), _) => g.size().y,
                        (None, Some(t)) => thumb_size(t).y,
                        (None, None) => 20.0,
                    };
                    let h = PAD_Y + content_h + 4.0 + sub_g.size().y + PAD_Y;
                    let (rect, resp) = ui.allocate_exact_size(vec2(width, h), Sense::click());

                    // Collect button rects so we can check if the click
                    // landed on a button vs the row body.
                    let mut btn_rects: Vec<(egui::Rect, UiAction)> = Vec::new();

                    if ui.is_rect_visible(rect) {
                        let p = ui.painter();
                        let bg = match (entry.pinned, selected, resp.hovered()) {
                            (true, _, _) => c.accent_soft,
                            (false, true, _) => c.card,
                            (false, false, true) => c.card_hover,
                            _ => c.surface,
                        };
                        p.rect_filled(rect, CornerRadius::ZERO, bg);
                        if selected {
                            let bar = egui::Rect::from_min_size(rect.min, vec2(3.0, rect.height()));
                            p.rect_filled(bar, CornerRadius::same(2), c.accent);
                        }
                        let x0 = rect.left() + PAD_X;
                        let y0 = rect.top() + PAD_Y;
                        let tx = x0;
                        if let Some(g) = &title_g {
                            p.galley(pos2(tx, y0), g.clone(), c.text);
                        } else if let Some(tex) = &thumb {
                            let r = egui::Rect::from_min_size(pos2(tx, y0), thumb_size(tex));
                            p.image(
                                tex.id(),
                                r,
                                egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                egui::Color32::WHITE,
                            );
                            p.rect_stroke(
                                r,
                                CornerRadius::same(6),
                                Stroke::new(1.0, c.border),
                                StrokeKind::Outside,
                            );
                        }
                        let sy = y0 + content_h + 4.0;
                        let mut sx = tx;
                        if entry.kind == EntryKind::Image {
                            let ir =
                                egui::Rect::from_min_size(pos2(sx, sy + 1.0), vec2(13.0, 11.0));
                            theme::icon_image(ui, ir, c.text_muted);
                            sx += 18.0;
                        }
                        p.galley(pos2(sx, sy), sub_g, sub_color);

                        // OCR pending indicator on the right side.
                        if entry.kind == EntryKind::Image && data.ocr_pending.contains(&entry.id) {
                            let ocr_text = "OCR...";
                            let ocr_g = p.layout_no_wrap(
                                ocr_text.into(),
                                theme::regular(10.0),
                                c.text_muted,
                            );
                            let ocr_x = rect.right() - PAD_X - ocr_g.size().x;
                            p.galley(pos2(ocr_x, sy + 1.0), ocr_g, c.text_muted);
                            ui.ctx()
                                .request_repaint_after(std::time::Duration::from_millis(500));
                        } else if entry.kind == EntryKind::Image
                            && entry.ocr_text.as_deref().is_some_and(|t| !t.is_empty())
                        {
                            let ocr_g =
                                p.layout_no_wrap("OCR".into(), theme::regular(10.0), c.accent);
                            let ocr_x = rect.right() - PAD_X - ocr_g.size().x;
                            p.galley(pos2(ocr_x, sy + 1.0), ocr_g, c.accent);
                        }

                        p.line_segment(
                            [
                                pos2(rect.left() + PAD_X, rect.bottom() - 0.5),
                                pos2(rect.right() - PAD_X, rect.bottom() - 0.5),
                            ],
                            Stroke::new(1.0, c.border),
                        );

                        // ---- Hover action buttons (right edge) ----
                        // Buttons are painted here but NOT given their own
                        // `interact`. Instead we record each rect + action and
                        // use the pointer position to decide what was clicked.
                        if resp.hovered() || selected {
                            let btn_sz = 22.0;
                            let btn_gap = 4.0;
                            let cy = rect.center().y;
                            let is_text = entry.kind == EntryKind::Text;
                            let btn_count: f32 = if is_text { 3.0 } else { 2.0 };

                            let bg_w = btn_count * (btn_sz + btn_gap) + 10.0;
                            let bg_rect = egui::Rect::from_min_max(
                                pos2(rect.right() - PAD_X - bg_w, rect.top() + 1.0),
                                pos2(rect.right(), rect.bottom() - 1.0),
                            );
                            p.rect_filled(bg_rect, CornerRadius::ZERO, bg);

                            let pointer = ui.input(|i| i.pointer.hover_pos());
                            let mut bx = rect.right() - PAD_X;

                            // Delete
                            bx -= btn_sz;
                            let del_r = egui::Rect::from_center_size(
                                pos2(bx + btn_sz / 2.0, cy),
                                vec2(btn_sz, btn_sz),
                            );
                            let del_action = if entry.pinned {
                                None // handled via pending_delete below
                            } else {
                                Some(UiAction::Delete(entry.id))
                            };
                            paint_row_button(
                                ui,
                                del_r,
                                theme::icon_trash,
                                pointer,
                                if entry.pinned {
                                    t("Delete (pinned)")
                                } else {
                                    t("Delete")
                                },
                            );
                            btn_rects
                                .push((del_r, del_action.unwrap_or(UiAction::Delete(entry.id))));
                            bx -= btn_gap;

                            // Edit (text only)
                            if is_text {
                                bx -= btn_sz;
                                let edit_r = egui::Rect::from_center_size(
                                    pos2(bx + btn_sz / 2.0, cy),
                                    vec2(btn_sz, btn_sz),
                                );
                                paint_row_button(ui, edit_r, theme::icon_edit, pointer, t("Edit"));
                                btn_rects.push((edit_r, UiAction::EditEntry(entry.id)));
                                bx -= btn_gap;
                            }

                            // Pin / Unpin
                            bx -= btn_sz;
                            let pin_r = egui::Rect::from_center_size(
                                pos2(bx + btn_sz / 2.0, cy),
                                vec2(btn_sz, btn_sz),
                            );
                            paint_row_button(
                                ui,
                                pin_r,
                                theme::icon_pin,
                                pointer,
                                if entry.pinned { t("Unpin") } else { t("Pin") },
                            );
                            btn_rects.push((pin_r, UiAction::TogglePin(entry.id)));
                        }
                    }
                    if resp.hovered() && self.selected != row {
                        self.selected = row;
                    }
                    if selected && scroll_to {
                        resp.scroll_to_me(None);
                    }
                    let row_clicked = resp.clicked();
                    let _ = resp.on_hover_ui(|ui| {
                        ui.set_max_width(480.0);
                        let tip = match entry.kind {
                            EntryKind::Text => store::truncate_chars(&entry.text, TOOLTIP_CHARS),
                            EntryKind::Image => row_title(entry),
                        };
                        ui.add(egui::Label::new(tip).wrap());
                    });
                    // Decide what was clicked: a button or the row itself.
                    if row_clicked {
                        let pointer = ui.input(|i| i.pointer.interact_pos());
                        let hit =
                            pointer.and_then(|pos| btn_rects.iter().find(|(r, _)| r.contains(pos)));
                        if let Some((_, action)) = hit {
                            match action {
                                UiAction::Delete(id) if entry.pinned => {
                                    self.pending_delete = Some(*id);
                                }
                                other => row_actions.push(other.clone()),
                            }
                        } else {
                            self.selected = row;
                            clicked = Some(entry.id);
                        }
                    }
                }
            });

        if let Some(id) = clicked {
            out.push(UiAction::Choose(id));
        }
        out.extend(row_actions);
    }

    // ---------------------------------------------------------- textures

    /// Load (once) and return the thumbnail texture for an image file.
    fn thumb(
        &mut self,
        ctx: &egui::Context,
        images_dir: &Path,
        file: &str,
    ) -> Option<egui::TextureHandle> {
        self.thumbs
            .entry(file.to_string())
            .or_insert_with(|| {
                let img = images::load_thumbnail(images_dir, file)?;
                let color = egui::ColorImage::from_rgba_unmultiplied(
                    [img.width() as usize, img.height() as usize],
                    img.as_raw(),
                );
                Some(ctx.load_texture(format!("thumb-{file}"), color, Default::default()))
            })
            .clone()
    }

    /// The embedded CopyThat logo as a texture: the navy original in light
    /// mode, the outlined version in dark mode (reloaded when the mode changes).
    fn logo(&mut self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        let dark = theme::is_dark();
        if self.logo.as_ref().map(|(d, _)| *d) != Some(dark)
            && let Ok(img) = crate::icon::decode(crate::icon::logo_png(dark))
        {
            let color = egui::ColorImage::from_rgba_unmultiplied(
                [img.width as usize, img.height as usize],
                &img.pixels,
            );
            let tex = ctx.load_texture("copythat-header-logo", color, Default::default());
            self.logo = Some((dark, tex));
        }
        self.logo.as_ref().map(|(_, t)| t.clone())
    }
}

/// Up to two lines of the 120-character preview, "…" when cut.
fn title_galley(ui: &egui::Ui, entry: &Entry, width: f32) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        store::preview(&entry.text, PREVIEW_CHARS),
        egui::TextFormat::simple(theme::regular(14.5), theme::p().text),
    );
    job.wrap = egui::text::TextWrapping {
        max_width: width,
        max_rows: 2,
        break_anywhere: false,
        overflow_character: Some('…'),
    };
    ui.fonts_mut(|f| f.layout_job(job))
}

/// Displayed thumbnail size: fit in THUMB_MAX_W × THUMB_MAX_H.
fn thumb_size(tex: &egui::TextureHandle) -> egui::Vec2 {
    let s = tex.size_vec2();
    let scale = (THUMB_MAX_H / s.y).min(THUMB_MAX_W / s.x).min(1.0);
    s * scale
}

/// "Pinned · manual · 2 min ago", "1920×1080 · 1.2 MB · just now", ...
fn sub_label(entry: &Entry, now: chrono::DateTime<Utc>) -> String {
    let mut parts: Vec<String> = Vec::new();
    if entry.pinned {
        parts.push(t("Pinned").into());
    }
    if entry.kind == EntryKind::Image {
        let [w, h] = entry.image_size.unwrap_or([0, 0]);
        parts.push(format!("{w}×{h}"));
        parts.push(store::format_bytes(entry.image_bytes.unwrap_or(0)));
    }
    if entry.manual {
        parts.push(t("manual").into());
    }
    parts.push(store::relative_time(entry.updated_at, now));
    parts.join(" · ")
}

/// Compact section header ("Pinned", "History") inside the scroll area.
/// If `pinned` is true, a pin icon is drawn before the label.
fn section_header(ui: &mut egui::Ui, width: f32, label: &str, pinned: bool) {
    let c = theme::p();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::ZERO, c.surface);
        let mut tx = rect.left() + PAD_X;
        if pinned {
            let ir =
                egui::Rect::from_center_size(pos2(tx + 6.0, rect.center().y), vec2(12.0, 12.0));
            theme::icon_pin(ui, ir, c.accent);
            tx += 18.0;
        }
        p.text(
            pos2(tx, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            theme::semibold(11.5),
            if pinned { c.accent_text } else { c.text_muted },
        );
        p.line_segment(
            [
                pos2(rect.left() + PAD_X, rect.bottom() - 0.5),
                pos2(rect.right() - PAD_X, rect.bottom() - 0.5),
            ],
            Stroke::new(1.0, c.border),
        );
    }
}

/// "Image 1920×1080 · 1.2 MB" for images, the preview for text.
fn row_title(entry: &Entry) -> String {
    match entry.kind {
        EntryKind::Text => store::preview(&entry.text, PREVIEW_CHARS),
        EntryKind::Image => {
            let [w, h] = entry.image_size.unwrap_or([0, 0]);
            tf(
                "Image {0}×{1} · {2}",
                &[&w, &h, &store::format_bytes(entry.image_bytes.unwrap_or(0))],
            )
        }
    }
}

/// Paint a row action button (no interaction — the row handles all clicks
/// and uses pointer position to decide which button was hit).
fn paint_row_button(
    ui: &egui::Ui,
    rect: egui::Rect,
    paint: theme::IconPainter,
    pointer: Option<egui::Pos2>,
    tooltip: &str,
) {
    let c = theme::p();
    let hovered = pointer.is_some_and(|p| rect.contains(p));
    let radius = rect.width().min(rect.height()) / 2.0;
    let painter = ui.painter();
    if hovered {
        painter.circle_filled(rect.center(), radius, c.card_hover);
        // Tooltip: paint a small label below the button.
        let font = theme::regular(11.0);
        let galley = painter.layout_no_wrap(tooltip.to_string(), font, c.text);
        let tip_pos = pos2(rect.center().x - galley.size().x / 2.0, rect.bottom() + 2.0);
        let tip_rect = egui::Rect::from_min_size(tip_pos, galley.size()).expand(3.0);
        painter.rect_filled(tip_rect, egui::CornerRadius::same(4), c.card);
        painter.rect_stroke(
            tip_rect,
            egui::CornerRadius::same(4),
            Stroke::new(1.0, c.border),
            egui::StrokeKind::Inside,
        );
        painter.galley(tip_pos, galley, c.text);
    }
    let icon_rect = egui::Rect::from_center_size(rect.center(), vec2(14.0, 14.0));
    paint(ui, icon_rect, if hovered { c.text } else { c.text_muted });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Source;

    #[test]
    fn sub_labels() {
        let now = Utc::now();
        let mut e = Entry::new_text("x".into(), Source::Manual);
        assert_eq!(sub_label(&e, now), "manual · just now");
        e.pinned = true;
        assert_eq!(sub_label(&e, now), "Pinned · manual · just now");
    }
}
