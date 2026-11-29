//! Cross-module tests: image files (images.rs) together with the store.

use std::fs;

use copythat::images::{self, StoreImageError};
use copythat::store::{AddOutcome, EntryKind, HISTORY_FILE, LoadOutcome, Source, Store};

fn bitmap(w: u32, h: u32, seed: u8) -> Vec<u8> {
    (0..w * h)
        .flat_map(|i| [(i as u8) ^ seed, (i >> 8) as u8, seed, 255])
        .collect()
}

fn new_store(dir: &std::path::Path) -> Store {
    Store::new(dir.join(HISTORY_FILE))
}

#[test]
fn deleting_an_entry_deletes_its_png() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = new_store(dir.path());
    let img = images::store_image(s.images_dir(), &bitmap(64, 48, 1), 64, 48, 10 << 20).unwrap();
    let png = images::image_path(s.images_dir(), &img.file).unwrap();
    let thumb = images::thumb_path(s.images_dir(), &img.file).unwrap();
    assert!(png.exists() && thumb.exists());

    assert_eq!(s.add_image(&img), AddOutcome::Added);
    let id = s.entries[0].id;
    assert!(s.remove(id).is_some());
    assert!(!png.exists(), "PNG must be deleted with its entry");
    assert!(!thumb.exists(), "thumbnail must be deleted too");
}

#[test]
fn evicting_and_clearing_delete_pngs_but_pinned_survive() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = new_store(dir.path());
    s.set_max_entries(20);
    let pinned = images::store_image(s.images_dir(), &bitmap(8, 8, 0), 8, 8, 1 << 20).unwrap();
    s.add_image(&pinned);
    let pid = s.entries[0].id;
    s.toggle_pin(pid);
    let mut files = Vec::new();
    for seed in 1..=25u8 {
        let r = images::store_image(s.images_dir(), &bitmap(8, 8, seed), 8, 8, 1 << 20).unwrap();
        s.add_image(&r);
        files.push(r.file);
    }
    // The 5 oldest unpinned images were evicted with their files.
    for f in &files[..5] {
        assert!(!images::image_path(s.images_dir(), f).unwrap().exists());
    }
    for f in &files[5..] {
        assert!(images::image_path(s.images_dir(), f).unwrap().exists());
    }
    assert_eq!(s.clear_unpinned(), 20);
    for f in &files {
        assert!(!images::image_path(s.images_dir(), f).unwrap().exists());
    }
    assert!(
        images::image_path(s.images_dir(), &pinned.file)
            .unwrap()
            .exists()
    );
    assert!(s.get(pid).is_some());
}

#[test]
fn same_image_twice_is_one_entry_and_one_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = new_store(dir.path());
    let px = bitmap(30, 30, 7);
    let a = images::store_image(s.images_dir(), &px, 30, 30, 1 << 20).unwrap();
    s.add_image(&a);
    s.add_text("between", Source::Clipboard);
    let b = images::store_image(s.images_dir(), &px, 30, 30, 1 << 20).unwrap();
    assert_eq!(a.file, b.file);
    assert_eq!(s.add_image(&b), AddOutcome::MovedToTop);
    assert_eq!(s.entries.len(), 2);
    let pngs = fs::read_dir(s.images_dir())
        .unwrap()
        .filter(|e| e.as_ref().unwrap().path().is_file())
        .count();
    assert_eq!(pngs, 1);
}

#[test]
fn oversize_image_is_skipped_and_nothing_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let s = new_store(dir.path());
    let r = images::store_image(s.images_dir(), &bitmap(300, 300, 3), 300, 300, 1024);
    assert!(matches!(r, Err(StoreImageError::TooLarge { .. })));
    assert!(s.entries.is_empty());
    assert!(!s.images_dir().exists() || fs::read_dir(s.images_dir()).unwrap().count() == 0);
}

#[test]
fn storage_limit_counts_image_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = new_store(dir.path());
    s.set_max_entries(0);
    s.set_max_storage_mb(1);
    // Noisy bitmaps compress badly, so each PNG is a few hundred KB.
    let mut seed = 1u32;
    let mut noisy = |n: usize| -> Vec<u8> {
        (0..n)
            .map(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (seed >> 16) as u8
            })
            .collect()
    };
    for _ in 0..8 {
        let mut px = noisy(256 * 256 * 4);
        px.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
        let r = images::store_image(s.images_dir(), &px, 256, 256, 10 << 20).unwrap();
        assert!(r.bytes > 100_000);
        s.add_image(&r);
    }
    assert!(s.total_bytes() <= 1024 * 1024);
    assert!(s.entries.len() < 8);
    // Every remaining entry still has its file; evicted files are gone.
    let on_disk = fs::read_dir(s.images_dir())
        .unwrap()
        .filter(|e| e.as_ref().unwrap().path().is_file())
        .count();
    assert_eq!(on_disk, s.entries.len());
}

#[test]
fn image_entries_survive_save_and_reload() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = new_store(dir.path());
    let r = images::store_image(s.images_dir(), &bitmap(20, 10, 9), 20, 10, 1 << 20).unwrap();
    s.add_image(&r);
    s.save_now().unwrap();
    let raw: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(dir.path().join(HISTORY_FILE)).unwrap()).unwrap();
    let e = &raw["entries"][0];
    assert_eq!(e["kind"], "image");
    assert_eq!(e["image_file"], r.file.as_str());
    assert_eq!(e["image_size"], serde_json::json!([20, 10]));
    assert!(e.get("text").is_none(), "image entries carry no text");
    let (loaded, outcome) = Store::load(dir.path());
    assert_eq!(outcome, LoadOutcome::Loaded);
    assert_eq!(loaded.entries[0].kind, EntryKind::Image);
    assert_eq!(loaded.entries, s.entries);
}

#[test]
fn orphan_cleanup_waits_while_a_corrupt_history_is_set_aside() {
    use copythat::store::safe_to_clean_orphans;
    let dir = tempfile::tempdir().unwrap();
    // First start: history unreadable -> quarantined, no cleanup.
    fs::write(dir.path().join(HISTORY_FILE), b"{ broken").unwrap();
    let (_, outcome) = Store::load(dir.path());
    assert!(matches!(outcome, LoadOutcome::Corrupt { .. }));
    assert!(!safe_to_clean_orphans(dir.path(), &outcome));
    // Next start: no history file at all -> still no cleanup.
    let (_, outcome) = Store::load(dir.path());
    assert_eq!(outcome, LoadOutcome::Missing);
    assert!(!safe_to_clean_orphans(dir.path(), &outcome));
    // A good history exists but a quarantined file is still there -> wait.
    let mut s = new_store(dir.path());
    s.add_text("x", Source::Clipboard);
    s.save_now().unwrap();
    let (_, outcome) = Store::load(dir.path());
    assert_eq!(outcome, LoadOutcome::Loaded);
    assert!(!safe_to_clean_orphans(dir.path(), &outcome));
    // Once the quarantined file is dealt with, cleanup may run.
    for e in fs::read_dir(dir.path()).unwrap().flatten() {
        if e.file_name()
            .to_string_lossy()
            .starts_with("history.corrupt-")
        {
            fs::remove_file(e.path()).unwrap();
        }
    }
    assert!(safe_to_clean_orphans(dir.path(), &outcome));
}
