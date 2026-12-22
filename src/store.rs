//! History model (schema v2), JSON load/save, v1 migration, eviction and
//! search filtering. This is the Phase 0 data contract.
//!
//! `entries` is kept in recency order: index 0 is the most recently copied
//! (or re-copied) entry. Pinned entries live in the same list; the UI shows
//! them first.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::i18n::{t, tf};
use crate::images::{self, ImageRef};
use crate::settings::{
    CaptureMode, Settings, clamp_max_entries, clamp_max_image_mb, clamp_max_storage_mb,
};

pub const SCHEMA_VERSION: u32 = 2;
pub const HISTORY_FILE: &str = "history.json";
pub const TEMP_FILE: &str = "history.json.tmp";
pub const V1_BACKUP_FILE: &str = "history.v1.bak.json";
/// Minimum time between two disk writes.
pub const SAVE_DEBOUNCE: Duration = Duration::from_secs(1);

/// `%APPDATA%\CopyThat` (kept stable so existing users retain their history).
/// Uses the `directories` crate, falling back to the APPDATA variable.
pub fn default_data_dir() -> Option<PathBuf> {
    directories::BaseDirs::new()
        .map(|b| b.config_dir().to_path_buf())
        .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
        .map(|p| p.join("CopyThat"))
}

/// In the default data folder: the path of a custom data folder, if the user
/// moved their data. Kept apart from history.json, which moves with the data.
pub const DATA_LOCATION_FILE: &str = "data_location.txt";

/// The custom data folder recorded in the default folder, if any.
pub fn read_data_location() -> Option<PathBuf> {
    let file = default_data_dir()?.join(DATA_LOCATION_FILE);
    let text = fs::read_to_string(file).ok()?;
    let path = text.trim();
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// Record `custom` as the data folder, or go back to the default with None.
pub fn write_data_location(custom: Option<&Path>) -> io::Result<()> {
    let default = default_data_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no default data folder"))?;
    let file = default.join(DATA_LOCATION_FILE);
    match custom {
        Some(dir) => {
            fs::create_dir_all(&default)?;
            fs::write(file, dir.to_string_lossy().as_bytes())
        }
        None => match fs::remove_file(file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
    }
}

/// Name for a quarantined corrupt file, e.g. `history.corrupt-20261129T101500.123Z.json`.
pub fn corrupt_file_name(now: DateTime<Utc>) -> String {
    format!("history.corrupt-{}.json", now.format("%Y%m%dT%H%M%S%.3fZ"))
}

/// Write `bytes` to `path` atomically: write `tmp_name` in the same folder,
/// flush it, then rename it over `path`. A crash never leaves a half file.
pub(crate) fn write_atomic(path: &Path, tmp_name: &str, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    fs::create_dir_all(&dir)?;
    let tmp = dir.join(tmp_name);
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        // On Windows std::fs::rename replaces an existing destination.
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// May unreferenced image files be deleted at startup? Only when a history
/// file was actually read (not missing, not corrupt) and no set-aside
/// `history.corrupt-*.json` is waiting to be recovered: those files still
/// refer to images, and deleting them would make a recovery useless.
pub fn safe_to_clean_orphans(data_dir: &Path, outcome: &LoadOutcome) -> bool {
    if !matches!(outcome, LoadOutcome::Loaded | LoadOutcome::Migrated) {
        return false;
    }
    let quarantined = fs::read_dir(data_dir)
        .map(|rd| {
            rd.flatten().any(|e| {
                let name = e.file_name();
                let name = name.to_string_lossy();
                name.starts_with("history.corrupt-") && name.ends_with(".json")
            })
        })
        .unwrap_or(true); // unreadable folder: be safe, keep the images
    !quarantined
}

// ------------------------------------------------------------------ model

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum EntryKind {
    Text,
    Image,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    #[default]
    Clipboard,
    Manual,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Stable across edits and devices (needed for a future sync).
    pub id: Uuid,
    pub kind: EntryKind,
    /// Exact copied text (text entries only).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// `<blake3 hash>.png` in the images folder (image entries only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_file: Option<String>,
    /// `[width, height]` in pixels (image entries only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_size: Option<[u32; 2]>,
    /// PNG size in bytes, for the storage limit (image entries only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_bytes: Option<u64>,
    /// Text extracted by background OCR (image entries only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ocr_text: Option<String>,
    /// When the entry was first recorded.
    pub created_at: DateTime<Utc>,
    /// Last change: re-copy (move to top), pin change, manual flag.
    pub updated_at: DateTime<Utc>,
    pub pinned: bool,
    #[serde(default)]
    pub manual: bool,
    #[serde(default)]
    pub source: Source,
    /// The app the copy was made in, as the system names it, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_app: Option<String>,
    /// When a copy that looks sensitive (a code, card number, key or
    /// password) is deleted. None = kept like any other entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<DateTime<Utc>>,
}

impl Entry {
    pub fn new_text(text: String, source: Source) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4(),
            kind: EntryKind::Text,
            text,
            image_file: None,
            image_size: None,
            image_bytes: None,
            ocr_text: None,
            created_at: now,
            updated_at: now,
            pinned: false,
            manual: source == Source::Manual,
            source,
            source_app: None,
            expires_at: None,
        }
    }

    pub fn new_image(img: &ImageRef) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4(),
            kind: EntryKind::Image,
            text: String::new(),
            image_file: Some(img.file.clone()),
            image_size: Some([img.width, img.height]),
            image_bytes: Some(img.bytes),
            ocr_text: None,
            created_at: now,
            updated_at: now,
            pinned: false,
            manual: false,
            source: Source::Clipboard,
            source_app: None,
            expires_at: None,
        }
    }

    /// Bytes this entry counts toward `max_storage_mb`.
    pub fn storage_bytes(&self) -> u64 {
        self.text.len() as u64 + self.image_bytes.unwrap_or(0)
    }

    /// Dedupe key: the text, or the image hash file name.
    fn same_content(&self, other_kind: EntryKind, key: &str) -> bool {
        self.kind == other_kind
            && match self.kind {
                EntryKind::Text => self.text == key,
                EntryKind::Image => self.image_file.as_deref() == Some(key),
            }
    }

    /// Text that search matches against. Images match "image", "WxH", and
    /// any text extracted by background OCR.
    fn search_text(&self) -> std::borrow::Cow<'_, str> {
        match (self.kind, self.image_size) {
            (EntryKind::Text, _) => self.text.as_str().into(),
            (EntryKind::Image, Some([w, h])) => {
                let base = format!("image {w}x{h} {w}×{h}");
                match &self.ocr_text {
                    Some(t) => format!("{base} {t}").into(),
                    None => base.into(),
                }
            }
            (EntryKind::Image, None) => match &self.ocr_text {
                Some(t) => format!("image {t}").into(),
                None => "image".into(),
            },
        }
    }
}

/// On-disk layout of history.json (v2).
#[derive(Serialize, Deserialize, Debug)]
struct HistoryFile {
    version: u32,
    #[serde(default)]
    entries: Vec<Entry>,
    #[serde(default)]
    settings: Settings,
}

// v1 layout, only for migration (F12.6).
#[derive(Deserialize)]
struct V1File {
    #[serde(default)]
    entries: Vec<V1Entry>,
    #[serde(default)]
    settings: V1Settings,
}

#[derive(Deserialize)]
struct V1Entry {
    id: Uuid,
    text: String,
    created_at: DateTime<Utc>,
    #[serde(default)]
    pinned: bool,
}

#[derive(Deserialize)]
#[serde(default)]
struct V1Settings {
    hotkey: String,
    auto_paste: bool,
    capture_paused: bool,
    max_entries: usize,
}

impl Default for V1Settings {
    fn default() -> Self {
        let d = Settings::default();
        Self {
            hotkey: d.hotkey,
            auto_paste: d.auto_paste,
            capture_paused: false,
            max_entries: d.max_entries,
        }
    }
}

fn migrate_v1(v1: V1File) -> HistoryFile {
    let entries = v1
        .entries
        .into_iter()
        .map(|e| Entry {
            id: e.id,
            kind: EntryKind::Text,
            text: e.text,
            image_file: None,
            image_size: None,
            image_bytes: None,
            ocr_text: None,
            created_at: e.created_at,
            updated_at: e.created_at,
            pinned: e.pinned,
            manual: false,
            source: Source::Clipboard,
            source_app: None,
            expires_at: None,
        })
        .collect();
    let settings = Settings {
        hotkey: v1.settings.hotkey,
        auto_paste: v1.settings.auto_paste,
        capture_mode: if v1.settings.capture_paused {
            CaptureMode::Paused
        } else {
            CaptureMode::Always
        },
        max_entries: v1.settings.max_entries,
        ..Settings::default()
    };
    HistoryFile {
        version: SCHEMA_VERSION,
        entries,
        settings,
    }
}

/// What happened when content was offered to the store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddOutcome {
    Added,
    MovedToTop,
    SkippedEmpty,
    SkippedSameAsLatest,
}

/// How the history file was found at startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadOutcome {
    Loaded,
    /// A version 1 file was converted; the original is kept as
    /// history.v1.bak.json.
    Migrated,
    Missing,
    /// Unreadable or unparsable. Renamed to `quarantined_as` (if the rename
    /// worked) and an empty history is used.
    Corrupt {
        reason: String,
        quarantined_as: Option<String>,
    },
}

pub struct Store {
    pub entries: Vec<Entry>,
    pub settings: Settings,
    path: PathBuf,
    images_dir: PathBuf,
    dirty: bool,
    last_save: Option<Instant>,
    /// Bumped on every change, so the UI can cache derived data.
    generation: u64,
}

impl Store {
    /// An empty store that persists to `path`; images live next to it in
    /// `images\`.
    pub fn new(path: PathBuf) -> Self {
        let images_dir = path
            .parent()
            .map(|p| p.join(images::IMAGES_DIR))
            .unwrap_or_else(|| PathBuf::from(images::IMAGES_DIR));
        Self {
            entries: Vec::new(),
            settings: Settings::default(),
            path,
            images_dir,
            dirty: false,
            last_save: None,
            generation: 0,
        }
    }

    /// Load from `dir/history.json`. Never fails: a missing or corrupt file
    /// yields an empty store. A corrupt file is renamed to
    /// `history.corrupt-<timestamp>.json`; a v1 file is migrated.
    pub fn load(dir: &Path) -> (Self, LoadOutcome) {
        let path = dir.join(HISTORY_FILE);
        let mut store = Store::new(path.clone());

        // Retry briefly: another process (e.g. a virus scanner) may hold it.
        let mut read = fs::read(&path);
        for _ in 0..3 {
            match &read {
                Err(e) if e.kind() != io::ErrorKind::NotFound => {
                    std::thread::sleep(Duration::from_millis(100));
                    read = fs::read(&path);
                }
                _ => break,
            }
        }

        let bytes = match read {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return (store, LoadOutcome::Missing),
            Err(e) => return store.quarantine(dir, format!("read failed: {e}")),
            Ok(b) => b,
        };

        // Accept a UTF-8 byte-order mark: editors like Notepad and PowerShell
        // add one, and it must not make a hand-edited file look corrupt.
        let json = bytes
            .strip_prefix(&[0xEF_u8, 0xBB, 0xBF][..])
            .unwrap_or(&bytes);
        let parsed = serde_json::from_slice::<serde_json::Value>(json)
            .map_err(|e| e.to_string())
            .and_then(|v| {
                let version = v.get("version").and_then(|x| x.as_u64());
                match version {
                    Some(1) => serde_json::from_value::<V1File>(v)
                        .map(|f| (migrate_v1(f), true))
                        .map_err(|e| e.to_string()),
                    Some(2) => serde_json::from_value::<HistoryFile>(v)
                        .map(|f| (f, false))
                        .map_err(|e| e.to_string()),
                    Some(other) => Err(format!("unsupported schema version {other}")),
                    None => Err("missing schema version".to_string()),
                }
            });

        match parsed {
            Ok((file, migrated)) => {
                store.entries = file.entries;
                store.settings = file.settings;
                store.settings.sanitize();
                store.drop_invalid_entries();
                store.dedupe_loaded();
                store.evict();
                if migrated {
                    if let Err(e) = fs::copy(&path, dir.join(V1_BACKUP_FILE)) {
                        tracing::warn!("could not back up v1 history: {e}");
                    }
                    store.touch(); // write v2 soon
                    (store, LoadOutcome::Migrated)
                } else {
                    // Loading itself is not a change worth writing, unless
                    // eviction or repairs changed something (touch() above).
                    (store, LoadOutcome::Loaded)
                }
            }
            Err(reason) => store.quarantine(dir, reason),
        }
    }

    fn quarantine(self, dir: &Path, reason: String) -> (Self, LoadOutcome) {
        let name = corrupt_file_name(Utc::now());
        let quarantined_as = fs::rename(dir.join(HISTORY_FILE), dir.join(&name))
            .is_ok()
            .then_some(name);
        (
            self,
            LoadOutcome::Corrupt {
                reason,
                quarantined_as,
            },
        )
    }

    /// Remove entries that cannot be shown (hand edits): empty text, or an
    /// image entry without a valid file name.
    fn drop_invalid_entries(&mut self) {
        let before = self.entries.len();
        self.entries.retain(|e| match e.kind {
            EntryKind::Text => !e.text.is_empty(),
            EntryKind::Image => e
                .image_file
                .as_deref()
                .is_some_and(images::is_valid_file_name),
        });
        if self.entries.len() != before {
            self.touch();
        }
    }

    /// Keep the newest copy of duplicate content (pinned if any copy was).
    fn dedupe_loaded(&mut self) {
        let mut seen: std::collections::HashMap<(EntryKind, String), usize> = Default::default();
        let mut keep: Vec<Entry> = Vec::with_capacity(self.entries.len());
        let mut changed = false;
        for e in self.entries.drain(..) {
            let key = (e.kind, dedupe_key(&e).to_string());
            if let Some(&idx) = seen.get(&key) {
                keep[idx].pinned |= e.pinned;
                keep[idx].manual |= e.manual;
                changed = true;
            } else {
                seen.insert(key, keep.len());
                keep.push(e);
            }
        }
        self.entries = keep;
        if changed {
            self.touch();
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn images_dir(&self) -> &Path {
        &self.images_dir
    }

    /// Persist to `dir` from now on (after its files were copied there).
    pub fn relocate(&mut self, dir: &Path) {
        self.path = dir.join(HISTORY_FILE);
        self.images_dir = dir.join(images::IMAGES_DIR);
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn touch(&mut self) {
        self.dirty = true;
        self.generation = self.generation.wrapping_add(1);
    }

    /// Mark settings as changed (callers mutate `settings` directly).
    pub fn settings_changed(&mut self) {
        self.settings.sanitize();
        self.evict();
        self.touch();
    }

    /// Record text. Exact text is stored; nothing is trimmed. Manual entries
    /// (F5) go through the same dedupe rules; a duplicate is moved to the
    /// top and marked manual.
    pub fn add_text(&mut self, text: &str, source: Source) -> AddOutcome {
        if text.is_empty() {
            return AddOutcome::SkippedEmpty;
        }
        self.add(EntryKind::Text, text, source, || {
            Entry::new_text(text.to_string(), source)
        })
    }

    /// Store OCR text for an image entry (called when background OCR finishes).
    pub fn set_ocr_text(&mut self, id: Uuid, text: String) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) {
            entry.ocr_text = Some(text);
            self.touch();
        }
    }

    /// Record an image already written to disk by [`images::store_image`].
    pub fn add_image(&mut self, img: &ImageRef) -> AddOutcome {
        if !images::is_valid_file_name(&img.file) {
            return AddOutcome::SkippedEmpty;
        }
        self.add(EntryKind::Image, &img.file, Source::Clipboard, || {
            Entry::new_image(img)
        })
    }

    fn add(
        &mut self,
        kind: EntryKind,
        key: &str,
        source: Source,
        make: impl FnOnce() -> Entry,
    ) -> AddOutcome {
        let manual = source == Source::Manual;
        if let Some(first) = self.entries.first_mut()
            && first.same_content(kind, key)
        {
            if manual && !first.manual {
                first.manual = true;
                first.source = Source::Manual;
                first.updated_at = Utc::now();
                self.touch();
            }
            return AddOutcome::SkippedSameAsLatest;
        }
        let outcome = if let Some(pos) = self.entries.iter().position(|e| e.same_content(kind, key))
        {
            let mut entry = self.entries.remove(pos);
            entry.updated_at = Utc::now();
            if manual {
                entry.manual = true;
                entry.source = Source::Manual;
            }
            self.entries.insert(0, entry);
            AddOutcome::MovedToTop
        } else {
            self.entries.insert(0, make());
            AddOutcome::Added
        };
        self.evict();
        self.touch();
        outcome
    }

    /// Note where the newest entry was copied and, for a copy that looks
    /// sensitive, when to delete it. Called right after `add_text` or
    /// `add_image` recorded a clipboard copy. Pinned and manual entries
    /// never expire.
    pub fn mark_latest(&mut self, app: Option<String>, expires_at: Option<DateTime<Utc>>) {
        let Some(entry) = self.entries.first_mut() else {
            return;
        };
        let mut changed = false;
        if app.is_some() && entry.source_app != app {
            entry.source_app = app;
            changed = true;
        }
        if expires_at.is_some() && !entry.pinned && !entry.manual {
            entry.expires_at = expires_at;
            changed = true;
        }
        if changed {
            self.touch();
        }
    }

    /// Delete unpinned entries whose `expires_at` has passed. Returns how
    /// many were deleted.
    pub fn remove_expired(&mut self, now: DateTime<Utc>) -> usize {
        let (expired, kept): (Vec<Entry>, Vec<Entry>) = std::mem::take(&mut self.entries)
            .into_iter()
            .partition(|e| !e.pinned && e.expires_at.is_some_and(|at| at <= now));
        self.entries = kept;
        if !expired.is_empty() {
            self.delete_files_of(&expired);
            self.touch();
        }
        expired.len()
    }

    /// The soonest time an entry is due to be deleted, if any.
    pub fn next_expiry(&self) -> Option<DateTime<Utc>> {
        self.entries
            .iter()
            .filter(|e| !e.pinned)
            .filter_map(|e| e.expires_at)
            .min()
    }

    /// Apply a new "Clear sensitive copies" time to entries already waiting
    /// to be deleted. 0 means they are kept like any other entry.
    pub fn reset_expiry(&mut self, minutes: u32) {
        let mut changed = false;
        for e in self.entries.iter_mut().filter(|e| e.expires_at.is_some()) {
            e.expires_at =
                (minutes > 0).then(|| e.updated_at + chrono::Duration::minutes(i64::from(minutes)));
            changed = true;
        }
        if changed {
            self.touch();
        }
    }

    /// Apps that copies in history came from, newest first, each once.
    pub fn recent_source_apps(&self, limit: usize) -> Vec<String> {
        let mut seen: Vec<String> = Vec::new();
        for app in self.entries.iter().filter_map(|e| e.source_app.as_ref()) {
            if !seen.iter().any(|s| s.eq_ignore_ascii_case(app)) {
                seen.push(app.clone());
                if seen.len() == limit {
                    break;
                }
            }
        }
        seen
    }

    /// Sum of `storage_bytes` over all entries.
    pub fn total_bytes(&self) -> u64 {
        self.entries.iter().map(Entry::storage_bytes).sum()
    }

    /// Enforce `max_entries` and `max_storage_mb` by removing the oldest
    /// unpinned entries (and their image files). Pinned entries are never
    /// removed, even if they alone exceed a limit.
    pub fn evict(&mut self) {
        let max_entries = clamp_max_entries(self.settings.max_entries);
        let max_bytes = self.settings.max_storage_bytes();
        let mut unpinned = self.entries.iter().filter(|e| !e.pinned).count();
        let mut total = self.total_bytes();
        let over = |unpinned: usize, total: u64| {
            (max_entries != 0 && unpinned > max_entries) || max_bytes.is_some_and(|m| total > m)
        };
        if !over(unpinned, total) {
            return;
        }
        let mut removed = Vec::new();
        let mut i = self.entries.len();
        while over(unpinned, total) && i > 0 {
            i -= 1;
            if !self.entries[i].pinned {
                let e = self.entries.remove(i);
                unpinned -= 1;
                total -= e.storage_bytes();
                removed.push(e);
            }
        }
        if !removed.is_empty() {
            tracing::debug!("evicted {} entries", removed.len());
            self.delete_files_of(&removed);
            self.touch();
        }
    }

    fn delete_files_of(&self, removed: &[Entry]) {
        for e in removed {
            if let Some(file) = &e.image_file {
                images::delete_files(&self.images_dir, file);
            }
        }
    }

    pub fn get(&self, id: Uuid) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Toggle the pin flag. Returns the new state, or None if not found.
    pub fn toggle_pin(&mut self, id: Uuid) -> Option<bool> {
        let entry = self.entries.iter_mut().find(|e| e.id == id)?;
        entry.pinned = !entry.pinned;
        entry.updated_at = Utc::now();
        // A pinned entry is kept, even one that looked sensitive.
        if entry.pinned {
            entry.expires_at = None;
        }
        let now = entry.pinned;
        // Unpinning can push the unpinned count over a limit.
        self.evict();
        self.touch();
        Some(now)
    }

    /// Update the text of an existing text entry. Returns `false` if the
    /// entry was not found or is not a text entry.
    pub fn update_text(&mut self, id: Uuid, new_text: String) -> bool {
        let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) else {
            return false;
        };
        if entry.kind != EntryKind::Text {
            return false;
        }
        entry.text = new_text;
        entry.updated_at = Utc::now();
        self.touch();
        true
    }

    /// Remove an entry (pinned or not; the UI confirms pinned deletes) and
    /// its image files. Returns the removed entry.
    pub fn remove(&mut self, id: Uuid) -> Option<Entry> {
        let pos = self.entries.iter().position(|e| e.id == id)?;
        let e = self.entries.remove(pos);
        self.delete_files_of(std::slice::from_ref(&e));
        self.touch();
        Some(e)
    }

    /// Remove all unpinned entries. Returns how many were removed.
    pub fn clear_unpinned(&mut self) -> usize {
        let (keep, removed): (Vec<Entry>, Vec<Entry>) =
            self.entries.drain(..).partition(|e| e.pinned);
        self.entries = keep;
        if !removed.is_empty() {
            self.delete_files_of(&removed);
            self.touch();
        }
        removed.len()
    }

    /// Drop image entries whose picture was deleted outside the app (pinned
    /// included: without the file there is nothing to paste), together with
    /// any leftover thumbnail. Does nothing when the images folder itself is
    /// missing, e.g. a custom data folder on a drive that is not connected,
    /// so history survives until the folder is back. Returns the count.
    pub fn remove_missing_images(&mut self) -> usize {
        // One folder listing instead of a lookup per image: this runs each
        // time the popup opens. An unreadable folder removes nothing.
        let Ok(present) = fs::read_dir(&self.images_dir).and_then(|dir| {
            dir.map(|f| f.map(|f| f.file_name()))
                .collect::<io::Result<HashSet<_>>>()
        }) else {
            return 0;
        };
        let (keep, removed): (Vec<Entry>, Vec<Entry>) = self.entries.drain(..).partition(|e| {
            e.kind != EntryKind::Image
                || e.image_file
                    .as_deref()
                    .is_some_and(|f| present.contains(std::ffi::OsStr::new(f)))
        });
        self.entries = keep;
        if !removed.is_empty() {
            self.delete_files_of(&removed);
            self.touch();
        }
        removed.len()
    }

    pub fn set_max_entries(&mut self, n: usize) {
        self.settings.max_entries = clamp_max_entries(n);
        self.settings_changed();
    }

    pub fn set_max_storage_mb(&mut self, n: u64) {
        self.settings.max_storage_mb = clamp_max_storage_mb(n);
        self.settings_changed();
    }

    pub fn set_max_image_mb(&mut self, n: u64) {
        self.settings.max_image_mb = clamp_max_image_mb(n);
        self.settings_changed();
    }

    /// Image files referenced by any entry (for orphan cleanup).
    pub fn referenced_image_files(&self) -> HashSet<String> {
        self.entries
            .iter()
            .filter_map(|e| e.image_file.clone())
            .collect()
    }

    /// Save if there are unsaved changes and the debounce interval has passed.
    /// Returns `Some(wait)` if a save is pending but must wait `wait` longer.
    pub fn maybe_save(&mut self, now: Instant) -> Option<Duration> {
        if !self.dirty {
            return None;
        }
        if let Some(last) = self.last_save {
            let elapsed = now.saturating_duration_since(last);
            if elapsed < SAVE_DEBOUNCE {
                return Some(SAVE_DEBOUNCE - elapsed);
            }
        }
        if let Err(e) = self.save_now() {
            tracing::error!("saving history failed: {e}");
            self.last_save = Some(now);
            return Some(SAVE_DEBOUNCE);
        }
        None
    }

    /// Write the store atomically: write a temp file in the same folder,
    /// flush it, then rename it over the real file.
    pub fn save_now(&mut self) -> io::Result<()> {
        let file = HistoryFile {
            version: SCHEMA_VERSION,
            entries: self.entries.clone(),
            settings: self.settings.clone(),
        };
        let json = serde_json::to_vec_pretty(&file).map_err(io::Error::other)?;
        write_atomic(&self.path, TEMP_FILE, &json)?;
        self.dirty = false;
        self.last_save = Some(Instant::now());
        Ok(())
    }

    /// Entries matching `query` in display order.
    pub fn filtered(&self, query: &str) -> Vec<&Entry> {
        filter_entries(&self.entries, query)
    }
}

fn dedupe_key(e: &Entry) -> &str {
    match e.kind {
        EntryKind::Text => &e.text,
        EntryKind::Image => e.image_file.as_deref().unwrap_or(""),
    }
}

// ---------------------------------------------------------------- search

/// Case-insensitive substring filter. An empty (or all-whitespace) query
/// returns every entry. Order: pinned first, then unpinned, keeping recency
/// order within each group.
pub fn filter_entries<'a>(entries: &'a [Entry], query: &str) -> Vec<&'a Entry> {
    filter_indices(entries, query)
        .into_iter()
        .map(|i| &entries[i])
        .collect()
}

/// Same as [`filter_entries`] but returns indices into `entries`.
pub fn filter_indices(entries: &[Entry], query: &str) -> Vec<usize> {
    let query = crate::smart::Query::parse(query);
    let today = chrono::Local::now().date_naive();
    let q = query.text.as_str();
    let kind_matches = |e: &Entry| match query.kind {
        None => true,
        Some(crate::smart::KindFilter::Image) => e.kind == EntryKind::Image,
        Some(crate::smart::KindFilter::Link) => {
            e.kind == EntryKind::Text && crate::smart::has_link(&e.text)
        }
        Some(crate::smart::KindFilter::Code) => {
            e.kind == EntryKind::Text && crate::smart::looks_like_code(&e.text)
        }
    };
    let matches = |e: &Entry| {
        kind_matches(e)
            && query.day_matches(e.updated_at, today)
            && (q.is_empty() || fuzzy_match(&e.search_text().to_lowercase(), q))
    };
    let pick = |pinned: bool| {
        entries
            .iter()
            .enumerate()
            .filter(move |(_, e)| e.pinned == pinned)
            .filter(|(_, e)| matches(e))
            .map(|(i, _)| i)
    };
    pick(true).chain(pick(false)).collect()
}

/// Fuzzy match: returns true if `text` contains `query` exactly, or if any
/// word in `text` is similar enough to any query word (Jaro-Winkler ≥ 0.82).
pub(crate) fn fuzzy_match(text: &str, query: &str) -> bool {
    if text.contains(query) {
        return true;
    }
    // Spacing and punctuation differences: "iam the repo" finds "I am the
    // repo", "readme md" finds "README.md". Compare letters and digits only;
    // very short queries are left to the word rules below (too broad).
    let compact_query = compact(query);
    if compact_query.chars().count() >= 3 && compact(text).contains(&compact_query) {
        return true;
    }
    let query_words: Vec<&str> = query.split_whitespace().collect();
    if query_words.is_empty() {
        return true;
    }
    let text_words: Vec<&str> = text.split_whitespace().collect();
    // Every query word must match at least one text word (exact substring or fuzzy).
    query_words.iter().all(|qw| {
        // Short queries (1-2 chars) require exact substring — fuzzy on them is too noisy.
        if qw.len() <= 2 {
            return text_words.iter().any(|tw| tw.contains(qw));
        }
        text_words
            .iter()
            .any(|tw| tw.contains(qw) || strsim::jaro_winkler(qw, tw) >= 0.82)
    })
}

/// Letters and digits only (spaces and punctuation dropped).
fn compact(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).collect()
}

#[cfg(test)]
mod fuzzy_tests {
    use super::fuzzy_match;

    #[test]
    fn spacing_and_punctuation_are_ignored() {
        // Texts and queries arrive lowercased from `filter_indices`.
        let text = "i am the repository..";
        assert!(fuzzy_match(text, "iam the repository"));
        assert!(fuzzy_match(text, "i am therepository"));
        assert!(fuzzy_match(text, "i-am the repository"));
        assert!(fuzzy_match("see readme.md for details", "readme md"));
        // Unrelated words still do not match.
        assert!(!fuzzy_match(text, "iam a cat"));
    }

    #[test]
    fn exact_substring() {
        assert!(fuzzy_match("hello world", "hello"));
        assert!(fuzzy_match("hello world", "world"));
    }

    #[test]
    fn ocr_typos_match() {
        // OCR produced "confim" instead of "confirm"
        assert!(fuzzy_match("confim whether", "confirm"));
        // OCR produced "runing" instead of "running"
        assert!(fuzzy_match("aculy runing", "running"));
        // OCR produced "immediatey" instead of "immediately"
        assert!(fuzzy_match("immediatey", "immediately"));
    }

    #[test]
    fn short_query_exact_only() {
        assert!(fuzzy_match("hello", "he"));
        assert!(!fuzzy_match("world", "he"));
    }

    #[test]
    fn no_false_positives() {
        assert!(!fuzzy_match("clipboard manager", "screenshot"));
    }

    #[test]
    fn multi_word_query() {
        assert!(fuzzy_match(
            "confim whether ocr is runing",
            "confirm running"
        ));
    }
}

// ------------------------------------------------------------- display

/// One-line preview: first `max_chars` characters, newlines shown as ↵.
pub fn preview(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    let mut count = 0;
    while let Some(c) = chars.next() {
        if count == max_chars {
            out.push('…');
            return out;
        }
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push('↵');
            }
            '\n' => out.push('↵'),
            '\t' => out.push(' '),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
        count += 1;
    }
    out
}

/// Truncate to at most `max_chars` characters, appending … if cut.
pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((idx, _)) => format!("{}…", &text[..idx]),
        None => text.to_string(),
    }
}

/// Human-readable age such as "just now", "2 min ago", "3 h ago"; from a
/// day on, the date in the system's format: "05-12-2026 (2 days ago)".
pub fn relative_time(then: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let secs = (now - then).num_seconds().max(0);
    match secs {
        0..=59 => t("just now").to_string(),
        60..=3599 => tf("{0} min ago", &[&(secs / 60)]),
        3600..=86_399 => tf("{0} h ago", &[&(secs / 3600)]),
        86_400..=172_799 => format!("{} ({})", local_date(then), t("yesterday")),
        172_800..=2_591_999 => format!(
            "{} ({})",
            local_date(then),
            tf("{0} days ago", &[&(secs / 86_400)])
        ),
        _ => local_date(then),
    }
}

/// The local date in the system's short date format (ISO where the
/// platform does not say).
pub fn local_date(at: DateTime<Utc>) -> String {
    use chrono::Datelike;
    let d = at.with_timezone(&chrono::Local).date_naive();
    crate::platform::short_date(d.year(), d.month(), d.day())
        .unwrap_or_else(|| d.format("%Y-%m-%d").to_string())
}

/// Local time for a reminder: "15:30" today, else "2026-12-08 09:00".
pub fn clock_time(at: DateTime<Utc>) -> String {
    let local = at.with_timezone(&chrono::Local);
    if local.date_naive() == chrono::Local::now().date_naive() {
        local.format("%H:%M").to_string()
    } else {
        local.format("%Y-%m-%d %H:%M").to_string()
    }
}

/// Info about a file on disk, used by the storage details UI.
#[derive(Debug, Clone)]
pub struct StorageFileInfo {
    /// File name (relative to the images directory).
    pub name: String,
    /// Size in bytes.
    pub bytes: u64,
    /// Image dimensions if known from the entry.
    pub dimensions: Option<[u32; 2]>,
    /// Last change of the file on disk.
    pub modified: Option<DateTime<Utc>>,
}

/// Scan the data directory and return the top `limit` largest files (images
/// and history.json), sorted biggest first.
pub fn scan_large_files(store: &Store, limit: usize) -> Vec<StorageFileInfo> {
    let mut files = Vec::new();

    // history.json size
    if let Ok(meta) = fs::metadata(store.path()) {
        files.push(StorageFileInfo {
            name: HISTORY_FILE.to_string(),
            bytes: meta.len(),
            dimensions: None,
            modified: meta.modified().ok().map(DateTime::from),
        });
    }

    // Image files referenced by entries
    let images_dir = store.images_dir();
    for entry in &store.entries {
        if let Some(ref file) = entry.image_file {
            let path = images_dir.join(file);
            if let Ok(meta) = fs::metadata(&path) {
                files.push(StorageFileInfo {
                    name: file.clone(),
                    bytes: meta.len(),
                    dimensions: entry.image_size,
                    modified: meta.modified().ok().map(DateTime::from),
                });
            }
        }
    }

    files.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    files.truncate(limit);
    files
}

/// Total size of data directory on disk (history.json + all images).
pub fn disk_usage(store: &Store) -> u64 {
    let mut total = 0u64;
    if let Ok(meta) = fs::metadata(store.path()) {
        total += meta.len();
    }
    let images_dir = store.images_dir();
    if let Ok(rd) = fs::read_dir(images_dir) {
        for entry in rd.flatten() {
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    total += meta.len();
                }
            }
        }
    }
    total
}

/// "1.2 MB", "340 KB", "12 B".
pub fn format_bytes(n: u64) -> String {
    const KB: f64 = 1024.0;
    let f = n as f64;
    if f >= KB * KB * KB {
        format!("{:.1} GB", f / (KB * KB * KB))
    } else if f >= KB * KB {
        format!("{:.1} MB", f / (KB * KB))
    } else if f >= KB {
        format!("{:.0} KB", f / KB)
    } else {
        format!("{n} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store_in(dir: &Path) -> Store {
        Store::new(dir.join(HISTORY_FILE))
    }

    fn fake_image(n: u8, bytes: u64) -> ImageRef {
        ImageRef {
            file: format!("{}.png", format!("{n:02x}").repeat(32)),
            width: 10,
            height: 20,
            bytes,
        }
    }

    #[test]
    fn eviction_keeps_pinned_entries() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store_in(dir.path());
        s.set_max_entries(20);
        s.add_text("keep me", Source::Clipboard);
        let id = s.entries[0].id;
        assert_eq!(s.toggle_pin(id), Some(true));
        for i in 0..250 {
            s.add_text(&format!("item {i}"), Source::Clipboard);
        }
        assert!(s.get(id).is_some(), "pinned entry was evicted");
        assert_eq!(s.entries.iter().filter(|e| !e.pinned).count(), 20);
        assert_eq!(s.entries[0].text, "item 249");
        assert!(s.entries.iter().all(|e| e.text != "item 0"));
    }

    #[test]
    fn unlimited_entries_still_respect_max_storage() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store_in(dir.path());
        s.set_max_entries(0);
        s.set_max_storage_mb(1); // 1 MiB
        s.add_text("pinned", Source::Clipboard);
        let pinned = s.entries[0].id;
        s.toggle_pin(pinned);
        // 300 entries of ~10 KB = ~3 MB of text, well over 1 MiB.
        for i in 0..300 {
            s.add_text(&format!("{i:04}{}", "x".repeat(10_000)), Source::Clipboard);
        }
        assert!(s.total_bytes() <= 1024 * 1024);
        assert!(s.get(pinned).is_some());
        assert!(s.entries.len() > 20, "count limit must not apply when 0");
        // Newest kept, oldest gone.
        assert!(s.entries[0].text.starts_with("0299"));
        assert!(!s.entries.iter().any(|e| e.text.starts_with("0000")));
    }

    #[test]
    fn unlimited_both_keeps_everything() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store_in(dir.path());
        s.set_max_entries(0);
        s.set_max_storage_mb(0);
        for i in 0..1500 {
            s.add_text(&format!("e{i}"), Source::Clipboard);
        }
        assert_eq!(s.entries.len(), 1500);
    }

    #[test]
    fn dedupe_moves_existing_entry_to_top() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store_in(dir.path());
        assert_eq!(s.add_text("a", Source::Clipboard), AddOutcome::Added);
        s.add_text("b", Source::Clipboard);
        s.add_text("c", Source::Clipboard);
        let a = s.entries[2].clone();
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(s.add_text("a", Source::Clipboard), AddOutcome::MovedToTop);
        assert_eq!(s.entries.len(), 3);
        assert_eq!(s.entries[0].id, a.id);
        assert_eq!(s.entries[0].created_at, a.created_at);
        assert!(s.entries[0].updated_at > a.updated_at);
        let texts: Vec<_> = s.entries.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(texts, ["a", "c", "b"]);
    }

    #[test]
    fn identical_to_latest_is_skipped_and_text_is_exact() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store_in(dir.path());
        assert_eq!(s.add_text("  x \n", Source::Clipboard), AddOutcome::Added);
        assert_eq!(
            s.add_text("  x \n", Source::Clipboard),
            AddOutcome::SkippedSameAsLatest
        );
        assert_eq!(s.add_text("", Source::Clipboard), AddOutcome::SkippedEmpty);
        assert_eq!(s.entries.len(), 1);
        assert_eq!(s.entries[0].text, "  x \n");
    }

    #[test]
    fn manual_entry_goes_through_dedupe() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store_in(dir.path());
        assert_eq!(s.add_text("note", Source::Manual), AddOutcome::Added);
        assert!(s.entries[0].manual);
        assert_eq!(s.entries[0].source, Source::Manual);
        s.add_text("copied", Source::Clipboard);
        s.add_text("other", Source::Clipboard);
        // Same text as an existing clipboard entry: moved, not duplicated.
        assert_eq!(s.add_text("copied", Source::Manual), AddOutcome::MovedToTop);
        assert_eq!(s.entries.len(), 3);
        assert_eq!(s.entries[0].text, "copied");
        assert!(s.entries[0].manual);
        // Same as latest: skipped.
        assert_eq!(
            s.add_text("copied", Source::Manual),
            AddOutcome::SkippedSameAsLatest
        );
        assert_eq!(s.entries.len(), 3);
    }

    #[test]
    fn image_dedupe_by_hash() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store_in(dir.path());
        let img = fake_image(1, 100);
        assert_eq!(s.add_image(&img), AddOutcome::Added);
        s.add_text("t", Source::Clipboard);
        assert_eq!(s.add_image(&img), AddOutcome::MovedToTop);
        assert_eq!(s.entries.len(), 2);
        assert_eq!(s.entries[0].kind, EntryKind::Image);
        assert_eq!(s.entries[0].image_size, Some([10, 20]));
        assert_eq!(s.total_bytes(), 101);
    }

    #[test]
    fn entries_of_deleted_images_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store_in(dir.path());
        let (kept, gone) = (fake_image(1, 10), fake_image(2, 10));
        s.add_image(&kept);
        s.add_image(&gone);
        s.add_text("text stays", Source::Clipboard);
        s.entries.iter_mut().for_each(|e| e.pinned = true);
        let gone_id = s.entries[1].id;
        s.set_ocr_text(gone_id, "quarterly invoice".into());
        assert_eq!(s.filtered("invoice").len(), 1);

        // Images folder missing (e.g. drive not connected): keep everything.
        assert_eq!(s.remove_missing_images(), 0);
        assert_eq!(s.entries.len(), 3);

        fs::create_dir_all(s.images_dir()).unwrap();
        fs::write(s.images_dir().join(&kept.file), b"png").unwrap();
        // Pinned or not, an entry without its file is dropped.
        assert_eq!(s.remove_missing_images(), 1);
        assert_eq!(s.entries.len(), 2);
        assert!(
            s.entries
                .iter()
                .all(|e| e.image_file.as_deref() != Some(gone.file.as_str()))
        );
        assert!(
            s.filtered("invoice").is_empty(),
            "no longer found by search"
        );
        assert_eq!(s.remove_missing_images(), 0);
    }

    #[test]
    fn invalid_image_name_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store_in(dir.path());
        let bad = ImageRef {
            file: "..\\..\\evil.png".into(),
            width: 1,
            height: 1,
            bytes: 1,
        };
        assert_eq!(s.add_image(&bad), AddOutcome::SkippedEmpty);
        assert!(s.entries.is_empty());
    }

    #[test]
    fn corrupt_file_is_quarantined_with_timestamp() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(HISTORY_FILE), b"{ not json").unwrap();
        let (s, outcome) = Store::load(dir.path());
        let LoadOutcome::Corrupt {
            quarantined_as: Some(name),
            ..
        } = outcome
        else {
            panic!("expected quarantine, got {outcome:?}");
        };
        assert!(name.starts_with("history.corrupt-") && name.ends_with(".json"));
        assert!(s.entries.is_empty());
        assert!(dir.path().join(&name).exists());
        assert!(!dir.path().join(HISTORY_FILE).exists());
    }

    #[test]
    fn atomic_save_leaves_no_temp_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store_in(dir.path());
        s.add_text("hello", Source::Clipboard);
        s.save_now().unwrap();
        s.add_text("world", Source::Manual);
        s.save_now().unwrap();
        let names: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, [HISTORY_FILE]);
        let (loaded, outcome) = Store::load(dir.path());
        assert_eq!(outcome, LoadOutcome::Loaded);
        assert_eq!(loaded.entries, s.entries);
    }

    #[test]
    fn v1_file_is_migrated() {
        let dir = tempfile::tempdir().unwrap();
        let v1 = r#"{
          "version": 1,
          "entries": [
            {"id": "2cc28228-6698-4c9e-84c8-3af7fbdfd734", "text": "old",
             "created_at": "2026-11-28T17:46:16.679Z", "pinned": true}
          ],
          "settings": {"hotkey": "Ctrl+Alt+V", "auto_paste": true,
                       "capture_paused": true, "max_entries": 300}
        }"#;
        fs::write(dir.path().join(HISTORY_FILE), v1).unwrap();
        let (mut s, outcome) = Store::load(dir.path());
        assert_eq!(outcome, LoadOutcome::Migrated);
        assert!(dir.path().join(V1_BACKUP_FILE).exists());
        let e = &s.entries[0];
        assert_eq!(e.text, "old");
        assert_eq!(e.kind, EntryKind::Text);
        assert!(e.pinned && !e.manual);
        assert_eq!(e.source, Source::Clipboard);
        assert_eq!(e.updated_at, e.created_at);
        assert_eq!(s.settings.hotkey, "Ctrl+Alt+V");
        assert!(s.settings.auto_paste);
        assert_eq!(s.settings.capture_mode, CaptureMode::Paused);
        assert_eq!(s.settings.max_entries, 300);
        assert_eq!(s.settings.capture_hotkey, "Ctrl+Shift+C");
        assert!(s.is_dirty(), "migrated store must be written as v2");
        s.save_now().unwrap();
        let (again, outcome) = Store::load(dir.path());
        assert_eq!(outcome, LoadOutcome::Loaded);
        assert_eq!(again.entries, s.entries);
    }

    #[test]
    fn filter_is_case_insensitive_and_empty_returns_all() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store_in(dir.path());
        s.add_text("Hello World", Source::Clipboard);
        s.add_text("goodbye", Source::Clipboard);
        s.add_text("HELLO again", Source::Clipboard);
        s.add_image(&fake_image(7, 10));
        assert_eq!(s.filtered("").len(), 4);
        assert_eq!(s.filtered("   ").len(), 4);
        let hits: Vec<_> = s.filtered("hello").iter().map(|e| e.text.clone()).collect();
        assert_eq!(hits, ["HELLO again", "Hello World"]);
        assert!(s.filtered("zzz").is_empty());
        assert_eq!(s.filtered("IMAGE").len(), 1);
        assert_eq!(s.filtered("10x20").len(), 1);
    }

    #[test]
    fn filter_puts_pinned_first() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store_in(dir.path());
        s.add_text("old pinned", Source::Clipboard);
        let id = s.entries[0].id;
        s.toggle_pin(id);
        s.add_text("newer", Source::Clipboard);
        let all = s.filtered("");
        assert_eq!(all[0].text, "old pinned");
        assert_eq!(all[1].text, "newer");
    }

    #[test]
    fn remove_works_for_pinned_and_unpinned() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store_in(dir.path());
        s.add_text("p", Source::Clipboard);
        let id = s.entries[0].id;
        s.toggle_pin(id);
        assert!(s.remove(id).is_some());
        assert!(s.entries.is_empty());
        assert!(s.remove(id).is_none());
    }

    #[test]
    fn debounce_delays_second_save() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store_in(dir.path());
        s.add_text("one", Source::Clipboard);
        assert_eq!(s.maybe_save(Instant::now()), None);
        assert!(!s.is_dirty());
        s.add_text("two", Source::Clipboard);
        assert!(s.maybe_save(Instant::now()).is_some());
        assert!(s.is_dirty());
        assert_eq!(s.maybe_save(Instant::now() + SAVE_DEBOUNCE), None);
        assert!(!s.is_dirty());
    }

    #[test]
    fn preview_truncate_bytes() {
        assert_eq!(preview("a\r\nb\nc", 120), "a↵b↵c");
        assert_eq!(preview("abcdef", 3), "abc…");
        assert_eq!(truncate_chars("héllo", 2), "hé…");
        assert_eq!(format_bytes(12), "12 B");
        assert_eq!(format_bytes(10 * 1024 * 1024), "10.0 MB");
    }

    #[test]
    fn relative_times() {
        let now = Utc::now();
        assert_eq!(relative_time(now, now), "just now");
        assert_eq!(
            relative_time(now - chrono::Duration::minutes(2), now),
            "2 min ago"
        );
        let three = now - chrono::Duration::days(3);
        assert_eq!(
            relative_time(three, now),
            format!("{} (3 days ago)", local_date(three))
        );
        assert!(!local_date(three).is_empty());
    }

    #[test]
    fn sensitive_copies_expire_unless_pinned() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store_in(dir.path());
        let now = Utc::now();
        s.add_text("keep", Source::Clipboard);
        s.add_text("481902", Source::Clipboard);
        s.mark_latest(
            Some("Messages".into()),
            Some(now + chrono::Duration::minutes(5)),
        );
        assert_eq!(s.entries[0].source_app.as_deref(), Some("Messages"));
        assert_eq!(s.next_expiry(), Some(now + chrono::Duration::minutes(5)));
        s.add_text("sk-live-key-0000000000000000", Source::Clipboard);
        s.mark_latest(None, Some(now + chrono::Duration::minutes(1)));
        let pinned = s.entries[0].id;
        s.toggle_pin(pinned);

        assert_eq!(s.remove_expired(now), 0, "nothing is due yet");
        assert_eq!(s.remove_expired(now + chrono::Duration::minutes(6)), 1);
        let texts: Vec<&str> = s.entries.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(texts, ["sk-live-key-0000000000000000", "keep"]);
        assert_eq!(s.next_expiry(), None);
        assert_eq!(s.recent_source_apps(5), Vec::<String>::new());
    }

    #[test]
    fn expiry_follows_the_setting_and_skips_manual_copies() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store_in(dir.path());
        s.add_text("4111 1111 1111 1111", Source::Clipboard);
        let at = s.entries[0].updated_at;
        s.mark_latest(
            Some("chrome".into()),
            Some(at + chrono::Duration::minutes(5)),
        );
        s.reset_expiry(15);
        assert_eq!(
            s.entries[0].expires_at,
            Some(at + chrono::Duration::minutes(15))
        );
        s.reset_expiry(0);
        assert_eq!(
            s.entries[0].expires_at, None,
            "turning it off keeps the copy"
        );

        s.add_text("Hunter2!secret", Source::Manual);
        s.mark_latest(Some("Chrome".into()), Some(Utc::now()));
        assert_eq!(s.entries[0].expires_at, None, "a manual capture is kept");
        assert_eq!(s.recent_source_apps(5), ["Chrome"]);
    }
}
