//! Renders the CopyThat logo (`assets/logo.png`, transparent background) to
//! the app's PNGs and .ico. No backgrounds or outlines are added: themed
//! variants only recolour the logo, solid white for dark backgrounds and
//! solid black for light ones.
//!
//! Usage (from this folder):
//!   cargo run --release -- ../../assets/logo.png ../../assets

use std::path::{Path, PathBuf};

#[derive(Clone, Copy)]
enum Variant {
    /// The logo's own colours (exe icon, packages, README).
    Plain,
    /// Solid black, for light backgrounds.
    Black,
    /// Solid white, for dark backgrounds.
    White,
}

/// (output file name, size in px, variant)
const OUTPUTS: &[(&str, u32, Variant)] = &[
    ("icon.png", 256, Variant::Plain),
    ("icon-512.png", 512, Variant::Plain),
    // In-app logo, picked at runtime from the light/dark theme.
    ("logo-black.png", 256, Variant::Black),
    ("logo-white.png", 256, Variant::White),
    // Tray: picked at runtime from the taskbar theme.
    ("tray-dark.png", 32, Variant::Black),
    ("tray-light.png", 32, Variant::White),
];

/// Sizes inside the .ico used as the exe's file icon (Explorer, taskbar
/// pins, shortcuts).
const ICO_SIZES: &[u32] = &[16, 20, 24, 32, 40, 48, 64, 96, 128, 256];

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(src), Some(out_dir)) = (args.next(), args.next()) else {
        eprintln!("usage: icon-gen <logo.png> <output dir>");
        std::process::exit(2);
    };
    let source = load_png(&src);
    let out_dir = PathBuf::from(out_dir);
    std::fs::create_dir_all(&out_dir).expect("create output dir");

    for &(name, size, variant) in OUTPUTS {
        let img = render(&source, size, variant);
        let path = out_dir.join(name);
        img.save(&path).expect("write png");
        report(&path, &img);
    }

    // Multi-size .ico, each size resized from the source directly.
    let frames: Vec<image::codecs::ico::IcoFrame<'static>> = ICO_SIZES
        .iter()
        .map(|&s| {
            let img = render(&source, s, Variant::Plain);
            image::codecs::ico::IcoFrame::as_png(
                img.as_raw(),
                s,
                s,
                image::ExtendedColorType::Rgba8,
            )
            .expect("ico frame")
        })
        .collect();
    let ico_path = out_dir.join("copythat.ico");
    let file = std::fs::File::create(&ico_path).expect("create ico");
    image::codecs::ico::IcoEncoder::new(file)
        .encode_images(&frames)
        .expect("write ico");
    println!("{}: sizes {:?}", ico_path.display(), ICO_SIZES);
}

fn render(src: &image::RgbaImage, size: u32, variant: Variant) -> image::RgbaImage {
    let mut img =
        image::imageops::resize(src, size, size, image::imageops::FilterType::Lanczos3);
    for p in img.pixels_mut() {
        // Thin strokes fade when shrunk; firm them up at small sizes.
        if size <= 64 {
            p[3] = (255.0 * (p[3] as f32 / 255.0).powf(0.55)).round() as u8;
        }
        match variant {
            Variant::Plain => {}
            Variant::Black => p.0[..3].copy_from_slice(&[0, 0, 0]),
            Variant::White => p.0[..3].copy_from_slice(&[255, 255, 255]),
        }
    }
    img
}

/// Load a PNG, crop it to its visible pixels and pad it to a square with a
/// small transparent margin, so every output size is filled edge to edge.
fn load_png(path: &str) -> image::RgbaImage {
    let img = image::open(path).expect("read png").to_rgba8();
    let (w, h) = img.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for (x, y, p) in img.enumerate_pixels() {
        if p[3] > 8 {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    assert!(x1 >= x0 && y1 >= y0, "png has no visible pixels");
    let crop = image::imageops::crop_imm(&img, x0, y0, x1 - x0 + 1, y1 - y0 + 1).to_image();
    let side = crop.width().max(crop.height());
    let pad = side / 32;
    let full = side + 2 * pad;
    let mut out = image::RgbaImage::new(full, full);
    image::imageops::overlay(
        &mut out,
        &crop,
        ((full - crop.width()) / 2) as i64,
        ((full - crop.height()) / 2) as i64,
    );
    out
}

fn report(path: &Path, img: &image::RgbaImage) {
    let transparent = img.pixels().filter(|p| p[3] == 0).count();
    let total = (img.width() * img.height()) as usize;
    println!(
        "{}: {}x{}, {:.0}% transparent, corner alpha {}",
        path.display(),
        img.width(),
        img.height(),
        100.0 * transparent as f32 / total as f32,
        img.get_pixel(0, 0)[3],
    );
}
