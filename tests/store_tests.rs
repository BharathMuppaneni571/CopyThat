//! Integration tests for the history store (schema v2) through the public API.

use std::fs;

use copythat::settings::CaptureMode;
use copythat::store::{
    AddOutcome, EntryKind, HISTORY_FILE, LoadOutcome, Source, Store, TEMP_FILE, filter_entries,
};

#[test]
fn missing_file_starts_fresh_with_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let (s, outcome) = Store::load(dir.path());
    assert_eq!(outcome, LoadOutcome::Missing);
    assert!(s.entries.is_empty());
    let st = &s.settings;
    assert_eq!(st.hotkey, "Ctrl+Shift+V");
    assert_eq!(st.capture_hotkey, "Ctrl+Shift+C");
    assert_eq!(st.capture_mode, CaptureMode::Always);
    assert_eq!(st.max_entries, 200);
    assert_eq!(st.max_storage_mb, 500);
    assert_eq!(st.max_image_mb, 10);
    assert!(!st.capture_images);
    assert!(!st.auto_paste);
}

#[test]
fn corrupt_file_is_quarantined_then_store_works() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(HISTORY_FILE), "\u{0}\u{1}garbage").unwrap();
    let (mut s, outcome) = Store::load(dir.path());
    let LoadOutcome::Corrupt {
        quarantined_as: Some(name),
        ..
    } = outcome
    else {
        panic!("expected quarantine: {outcome:?}");
    };
    assert_eq!(
        fs::read_to_string(dir.path().join(name)).unwrap(),
        "\u{0}\u{1}garbage"
    );
    assert!(s.entries.is_empty());
    s.add_text("fresh", Source::Clipboard);
    s.save_now().unwrap();
    let (again, outcome) = Store::load(dir.path());
    assert_eq!(outcome, LoadOutcome::Loaded);
    assert_eq!(again.entries.len(), 1);
}

#[test]
fn unknown_schema_version_is_quarantined() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(HISTORY_FILE),
        r#"{"version": 99, "entries": [], "settings": {}}"#,
    )
    .unwrap();
    let (_s, outcome) = Store::load(dir.path());
    assert!(matches!(
        outcome,
        LoadOutcome::Corrupt {
            quarantined_as: Some(_),
            ..
        }
    ));
}

#[test]
fn file_matches_documented_v2_schema() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Store::new(dir.path().join(HISTORY_FILE));
    s.add_text("hello", Source::Manual);
    s.save_now().unwrap();
    let v: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(dir.path().join(HISTORY_FILE)).unwrap()).unwrap();
    assert_eq!(v["version"], 2);
    let e = &v["entries"][0];
    assert_eq!(e["kind"], "text");
    assert_eq!(e["text"], "hello");
    assert_eq!(e["pinned"], false);
    assert_eq!(e["manual"], true);
    assert_eq!(e["source"], "manual");
    assert!(uuid::Uuid::parse_str(e["id"].as_str().unwrap()).is_ok());
    for field in ["created_at", "updated_at"] {
        assert!(chrono::DateTime::parse_from_rfc3339(e[field].as_str().unwrap()).is_ok());
    }
    assert!(
        e.get("image_file").is_none(),
        "text entries carry no image fields"
    );
    let st = &v["settings"];
    assert_eq!(st["hotkey"], "Ctrl+Shift+V");
    assert_eq!(st["capture_hotkey"], "Ctrl+Shift+C");
    assert_eq!(st["capture_mode"], "always");
    assert_eq!(st["max_entries"], 200);
    assert_eq!(st["max_storage_mb"], 500);
    assert_eq!(st["capture_images"], false);
    assert_eq!(st["max_image_mb"], 10);
    assert_eq!(st["auto_paste"], false);
}

#[test]
fn all_settings_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Store::new(dir.path().join(HISTORY_FILE));
    s.settings.hotkey = "Ctrl+Alt+V".into();
    s.settings.capture_hotkey = "Ctrl+Alt+C".into();
    s.settings.auto_paste = true;
    s.settings.set_capture_mode(CaptureMode::HotkeyOnly);
    s.settings.toggle_pause();
    s.settings.capture_images = true;
    s.set_max_entries(0);
    s.set_max_storage_mb(42);
    s.set_max_image_mb(3);
    s.save_now().unwrap();
    let (loaded, _) = Store::load(dir.path());
    assert_eq!(loaded.settings, s.settings);
    assert_eq!(loaded.settings.capture_mode, CaptureMode::Paused);
    assert_eq!(loaded.settings.resume_capture_mode, CaptureMode::HotkeyOnly);
    assert_eq!(loaded.settings.max_entries, 0);
}

#[test]
fn hand_edited_values_are_sanitized() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(HISTORY_FILE),
        r#"{"version": 2, "entries": [
              {"id": "9dfaeacc-7ea7-4b0e-a16b-166d2db357d4", "kind": "image",
               "image_file": "../../evil.png", "created_at": "2026-11-28T17:46:18Z",
               "updated_at": "2026-11-28T17:46:18Z", "pinned": false}
            ],
            "settings": {"max_entries": 5, "max_image_mb": 0, "resume_capture_mode": "paused"}}"#,
    )
    .unwrap();
    let (s, outcome) = Store::load(dir.path());
    assert_eq!(outcome, LoadOutcome::Loaded);
    assert!(
        s.entries.is_empty(),
        "entry with an unsafe file name is dropped"
    );
    assert_eq!(s.settings.max_entries, 20);
    assert_eq!(s.settings.max_image_mb, 1);
    assert_eq!(s.settings.resume_capture_mode, CaptureMode::Always);
}

#[test]
fn pinned_survives_many_copies_and_reload() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Store::new(dir.path().join(HISTORY_FILE));
    s.add_text("pinned snippet", Source::Clipboard);
    let id = s.entries[0].id;
    s.toggle_pin(id);
    for i in 0..1200 {
        s.add_text(&format!("copy {i}"), Source::Clipboard);
    }
    s.save_now().unwrap();
    assert!(!dir.path().join(TEMP_FILE).exists());
    let (loaded, _) = Store::load(dir.path());
    assert!(loaded.entries.iter().any(|e| e.id == id && e.pinned));
    assert_eq!(loaded.entries.iter().filter(|e| !e.pinned).count(), 200);
}

#[test]
fn readding_moves_to_top_without_duplicate() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Store::new(dir.path().join(HISTORY_FILE));
    for t in ["one", "two", "three"] {
        s.add_text(t, Source::Clipboard);
    }
    assert_eq!(s.add_text("one", Source::Clipboard), AddOutcome::MovedToTop);
    assert_eq!(s.entries.iter().filter(|e| e.text == "one").count(), 1);
    assert_eq!(s.entries[0].text, "one");
    assert_eq!(s.entries[0].kind, EntryKind::Text);
}

#[test]
fn search_filter_case_insensitive() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Store::new(dir.path().join(HISTORY_FILE));
    s.add_text("Straße", Source::Clipboard);
    s.add_text("RUST lang", Source::Clipboard);
    s.add_text("python", Source::Manual);
    assert_eq!(filter_entries(&s.entries, "").len(), 3);
    assert_eq!(filter_entries(&s.entries, "rust")[0].text, "RUST lang");
    assert_eq!(filter_entries(&s.entries, "STRAßE").len(), 1);
    assert_eq!(filter_entries(&s.entries, "PyThOn").len(), 1);
}

#[test]
fn utf8_bom_is_accepted() {
    // Notepad / PowerShell may save hand-edited files with a BOM.
    let dir = tempfile::tempdir().unwrap();
    let mut body = b"\xEF\xBB\xBF".to_vec();
    body.extend_from_slice(
        br#"{"version": 2, "entries": [
              {"id": "9dfaeacc-7ea7-4b0e-a16b-166d2db357d4", "kind": "text",
               "text": "kept", "created_at": "2026-11-28T17:46:18Z",
               "updated_at": "2026-11-28T17:46:18Z", "pinned": true}
            ], "settings": {}}"#,
    );
    fs::write(dir.path().join(HISTORY_FILE), body).unwrap();
    let (s, outcome) = Store::load(dir.path());
    assert_eq!(outcome, LoadOutcome::Loaded);
    assert_eq!(s.entries.len(), 1);
    assert_eq!(s.entries[0].text, "kept");
}
