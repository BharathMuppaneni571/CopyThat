//! Visual design: colours, fonts, and small custom widgets (toggle switch,
//! segmented control, number spinner, vector icons).
//!
//! The look follows the BreysonLabs website's "Showcase" style
//! (https://breysonlabs.in): near-black ink for primary actions, one green
//! accent, soft grey surfaces, and corners that match the window, in a
//! light and a dark variant. The popup follows the Windows app light/dark
//! setting. The navy/teal CopyThat logo stays the app's own mark.

use std::sync::Arc;
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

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
    /// Green accent: toggle on, selected row tint, pin icon, focus ring (`--accent`).
    pub accent: Color32,
    /// Accent for small text (links, status, pinned sub-label). The site's
    /// light `--accent` is 4.4:1 on white, so light mode uses a slightly
    /// darker green here to reach 4.5:1; dark mode uses `--accent` itself.
    pub accent_text: Color32,
    /// Pinned row tint (`--accent-soft`, flattened over `surface` in dark).
    pub accent_soft: Color32,
    /// On glass, [`Self::accent_soft`] as a see-through tint (see
    /// [`selected_fill`]).
    pub glass_tint: Color32,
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
    accent_soft: hex(0xEBF6F1),
    glass_tint: Color32::TRANSPARENT,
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
    glass_tint: Color32::TRANSPARENT,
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
/// User colours (Settings → Appearance): 0 = default, else 0x01RRGGBB.
static CUSTOM_PRIMARY: AtomicU32 = AtomicU32::new(0);
static CUSTOM_SECONDARY: AtomicU32 = AtomicU32::new(0);
/// The palette in use: the mode's base palette with the user colours
/// applied (see [`derive`]). Recomputed whenever either input changes.
static CURRENT: RwLock<Palette> = RwLock::new(LIGHT);

/// The palette for the current mode, including any user colours.
pub fn p() -> Palette {
    CURRENT.read().map(|g| *g).unwrap_or(LIGHT)
}

/// The mode's palette without user colours (for "Default" swatches).
pub fn base() -> Palette {
    if is_dark() { DARK } else { LIGHT }
}

/// Switch between the light and dark palette. Call [`apply`] afterwards.
pub fn set_dark(dark: bool) {
    DARK_MODE.store(dark, Ordering::Relaxed);
    recompute();
}

/// Set the user's primary (`ink`) and secondary (`accent`) colours; `None`
/// keeps the design default. Call [`apply`] afterwards.
pub fn set_custom(primary: Option<[u8; 3]>, secondary: Option<[u8; 3]>) {
    let pack = |c: Option<[u8; 3]>| {
        c.map_or(0, |[r, g, b]| {
            0x0100_0000 | (r as u32) << 16 | (g as u32) << 8 | b as u32
        })
    };
    CUSTOM_PRIMARY.store(pack(primary), Ordering::Relaxed);
    CUSTOM_SECONDARY.store(pack(secondary), Ordering::Relaxed);
    recompute();
}

fn recompute() {
    let unpack = |v: u32| (v != 0).then(|| hex(v & 0x00FF_FFFF));
    let mut palette = derive(
        &base(),
        unpack(CUSTOM_PRIMARY.load(Ordering::Relaxed)),
        unpack(CUSTOM_SECONDARY.load(Ordering::Relaxed)),
    );
    if let Some(opacity) = glass() {
        let picked = unpack(GLASS_TEXT.load(Ordering::Relaxed));
        apply_glass(
            &mut palette,
            opacity,
            picked,
            FROSTED.load(Ordering::Relaxed),
        );
    }
    if let Ok(mut g) = CURRENT.write() {
        *g = palette;
    }
}

/// Apply user colours to a base palette. The partner colours are derived so
/// every pair still meets the design's contrast rules in this mode: the
/// chosen colour is darkened (light mode) or lightened (dark mode) only as
/// far as needed. `primary` replaces `ink`; `secondary` replaces `accent`.
pub fn derive(base: &Palette, primary: Option<Color32>, secondary: Option<Color32>) -> Palette {
    let mut p = *base;
    if let Some(c) = primary {
        // A filled shape: needs 3:1 against the surface to be seen.
        let ink = ensure_contrast(c, &[p.surface, p.card], 3.0);
        p.ink = ink;
        p.on_ink = best_text_on(ink);
        p.ink_hover = mix(ink, p.surface, 0.18);
    }
    if let Some(c) = secondary {
        let accent = ensure_contrast(c, &[p.surface, p.card], 3.0);
        p.accent = accent;
        p.accent_soft = soft_tint(&p, accent);
        p.selection = mix(accent, p.surface, if p.dark { 0.68 } else { 0.76 });
        p.accent_text = ensure_contrast(c, &[p.surface, p.card, p.accent_soft], 4.5);
    }
    p
}

/// The selected-row tint for an accent: a light wash of it over the surface,
/// moved toward the surface only as far as muted text on it needs to stay
/// readable (4.5:1).
fn soft_tint(p: &Palette, accent: Color32) -> Color32 {
    let mut t = if p.dark { 0.82 } else { 0.88 };
    let mut soft = mix(accent, p.surface, t);
    while contrast(p.text_muted, soft) < 4.5 && t < 1.0 {
        t = (t + 0.01_f32).min(1.0);
        soft = mix(accent, p.surface, t);
    }
    soft
}

/// WCAG contrast ratio between two colours (1.0 to 21.0).
pub fn contrast(a: Color32, b: Color32) -> f32 {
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

/// Linear mix: `t` = 0 gives `a`, 1 gives `b`.
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// Move `c` towards black (on light backgrounds) or white (on dark ones)
/// until it reaches `min` contrast against every background.
fn ensure_contrast(c: Color32, bgs: &[Color32], min: f32) -> Color32 {
    let ok = |c: Color32| bgs.iter().all(|&bg| contrast(c, bg) >= min);
    if ok(c) {
        return c;
    }
    let light_bg = bgs
        .iter()
        .map(|b| b.r() as u32 + b.g() as u32 + b.b() as u32)
        .sum::<u32>()
        > 382 * bgs.len() as u32;
    let target = if light_bg {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    (1..=20)
        .map(|i| mix(c, target, i as f32 * 0.05))
        .find(|&m| ok(m))
        .unwrap_or(target)
}

/// White or black text, whichever reads better on `bg`.
fn best_text_on(bg: Color32) -> Color32 {
    if contrast(Color32::WHITE, bg) >= contrast(Color32::BLACK, bg) {
        Color32::WHITE
    } else {
        Color32::BLACK
    }
}

/// Parse "#RRGGBB" (as stored in history.json).
pub fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

pub fn format_hex(c: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

pub fn is_dark() -> bool {
    DARK_MODE.load(Ordering::Relaxed)
}

// ----------------------------------------------------------------- radii

/// Large enough to round any control here fully (a capsule, or a circle for
/// a square control). egui clamps it to half the shorter side.
pub const PILL: u8 = 255;

/// Corner style, picked in Settings → Appearance. The popup window draws
/// its own shape (it is transparent), so the window corner follows too.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum CornerStyle {
    /// Apple's current look (macOS 26 / iOS 26): capsule buttons and fields,
    /// circular icon buttons, generously rounded window and cards.
    #[default]
    Rounded,
    /// Windows 11: 8 px everywhere, the same as its own window corner.
    Standard,
    /// Sharp and minimal: square window, barely rounded controls.
    Square,
}

impl CornerStyle {
    pub const ALL: [CornerStyle; 3] = [Self::Rounded, Self::Standard, Self::Square];

    fn shape(self) -> Shape {
        match self {
            Self::Rounded => Shape {
                window: 20,
                panel: 14,
                control: PILL,
            },
            Self::Standard => Shape {
                window: 8,
                panel: 8,
                control: 8,
            },
            Self::Square => Shape {
                window: 0,
                panel: 2,
                control: 2,
            },
        }
    }

    fn as_u8(self) -> u8 {
        self as u8
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Standard,
            2 => Self::Square,
            _ => Self::Rounded,
        }
    }
}

/// Corner radii of one style.
#[derive(Clone, Copy)]
struct Shape {
    /// The popup window and dialogs in it.
    window: u8,
    /// Cards, banners, inputs, sidebar items, the hover preview.
    panel: u8,
    /// Buttons, icon buttons, the search box, tabs, badges, swatches.
    control: u8,
}

static CORNERS: AtomicU8 = AtomicU8::new(0);

/// Glass window style: how opaque the window's tint is, in percent.
/// 0 = solid (Settings → Appearance → Window).
static GLASS: AtomicU8 = AtomicU8::new(0);
/// Below this tint opacity no text colour reaches 4.5:1 in dark mode over a
/// white window, when what is behind shows as it is.
const SEE_THROUGH_MIN: u8 = 70;
/// Limits of the tint opacity. On Windows what is behind is a picture that
/// [`frost`] keeps away from the text's brightness, so far less tint will do.
pub const GLASS_MIN: u8 = if cfg!(target_os = "windows") {
    10
} else {
    SEE_THROUGH_MIN
};
pub const GLASS_MAX: u8 = 95;

/// Solid window (None) or glass with this tint opacity in percent.
pub fn set_glass(opacity: Option<u8>) {
    let v = opacity.map_or(0, |o| o.clamp(GLASS_MIN, GLASS_MAX));
    GLASS.store(v, Ordering::Relaxed);
    recompute();
}

/// The user's text colour for the glass style (0 = the mode's own).
static GLASS_TEXT: AtomicU32 = AtomicU32::new(0);

/// Set the glass style's text colour; None = the mode's own. Used only
/// while the glass style is on. Call [`apply_visuals`] afterwards.
pub fn set_glass_text(rgb: Option<[u8; 3]>) {
    let v = rgb.map_or(0, |[r, g, b]| {
        0xFF00_0000 | u32::from_be_bytes([0, r, g, b])
    });
    GLASS_TEXT.store(v, Ordering::Relaxed);
    recompute();
}

/// Make the palette readable on glass whatever is behind the window: over a
/// white window in dark mode, over a black one in light mode. `picked` is
/// the user's text colour; secondary text is the same colour a little toward
/// the window's tint. Colours move only as far as they need to, and stay
/// readable on the solid surfaces (menus, cards) too.
fn apply_glass(p: &mut Palette, opacity: u8, picked: Option<Color32>, frosted: bool) {
    if let Some(rgb) = picked {
        p.text = rgb;
        p.text_muted = mix(rgb, p.surface, 0.35);
    }
    // The window's own end of the range, and the other one.
    let (own_end, extreme) = if p.dark {
        (Color32::BLACK, Color32::WHITE)
    } else {
        (Color32::WHITE, Color32::BLACK)
    };
    let behind = if frosted {
        mix(own_end, extreme, frost_depth(opacity, p.dark) / 255.0)
    } else {
        extreme
    };
    let mut pane = mix(behind, p.surface, f32::from(opacity) / 100.0);
    if p.dark && frosted {
        pane = mix(pane, Color32::WHITE, sheen_strength(true));
    }
    // Fields and tabs add a wash of the text colour, at most white or black.
    let field = mix(pane, extreme, wash_strength(p.dark));
    // The selection is tinted glass: the accent, deepened in dark mode and
    // paled in light mode so text reads on it, and strong enough to stay
    // clean over other colours; weaker only where text needs it.
    let (tone, mut strength) = if p.dark {
        (mix(p.accent, Color32::BLACK, 0.35), 0.65_f32)
    } else {
        (mix(p.accent, Color32::WHITE, 0.68), 0.70)
    };
    p.glass_tint = tone.gamma_multiply(strength);
    while strength > 0.0
        && [pane, field]
            .iter()
            .any(|&bg| contrast(extreme, over(bg, p.glass_tint)) < 4.5)
    {
        strength = (strength - 0.02).max(0.0);
        p.glass_tint = tone.gamma_multiply(strength);
    }
    let tinted = [over(pane, p.glass_tint), over(field, p.glass_tint)];
    let all = [
        p.surface,
        p.card,
        p.accent_soft,
        pane,
        field,
        tinted[0],
        tinted[1],
    ];
    p.text = ensure_contrast(p.text, &all, 4.5);
    p.text_muted = ensure_contrast(p.text_muted, &all, 4.5);
    p.accent_text = ensure_contrast(p.accent_text, &all, 4.5);
    p.err = ensure_contrast(p.err, &all, 4.5);
    p.accent = ensure_contrast(p.accent, &all, 3.0);
}

/// There is a [`frost`]ed picture behind the glass.
static FROSTED: AtomicBool = AtomicBool::new(false);

pub fn is_frosted() -> bool {
    FROSTED.load(Ordering::Relaxed)
}

/// Without the picture the tint is kept strong enough for text on its own.
/// Call [`apply_visuals`] afterwards.
pub fn set_frosted(on: bool) {
    FROSTED.store(on, Ordering::Relaxed);
    recompute();
}

/// The glass tint's opacity in percent while the window is drawn as glass.
pub fn glass() -> Option<u8> {
    match GLASS.load(Ordering::Relaxed) {
        0 => None,
        v if FROSTED.load(Ordering::Relaxed) => Some(v),
        v => Some(v.max(SEE_THROUGH_MIN)),
    }
}

/// The popup window's own fill: the surface colour, or in the glass style
/// the same colour see-through, so the desktop shows softly behind it.
pub fn window_fill(c: &Palette) -> Color32 {
    match glass() {
        None => c.surface,
        Some(o) => with_opacity(c.surface, o),
    }
}

/// The window's outline. In the glass style a dark hairline, so the pane
/// keeps its shape over a white desktop; [`glass_rim`] adds the light.
pub fn window_edge(c: &Palette) -> Color32 {
    match glass() {
        None => c.border_strong,
        Some(_) => Color32::from_black_alpha(if c.dark { 120 } else { 45 }),
    }
}

/// The light on a pane of glass: a thin line just inside the window's
/// outline, bright along the top edge and fading down the sides, as if lit
/// from above.
pub fn glass_rim(painter: &egui::Painter, window: Rect, radius: u8, dark: bool) {
    let rect = window.shrink(1.5);
    let radius = f32::from(radius.saturating_sub(1));
    let mut points = Vec::new();
    egui::epaint::tessellator::path::rounded_rectangle(
        &mut points,
        egui::epaint::RoundedRect::new(rect, radius),
    );
    let (top, bottom) = if dark { (0.34, 0.07) } else { (0.95, 0.30) };
    let stroke = egui::epaint::PathStroke::new_uv(1.0, move |bounds, at| {
        let y = ((at.y - bounds.top()) / bounds.height().max(1.0)).clamp(0.0, 1.0);
        Color32::WHITE.gamma_multiply(egui::lerp(top..=bottom, y))
    });
    painter.add(egui::epaint::PathShape::closed_line(points, stroke));
}

/// Frost a picture of what is behind the window: soft enough that no shape
/// or word is left to read, with livelier colours, and exposed like a photo:
/// a bright scene is toned down and a dark one brought up in dark mode (the
/// other way round in light mode), so the glass always shows and text over
/// it stays readable.
pub fn frost(behind: &image::RgbImage, dark: bool) -> image::RgbImage {
    const SIGMA: f32 = 4.0;
    const SATURATION: f32 = 1.5;
    /// A plain dark desktop must not turn into bright noise.
    const MAX_GAIN: f32 = 2.5;
    let mut img = image::imageops::fast_blur(behind, SIGMA);
    // How far a channel is from the window's own end of the range.
    let depth = |v: f32| if dark { v } else { 255.0 - v }.clamp(0.0, 255.0);
    let mut deepest = 1.0_f32;
    let mut livelier = Vec::with_capacity(img.len() / 3);
    for px in img.pixels() {
        let [r, g, b] = px.0.map(f32::from);
        let grey = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let px = [r, g, b].map(|v| depth(grey + (v - grey) * SATURATION));
        deepest = px.into_iter().fold(deepest, f32::max);
        livelier.push(px);
    }
    let gain = (FROST_DEPTH / deepest).min(MAX_GAIN);
    for (px, depths) in img.pixels_mut().zip(livelier) {
        px.0 = depths.map(|d| depth(d * gain).round() as u8);
    }
    img
}

/// How far from the window's own end of the range (black in dark mode,
/// white in light mode) a [`frost`]ed channel may go.
const FROST_DEPTH: f32 = 112.0;

/// [`FROST_DEPTH`] as drawn under a tint of `opacity` percent. In dark mode
/// a light tint leaves less of the window's own dark, so the picture is
/// dimmed to keep the pane no brighter than white text can stand.
fn frost_depth(opacity: u8, dark: bool) -> f32 {
    const BRIGHTEST_PANE: f32 = 78.0;
    if !dark {
        return FROST_DEPTH;
    }
    let tint = f32::from(opacity) / 100.0;
    let own = f32::from(DARK.surface.r()) * tint;
    ((BRIGHTEST_PANE - own) / (1.0 - tint))
        .min(FROST_DEPTH)
        .floor()
}

/// The light falling on the pane, as an opacity of white at its top edge.
fn sheen_strength(dark: bool) -> f32 {
    if dark { 0.11 } else { 0.30 }
}

/// The glass window's background, back to front: the frosted picture, the
/// tint, and light that fades from the top edge down, so it reads as a pane
/// of glass even over a plain dark desktop. Without a picture only the tint:
/// the light would cost text too much contrast over a white desktop.
/// `radius` is the window's own corner radius (0 with a system frame).
/// `rect` is the part of the `window` the pane covers.
pub fn glass_pane(
    rect: Rect,
    window: Rect,
    radius: u8,
    behind: Option<egui::TextureId>,
    c: &Palette,
) -> egui::Shape {
    let corner = CornerRadius::same(radius);
    let mut layers = Vec::new();
    if let Some(id) = behind {
        let part = |at: egui::Pos2| ((at - window.min) / window.size()).to_pos2();
        let part = Rect::from_min_max(part(rect.min), part(rect.max));
        // The picture is drawn multiplied by this grey.
        let depth = frost_depth(glass().unwrap_or(GLASS_MAX), c.dark);
        let dim = Color32::from_gray((255.0 * depth / FROST_DEPTH).round() as u8);
        layers.push(
            egui::epaint::RectShape::filled(rect, corner, dim)
                .with_texture(id, part)
                .into(),
        );
    }
    layers.push(egui::Shape::rect_filled(rect, corner, window_fill(c)));
    if behind.is_none() {
        return egui::Shape::Vec(layers);
    }
    let lit = rect.shrink(1.0);
    let mut points = Vec::new();
    let radius = f32::from(radius.saturating_sub(1));
    egui::epaint::tessellator::path::rounded_rectangle(
        &mut points,
        egui::epaint::RoundedRect::new(lit, radius),
    );
    let mut sheen = egui::Mesh::default();
    for at in &points {
        let y = (at.y - lit.top()) / lit.height().max(1.0);
        let light = sheen_strength(c.dark) * (1.0 - y);
        sheen.colored_vertex(*at, Color32::WHITE.gamma_multiply(light));
    }
    for i in 2..points.len() as u32 {
        sheen.add_triangle(0, i - 1, i);
    }
    layers.push(egui::Shape::mesh(sheen));
    egui::Shape::Vec(layers)
}

/// What [`glass_pane`] makes of one [`frost`]ed colour, `y` of the way
/// down the window (0 to 1).
pub fn pane_color(frosted: Color32, y: f32) -> Color32 {
    let c = p();
    let opacity = glass().unwrap_or(100);
    if opacity >= 100 {
        return c.surface;
    }
    let dimmed = mix(
        Color32::BLACK,
        frosted,
        frost_depth(opacity, c.dark) / FROST_DEPTH,
    );
    let tinted = mix(dimmed, c.surface, f32::from(opacity) / 100.0);
    mix(tinted, Color32::WHITE, sheen_strength(c.dark) * (1.0 - y))
}

/// The average of some opaque colours (black for none).
pub fn average(colors: impl Iterator<Item = Color32>) -> Color32 {
    let (mut sum, mut n) = ([0_u32; 3], 0);
    for c in colors {
        for (s, v) in sum.iter_mut().zip([c.r(), c.g(), c.b()]) {
            *s += u32::from(v);
        }
        n += 1;
    }
    let [r, g, b] = sum.map(|s| (s / n.max(1)) as u8);
    Color32::from_rgb(r, g, b)
}

/// How strong the wash of text colour on a glass field is.
fn wash_strength(dark: bool) -> f32 {
    if dark { 0.10 } else { 0.07 }
}

/// The fill of a control's track or field (tabs, search). In the glass
/// style a light wash of the text colour, so it reads as part of the pane
/// instead of a solid block on it.
pub fn control_fill(c: &Palette, solid: Color32) -> Color32 {
    match glass() {
        None => solid,
        Some(_) => c.text.gamma_multiply(wash_strength(c.dark)),
    }
}

/// The fill of what is selected (a row, a Settings page). In the glass
/// style a see-through tint of the accent, so the pane still shows.
pub fn selected_fill(c: &Palette, solid: Color32) -> Color32 {
    match glass() {
        None => solid,
        Some(_) => c.glass_tint,
    }
}

/// The see-through `fill` drawn over the opaque `bg`.
fn over(bg: Color32, fill: Color32) -> Color32 {
    let left = 1.0 - f32::from(fill.a()) / 255.0;
    let l = |b: u8, f: u8| (f32::from(b) * left).round() as u8 + f;
    Color32::from_rgb(
        l(bg.r(), fill.r()),
        l(bg.g(), fill.g()),
        l(bg.b(), fill.b()),
    )
}

/// `color` (opaque) at `percent` opacity.
fn with_opacity(color: Color32, percent: u8) -> Color32 {
    let [r, g, b, _] = color.to_array();
    let a = (f32::from(percent.min(100)) * 2.55).round() as u8;
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// Switch the corner style; call [`apply_visuals`] afterwards.
pub fn set_corners(style: CornerStyle) {
    CORNERS.store(style.as_u8(), Ordering::Relaxed);
}

pub fn corners() -> CornerStyle {
    CornerStyle::from_u8(CORNERS.load(Ordering::Relaxed))
}

/// Popup window corner (and dialogs inside it).
pub fn window_radius() -> u8 {
    corners().shape().window
}

/// Cards, banners, inputs, sidebar items.
pub fn panel_radius() -> u8 {
    corners().shape().panel
}

/// Buttons, icon buttons, the search box, tabs, badges, swatches.
pub fn control_radius() -> u8 {
    corners().shape().control
}

/// List rows' rounded fill (selected or hovered).
pub fn row_radius() -> u8 {
    nested(panel_radius(), 2)
}

/// Radius for a shape inset by `inset` px inside one with radius `outer`,
/// so the two curves stay parallel. A capsule stays a capsule.
pub fn nested(outer: u8, inset: u8) -> u8 {
    if outer == PILL {
        PILL
    } else {
        outer.saturating_sub(inset)
    }
}

// ------------------------------------------------------------------ fonts

static HAS_SEMIBOLD: AtomicBool = AtomicBool::new(false);
const SEMIBOLD: &str = "semibold";

/// Inter, bundled, for macOS and Linux (and Windows if Segoe UI is
/// missing): the BreysonLabs site's font after the system ones, so the app
/// looks the same on every system. SIL Open Font License, see
/// `assets/fonts/Inter-LICENSE.txt`.
pub const INTER_REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
pub const INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");

/// The UI font: Segoe UI and Segoe UI Semibold on Windows (read from the
/// Windows font folder), else the bundled Inter Regular and SemiBold.
/// eframe's system-font fallback still covers symbols and other scripts.
pub fn install_fonts(ctx: &egui::Context) {
    let dir = std::env::var_os("WINDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "C:\\Windows".into())
        .join("Fonts");
    let mut defs = FontDefinitions::default();
    let (regular, semibold): (Arc<FontData>, Arc<FontData>) = match (
        std::fs::read(dir.join("segoeui.ttf")),
        std::fs::read(dir.join("seguisb.ttf")),
    ) {
        (Ok(r), Ok(b)) => (
            Arc::new(FontData::from_owned(r)),
            Arc::new(FontData::from_owned(b)),
        ),
        _ => (
            Arc::new(FontData::from_static(INTER_REGULAR)),
            Arc::new(FontData::from_static(INTER_SEMIBOLD)),
        ),
    };
    defs.font_data.insert("ui-regular".into(), regular);
    defs.font_data.insert("ui-semibold".into(), semibold);
    if let Some(list) = defs.families.get_mut(&FontFamily::Proportional) {
        list.insert(0, "ui-regular".into());
    }
    let mut semibold_family = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    semibold_family.insert(0, "ui-semibold".into());
    // Always register the family so `semibold()` never names a missing one.
    defs.families
        .insert(FontFamily::Name(SEMIBOLD.into()), semibold_family);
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

/// Letter spacing for a text size, in the spirit of San Francisco's
/// tracking table: body text and up sit a little tighter, small text keeps
/// its natural spacing so it stays easy to read.
pub fn tracking(size: f32) -> f32 {
    if size >= size::BODY {
        -0.012 * size
    } else {
        0.0
    }
}

/// A text format with the size's [`tracking`].
pub fn text_format(font: FontId, color: Color32) -> egui::TextFormat {
    egui::TextFormat {
        extra_letter_spacing: tracking(font.size),
        ..egui::TextFormat::simple(font, color)
    }
}

/// The type scale: a few fixed sizes, used everywhere, in the spirit of
/// Apple's text styles. Pick by role, not by eye.
pub mod size {
    /// Badges, chips, key caps, tiny labels.
    pub const CAPTION: f32 = 11.5;
    /// Dates, sources, hints and other secondary text.
    pub const SECONDARY: f32 = 12.5;
    /// Compact body: menu items, row buttons, dense lists.
    pub const CALLOUT: f32 = 13.5;
    /// Body text, tabs, buttons.
    pub const BODY: f32 = 14.0;
    /// Section and dialog titles.
    pub const HEADLINE: f32 = 15.0;
    /// Screen titles.
    pub const TITLE: f32 = 20.0;
    /// The About screen's name.
    pub const LARGE: f32 = 22.0;
}

// ----------------------------------------------------------------- visuals

/// Apply the current palette (see [`set_dark`]) to egui. Safe to call again
/// when the Windows light/dark setting changes.
pub fn apply(ctx: &egui::Context) {
    install_fonts(ctx);
    apply_visuals(ctx);
}

/// Re-apply only the colours (no font reload): for live colour changes.
pub fn apply_visuals(ctx: &egui::Context) {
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
    v.weak_text_color = Some(c.text_muted); // placeholders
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
    v.window_corner_radius = CornerRadius::same(window_radius());
    v.menu_corner_radius = CornerRadius::same(panel_radius());
    v.window_stroke = Stroke::new(1.0, c.border);
    v.window_shadow = shadow(&c);
    v.popup_shadow = shadow_ambient(&c);
    let r = CornerRadius::same(panel_radius());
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
    // Glass: fields and buttons are a light wash on the pane, not solid
    // blocks. Menus and popups keep the solid surface to stay readable.
    if glass().is_some() {
        let wash = control_fill(&c, c.surface);
        v.extreme_bg_color = wash;
        v.faint_bg_color = wash;
        v.widgets.inactive.bg_fill = wash;
        v.widgets.inactive.weak_bg_fill = wash;
    }
    ctx.set_visuals_of(theme, v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(14.0, 6.0);
        s.spacing.interact_size.y = 30.0;
        // Overlay scroll bars, like macOS: a thin handle that widens when
        // the pointer is on it. The list also hides it while not scrolling
        // (see `popup_ui`).
        s.spacing.scroll = egui::style::ScrollStyle {
            bar_width: 7.0,
            floating_width: 3.0,
            handle_min_length: 24.0,
            bar_inner_margin: 3.0,
            active_background_opacity: 0.0,
            interact_background_opacity: 0.0,
            active_handle_opacity: 0.45,
            interact_handle_opacity: 0.75,
            ..egui::style::ScrollStyle::floating()
        };
        // The edge fades paint the window colour over the list; on a
        // see-through window that doubles the tint into a dark band.
        if glass().is_some() {
            s.spacing.scroll.fade.strength = 0.0;
        }
        s.text_styles
            .insert(egui::TextStyle::Body, regular(size::BODY));
        s.text_styles
            .insert(egui::TextStyle::Button, regular(size::BODY));
        s.text_styles
            .insert(egui::TextStyle::Small, regular(size::SECONDARY));
        s.text_styles
            .insert(egui::TextStyle::Heading, semibold(size::TITLE));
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

/// The wide, soft layer of a floating card's shadow (menus, previews).
pub fn shadow_ambient(c: &Palette) -> Shadow {
    Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: c.shadow.gamma_multiply(0.7),
    }
}

/// The tight contact layer under [`shadow_ambient`], so a card looks set
/// down on the surface rather than hovering in a haze.
pub fn shadow_key(c: &Palette) -> Shadow {
    Shadow {
        offset: [0, 1],
        blur: 4,
        spread: 0,
        color: c.shadow.gamma_multiply(0.5),
    }
}

/// Fill of a floating card: the window colour in light mode, one step
/// lighter in dark mode, as macOS lifts popovers above the window.
pub fn raised_fill(c: &Palette) -> Color32 {
    if c.dark { c.card_hover } else { c.surface }
}

/// Let what was painted after `first` trail off to nothing over the `width`
/// before `right`, whatever is behind it.
pub fn trail_off(painter: &egui::Painter, first: egui::layers::ShapeIdx, right: f32, width: f32) {
    const STEPS: usize = 8;
    let step = width / STEPS as f32;
    painter.ctx().graphics_mut(|g| {
        let list = g.entry(painter.layer_id());
        for i in first.0 + 1..list.next_idx().0 {
            let mut slices = Vec::new();
            list.mutate_shape(egui::layers::ShapeIdx(i), |s| {
                let clip = s.clip_rect;
                if s.shape.visual_bounding_rect().right() <= right - width {
                    return;
                }
                s.clip_rect.max.x = clip.right().min(right - width);
                for n in 0..STEPS {
                    let left = right - width + step * n as f32;
                    let slice = Rect::everything_right_of(left).with_max_x(left + step);
                    let mut shape = s.shape.clone();
                    let show = 1.0 - (n as f32 + 0.5) / STEPS as f32;
                    if let egui::Shape::Text(text) = &mut shape {
                        text.opacity_factor *= show;
                    } else {
                        egui::epaint::shape_transform::adjust_colors(&mut shape, move |c| {
                            *c = c.gamma_multiply(show);
                        });
                    }
                    slices.push((clip.intersect(slice), shape));
                }
            });
            for (clip, shape) in slices {
                list.add(clip, shape);
            }
        }
    });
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
        .corner_radius(CornerRadius::same(panel_radius()))
        .inner_margin(Margin::same(18))
}

pub fn section_title(ui: &mut Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(semibold(size::BODY))
            .extra_letter_spacing(tracking(size::BODY))
            .color(p().text),
    );
}

pub fn muted(ui: &mut Ui, text: impl Into<String>) {
    ui.label(
        egui::RichText::new(text.into())
            .font(regular(size::SECONDARY))
            .color(p().text_muted),
    );
}

pub fn hairline(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    let c = p();
    ui.painter()
        .rect_filled(rect, 0.0, control_fill(&c, c.border));
}

// ---------------------------------------------------------------- buttons

/// Primary button: ink fill, on-ink semibold label (the website's
/// black "Contact Team" / "Explore Applications" buttons). One per view.
pub fn primary_button(text: &str) -> PressButton {
    let c = p();
    PressButton(
        egui::Button::new(
            egui::RichText::new(text.to_string())
                .font(semibold(size::BODY))
                .color(c.on_ink),
        )
        .fill(c.ink)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(control_radius()))
        .min_size(vec2(0.0, 32.0)),
    )
}

/// Secondary button: surface fill, `border_strong` outline (the
/// website's outlined "Google Play" button).
pub fn secondary_button(text: &str) -> PressButton {
    let c = p();
    PressButton(
        egui::Button::new(egui::RichText::new(text.to_string()).color(c.text))
            .fill(control_fill(&c, c.surface))
            .stroke(Stroke::new(1.0, c.border_strong))
            .corner_radius(CornerRadius::same(control_radius()))
            .min_size(vec2(0.0, 32.0)),
    )
}

/// Destructive button: error-red fill with a white label, for confirms
/// that delete data.
pub fn danger_button(text: &str) -> PressButton {
    // Soft tint instead of solid red: still clearly destructive, less loud.
    let c = p();
    let (fill, fg) = if c.dark {
        (hex(0x3B2224), hex(0xFF8A80))
    } else {
        (hex(0xFCEBEA), hex(0xB42318))
    };
    PressButton(
        egui::Button::new(
            egui::RichText::new(text.to_string())
                .font(semibold(size::BODY))
                .color(fg),
        )
        .fill(fill)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(control_radius()))
        .min_size(vec2(0.0, 32.0)),
    )
}

/// How far a pressed button's frame pulls in on each side, in points:
/// about a 0.95 scale on a 32 pt button.
pub const PRESS_INSET: f32 = 1.0;

/// A button that pulls in a little while it is pressed, so a click feels
/// heard at once. Made by [`primary_button`], [`secondary_button`] and
/// [`danger_button`]; add it with `ui.add` like an `egui::Button`.
#[must_use = "add it with ui.add"]
pub struct PressButton(egui::Button<'static>);

impl PressButton {
    pub fn min_size(self, size: egui::Vec2) -> Self {
        Self(self.0.min_size(size))
    }
}

impl egui::Widget for PressButton {
    fn ui(self, ui: &mut Ui) -> Response {
        // egui draws a widget's frame grown by its state's `expansion`, and
        // a button under a held mouse button is in the active state. Only
        // while the mouse button is down, so a button focused with Tab keeps
        // its size.
        if !ui.input(|i| i.pointer.primary_down()) {
            return ui.add(self.0);
        }
        let before = ui.style().visuals.widgets.active.expansion;
        ui.style_mut().visuals.widgets.active.expansion = -PRESS_INSET;
        let resp = ui.add(self.0);
        ui.style_mut().visuals.widgets.active.expansion = before;
        resp
    }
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
    // The knob slides over, or jumps with reduced motion.
    let t = if reduce_motion() {
        f32::from(u8::from(*on))
    } else {
        ui.ctx().animate_bool_responsive(resp.id, *on)
    };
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
        // Leave room for the switch, so a long hint wraps instead of
        // running under it.
        let text_width = (ui.available_width() - 40.0 - 16.0).max(80.0);
        ui.vertical(|ui| {
            ui.set_max_width(text_width);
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

/// How long the popup's fades, slides and menus take, in seconds.
pub const MOTION_SECS: f32 = 0.15;

static REDUCE_MOTION: AtomicBool = AtomicBool::new(false);

/// Reduced motion (Settings → Appearance, or the system setting): things
/// still fade, but nothing slides, rises or scales.
pub fn set_reduce_motion(on: bool) {
    REDUCE_MOTION.store(on, Ordering::Relaxed);
}

pub fn reduce_motion() -> bool {
    REDUCE_MOTION.load(Ordering::Relaxed)
}

/// Strong ease-out, `cubic-bezier(0.23, 1, 0.32, 1)`: starts fast, so the
/// interface answers at once, and settles gently. For things that appear.
pub fn ease_out(t: f32) -> f32 {
    cubic_bezier(0.23, 1.0, 0.32, 1.0, t)
}

/// Strong ease-in-out, `cubic-bezier(0.77, 0, 0.175, 1)`: for something
/// that moves from one place on screen to another.
pub fn ease_in_out(t: f32) -> f32 {
    cubic_bezier(0.77, 0.0, 0.175, 1.0, t)
}

/// How long navigation takes to settle: a new tab or screen, the tab
/// bar's block, the Settings side menu's pill. One duration, so everything
/// that moves together arrives together.
pub const NAV_SECS: f32 = 0.35;

/// A critically damped spring (no bounce), the way Apple's controls move:
/// fast at first, then settling smoothly, with no overshoot. `t` is the
/// progress through [`NAV_SECS`], 0 to 1; the curve is scaled to end at
/// exactly 1. Its response is 0.3 s, Apple's default for interactive springs.
pub fn spring(t: f32) -> f32 {
    // Angular frequency times NAV_SECS: 2π / response × duration.
    const K: f32 = std::f32::consts::TAU / 0.3 * NAV_SECS;
    let t = t.clamp(0.0, 1.0);
    let raw = |x: f32| 1.0 - (1.0 + K * x) * (-K * x).exp();
    raw(t) / raw(1.0)
}

/// Progress (0 to 1) of navigation that started at `since`, on [`spring`].
/// Keeps repainting until it settles.
pub fn settle_since(ctx: &egui::Context, since: f64) -> f32 {
    let now = ctx.input(|i| i.time);
    let t = ((now - since) as f32 / NAV_SECS).clamp(0.0, 1.0);
    if t < 1.0 {
        ctx.request_repaint();
    }
    spring(t)
}

/// Opacity for content that is arriving, at progress `e`. It starts partly
/// visible instead of at nothing, so a tab or screen change never shows an
/// empty frame.
pub fn fade_in(e: f32) -> f32 {
    0.35 + 0.65 * e.clamp(0.0, 1.0)
}

/// CSS `cubic-bezier(x1, y1, x2, y2)` at progress `x` (0 to 1).
fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x == 0.0 || x == 1.0 {
        return x;
    }
    // Each coordinate is a cubic in the curve parameter u, with ends at 0
    // and 1: 3(1-u)²u·p1 + 3(1-u)u²·p2 + u³.
    let curve = |u: f32, a: f32, b: f32| {
        let v = 1.0 - u;
        3.0 * v * v * u * a + 3.0 * v * u * u * b + u * u * u
    };
    let slope = |u: f32, a: f32, b: f32| {
        let v = 1.0 - u;
        3.0 * v * v * a + 6.0 * v * u * (b - a) + 3.0 * u * u * (1.0 - b)
    };
    // Newton's method from u = x, then bisection if it stalls.
    let mut u = x;
    for _ in 0..8 {
        let err = curve(u, x1, x2) - x;
        if err.abs() < 1e-5 {
            return curve(u, y1, y2);
        }
        let d = slope(u, x1, x2);
        if d.abs() < 1e-6 {
            break;
        }
        u = (u - err / d).clamp(0.0, 1.0);
    }
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    for _ in 0..30 {
        u = (lo + hi) / 2.0;
        if curve(u, x1, x2) < x {
            lo = u;
        } else {
            hi = u;
        }
    }
    curve(u, y1, y2)
}

/// Motion progress from 0 to 1 over `secs` since `since` (egui input
/// time), with the strong [`ease_out`]. Keeps repainting until it
/// reaches 1. A `since` of minus infinity is already done: that is how a
/// change made from the keyboard skips its motion.
pub fn ease_since(ctx: &egui::Context, since: f64, secs: f32) -> f32 {
    let now = ctx.input(|i| i.time);
    let t = ((now - since) as f32 / secs).clamp(0.0, 1.0);
    if t < 1.0 {
        ctx.request_repaint();
    }
    ease_out(t)
}

/// How far something should still be moved for motion at progress `e`
/// (0 to 1): `distance` at the start, none at the end, and none at all
/// with reduced motion.
pub fn travel(distance: f32, e: f32) -> f32 {
    if reduce_motion() {
        0.0
    } else {
        distance * (1.0 - e)
    }
}

/// The scale a menu or popover grows from as it appears: from 0.97 to 1,
/// never from nothing, and always 1 with reduced motion.
pub fn appear_scale(e: f32) -> f32 {
    if reduce_motion() {
        1.0
    } else {
        egui::lerp(0.97..=1.0, e)
    }
}

/// Grow a menu or popover's layer (an `egui::Area`, already drawn this
/// frame in `rect`) by [`appear_scale`] at progress `e`, from the corner
/// nearest `trigger`: the button or point that opened it. Only the drawing
/// is scaled; clicks land where things end up, at most a few points away
/// for the 150 ms this lasts.
pub fn grow_layer(
    ctx: &egui::Context,
    layer: egui::LayerId,
    rect: Rect,
    trigger: egui::Pos2,
    e: f32,
) {
    let s = appear_scale(e);
    if s >= 1.0 {
        return;
    }
    let o = rect.clamp(trigger).to_vec2();
    let transform = egui::emath::TSTransform::from_translation(o)
        * egui::emath::TSTransform::from_scaling(s)
        * egui::emath::TSTransform::from_translation(-o);
    ctx.transform_layer_shapes_after_rounding(layer, transform);
}

/// Equal-width segmented control: the selected segment is an ink block
/// with on-ink text that slides to a newly picked segment, the rest sit on
/// the card grey. Returns the newly clicked index, if any.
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
    painter.rect_filled(
        rect,
        CornerRadius::same(control_radius()),
        control_fill(&c, c.card),
    );
    let seg_rect = |x: f32| {
        Rect::from_min_size(
            pos2(inner.left() + seg_w * x, inner.top()),
            vec2(seg_w, inner.height()),
        )
    };
    // The ink block's position in segments, sliding to `selected`.
    let at = slide_position(ui.ctx(), base.with("ink"), selected);
    let radius = CornerRadius::same(nested(control_radius(), 3));
    let mut hover_fill = None;
    let mut segments = Vec::with_capacity(labels.len());
    for (i, label) in labels.iter().enumerate() {
        let r = seg_rect(i as f32);
        let resp = ui
            .interact(r, base.with(i), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.hovered() && i != selected {
            hover_fill = Some(r);
        }
        segments.push((r, *label, resp));
    }
    if let Some(r) = hover_fill {
        // Lighter on glass, where the track is already a wash.
        let on_track = glass().map_or(1.0, |_| 0.4);
        let fill = control_fill(&c, c.card_hover).gamma_multiply(on_track);
        painter.rect_filled(r, radius, fill);
    }
    // Every label is drawn twice: plain on the track, then in on-ink colour
    // clipped to the block. A label changes colour exactly where the block
    // covers it, so none disappears while the block slides.
    let ink = seg_rect(at);
    for (r, label, _) in &segments {
        painter.text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            *label,
            regular(size::BODY),
            c.text,
        );
    }
    painter.rect_filled(ink, radius, c.ink);
    let on_ink = painter.with_clip_rect(ink.intersect(painter.clip_rect()));
    for (r, label, _) in &segments {
        on_ink.text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            *label,
            semibold(size::BODY),
            c.on_ink,
        );
    }
    for (i, (r, _, resp)) in segments.into_iter().enumerate() {
        if resp.has_focus() {
            focus_ring(ui, r, nested(control_radius(), 3));
        }
        if resp.clicked() && i != selected {
            clicked = Some(i);
        }
    }
    clicked
}

/// Where a sliding selection (the tab bar's block, the Settings side
/// menu's pill) is, in items: it moves to `selected` on [`spring`] over
/// [`NAV_SECS`], from wherever it was, so a second click mid-slide turns it
/// smoothly. With reduced motion it jumps.
pub fn slide_position(ctx: &egui::Context, id: egui::Id, selected: usize) -> f32 {
    let slide = !reduce_motion();
    let now = ctx.input(|i| i.time);
    let target = selected as f32;
    // (where it started, where it is going, when it started)
    let (from, to, start) = ctx.data(|d| d.get_temp::<(f32, f32, f64)>(id)).unwrap_or((
        target,
        target,
        f64::NEG_INFINITY,
    ));
    let current = |now: f64| {
        let t = ((now - start) as f32 / NAV_SECS).clamp(0.0, 1.0);
        from + (to - from) * spring(t)
    };
    let state = if to == target {
        (from, to, start)
    } else if slide && selected != usize::MAX && to.is_finite() && to < 64.0 {
        (current(now), target, now)
    } else {
        (target, target, f64::NEG_INFINITY)
    };
    ctx.data_mut(|d| d.insert_temp(id, state));
    let (from, to, start) = state;
    let t = ((now - start) as f32 / NAV_SECS).clamp(0.0, 1.0);
    if t < 1.0 {
        ctx.request_repaint();
    }
    from + (to - from) * spring(t)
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
    spinner_impl(ui, id_salt, value, range, step, suffix, 0)
}

/// A [`spinner`] that shows at least `digits` digits, zero-padded, for
/// clock values such as "09" and "05".
pub fn clock_spinner(
    ui: &mut Ui,
    id_salt: &str,
    value: &mut u64,
    range: std::ops::RangeInclusive<u64>,
    step: u64,
    digits: usize,
) -> bool {
    spinner_impl(ui, id_salt, value, range, step, "", digits)
}

fn spinner_impl(
    ui: &mut Ui,
    id_salt: &str,
    value: &mut u64,
    range: std::ops::RangeInclusive<u64>,
    step: u64,
    suffix: &str,
    digits: usize,
) -> bool {
    let c = p();
    let mut changed = false;
    let frame = egui::Frame::new()
        .fill(control_fill(&c, c.surface))
        .stroke(Stroke::new(1.0, c.border_active))
        .corner_radius(CornerRadius::same(panel_radius()))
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
            let mut dv = egui::DragValue::new(value)
                .range(range.clone())
                .speed(1.0)
                .suffix(suffix);
            if digits > 0 {
                dv = dv
                    .custom_formatter(move |n, _| format!("{:0digits$}", n.max(0.0) as u64))
                    .custom_parser(|s| s.trim().parse::<f64>().ok());
            }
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
        .corner_radius(CornerRadius::same(panel_radius()))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                icon_warning(ui, r);
                ui.label(
                    egui::RichText::new(text)
                        .font(regular(size::SECONDARY))
                        .color(c.warn_fg),
                );
            });
        });
}

/// Let the system move the window with the pointer. It may keep the button's
/// release to itself (macOS, Linux), so egui's own drag ends here; else the
/// next one would not start.
pub fn drag_window(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
    ctx.stop_dragging();
}

/// Small square icon button (info, plus, settings) with window-matched corners.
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
    let corner = CornerRadius::same(control_radius());
    let painter = ui.painter();
    // Pulls in a little while held, like the text buttons.
    let pressed = resp.is_pointer_button_down_on();
    let (shape, icon) = if pressed {
        (rect.shrink(PRESS_INSET), 15.0)
    } else {
        (rect, 16.0)
    };
    if selected {
        painter.rect_filled(shape, corner, c.ink);
    } else if pressed {
        painter.rect_filled(shape, corner, control_fill(&c, c.border));
    } else if resp.hovered() {
        painter.rect_filled(shape, corner, control_fill(&c, c.card_hover));
    }
    if resp.has_focus() {
        focus_ring(ui, rect, control_radius());
    }
    paint(
        ui,
        Rect::from_center_size(rect.center(), vec2(icon, icon)),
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
    let s = Stroke::new(ICON_STROKE, color);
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

/// One line weight for every icon, thin like Apple's SF Symbols at this
/// size, so the set reads as one family.
pub const ICON_STROKE: f32 = 1.25;

pub fn icon_search(ui: &Ui, r: Rect, color: Color32) {
    let s = Stroke::new(ICON_STROKE, color);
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
    let s = Stroke::new(ICON_STROKE, color);
    ui.painter().circle_stroke(c, rad, s);
    ui.painter()
        .circle_filled(c - vec2(0.0, rad * 0.45), 1.2, color);
    ui.painter()
        .line_segment([c - vec2(0.0, rad * 0.1), c + vec2(0.0, rad * 0.5)], s);
}

pub fn icon_plus(ui: &Ui, r: Rect, color: Color32) {
    let c = r.center();
    let h = r.width().min(r.height()) / 2.0;
    let s = Stroke::new(ICON_STROKE, color);
    ui.painter()
        .line_segment([c - vec2(h, 0.0), c + vec2(h, 0.0)], s);
    ui.painter()
        .line_segment([c - vec2(0.0, h), c + vec2(0.0, h)], s);
}

pub fn icon_gear(ui: &Ui, r: Rect, color: Color32) {
    let c = r.center();
    let rad = r.width().min(r.height()) / 2.0;
    let s = Stroke::new(ICON_STROKE, color);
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
    let s = Stroke::new(ICON_STROKE, color);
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

/// The swatch of a note color: mid tones that read on light and dark
/// surfaces (a little brighter in dark mode).
pub fn note_color(color: crate::notes::NoteColor) -> Color32 {
    use crate::notes::NoteColor as N;
    let dark = p().dark;
    let (light, on_dark) = match color {
        N::Red => ((0xe5, 0x48, 0x4d), (0xff, 0x63, 0x69)),
        N::Orange => ((0xf7, 0x6b, 0x15), (0xff, 0x80, 0x1f)),
        N::Yellow => ((0xd6, 0x9a, 0x00), (0xff, 0xc5, 0x3d)),
        N::Green => ((0x30, 0xa4, 0x6c), (0x3d, 0xd6, 0x8c)),
        N::Blue => ((0x00, 0x86, 0xf0), (0x3b, 0x9e, 0xff)),
        N::Purple => ((0x8e, 0x4e, 0xc6), (0xb6, 0x8a, 0xf0)),
    };
    let (r, g, b) = if dark { on_dark } else { light };
    Color32::from_rgb(r, g, b)
}

/// Tag for a note's color and labels: a label shape with a hole.
pub fn icon_tag(ui: &Ui, r: Rect, color: Color32) {
    let s = Stroke::new(ICON_STROKE, color);
    let k = r.width().min(r.height()) / 16.0;
    let c = r.center();
    let at = |x: f32, y: f32| c + vec2(x, y) * k;
    let shape = [
        at(-7.0, -7.0),
        at(0.5, -7.0),
        at(7.5, 0.0),
        at(0.0, 7.5),
        at(-7.0, 0.5),
    ];
    for i in 0..shape.len() {
        ui.painter()
            .line_segment([shape[i], shape[(i + 1) % shape.len()]], s);
    }
    ui.painter().circle_stroke(at(-3.2, -3.2), 1.4 * k, s);
}

/// Archive box: a lid over a box with a handle slot.
pub fn icon_archive(ui: &Ui, r: Rect, color: Color32) {
    let s = Stroke::new(ICON_STROKE, color);
    let k = r.width().min(r.height()) / 16.0;
    let c = r.center();
    let at = |x: f32, y: f32| c + vec2(x, y) * k;
    let p = ui.painter();
    let lid = [at(-7.5, -6.5), at(7.5, -6.5), at(7.5, -2.5), at(-7.5, -2.5)];
    for i in 0..lid.len() {
        p.line_segment([lid[i], lid[(i + 1) % lid.len()]], s);
    }
    p.line_segment([at(-6.0, -2.5), at(-6.0, 7.0)], s);
    p.line_segment([at(-6.0, 7.0), at(6.0, 7.0)], s);
    p.line_segment([at(6.0, 7.0), at(6.0, -2.5)], s);
    p.line_segment([at(-2.0, 1.5), at(2.0, 1.5)], s);
}

/// Bell for reminders: a dome on a rim, with the clapper below.
pub fn icon_bell(ui: &Ui, r: Rect, color: Color32) {
    let s = Stroke::new(ICON_STROKE, color);
    let k = r.width().min(r.height()) / 16.0;
    let c = r.center();
    let at = |x: f32, y: f32| c + vec2(x, y) * k;
    let dome = [
        at(-6.0, 4.0),
        at(-4.5, 2.0),
        at(-4.5, -2.5),
        at(-3.0, -5.5),
        at(0.0, -6.5),
        at(3.0, -5.5),
        at(4.5, -2.5),
        at(4.5, 2.0),
        at(6.0, 4.0),
    ];
    let p = ui.painter();
    p.add(egui::Shape::line(dome.to_vec(), s));
    p.line_segment([at(-6.0, 4.0), at(6.0, 4.0)], s);
    p.circle_filled(at(0.0, 6.0), 1.4 * k, color);
}

/// Notepad: a page with a folded top-right corner and three text lines.
pub fn icon_note(ui: &Ui, r: Rect, color: Color32) {
    let s = Stroke::new(ICON_STROKE, color);
    let k = r.width().min(r.height()) / 16.0;
    let c = r.center();
    let at = |x: f32, y: f32| c + vec2(x, y) * k;
    let page = [
        at(-6.0, -8.0),
        at(2.5, -8.0),
        at(6.0, -4.5),
        at(6.0, 8.0),
        at(-6.0, 8.0),
    ];
    for i in 0..page.len() {
        ui.painter()
            .line_segment([page[i], page[(i + 1) % page.len()]], s);
    }
    // Folded corner.
    ui.painter().line_segment([at(2.5, -8.0), at(2.5, -4.5)], s);
    ui.painter().line_segment([at(2.5, -4.5), at(6.0, -4.5)], s);
    // Text lines.
    for (y, end) in [(-1.5, 3.0), (1.75, 3.0), (5.0, 0.5)] {
        ui.painter().line_segment([at(-3.0, y), at(end, y)], s);
    }
}

pub fn icon_image(ui: &Ui, r: Rect, color: Color32) {
    let s = Stroke::new(ICON_STROKE, color);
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

/// Eye icon for the image preview action.
pub fn icon_eye(ui: &Ui, r: Rect, color: Color32) {
    let s = Stroke::new(ICON_STROKE, color);
    let c = r.center();
    let w = r.width().min(r.height()) / 2.0;
    for lid in [-1.0, 1.0] {
        ui.painter()
            .add(egui::epaint::QuadraticBezierShape::from_points_stroke(
                [
                    c - vec2(w, 0.0),
                    c + vec2(0.0, w * 1.3 * lid),
                    c + vec2(w, 0.0),
                ],
                false,
                Color32::TRANSPARENT,
                s,
            ));
    }
    ui.painter().circle_stroke(c, w * 0.3, s);
}

/// Trash-can icon for the delete action.
pub fn icon_trash(ui: &Ui, r: Rect, color: Color32) {
    let s = Stroke::new(ICON_STROKE, color);
    let c = r.center();
    let w = r.width().min(r.height());
    let hw = w * 0.35;
    let hh = w * 0.4;
    let p = ui.painter();
    // Lid
    p.line_segment(
        [
            pos2(c.x - hw, c.y - hh + 1.0),
            pos2(c.x + hw, c.y - hh + 1.0),
        ],
        s,
    );
    // Handle on lid
    p.line_segment(
        [
            pos2(c.x - hw * 0.35, c.y - hh + 1.0),
            pos2(c.x - hw * 0.35, c.y - hh - 1.5),
        ],
        s,
    );
    p.line_segment(
        [
            pos2(c.x - hw * 0.35, c.y - hh - 1.5),
            pos2(c.x + hw * 0.35, c.y - hh - 1.5),
        ],
        s,
    );
    p.line_segment(
        [
            pos2(c.x + hw * 0.35, c.y - hh - 1.5),
            pos2(c.x + hw * 0.35, c.y - hh + 1.0),
        ],
        s,
    );
    // Body (trapezoid)
    let bw_top = hw * 0.9;
    let bw_bot = hw * 0.75;
    p.line_segment(
        [
            pos2(c.x - bw_top, c.y - hh + 1.0),
            pos2(c.x - bw_bot, c.y + hh),
        ],
        s,
    );
    p.line_segment(
        [
            pos2(c.x + bw_top, c.y - hh + 1.0),
            pos2(c.x + bw_bot, c.y + hh),
        ],
        s,
    );
    p.line_segment(
        [pos2(c.x - bw_bot, c.y + hh), pos2(c.x + bw_bot, c.y + hh)],
        s,
    );
    // Vertical line inside
    p.line_segment([pos2(c.x, c.y - hh + 3.5), pos2(c.x, c.y + hh - 1.5)], s);
}

/// Pencil / edit icon.
pub fn icon_edit(ui: &Ui, r: Rect, color: Color32) {
    let s = Stroke::new(ICON_STROKE, color);
    let c = r.center();
    let w = r.width().min(r.height());
    let h = w * 0.4;
    let p = ui.painter();
    // Pencil body (two parallel diagonal lines + tip)
    let top_right = pos2(c.x + h * 0.7, c.y - h * 0.9);
    let bot_left = pos2(c.x - h * 0.9, c.y + h * 0.7);
    let tip = pos2(c.x - h, c.y + h);
    let off = vec2(1.5, 1.5);
    p.line_segment([top_right, bot_left], s);
    p.line_segment([bot_left, tip], s);
    p.line_segment([top_right + off, bot_left + off], s);
    p.line_segment([bot_left + off, tip], s);
    // Top cap
    p.line_segment([top_right, top_right + off], s);
}

/// Copy icon: two overlapping pages (front one full, back one peeking out).
pub fn icon_copy(ui: &Ui, r: Rect, color: Color32) {
    let s = Stroke::new(ICON_STROKE, color);
    let w = r.width().min(r.height());
    let page = vec2(w * 0.55, w * 0.65);
    let corner = CornerRadius::same(2);
    let p = ui.painter();
    let front = Rect::from_min_size(r.center() - page * 0.5 + vec2(w * 0.1, w * 0.1), page);
    p.rect_stroke(front, corner, s, StrokeKind::Middle);
    // Back page: only the top and left edges show behind the front one.
    let back = front.translate(vec2(-w * 0.22, -w * 0.22));
    p.line_segment([back.left_bottom(), back.left_top()], s);
    p.line_segment([back.left_top(), back.right_top()], s);
}

/// A globe: what a link points to.
pub fn icon_link(ui: &Ui, r: Rect, color: Color32) {
    let s = Stroke::new(ICON_STROKE, color);
    let k = r.width().min(r.height()) / 16.0;
    let c = r.center();
    let p = ui.painter();
    p.circle_stroke(c, 7.0 * k, s);
    p.line_segment([c - vec2(7.0 * k, 0.0), c + vec2(7.0 * k, 0.0)], s);
    // The meridian as two arcs.
    for side in [-1.0, 1.0] {
        let pts: Vec<egui::Pos2> = (0..=12)
            .map(|i| {
                let a = std::f32::consts::PI * (i as f32 / 12.0 - 0.5);
                c + vec2(side * 3.2 * k * a.cos(), 7.0 * k * a.sin())
            })
            .collect();
        p.add(egui::Shape::line(pts, s));
    }
}

/// "</>": a piece of code.
pub fn icon_code(ui: &Ui, r: Rect, color: Color32) {
    let s = Stroke::new(ICON_STROKE, color);
    let k = r.width().min(r.height()) / 16.0;
    let c = r.center();
    let at = |x: f32, y: f32| c + vec2(x, y) * k;
    let p = ui.painter();
    p.add(egui::Shape::line(
        vec![at(-3.5, -4.5), at(-7.5, 0.0), at(-3.5, 4.5)],
        s,
    ));
    p.add(egui::Shape::line(
        vec![at(3.5, -4.5), at(7.5, 0.0), at(3.5, 4.5)],
        s,
    ));
    p.line_segment([at(1.5, -6.5), at(-1.5, 6.5)], s);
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
    fn part_of_a_pane_shows_its_part_of_the_picture() {
        let window = Rect::from_min_max(pos2(0.0, 0.0), pos2(200.0, 100.0));
        let part = Rect::from_min_max(pos2(50.0, 50.0), pos2(200.0, 100.0));
        let picture = Some(egui::TextureId::User(1));
        let egui::Shape::Vec(layers) = glass_pane(part, window, 0, picture, &DARK) else {
            panic!("a pane is layers");
        };
        let egui::Shape::Rect(shape) = &layers[0] else {
            panic!("the picture is at the back");
        };
        let uv = shape.brush.as_ref().unwrap().uv;
        assert_eq!(uv, Rect::from_min_max(pos2(0.25, 0.5), pos2(1.0, 1.0)));
    }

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
            ui.label(egui::RichText::new("x").font(semibold(size::BODY)));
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

    /// The design's readability rules for one palette.
    fn assert_readable(c: &Palette, what: &str) {
        for bg in [c.surface, c.card] {
            assert!(contrast(c.text, bg) >= 4.5, "{what}: text");
            assert!(contrast(c.text_muted, bg) >= 4.5, "{what}: text_muted");
            assert!(contrast(c.accent_text, bg) >= 4.5, "{what}: accent_text");
        }
        assert!(
            contrast(c.accent_text, c.accent_soft) >= 4.5,
            "{what}: pinned sub-label"
        );
        assert!(
            contrast(c.text, c.accent_soft) >= 4.5,
            "{what}: selected row text"
        );
        assert!(
            contrast(c.text_muted, c.accent_soft) >= 4.5,
            "{what}: selected row sub-label"
        );
        assert!(contrast(c.on_ink, c.ink) >= 4.5, "{what}: on_ink");
        assert!(contrast(c.accent, c.card) >= 3.0, "{what}: accent");
        assert!(contrast(c.ink, c.surface) >= 3.0, "{what}: ink vs surface");
    }

    /// Any user colour, however light, dark or saturated, must still give a
    /// palette that meets the same rules in both modes.
    #[test]
    fn custom_colors_stay_readable_in_both_modes() {
        let picks = [
            0xFFEB3B, // yellow
            0xFFFFFF, // white
            0x000000, // black
            0x0000FF, // pure blue
            0x0F2D4E, // logo navy
            0x1FAFA0, // logo teal
            0xD0D0D0, // light grey
            0xFF00FF, // magenta
        ];
        for base in [LIGHT, DARK] {
            for &rgb in &picks {
                let col = hex(rgb);
                let d = derive(&base, Some(col), Some(col));
                assert_readable(&d, &format!("{rgb:06X} on dark={}", base.dark));
            }
            // No user colours: the palette is unchanged.
            assert_eq!(derive(&base, None, None), base);
        }
        // A colour that already reads well is kept exactly.
        let blue = hex(0x1D4ED8);
        assert_eq!(derive(&LIGHT, Some(blue), None).ink, blue);
    }

    #[test]
    fn hex_round_trip() {
        assert_eq!(parse_hex("#1D4ED8"), Some([0x1D, 0x4E, 0xD8]));
        assert_eq!(parse_hex("#1d4ed8"), Some([0x1D, 0x4E, 0xD8]));
        assert_eq!(format_hex([0x1D, 0x4E, 0xD8]), "#1D4ED8");
        for bad in ["", "#12345", "1D4ED8", "#GGGGGG", "#1D4ED8FF"] {
            assert_eq!(parse_hex(bad), None, "{bad}");
        }
    }

    #[test]
    fn text_meets_contrast_in_both_modes() {
        for c in [LIGHT, DARK] {
            assert_readable(&c, if c.dark { "dark" } else { "light" });
            for bg in [c.surface, c.card] {
                assert!(contrast(c.text, bg) >= 4.5);
                assert!(contrast(c.text_muted, bg) >= 4.5, "{c:?}");
                assert!(contrast(c.accent_text, bg) >= 4.5, "{c:?}");
            }
            assert!(contrast(c.accent_text, c.accent_soft) >= 4.5);
            // Selected rows sit on accent_soft.
            assert!(contrast(c.text, c.accent_soft) >= 4.5, "{c:?}");
            assert!(contrast(c.text_muted, c.accent_soft) >= 4.5, "{c:?}");
            assert!(contrast(c.on_ink, c.ink) >= 4.5);
            assert!(contrast(c.warn_fg, c.warn_bg) >= 4.5);
            assert!(contrast(c.err, c.surface) >= 4.5);
            // Non-text: the toggle-on track.
            assert!(contrast(c.accent, c.card) >= 3.0);
        }
    }

    #[test]
    fn easing_curves_match_css() {
        for ease in [ease_out, ease_in_out] {
            assert_eq!(ease(0.0), 0.0);
            assert_eq!(ease(1.0), 1.0);
            let mut last = 0.0;
            for i in 1..=100 {
                let y = ease(i as f32 / 100.0);
                assert!(y >= last - 1e-4, "not monotonic at {i}");
                last = y;
            }
        }
        // Reference values of the same CSS curves, worked out separately.
        assert!((ease_out(0.2) - 0.6819).abs() < 0.002, "{}", ease_out(0.2));
        assert!((ease_out(0.5) - 0.9660).abs() < 0.002);
        assert!((ease_in_out(0.1) - 0.0064).abs() < 0.002);
        assert!((ease_in_out(0.5) - 0.5960).abs() < 0.002);
        // Navigation's spring: starts at 0, ends at exactly 1, never
        // overshoots and never moves backwards.
        assert_eq!(spring(0.0), 0.0);
        assert!((spring(1.0) - 1.0).abs() < 1e-6);
        let mut last = 0.0;
        for i in 1..=100 {
            let v = spring(i as f32 / 100.0);
            assert!(v >= last && v <= 1.0 + 1e-6, "{i}: {v}");
            last = v;
        }
        // Mostly there by half way, so it feels quick.
        assert!(spring(0.5) > 0.8, "{}", spring(0.5));
        // New content is never fully invisible.
        assert!(fade_in(0.0) > 0.3 && (fade_in(1.0) - 1.0).abs() < 1e-6);
        // Out of range clamps.
        assert_eq!(ease_out(-1.0), 0.0);
        assert_eq!(ease_out(2.0), 1.0);
    }

    #[test]
    fn glass_fill_is_see_through() {
        let c = p();
        set_glass(None);
        assert_eq!(window_fill(&c), c.surface);
        assert_eq!(control_fill(&c, c.card), c.card);
        set_glass(Some(80));
        assert_eq!(window_fill(&c).a(), 204, "80% of 255");
        assert!(control_fill(&c, c.card).a() < 40);
        set_glass(Some(1));
        assert_eq!(glass(), Some(SEE_THROUGH_MIN), "readable without a picture");
        set_frosted(true);
        assert_eq!(glass(), Some(GLASS_MIN), "clamped to stay readable");
        set_frosted(false);
        set_glass(None);
        assert_eq!(glass(), None);
    }

    #[test]
    fn frost_blurs_shapes_and_keeps_plain_colours() {
        // One-pixel stripes, like text behind the window, turn to even grey.
        let stripes = image::RgbImage::from_fn(60, 60, |x, _| {
            image::Rgb([if x % 2 == 0 { 255 } else { 0 }; 3])
        });
        let px = |img: &image::RgbImage, dark| frost(img, dark).get_pixel(10, 10).0;
        let near = |got: [u8; 3], want: u8| {
            assert!(got.iter().all(|v| v.abs_diff(want) <= 6), "{got:?} {want}");
        };
        let stripes = frost(&stripes, true);
        let (a, b) = (stripes.get_pixel(30, 30).0, stripes.get_pixel(31, 30).0);
        assert!(a[0].abs_diff(b[0]) <= 4, "{a:?} {b:?}");
        let plain = |v| image::RgbImage::from_pixel(20, 20, image::Rgb([v; 3]));
        // White is toned down under light text, black under dark text.
        near(px(&plain(255), true), 112);
        near(px(&plain(0), false), 255 - 112);
        // A dark desktop is brought up, but not without limit.
        near(px(&plain(30), true), 75);
        near(px(&plain(0), true), 0);
    }

    /// Text on glass must be readable with the worst thing behind it, at
    /// every opacity on offer and for any colour the user picks.
    #[test]
    fn glass_text_is_readable_over_any_desktop() {
        let picks = [
            None,
            Some(0xFFFFFF),
            Some(0x000000),
            Some(0xB9F6CA),
            Some(0x808080),
        ];
        let ways = [(true, 10), (false, SEE_THROUGH_MIN)];
        for (base, (frosted, min)) in [LIGHT, DARK].into_iter().flat_map(|b| ways.map(|w| (b, w))) {
            for (opacity, pick) in (min..=GLASS_MAX).flat_map(|o| picks.map(|p| (o, p))) {
                let mut c = base;
                apply_glass(&mut c, opacity, pick.map(hex), frosted);
                let what = format!("dark={} {frosted} {opacity}% {pick:06X?}", c.dark);
                assert_readable(&c, &what);
                for v in [0u8, 255] {
                    let v = match (frosted, c.dark) {
                        (false, _) => v,
                        (true, true) => v.min(frost_depth(opacity, true) as u8),
                        (true, false) => v.max(255 - 112),
                    };
                    let tinted = mix(Color32::from_gray(v), c.surface, f32::from(opacity) / 100.0);
                    let sheen = if frosted { sheen_strength(c.dark) } else { 0.0 };
                    let lit = mix(tinted, Color32::WHITE, sheen);
                    for pane in [tinted, lit] {
                        let washed = mix(pane, c.text, wash_strength(c.dark));
                        let tint = |bg| over(bg, c.glass_tint);
                        for bg in [pane, washed, tint(pane), tint(washed)] {
                            assert!(contrast(c.text, bg) >= 4.5, "{what}: text");
                            assert!(contrast(c.text_muted, bg) >= 4.5, "{what}: muted");
                            assert!(contrast(c.accent_text, bg) >= 4.5, "{what}: accent");
                            assert!(contrast(c.err, bg) >= 4.5, "{what}: err");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn reduced_motion_keeps_fades_but_not_movement() {
        set_reduce_motion(false);
        assert_eq!(travel(6.0, 0.0), 6.0);
        assert_eq!(travel(6.0, 1.0), 0.0);
        assert!((appear_scale(0.0) - 0.97).abs() < 1e-6);
        assert_eq!(appear_scale(1.0), 1.0);
        set_reduce_motion(true);
        assert_eq!(travel(6.0, 0.0), 0.0);
        assert_eq!(appear_scale(0.0), 1.0);
        set_reduce_motion(false);
    }
}
