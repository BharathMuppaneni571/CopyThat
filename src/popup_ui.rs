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
const ICON_COL: f32 = 26.0;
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
}

pub struct PopupUi {
    pub view: View,
    pub query: String,
    pub selected: usize,
    pub editor: String,
    pub settings_panel: SettingsPanel,
    pub about: About,
    focus_search: bool,
    focus_editor: bool,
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
        self.refresh_cache(data.store);
        self.handle_keys(&ctx, data.store, &mut actions);

        self.header(ui);
        ui.add_space(4.0);
        self.status_lines(ui, data.store, &mut actions);
        match self.view {
            View::List => self.list(ui, data.store, &mut actions),
            View::AddEntry => self.editor_view(ui, &mut actions),
            View::Settings => {
                let panel_data = PanelData {
                    settings: &data.store.settings,
                    start_with_windows: data.start_with_windows,
                    storage_used: data.store.total_bytes(),
                    entry_count: data.store.entries.len(),
                    system_language: data.system_language,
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
        if self.about.open {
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
        let (down, up, enter, pin, delete) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::COMMAND, Key::P),
                i.consume_key(Modifiers::NONE, Key::Delete),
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
        if enter {
            out.push(UiAction::Choose(id));
        }
    }

    fn back_to_list(&mut self) {
        self.view = View::List;
        self.focus_search = true;
    }

    fn save_editor(&mut self, out: &mut Vec<UiAction>) {
        if self.editor.is_empty() {
            self.set_status(t("Nothing to save"));
            return;
        }
        out.push(UiAction::AddManual(std::mem::take(&mut self.editor)));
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
                "↑↓ select · Enter copy · Ctrl+P pin · Del delete · Esc close · {0} toggles",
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
        theme::section_title(ui, t("New entry"));
        theme::muted(
            ui,
            t("Saved as a manual entry. Same text is not duplicated."),
        );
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
            let save = theme::primary_button(t("Save (Ctrl+Enter)")).min_size(vec2(150.0, 32.0));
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

    fn list(&mut self, ui: &mut egui::Ui, store: &Store, out: &mut Vec<UiAction>) {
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
        let scroll_to = std::mem::take(&mut self.scroll_to_selected);
        let images_dir = store.images_dir().to_path_buf();

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height(list_h)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let width = ui.available_width();
                let text_w = width - PAD_X * 2.0 - ICON_COL;
                for row in 0..self.cache.len() {
                    let entry = &store.entries[self.cache[row]];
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

                    if ui.is_rect_visible(rect) {
                        let p = ui.painter();
                        // Pinned rows keep their green tint when selected; the
                        // accent bar marks the selection in both cases.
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
                        if entry.pinned {
                            let ir =
                                egui::Rect::from_min_size(pos2(x0, y0 + 1.0), vec2(16.0, 16.0));
                            theme::icon_pin(ui, ir, c.accent);
                        }
                        let tx = x0 + ICON_COL;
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
                        // Hairline separator between rows.
                        p.line_segment(
                            [
                                pos2(rect.left() + PAD_X, rect.bottom() - 0.5),
                                pos2(rect.right() - PAD_X, rect.bottom() - 0.5),
                            ],
                            Stroke::new(1.0, c.border),
                        );
                    }
                    if selected && scroll_to {
                        resp.scroll_to_me(None);
                    }
                    let resp = resp.on_hover_ui(|ui| {
                        ui.set_max_width(480.0);
                        let tip = match entry.kind {
                            EntryKind::Text => store::truncate_chars(&entry.text, TOOLTIP_CHARS),
                            EntryKind::Image => row_title(entry),
                        };
                        ui.add(egui::Label::new(tip).wrap());
                    });
                    if resp.clicked() {
                        self.selected = row;
                        clicked = Some(entry.id);
                    }
                }
            });

        if let Some(id) = clicked {
            out.push(UiAction::Choose(id));
        }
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
