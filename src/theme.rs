//! Visual design: colours, fonts, and small custom widgets (toggle switch,
//! segmented control, number spinner, vector icons). The palette comes from
//! the ClipSnip logo: navy #0F2D4E, teal #1FAFA0, slate #F1F5F9.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Rect,
    Response, Sense, Shadow, Stroke, StrokeKind, Ui, pos2, vec2,
};

// ---------------------------------------------------------------- palette

pub const NAVY: Color32 = Color32::from_rgb(0x0F, 0x2D, 0x4E);
pub const TEAL: Color32 = Color32::from_rgb(0x1F, 0xAF, 0xA0);
pub const TEAL_DARK: Color32 = Color32::from_rgb(0x13, 0x7F, 0x74);
/// Pinned row background.
pub const TEAL_TINT: Color32 = Color32::from_rgb(0xD8, 0xF1, 0xEE);
pub const TEAL_TINT_STRONG: Color32 = Color32::from_rgb(0xBF, 0xE8, 0xE3);
pub const SLATE: Color32 = Color32::from_rgb(0xF1, 0xF5, 0xF9);
pub const SLATE_SOFT: Color32 = Color32::from_rgb(0xF8, 0xFA, 0xFC);
pub const WHITE: Color32 = Color32::WHITE;
pub const BORDER: Color32 = Color32::from_rgb(0xE2, 0xE8, 0xF0);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0xCB, 0xD5, 0xE1);
pub const TEXT: Color32 = Color32::from_rgb(0x0F, 0x17, 0x2A);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x64, 0x74, 0x8B);
/// Selected (keyboard) row background for unpinned rows.
pub const SELECT_BG: Color32 = Color32::from_rgb(0xE4, 0xEC, 0xF5);
pub const HOVER_BG: Color32 = Color32::from_rgb(0xF4, 0xF7, 0xFA);
pub const OK: Color32 = Color32::from_rgb(0x15, 0x80, 0x3D);
pub const ERR: Color32 = Color32::from_rgb(0xB9, 0x1C, 0x1C);
pub const WARN_BG: Color32 = Color32::from_rgb(0xF1, 0xF5, 0xF9);

pub const RADIUS: u8 = 8;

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

/// Light theme matching the design.
pub fn apply(ctx: &egui::Context) {
    install_fonts(ctx);
    ctx.set_theme(egui::ThemePreference::Light);
    let mut v = egui::Visuals::light();
    v.override_text_color = Some(TEXT);
    v.panel_fill = WHITE;
    v.window_fill = WHITE;
    v.faint_bg_color = SLATE_SOFT;
    v.extreme_bg_color = WHITE; // text edit background
    v.hyperlink_color = TEAL_DARK;
    v.selection.bg_fill = Color32::from_rgb(0xC9, 0xE9, 0xE5);
    v.selection.stroke = Stroke::new(1.0, NAVY);
    v.window_corner_radius = CornerRadius::same(12);
    v.window_stroke = Stroke::new(1.0, BORDER);
    v.window_shadow = Shadow {
        offset: [0, 6],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(40),
    };
    v.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 12,
        spread: 0,
        color: Color32::from_black_alpha(30),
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
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.inactive.bg_fill = WHITE;
    v.widgets.inactive.weak_bg_fill = WHITE;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.hovered.bg_fill = SLATE;
    v.widgets.hovered.weak_bg_fill = SLATE;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.active.bg_fill = BORDER;
    v.widgets.active.weak_bg_fill = BORDER;
    v.widgets.active.bg_stroke = Stroke::new(1.5, NAVY);
    v.widgets.active.fg_stroke = Stroke::new(1.0, TEXT);
    ctx.set_visuals_of(egui::Theme::Light, v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(10.0, 5.0);
        s.spacing.interact_size.y = 28.0;
        s.text_styles.insert(egui::TextStyle::Body, regular(14.5));
        s.text_styles.insert(egui::TextStyle::Button, regular(14.0));
        s.text_styles.insert(egui::TextStyle::Small, regular(12.0));
        s.text_styles
            .insert(egui::TextStyle::Heading, semibold(20.0));
    });
}

/// Rounded white card with a soft border (About dialog, settings body).
pub fn card() -> egui::Frame {
    egui::Frame::new()
        .fill(WHITE)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(18))
}

pub fn section_title(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).font(semibold(14.5)).color(TEXT));
}

pub fn muted(ui: &mut Ui, text: impl Into<String>) {
    ui.label(
        egui::RichText::new(text.into())
            .font(regular(12.5))
            .color(TEXT_MUTED),
    );
}

pub fn hairline(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, BORDER);
}

// ---------------------------------------------------------------- widgets

/// iOS-style switch (teal when on). Returns a response that is `changed()`
/// when toggled.
pub fn toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let size = vec2(40.0, 22.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let track = lerp_color(BORDER_STRONG, TEAL, t);
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(11), track);
    let x = egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, t);
    p.circle_filled(pos2(x, rect.center().y), 8.0, WHITE);
    resp
}

/// Label on the left, switch on the right, full width (settings rows).
pub fn toggle_row(ui: &mut Ui, label: &str, hint: Option<&str>, on: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(label).color(TEXT));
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

/// Equal-width segmented control; the selected segment is navy with white
/// text. Returns the newly clicked index, if any.
/// `id_salt` must be unique among segmented controls on the same screen.
pub fn segmented(ui: &mut Ui, id_salt: &str, labels: &[&str], selected: usize) -> Option<usize> {
    let base = egui::Id::unique(("segmented", id_salt));
    let height = 32.0;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let seg_w = width / labels.len() as f32;
    let mut clicked = None;
    let p = ui.painter().clone();
    p.rect_filled(rect, CornerRadius::same(6), WHITE);
    for (i, label) in labels.iter().enumerate() {
        let r = Rect::from_min_size(
            pos2(rect.left() + seg_w * i as f32, rect.top()),
            vec2(seg_w, height),
        );
        let resp = ui.interact(r, base.with(i), Sense::click());
        let radius = CornerRadius {
            nw: if i == 0 { 6 } else { 0 },
            sw: if i == 0 { 6 } else { 0 },
            ne: if i + 1 == labels.len() { 6 } else { 0 },
            se: if i + 1 == labels.len() { 6 } else { 0 },
        };
        let (fill, color) = if i == selected {
            (NAVY, WHITE)
        } else if resp.hovered() {
            (SLATE, TEXT)
        } else {
            (WHITE, TEXT)
        };
        p.rect_filled(r, radius, fill);
        if i > 0 {
            p.line_segment(
                [pos2(r.left(), r.top()), pos2(r.left(), r.bottom())],
                Stroke::new(1.0, BORDER_STRONG),
            );
        }
        p.text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            *label,
            regular(14.0),
            color,
        );
        if resp.clicked() && i != selected {
            clicked = Some(i);
        }
    }
    p.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0, BORDER_STRONG),
        StrokeKind::Inside,
    );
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
    let mut changed = false;
    let frame = egui::Frame::new()
        .fill(WHITE)
        .stroke(Stroke::new(1.0, BORDER_STRONG))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 2));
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
                let (rect, _) = ui.allocate_exact_size(vec2(14.0, 24.0), Sense::hover());
                let up = Rect::from_min_max(rect.min, pos2(rect.max.x, rect.center().y));
                let down = Rect::from_min_max(pos2(rect.min.x, rect.center().y), rect.max);
                let ru = ui.interact(
                    up,
                    egui::Id::unique(("spinner-up", id_salt)),
                    Sense::click(),
                );
                let rd = ui.interact(
                    down,
                    egui::Id::unique(("spinner-down", id_salt)),
                    Sense::click(),
                );
                chevron(ui, up, true, if ru.hovered() { NAVY } else { TEXT_MUTED });
                chevron(
                    ui,
                    down,
                    false,
                    if rd.hovered() { NAVY } else { TEXT_MUTED },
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

/// Grey rounded banner with a warning triangle.
pub fn warning(ui: &mut Ui, text: &str) {
    egui::Frame::new()
        .fill(WARN_BG)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                icon_warning(ui, r);
                ui.label(egui::RichText::new(text).font(regular(12.5)).color(TEXT));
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
    let resp = ui.interact(
        rect,
        egui::Id::unique(("icon-button", index)),
        Sense::click(),
    );
    let color = if selected { WHITE } else { NAVY };
    let radius = rect.width().min(rect.height()) / 2.0;
    let p = ui.painter();
    if selected {
        p.circle_filled(rect.center(), radius, NAVY);
    } else if resp.hovered() {
        p.circle_filled(rect.center(), radius, SLATE);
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
    let p = ui.painter();
    let top = pos2(r.center().x, r.top());
    let pts = vec![top, pos2(r.right(), r.bottom()), pos2(r.left(), r.bottom())];
    p.add(egui::Shape::convex_polygon(pts, TEXT, Stroke::NONE));
    let c = r.center() + vec2(0.0, 1.5);
    p.line_segment(
        [c - vec2(0.0, 3.0), c + vec2(0.0, 1.0)],
        Stroke::new(1.5, WHITE),
    );
    p.circle_filled(c + vec2(0.0, 3.3), 0.9, WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lerp_endpoints() {
        assert_eq!(lerp_color(BORDER_STRONG, TEAL, 0.0), BORDER_STRONG);
        assert_eq!(lerp_color(BORDER_STRONG, TEAL, 1.0), TEAL);
    }

    #[test]
    fn theme_applies_without_panic() {
        let ctx = egui::Context::default();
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
}
