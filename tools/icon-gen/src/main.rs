//! Renders the CopyThat logo SVG to PNGs with a transparent background.
//!
//! The source artwork paints an opaque background and uses the same colour
//! (#F1F5F9) for the "gaps" (halos around the arrow and magnifier, the clip
//! hole, clock hands, lens glass). All of those are meant to be see-through,
//! so they become transparent here.
//!
//! Method (difference matting): render the SVG twice, once with that colour
//! swapped to black and once to white. Wherever the two renders differ, the
//! background colour shows through; the size of the difference is exactly
//! (1 - alpha). Anti-aliased edges keep correct partial alpha.
//!
//! Usage (from this folder):
//!   cargo run --release -- ../../assets/icon-source.svg ../../assets

use std::path::{Path, PathBuf};

use resvg::{tiny_skia, usvg};

const KEY_COLOR: &str = "#F1F5F9";

/// Outline colour: the artwork's own light tone.
const OUTLINE_RGB: [u8; 3] = [0xF1, 0xF5, 0xF9];
/// Outline width as a fraction of the icon size (1.5 px at 32 px).
const OUTLINE_FRACTION: f32 = 1.5 / 32.0;

#[derive(Clone, Copy)]
enum Variant {
    /// The artwork exactly (navy), for light backgrounds.
    Plain,
    /// Navy artwork with a thin light outline, readable on any background.
    Outlined,
    /// Navy parts recoloured near-white, for dark backgrounds (dark taskbar).
    Light,
}

/// Recolouring for the Light variant. The new colours must differ from
/// KEY_COLOR, which marks transparent areas.
const LIGHT_SWAPS: &[(&str, &str)] = &[("#0F2D4E", "#E8EEF5"), ("#5B7089", "#A8B6C8")];

/// (output file name, size in px, variant)
const OUTPUTS: &[(&str, u32, Variant)] = &[
    ("icon.png", 256, Variant::Plain),
    ("icon-512.png", 512, Variant::Plain),
    ("icon-outlined.png", 256, Variant::Outlined),
    // Tray: picked at runtime from the Windows taskbar theme.
    ("tray-dark.png", 32, Variant::Plain),
    ("tray-light.png", 32, Variant::Light),
];

/// Sizes inside the .ico used as the exe's file icon (Explorer, taskbar
/// pins, shortcuts). Outlined, so it reads on light and dark Explorer.
const ICO_SIZES: &[u32] = &[16, 20, 24, 32, 40, 48, 64, 96, 128, 256];

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(src), Some(out_dir)) = (args.next(), args.next()) else {
        eprintln!("usage: icon-gen <source.svg> <output dir>");
        std::process::exit(2);
    };
    let svg = std::fs::read_to_string(&src).expect("read svg");
    let out_dir = PathBuf::from(out_dir);
    std::fs::create_dir_all(&out_dir).expect("create output dir");

    for &(name, size, variant) in OUTPUTS {
        let img = render_variant(&svg, size, variant);
        let path = out_dir.join(name);
        img.save(&path).expect("write png");
        report(&path, &img);
    }

    // Multi-size .ico, each size rendered directly (no downscaling blur).
    let frames: Vec<image::codecs::ico::IcoFrame<'static>> = ICO_SIZES
        .iter()
        .map(|&s| {
            let img = render_variant(&svg, s, Variant::Outlined);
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

fn render_variant(svg: &str, size: u32, variant: Variant) -> image::RgbaImage {
    match variant {
        Variant::Plain => render_transparent(svg, size),
        Variant::Outlined => add_outline(
            &render_transparent(svg, size),
            size as f32 * OUTLINE_FRACTION,
        ),
        Variant::Light => {
            let mut s = svg.to_string();
            for (from, to) in LIGHT_SWAPS {
                s = s.replace(from, to).replace(&from.to_lowercase(), to);
            }
            render_transparent(&s, size)
        }
    }
}

/// Put a soft-edged light outline of `radius` px behind the artwork: the
/// alpha is dilated by a disk, filled with the outline colour, and the
/// artwork is composited on top. The background stays transparent.
fn add_outline(img: &image::RgbaImage, radius: f32) -> image::RgbaImage {
    let (w, h) = img.dimensions();
    let r = radius.ceil() as i32 + 1;
    let mut out = image::RgbaImage::new(w, h);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            // Outline coverage: max over the disk, with a 1 px soft edge.
            let mut halo = 0f32;
            for dy in -r..=r {
                for dx in -r..=r {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                        continue;
                    }
                    let d = ((dx * dx + dy * dy) as f32).sqrt();
                    let edge = (radius + 0.5 - d).clamp(0.0, 1.0);
                    if edge > 0.0 {
                        let a = img.get_pixel(nx as u32, ny as u32)[3] as f32 / 255.0;
                        halo = halo.max(a * edge);
                    }
                }
            }
            // Artwork over outline (straight alpha "over").
            let src = img.get_pixel(x as u32, y as u32);
            let sa = src[3] as f32 / 255.0;
            let oa = sa + halo * (1.0 - sa);
            if oa <= 0.0 {
                continue;
            }
            let mix =
                |s: u8, o: u8| ((s as f32 * sa + o as f32 * halo * (1.0 - sa)) / oa).round() as u8;
            out.put_pixel(
                x as u32,
                y as u32,
                image::Rgba([
                    mix(src[0], OUTLINE_RGB[0]),
                    mix(src[1], OUTLINE_RGB[1]),
                    mix(src[2], OUTLINE_RGB[2]),
                    (oa * 255.0).round() as u8,
                ]),
            );
        }
    }
    out
}

fn render_transparent(svg: &str, size: u32) -> image::RgbaImage {
    let on_black = render(&replace_key(svg, "#000000"), size);
    let on_white = render(&replace_key(svg, "#FFFFFF"), size);
    let mut out = image::RgbaImage::new(size, size);
    for (i, px) in out.pixels_mut().enumerate() {
        let a = &on_black[i * 4..i * 4 + 4];
        let b = &on_white[i * 4..i * 4 + 4];
        // Per channel: white - black = 255 * (1 - alpha). Average the three.
        let diff: f32 = (0..3).map(|c| b[c] as f32 - a[c] as f32).sum::<f32>() / 3.0;
        let alpha = (1.0 - diff / 255.0).clamp(0.0, 1.0);
        if alpha < 1.0 / 255.0 {
            *px = image::Rgba([0, 0, 0, 0]);
            continue;
        }
        // On black: value = colour * alpha, so colour = value / alpha.
        let un = |v: u8| ((v as f32 / alpha).round()).clamp(0.0, 255.0) as u8;
        *px = image::Rgba([un(a[0]), un(a[1]), un(a[2]), (alpha * 255.0).round() as u8]);
    }
    out
}

fn replace_key(svg: &str, with: &str) -> String {
    svg.replace(KEY_COLOR, with)
        .replace(&KEY_COLOR.to_lowercase(), with)
}

/// Render to RGBA bytes. The key colour covers the whole canvas (it is the
/// background), so the result is opaque and premultiplied == straight.
fn render(svg: &str, size: u32) -> Vec<u8> {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).expect("parse svg");
    let mut pixmap = tiny_skia::Pixmap::new(size, size).expect("pixmap");
    let scale = size as f32 / tree.size().width().max(tree.size().height());
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.data().to_vec()
}

fn report(path: &Path, img: &image::RgbaImage) {
    let transparent = img.pixels().filter(|p| p[3] == 0).count();
    let opaque = img.pixels().filter(|p| p[3] == 255).count();
    let total = (img.width() * img.height()) as usize;
    println!(
        "{}: {}x{}, {:.0}% transparent, {:.0}% opaque, corner alpha {}",
        path.display(),
        img.width(),
        img.height(),
        100.0 * transparent as f32 / total as f32,
        100.0 * opaque as f32 / total as f32,
        img.get_pixel(0, 0)[3],
    );
}
