//! The CopyThat logo (F9.3), embedded at compile time.
//!
//! The PNGs and the .ico in `assets/` are generated from `assets/logo.png`
//! by `tools/icon-gen`. To change the logo, replace `logo.png` and run
//! (from `tools/icon-gen`): `cargo run --release -- ../../assets/logo.png ../../assets`

/// 256×256 logo in its own colours, for the window icon (Alt+Tab).
pub const ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");
/// 256×256 solid black logo, for the light popup and About.
pub const LOGO_BLACK_PNG: &[u8] = include_bytes!("../assets/logo-black.png");
/// 256×256 solid white logo, for the dark popup and About.
pub const LOGO_WHITE_PNG: &[u8] = include_bytes!("../assets/logo-white.png");
/// 32×32 solid white tray icon, for a dark taskbar.
pub const TRAY_LIGHT_PNG: &[u8] = include_bytes!("../assets/tray-light.png");
/// 32×32 solid black tray icon, for a light taskbar.
pub const TRAY_DARK_PNG: &[u8] = include_bytes!("../assets/tray-dark.png");

/// In-app logo (popup header, About): white in dark mode, black in light.
pub fn logo_png(dark: bool) -> &'static [u8] {
    if dark { LOGO_WHITE_PNG } else { LOGO_BLACK_PNG }
}

/// Tray icon bytes for the current taskbar theme (F9.3): light icon on a
/// dark taskbar, dark icon on a light taskbar.
pub fn tray_png(taskbar_is_light: bool) -> &'static [u8] {
    if taskbar_is_light {
        TRAY_DARK_PNG
    } else {
        TRAY_LIGHT_PNG
    }
}

/// Decoded straight-alpha RGBA pixels.
pub struct Rgba {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

pub fn decode(png: &[u8]) -> Result<Rgba, String> {
    let img = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?
        .to_rgba8();
    Ok(Rgba {
        width: img.width(),
        height: img.height(),
        pixels: img.into_raw(),
    })
}

/// Greyed-out copy (used for the tray icon while capture is paused):
/// luminance only, at 60% opacity.
pub fn greyed(src: &Rgba) -> Rgba {
    let mut pixels = src.pixels.clone();
    for px in pixels.as_chunks_mut::<4>().0 {
        let l = (0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32) as u8;
        // Lift dark tones so the grey icon stays visible on dark taskbars.
        let l = 90 + (l as u16 * 140 / 255) as u8;
        px[0] = l;
        px[1] = l;
        px[2] = l;
        px[3] = (px[3] as u16 * 60 / 100) as u8;
    }
    Rgba {
        pixels,
        width: src.width,
        height: src.height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_icons_decode_with_transparency() {
        for (png, size) in [
            (ICON_PNG, 256),
            (LOGO_BLACK_PNG, 256),
            (LOGO_WHITE_PNG, 256),
            (TRAY_LIGHT_PNG, 32),
            (TRAY_DARK_PNG, 32),
        ] {
            let img = decode(png).unwrap();
            assert_eq!((img.width, img.height), (size, size));
            // Top-left corner is background, which must be transparent.
            assert_eq!(img.pixels[3], 0, "corner should be transparent");
            assert!(img.pixels.as_chunks::<4>().0.iter().any(|p| p[3] == 255));
        }
    }

    #[test]
    fn greyed_keeps_shape() {
        let img = decode(tray_png(false)).unwrap();
        let g = greyed(&img);
        assert_eq!(g.pixels.len(), img.pixels.len());
        assert_eq!(g.pixels[3], 0);
        assert!(
            g.pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[0] == p[1] && p[1] == p[2])
        );
    }
}
