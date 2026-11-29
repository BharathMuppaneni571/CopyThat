//! Image storage (F2): PNG encoding, BLAKE3 hashing, size limit, thumbnails,
//! and file cleanup. Files live in `%APPDATA%\CopyThat\images\`:
//!
//! - `<hash>.png`: the full image, exactly the bytes that were hashed
//! - `thumbs\<hash>.png`: a small thumbnail (about 64 px high) for the popup
//!
//! history.json only stores the file name, dimensions and byte size.

use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use image::{ImageEncoder, RgbaImage};

pub const IMAGES_DIR: &str = "images";
pub const THUMBS_DIR: &str = "thumbs";

// ------------------------------------------------------- Phase 0 contract

/// Image metadata as stored in history.json (produced by [`store_image`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRef {
    /// `<blake3 hex>.png`
    pub file: String,
    pub width: u32,
    pub height: u32,
    /// Size of the PNG file in bytes.
    pub bytes: u64,
}

/// Only names we generate are accepted (64 hex chars + ".png"), so a
/// hand-edited history.json cannot point outside the images folder.
pub fn is_valid_file_name(name: &str) -> bool {
    match name.strip_suffix(".png") {
        Some(hash) => hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
        None => false,
    }
}

pub fn image_path(images_dir: &Path, file: &str) -> Option<PathBuf> {
    is_valid_file_name(file).then(|| images_dir.join(file))
}

pub fn thumb_path(images_dir: &Path, file: &str) -> Option<PathBuf> {
    is_valid_file_name(file).then(|| images_dir.join(THUMBS_DIR).join(file))
}

/// Delete the PNG and its thumbnail. Missing files are not an error.
pub fn delete_files(images_dir: &Path, file: &str) {
    for path in [image_path(images_dir, file), thumb_path(images_dir, file)]
        .into_iter()
        .flatten()
    {
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => tracing::warn!("cannot delete {}: {e}", path.display()),
        }
    }
}

// ------------------------------------------------------ Phase 1 (Agent B)

/// Displayed thumbnail height is about 64 px; files are stored at 2x so they
/// stay sharp at 200% display scaling.
pub const THUMB_HEIGHT: u32 = 128;
pub const THUMB_MAX_WIDTH: u32 = 512;
/// Refuse to even encode bitmaps beyond this raw size (about 8K x 8K RGBA),
/// whatever the PNG limit: encoding them would take seconds and lots of RAM.
pub const MAX_RAW_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug)]
pub enum StoreImageError {
    /// Encoded PNG (or the raw bitmap) is bigger than allowed.
    TooLarge {
        bytes: u64,
        limit: u64,
    },
    Invalid(String),
    Io(std::io::Error),
}

impl std::fmt::Display for StoreImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge { bytes, limit } => {
                write!(f, "image is {bytes} bytes, limit is {limit} bytes")
            }
            Self::Invalid(e) => write!(f, "invalid image: {e}"),
            Self::Io(e) => write!(f, "image file error: {e}"),
        }
    }
}

/// Lowercase hex BLAKE3 hash.
pub fn hash_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// Encode straight-alpha RGBA as PNG. Deterministic for the same input, so
/// the same bitmap always gets the same hash.
pub fn encode_png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 || rgba.len() as u64 != width as u64 * height as u64 * 4 {
        return Err(format!(
            "bad bitmap {width}x{height} ({} bytes)",
            rgba.len()
        ));
    }
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(rgba, width, height, image::ExtendedColorType::Rgba8)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// Encode, apply the size limit, hash, and write `<hash>.png` plus its
/// thumbnail. If the file already exists (same image copied again) it is
/// not rewritten. `max_png_bytes` is the per-image limit (F2.6).
pub fn store_image(
    images_dir: &Path,
    rgba: &[u8],
    width: u32,
    height: u32,
    max_png_bytes: u64,
) -> Result<ImageRef, StoreImageError> {
    let raw = width as u64 * height as u64 * 4;
    if raw > MAX_RAW_BYTES {
        return Err(StoreImageError::TooLarge {
            bytes: raw,
            limit: MAX_RAW_BYTES,
        });
    }
    let png = encode_png(rgba, width, height).map_err(StoreImageError::Invalid)?;
    let bytes = png.len() as u64;
    if bytes > max_png_bytes {
        return Err(StoreImageError::TooLarge {
            bytes,
            limit: max_png_bytes,
        });
    }
    let file = format!("{}.png", hash_hex(&png));
    let path = images_dir.join(&file);
    if !path.exists() {
        write_atomic(&path, &png).map_err(StoreImageError::Io)?;
    }
    if let Some(thumb) = thumb_path(images_dir, &file)
        && !thumb.exists()
        && let Some(img) = RgbaImage::from_raw(width, height, rgba.to_vec())
        && let Err(e) = write_png(&thumb, &make_thumbnail(&img))
    {
        // Not fatal: the popup regenerates missing thumbnails.
        tracing::warn!("thumbnail write failed: {e}");
    }
    Ok(ImageRef {
        file,
        width,
        height,
        bytes,
    })
}

/// Scale down to `THUMB_HEIGHT` (never up), capping very wide images.
pub fn make_thumbnail(img: &RgbaImage) -> RgbaImage {
    let (w, h) = img.dimensions();
    let scale = (THUMB_HEIGHT as f32 / h as f32)
        .min(THUMB_MAX_WIDTH as f32 / w as f32)
        .min(1.0);
    let tw = ((w as f32 * scale).round() as u32).max(1);
    let th = ((h as f32 * scale).round() as u32).max(1);
    if (tw, th) == (w, h) {
        img.clone()
    } else {
        image::imageops::resize(img, tw, th, image::imageops::FilterType::Triangle)
    }
}

/// Thumbnail for the popup; regenerated from the full image if missing.
pub fn load_thumbnail(images_dir: &Path, file: &str) -> Option<RgbaImage> {
    let thumb = thumb_path(images_dir, file)?;
    if let Ok(img) = image::open(&thumb) {
        return Some(img.to_rgba8());
    }
    let full = image::open(image_path(images_dir, file)?).ok()?.to_rgba8();
    let t = make_thumbnail(&full);
    let _ = write_png(&thumb, &t);
    Some(t)
}

/// Full image as straight RGBA, for copying back to the clipboard.
pub fn load_rgba(images_dir: &Path, file: &str) -> Result<RgbaImage, String> {
    let path = image_path(images_dir, file).ok_or("invalid image file name")?;
    Ok(image::open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .to_rgba8())
}

/// Delete PNGs (and thumbnails) that no entry refers to, e.g. after a crash
/// between writing the file and saving history.json. Returns the count.
pub fn cleanup_orphans(images_dir: &Path, referenced: &HashSet<String>) -> usize {
    let mut removed = 0;
    for dir in [images_dir.to_path_buf(), images_dir.join(THUMBS_DIR)] {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            // Only touch files we would have created.
            if is_valid_file_name(&name) && !referenced.contains(&name) {
                if fs::remove_file(entry.path()).is_ok() {
                    removed += 1;
                }
            } else if name.ends_with(".png.tmp") {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    removed
}

fn write_png(path: &Path, img: &RgbaImage) -> std::io::Result<()> {
    let png = encode_png(img.as_raw(), img.width(), img.height()).map_err(std::io::Error::other)?;
    write_atomic(path, &png)
}

/// Temp file in the same folder, then rename (same pattern as history.json).
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bitmap(w: u32, h: u32, seed: u8) -> Vec<u8> {
        (0..w * h)
            .flat_map(|i| [(i as u8).wrapping_add(seed), (i >> 8) as u8, seed, 255])
            .collect()
    }

    #[test]
    fn same_bytes_give_same_hash() {
        let a = encode_png(&bitmap(40, 30, 1), 40, 30).unwrap();
        let b = encode_png(&bitmap(40, 30, 1), 40, 30).unwrap();
        let c = encode_png(&bitmap(40, 30, 2), 40, 30).unwrap();
        assert_eq!(hash_hex(&a), hash_hex(&b));
        assert_ne!(hash_hex(&a), hash_hex(&c));
        assert_eq!(hash_hex(&a).len(), 64);
    }

    #[test]
    fn store_image_writes_png_and_thumbnail_once() {
        let dir = tempfile::tempdir().unwrap();
        let px = bitmap(400, 300, 3);
        let r1 = store_image(dir.path(), &px, 400, 300, 10 << 20).unwrap();
        let r2 = store_image(dir.path(), &px, 400, 300, 10 << 20).unwrap();
        assert_eq!(r1, r2);
        assert!(is_valid_file_name(&r1.file));
        let full = image_path(dir.path(), &r1.file).unwrap();
        assert_eq!(fs::metadata(&full).unwrap().len(), r1.bytes);
        let thumb = load_thumbnail(dir.path(), &r1.file).unwrap();
        assert_eq!(thumb.height(), THUMB_HEIGHT);
        assert_eq!(thumb.width(), 171); // 400 * 128 / 300, rounded
        let back = load_rgba(dir.path(), &r1.file).unwrap();
        assert_eq!(back.as_raw(), &px, "PNG round-trip is lossless");
    }

    #[test]
    fn oversize_images_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let px = bitmap(200, 200, 9);
        let err = store_image(dir.path(), &px, 200, 200, 100).unwrap_err();
        assert!(matches!(err, StoreImageError::TooLarge { limit: 100, .. }));
        assert_eq!(
            fs::read_dir(dir.path()).unwrap().count(),
            0,
            "nothing written"
        );
    }

    #[test]
    fn invalid_bitmap_is_rejected() {
        assert!(encode_png(&[0; 7], 2, 2).is_err());
        assert!(encode_png(&[], 0, 0).is_err());
    }

    #[test]
    fn missing_thumbnail_is_regenerated() {
        let dir = tempfile::tempdir().unwrap();
        let r = store_image(dir.path(), &bitmap(50, 20, 4), 50, 20, 1 << 20).unwrap();
        fs::remove_file(thumb_path(dir.path(), &r.file).unwrap()).unwrap();
        let t = load_thumbnail(dir.path(), &r.file).unwrap();
        assert_eq!(t.dimensions(), (50, 20), "small images are not upscaled");
        assert!(thumb_path(dir.path(), &r.file).unwrap().exists());
    }

    #[test]
    fn orphans_are_cleaned_but_other_files_kept() {
        let dir = tempfile::tempdir().unwrap();
        let keep = store_image(dir.path(), &bitmap(8, 8, 5), 8, 8, 1 << 20).unwrap();
        let orphan = store_image(dir.path(), &bitmap(8, 8, 6), 8, 8, 1 << 20).unwrap();
        fs::write(dir.path().join("notes.txt"), "user file").unwrap();
        let referenced: HashSet<String> = [keep.file.clone()].into();
        assert_eq!(cleanup_orphans(dir.path(), &referenced), 2); // png + thumb
        assert!(image_path(dir.path(), &keep.file).unwrap().exists());
        assert!(!image_path(dir.path(), &orphan.file).unwrap().exists());
        assert!(dir.path().join("notes.txt").exists());
    }

    #[test]
    fn file_names_are_validated() {
        assert!(!is_valid_file_name("../x.png"));
        assert!(!is_valid_file_name(&format!("{}.jpg", "a".repeat(64))));
        assert!(is_valid_file_name(&format!("{}.png", "a".repeat(64))));
    }
}
