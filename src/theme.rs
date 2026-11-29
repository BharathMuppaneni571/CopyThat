//! Visual design: colours, fonts, and small custom widgets (toggle switch,
//! segmented control, number spinner, vector icons).
//!
//! The look follows the BreysonLabs website's "Showcase" style
//! (https://breysonlabs.in): near-black ink for primary actions, one green
//! accent, soft grey surfaces, generous rounding and pill buttons, in a
//! light and a dark variant. The popup follows the Windows app light/dark
//! setting. The navy/teal ClipSnip logo stays the app's own mark.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Rect,
    Response, Sense, Shadow, Stroke, StrokeKind, Ui, pos2, vec2,
};

// ---------------------------------------------------------------- palette

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// Every colour the UI uses. Names follow the website's CSS variables.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    /// Window and text-field background (site `--bg-secondary`).
    pub surface: Color32,
    /// Soft grey fill: sidebar, hovered controls, selected row (`--bg-card`).
    pub card: Color32,
    /// Slightly stronger grey: hovered row, pressed widget (`--bg-card-hover`).
    pub card_hover: Color32,
    /// Primary buttons, selected segment and icon button (`--ink`).
    pub ink: Color32,
    /// Hovered primary button (`--ink-hover`).
    pub ink_hover: Color32,
    /// Text and icons on `ink` (`--on-ink`).
    pub on_ink: Color32,
    /// Green accent: toggle on, selection bar, pin icon, focus ring (`--accent`).
    pub accent: Color32,
    /// Accent for small text (links, status, pinned sub-label). The site's
    /// light `--accent` is 4.4:1 on white, so light mode uses a slightly
    /// darker green here to reach 4.5:1; dark mode uses `--accent` itself.
    pub accent_text: Color32,
    /// Pinned row tint (`--accent-soft`, flattened over `surface` in dark).
    pub accent_soft: Color32,
    /// Hairlines, card and window outlines (`--border-subtle`).
    pub border: Color32,
    /// Toggle track when off, outlined buttons (`--border-strong`).
    pub border_strong: Color32,
    /// Outline of inputs at rest (`--border-active`).
    pub border_active: Color32,
    /// Body text (`--text-main`).
    pub text: Color32,
    /// Hints, sub-labels, placeholders (`--text-muted`).
    pub text_muted: Color32,
    /// Warning banner background and text (`--upcoming-bg`, `--upcoming-fg`).
    pub warn_bg: Color32,
    pub warn_fg: Color32,
    /// Error text. Not on the website; chosen to sit with the palette.
    pub err: Color32,
    /// Text selection highlight (accent at about 22%).
    pub selection: Color32,
    /// Shadow colour under floating layers.
    pub shadow: Color32,
    pub dark: bool,
}

pub const LIGHT: Palette = Palette {
    surface: hex(0xFFFFFF),
    card: hex(0xF5F5F7),
    card_hover: hex(0xF0F0F3),
    ink: hex(0x1D1D1F),
    ink_hover: hex(0x424245),
    on_ink: hex(0xFFFFFF),
    accent: hex(0x0B8A4A),
    accent_text: hex(0x087A40),
    accent_soft: hex(0xE3F5EA),
    border: hex(0xE8E8ED),
    border_strong: hex(0xD2D2D7),
    border_active: hex(0xB0B0B8),
    text: hex(0x1D1D1F),
    text_muted: hex(0x6E6E73),
    warn_bg: hex(0xFFF4E0),
    warn_fg: hex(0xA35200),
    err: hex(0xB91C1C),
    selection: hex(0xC8E7D5),
    shadow: Color32::from_black_alpha(36),
    dark: false,
};

pub const DARK: Palette = Palette {
    surface: hex(0x1C1C1E),
    card: hex(0x161617),
    card_hover: hex(0x2C2C2E),
    ink: hex(0xF5F5F7),
    ink_hover: hex(0xD2D2D7),
    on_ink: hex(0x000000),
    accent: hex(0x34C77B),
    accent_text: hex(0x34C77B),
    accent_soft: hex(0x20372D),
    border: hex(0x2A2A2D),
    border_strong: hex(0x3A3A3D),
    border_active: hex(0x56565B),
    text: hex(0xF5F5F7),
    text_muted: hex(0xA1A1A6),
    warn_bg: hex(0x3C2E1B),
    warn_fg: hex(0xFFB340),
    err: hex(0xFF6961),
    selection: hex(0x245239),
    shadow: Color32::from_black_alpha(110),
    dark: true,
};

static DARK_MODE: AtomicBool = AtomicBool::new(false);

/// The palette for the current mode.
pub fn p() -> &'static Palette {
    if DARK_MODE.load(Ordering::Relaxed) {
        &DARK
    } else {
        &LIGHT
    }
}

/// Switch between the light and dark palette. Call [`apply`] afterwards.
pub fn set_dark(dark: bool) {
    DARK_MODE.store(dark, Ordering::Relaxed);
}

pub fn is_dark() -> bool {
    DARK_MODE.load(Ordering::Relaxed)
}

// ----------------------------------------------------------------- radii

/// Inputs, spinners, banners, sidebar items (site `--radius-sm`).
pub const RADIUS: u8 = 12;
/// Cards and the popup's inner panels (site `--radius-md`).
pub const RADIUS_MD: u8 = 18;
/// Dialogs (site `--radius-lg`).
pub const RADIUS_LG: u8 = 28;
/// Pills: large enough to round any control here fully (site `--radius-full`).
pub const PILL: u8 = 255;

// ------------------------------------------------------------------ fonts

static HAS_SEMIBOLD: AtomicBool = AtomicBool::new(false);
const SEMIBOLD: &str = "semibold";

/// Segoe UI (the Windows UI font) as the primary font, plus Segoe UI
/// Semibold for headings. Read from the Windows font folder at startup; if
/// missing, egui's bundled fonts are used. The system-font fallback of
/// eframe still covers symbols and other scripts.
pub fn install_fonts(ctx: &egui::Context) {
    let dir = std::env::var_os("WINDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "C:\\Windows".into())
        .join("Fonts");
    let mut defs = FontDefinitions::default();
    if let Ok(bytes) = std::fs::read(dir.join("segoeui.ttf")) {
        defs.font_data
            .insert("segoeui".into(), Arc::new(FontData::from_owned(bytes)));
        if let Some(list) = defs.families.get_mut(&FontFamily::Proportional) {
            list.insert(0, "segoeui".into());
        }
    }
    let proportional = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut semibold = proportional;
    if let Ok(bytes) = std::fs::read(dir.join("seguisb.ttf")) {
        defs.font_data
            .insert("seguisb".into(), Arc::new(FontData::from_owned(bytes)));
        semibold.insert(0, "seguisb".into());
    }
    // Always register the family so `semibold()` never names a missing one.
    defs.families
        .insert(FontFamily::Name(SEMIBOLD.into()), semibold);
    HAS_SEMIBOLD.store(true, Ordering::Relaxed);
    ctx.set_fonts(defs);
}

pub fn semibold(size: f32) -> FontId {
    if HAS_SEMIBOLD.load(Ordering::Relaxed) {
        FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
    } else {
        FontId::proportional(size)
    }
}

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

// ----------------------------------------------------------------- visuals

/// Apply the current palette (see [`set_dark`]) to egui. Safe to call again
/// when the Windows light/dark setting changes.
pub fn apply(ctx: &egui::Context) {
    install_fonts(ctx);
    let c = p();
    let (pref, theme, mut v) = if c.dark {
        (
            egui::ThemePreference::Dark,
            egui::Theme::Dark,
            egui::Visuals::dark(),
        )
    } else {
        (
            egui::ThemePreference::Light,
            egui::Theme::Light,
            egui::Visuals::light(),
        )
    };
    ctx.set_theme(pref);
    v.override_text_color = Some(c.text);
    v.panel_fill = c.surface;
    v.window_fill = c.surface;
    v.faint_bg_color = c.card;
    v.extreme_bg_color = c.surface; // text edit background
    v.code_bg_color = c.card;
    v.hyperlink_color = c.accent_text;
    v.warn_fg_color = c.warn_fg;
    v.error_fg_color = c.err;
    v.selection.bg_fill = c.selection;
    v.selection.stroke = Stroke::new(1.0, c.accent);
    v.window_corner_radius = CornerRadius::same(RADIUS_MD);
    v.menu_corner_radius = CornerRadius::same(RADIUS);
    v.window_stroke = Stroke::new(1.0, c.border);
    v.window_shadow = shadow(c);
    v.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 16,
        spread: 0,
        color: c.shadow,
    };
    let r = CornerRadius::same(RADIUS);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = r;
    }
    v.widgets.noninteractive.bg_fill = c.surface;
    v.widgets.noninteractive.weak_bg_fill = c.surface;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, c.border);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, c.text);
    v.widgets.inactive.bg_fill = c.surface;
    v.widgets.inactive.weak_bg_fill = c.surface;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, c.border_active);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, c.text);
    v.widgets.hovered.bg_fill = c.card;
    v.widgets.hovered.weak_bg_fill = c.card;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, c.border_active);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, c.text);
    v.widgets.active.bg_fill = c.card_hover;
    v.widgets.active.weak_bg_fill = c.card_hover;
    v.widgets.active.bg_stroke = Stroke::new(1.5, c.accent);
    v.widgets.active.fg_stroke = Stroke::new(1.0, c.text);
    v.widgets.open = v.widgets.active;
    ctx.set_visuals_of(theme, v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(14.0, 6.0);
        s.spacing.interact_size.y = 30.0;
        s.text_styles.insert(egui::TextStyle::Body, regular(14.5));
        s.text_styles.insert(egui::TextStyle::Button, regular(14.0));
        s.text_styles.insert(egui::TextStyle::Small, regular(12.0));
        s.text_styles
            .insert(egui::TextStyle::Heading, semibold(20.0));
    });
}

/// The website's soft two-layer shadow, approximated (egui has one layer and
/// no negative spread).
pub fn shadow(c: &Palette) -> Shadow {
    Shadow {
        offset: [0, 10],
        blur: 32,
        spread: 0,
        color: c.shadow,
    }
}

/// `[r, g, b]` of a colour, for the Windows 11 window border.
pub fn rgb(c: Color32) -> [u8; 3] {
    [c.r(), c.g(), c.b()]
}

/// Rounded card with a soft border (About dialog, settings body).
pub fn card() -> egui::Frame {
    let c = p();
    egui::Frame::new()
        .fill(c.surface)
        .stroke(Stroke::new(1.0, c.border))
        .corner_radius(CornerRadius::same(RADIUS_MD))
        .inner_margin(Margin::same(18))
}

pub fn section_title(ui: &mut Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(semibold(14.5))
            .color(p().text),
    );
}

pub fn muted(ui: &mut Ui, text: impl Into<String>) {
    ui.label(
        egui::RichText::new(text.into())
            .font(regular(12.5))
            .color(p().text_muted),
    );
}

pub fn hairline(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, p().border);
}

// ---------------------------------------------------------------- buttons

/// Primary pill button: ink fill, on-ink semibold label (the website's
/// black "Contact Team" / "Explore Applications" buttons). One per view.
pub fn primary_button(text: &str) -> egui::Button<'static> {
    let c = p();
    egui::Button::new(
        egui::RichText::new(text.to_string())
            .font(semibold(14.0))
            .color(c.on_ink),
    )
    .fill(c.ink)
    .stroke(Stroke::NONE)
    .corner_radius(CornerRadius::same(PILL))
    .min_size(vec2(0.0, 32.0))
}

/// Secondary pill button: surface fill, `border_strong` outline (the
/// website's outlined "Google Play" button).
pub fn secondary_button(text: &str) -> egui::Button<'static> {
    let c = p();
    egui::Button::new(egui::RichText::new(text.to_string()).color(c.text))
        .fill(c.surface)
        .stroke(Stroke::new(1.0, c.border_strong))
        .corner_radius(CornerRadius::same(PILL))
        .min_size(vec2(0.0, 32.0))
}

/// Destructive pill button: error-red fill with a white label, for confirms
/// that delete data.
pub fn danger_button(text: &str) -> egui::Button<'static> {
    let c = p();
    let fill = if c.dark { hex(0xD9372E) } else { c.err };
    egui::Button::new(
        egui::RichText::new(text.to_string())
            .font(semibold(14.0))
            .color(Color32::WHITE),
    )
    .fill(fill)
    .stroke(Stroke::NONE)
    .corner_radius(CornerRadius::same(PILL))
    .min_size(vec2(0.0, 32.0))
}

// ---------------------------------------------------------------- widgets

/// iOS-style switch (green when on). Returns a response that is `changed()`
/// when toggled.
pub fn toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let c = p();
    let size = vec2(40.0, 22.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let track = lerp_color(c.border_active, c.accent, t);
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(11), track);
    let x = egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, t);
    painter.circle_filled(pos2(x, rect.center().y), 8.0, Color32::WHITE);
    if resp.has_focus() {
        focus_ring(ui, rect, 11);
    }
    resp
}

/// The website's focus glow: a soft accent ring outside a control.
pub fn focus_ring(ui: &Ui, rect: Rect, radius: u8) {
    let c = p();
    ui.painter().rect_stroke(
        rect.expand(2.0),
        CornerRadius::same(radius.saturating_add(2)),
        Stroke::new(2.0, c.accent),
        StrokeKind::Outside,
    );
}

/// Label on the left, switch on the right, full width (settings rows).
pub fn toggle_row(ui: &mut Ui, label: &str, hint: Option<&str>, on: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(label).color(p().text));
            if let Some(h) = hint {
                muted(ui, h);
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            changed = toggle(ui, on).changed();
        });
    });
    changed
}

/// Equal-width segmented control in a pill: the selected segment is an ink
/// pill with on-ink text, the rest sit on the card grey. Returns the newly
/// clicked index, if any.
/// `id_salt` must be unique among segmented controls on the same screen.
pub fn segmented(ui: &mut Ui, id_salt: &str, labels: &[&str], selected: usize) -> Option<usize> {
    let c = p();
    let base = egui::Id::unique(("segmented", id_salt));
    let height = 34.0;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let inner = rect.shrink(3.0);
    let seg_w = inner.width() / labels.len() as f32;
    let mut clicked = None;
    let painter = ui.painter().clone();
    painter.rect_filled(rect, CornerRadius::same(PILL), c.card);
    for (i, label) in labels.iter().enumerate() {
        let r = Rect::from_min_size(
            pos2(inner.left() + seg_w * i as f32, inner.top()),
            vec2(seg_w, inner.height()),
        );
        let resp = ui
            .interact(r, base.with(i), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let (fill, color, font) = if i == selected {
            (Some(c.ink), c.on_ink, semibold(14.0))
        } else if resp.hovered() {
            (Some(c.card_hover), c.text, regular(14.0))
        } else {
            (None, c.text, regular(14.0))
        };
        if let Some(fill) = fill {
            painter.rect_filled(r, CornerRadius::same(PILL), fill);
        }
        painter.text(r.center(), egui::Align2::CENTER_CENTER, *label, font, color);
        if resp.has_focus() {
            focus_ring(ui, r, 14);
        }
        if resp.clicked() && i != selected {
            clicked = Some(i);
        }
    }
    clicked
}

/// Number box with up/down chevrons inside, like the design's spinners.
/// Returns true when the value changed.
pub fn spinner(
    ui: &mut Ui,
    id_salt: &str,
    value: &mut u64,
    range: std::ops::RangeInclusive<u64>,
    step: u64,
    suffix: &str,
) -> bool {
    let c = p();
    let mut changed = false;
    let frame = egui::Frame::new()
        .fill(c.surface)
        .stroke(Stroke::new(1.0, c.border_active))
        .corner_radius(CornerRadius::same(RADIUS))
        .inner_margin(Margin::symmetric(10, 2));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            // Frameless value: the spinner box itself is the frame.
            let w = &mut ui.visuals_mut().widgets;
            for v in [&mut w.inactive, &mut w.hovered, &mut w.active] {
                v.bg_stroke = Stroke::NONE;
                v.weak_bg_fill = Color32::TRANSPARENT;
                v.bg_fill = Color32::TRANSPARENT;
            }
            let dv = egui::DragValue::new(value)
                .range(range.clone())
                .speed(1.0)
                .suffix(suffix);
            changed |= ui.add(dv).changed();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // 20 px wide hit areas (the chevrons are drawn smaller).
                let (rect, _) = ui.allocate_exact_size(vec2(20.0, 26.0), Sense::hover());
                let up = Rect::from_min_max(rect.min, pos2(rect.max.x, rect.center().y));
                let down = Rect::from_min_max(pos2(rect.min.x, rect.center().y), rect.max);
                let ru = ui
                    .interact(
                        up,
                        egui::Id::unique(("spinner-up", id_salt)),
                        Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let rd = ui
                    .interact(
                        down,
                        egui::Id::unique(("spinner-down", id_salt)),
                        Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                chevron(
                    ui,
                    up,
                    true,
                    if ru.hovered() { c.ink } else { c.text_muted },
                );
                chevron(
                    ui,
                    down,
                    false,
                    if rd.hovered() { c.ink } else { c.text_muted },
                );
                if ru.clicked() {
                    *value = value
                        .saturating_add(step)
                        .clamp(*range.start(), *range.end());
                    changed = true;
                }
                if rd.clicked() {
                    *value = value
                        .saturating_sub(step)
                        .clamp(*range.start(), *range.end());
                    changed = true;
                }
            });
        });
    });
    changed
}

/// Amber rounded banner with a warning triangle (the website's "upcoming"
/// colours), for states the user should notice: paused capture, no limits.
pub fn warning(ui: &mut Ui, text: &str) {
    let c = p();
    egui::Frame::new()
        .fill(c.warn_bg)
        .corner_radius(CornerRadius::same(RADIUS))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                icon_warning(ui, r);
                ui.label(
                    egui::RichText::new(text)
                        .font(regular(12.5))
                        .color(c.warn_fg),
                );
            });
        });
}

/// Small round icon button (info, plus, settings) like the design's ⓘ.
/// Draws an icon into a rect in a colour.
pub type IconPainter = fn(&Ui, Rect, Color32);

/// Placed at an exact `rect`; `index` keeps ids unique within a row.
pub fn icon_button_at(
    ui: &mut Ui,
    rect: Rect,
    selected: bool,
    paint: IconPainter,
    tooltip: &str,
    index: usize,
) -> Response {
    let c = p();
    let resp = ui.interact(
        rect,
        egui::Id::unique(("icon-button", index)),
        Sense::click(),
    );
    let color = if selected { c.on_ink } else { c.ink };
    let radius = rect.width().min(rect.height()) / 2.0;
    let painter = ui.painter();
    if selected {
        painter.circle_filled(rect.center(), radius, c.ink);
    } else if resp.hovered() {
        painter.circle_filled(rect.center(), radius, c.card_hover);
    }
    if resp.has_focus() {
        painter.circle_stroke(rect.center(), radius + 2.0, Stroke::new(2.0, c.accent));
    }
    paint(
        ui,
        Rect::from_center_size(rect.center(), vec2(16.0, 16.0)),
        color,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

// ----------------------------------------------------------------- icons
// Vector icons drawn with the painter, so they are crisp at any scale and
// need no icon font.

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

fn chevron(ui: &Ui, r: Rect, up: bool, color: Color32) {
    let c = r.center();
    let (dx, dy) = (3.5, 2.0);
    let s = Stroke::new(1.5, color);
    let (a, b, d) = if up {
        (
            pos2(c.x - dx, c.y + dy),
            pos2(c.x, c.y - dy),
            pos2(c.x + dx, c.y + dy),
        )
    } else {
        (
            pos2(c.x - dx, c.y - dy),
            pos2(c.x, c.y + dy),
            pos2(c.x + dx, c.y - dy),
        )
    };
    ui.painter().line_segment([a, b], s);
    ui.painter().line_segment([b, d], s);
}

pub fn icon_search(ui: &Ui, r: Rect, color: Color32) {
    let s = Stroke::new(1.6, color);
    let c = r.center() - vec2(1.5, 1.5);
    let rad = r.width().min(r.height()) * 0.32;
    ui.painter().circle_stroke(c, rad, s);
    let d = rad * 0.72;
    ui.painter()
        .line_segment([c + vec2(d, d), c + vec2(d + 4.0, d + 4.0)], s);
}

pub fn icon_info(ui: &Ui, r: Rect, color: Color32) {
    let c = r.center();
    let rad = r.width().min(r.height()) / 2.0;
    let s = Stroke::new(1.5, color);
    ui.painter().circle_stroke(c, rad, s);
    ui.painter()
        .circle_filled(c - vec2(0.0, rad * 0.45), 1.2, color);
    ui.painter()
        .line_segment([c - vec2(0.0, rad * 0.1), c + vec2(0.0, rad * 0.5)], s);
}

pub fn icon_plus(ui: &Ui, r: Rect, color: Color32) {
    let c = r.center();
    let h = r.width().min(r.height()) / 2.0;
    let s = Stroke::new(1.7, color);
    ui.painter()
        .line_segment([c - vec2(h, 0.0), c + vec2(h, 0.0)], s);
    ui.painter()
        .line_segment([c - vec2(0.0, h), c + vec2(0.0, h)], s);
}

pub fn icon_gear(ui: &Ui, r: Rect, color: Color32) {
    let c = r.center();
    let rad = r.width().min(r.height()) / 2.0;
    let s = Stroke::new(1.5, color);
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::TAU / 8.0;
        let dir = vec2(a.cos(), a.sin());
        ui.painter().line_segment(
            [c + dir * rad * 0.62, c + dir * rad],
            Stroke::new(2.2, color),
        );
    }
    ui.painter().circle_stroke(c, rad * 0.62, s);
    ui.painter().circle_stroke(c, rad * 0.25, s);
}

/// Outline push-pin, tilted like the design.
pub fn icon_pin(ui: &Ui, r: Rect, color: Color32) {
    let s = Stroke::new(1.5, color);
    let c = r.center();
    let k = r.width().min(r.height()) / 16.0;
    // Pin drawn pointing down, then rotated 45° about the centre.
    let rot = |x: f32, y: f32| {
        let (sin, cos) = std::f32::consts::FRAC_PI_4.sin_cos();
        c + vec2(x * cos - y * sin, x * sin + y * cos) * k
    };
    let head = [
        rot(-3.0, -7.0),
        rot(3.0, -7.0),
        rot(2.5, -2.0),
        rot(5.5, 1.5),
        rot(-5.5, 1.5),
        rot(-2.5, -2.0),
    ];
    for i in 0..head.len() {
        ui.painter()
            .line_segment([head[i], head[(i + 1) % head.len()]], s);
    }
    ui.painter().line_segment([rot(0.0, 1.5), rot(0.0, 8.0)], s);
}

pub fn icon_image(ui: &Ui, r: Rect, color: Color32) {
    let s = Stroke::new(1.3, color);
    ui.painter()
        .rect_stroke(r, CornerRadius::same(2), s, StrokeKind::Inside);
    let b = r.shrink(2.5);
    ui.painter().line_segment(
        [
            pos2(b.left(), b.bottom()),
            pos2(b.center().x - 1.0, b.center().y),
        ],
        s,
    );
    ui.painter().line_segment(
        [
            pos2(b.center().x - 1.0, b.center().y),
            pos2(b.right(), b.bottom()),
        ],
        s,
    );
    ui.painter()
        .circle_filled(pos2(b.right() - 2.0, b.top() + 2.0), 1.2, color);
}

pub fn icon_warning(ui: &Ui, r: Rect) {
    let top = pos2(r.center().x, r.top());
    let pts = vec![top, pos2(r.right(), r.bottom()), pos2(r.left(), r.bottom())];
    let pal = p();
    let painter = ui.painter();
    painter.add(egui::Shape::convex_polygon(pts, pal.warn_fg, Stroke::NONE));
    let c = r.center() + vec2(0.0, 1.5);
    painter.line_segment(
        [c - vec2(0.0, 3.0), c + vec2(0.0, 1.0)],
        Stroke::new(1.5, pal.warn_bg),
    );
    painter.circle_filled(c + vec2(0.0, 3.3), 0.9, pal.warn_bg);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lerp_endpoints() {
        assert_eq!(
            lerp_color(LIGHT.border_active, LIGHT.accent, 0.0),
            LIGHT.border_active
        );
        assert_eq!(
            lerp_color(LIGHT.border_active, LIGHT.accent, 1.0),
            LIGHT.accent
        );
    }

    #[test]
    fn theme_applies_without_panic() {
        let ctx = egui::Context::default();
        set_dark(true);
        apply(&ctx);
        set_dark(false);
        apply(&ctx);
        let mut out = ctx.run_ui(Default::default(), |ui| {
            ui.label(egui::RichText::new("x").font(semibold(14.0)));
            let mut on = true;
            toggle(ui, &mut on);
            segmented(ui, "t", &["A", "B", "C"], 1);
            let mut v = 5u64;
            spinner(ui, "a", &mut v, 0..=10, 1, "");
            spinner(ui, "b", &mut v, 0..=10, 1, "");
            warning(ui, "careful");
        });
        out.textures_delta.clear();
    }

    /// WCAG contrast ratio of two opaque colours.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let lum = |c: Color32| {
            let f = |v: u8| {
                let v = v as f32 / 255.0;
                if v <= 0.03928 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
        };
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn text_meets_contrast_in_both_modes() {
        for c in [LIGHT, DARK] {
            for bg in [c.surface, c.card] {
                assert!(contrast(c.text, bg) >= 4.5);
                assert!(contrast(c.text_muted, bg) >= 4.5, "{c:?}");
                assert!(contrast(c.accent_text, bg) >= 4.5, "{c:?}");
            }
            assert!(contrast(c.accent_text, c.accent_soft) >= 4.5);
            assert!(contrast(c.on_ink, c.ink) >= 4.5);
            assert!(contrast(c.warn_fg, c.warn_bg) >= 4.5);
            assert!(contrast(c.err, c.surface) >= 4.5);
            // Non-text: the selection bar and toggle-on track.
            assert!(contrast(c.accent, c.card) >= 3.0);
        }
    }
}
