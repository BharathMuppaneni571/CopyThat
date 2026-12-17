//! Notes: text the user writes and keeps, separate from clipboard history.
//!
//! Notes live in `notes.json` next to `history.json` and are never evicted
//! by the history limits. They are kept newest-edited first. A pinned note
//! also shows on the Pinned tab, in its own "Notes" section.
//!
//! `text` is the plain-text body: it is what search looks at and what
//! "Copy" puts on the clipboard as plain text. The note editor window
//! (`editor.rs`) also stores an `html` body; notes written in the popup's
//! plain editor have none.
//!
//! The editor runs as a separate process, so it never writes notes.json.
//! It writes *drafts* (`note-drafts/<id>.<seq>.json`) and tells the main
//! process, which applies them (see [`pending_drafts`]). Drafts left behind
//! (CopyThat was not running) are applied at the next start.
//!
//! A note can have a colour and labels. Both are optional fields, so files
//! written before they existed load unchanged; a colour this version does
//! not know reads as no colour instead of failing the whole file.
//!
//! Images in notes are files in `images/notes/<blake3>.<ext>`, referenced
//! from the HTML as `note-images/<file>` (resolved by the editor's own
//! protocol, so the stored HTML never contains a machine-specific path).

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::Engine;
use chrono::{DateTime, Datelike, Local, NaiveDate, TimeZone, Utc, Weekday};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::store::{SAVE_DEBOUNCE, fuzzy_match, write_atomic};

pub const NOTES_FILE: &str = "notes.json";
pub const NOTES_TEMP_FILE: &str = "notes.json.tmp";
pub const NOTES_SCHEMA_VERSION: u32 = 1;
/// Drafts written by the editor process, waiting to be applied.
pub const DRAFTS_DIR: &str = "note-drafts";
/// Note images, inside the images folder.
pub const NOTE_IMAGES_DIR: &str = "notes";
/// How note HTML refers to an image file.
pub const NOTE_IMAGE_URL_PREFIX: &str = "note-images/";
/// Biggest image accepted into a note.
pub const MAX_NOTE_IMAGE_BYTES: usize = 20 * 1024 * 1024;
/// Images bigger than this together are not inlined when copying a note.
const MAX_CLIPBOARD_IMAGE_BYTES: u64 = 15 * 1024 * 1024;
/// Most labels one note keeps, and the longest label.
pub const MAX_LABELS: usize = 8;
pub const MAX_LABEL_CHARS: usize = 24;

/// A note's colour, shown on its row.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum NoteColor {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
}

impl NoteColor {
    pub const ALL: [Self; 6] = [
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Blue,
        Self::Purple,
    ];

    /// The colour's name (an i18n key).
    pub fn name(self) -> &'static str {
        match self {
            Self::Red => "Red",
            Self::Orange => "Orange",
            Self::Yellow => "Yellow",
            Self::Green => "Green",
            Self::Blue => "Blue",
            Self::Purple => "Purple",
        }
    }
}

/// How often a reminder repeats.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum RepeatEvery {
    Day,
    /// Monday to Friday.
    Weekday,
    Week,
    Month,
}

impl RepeatEvery {
    pub const ALL: [Self; 4] = [Self::Day, Self::Weekday, Self::Week, Self::Month];

    /// The choice's name (an i18n key).
    pub fn name(self) -> &'static str {
        match self {
            Self::Day => "Every day",
            Self::Weekday => "Weekdays",
            Self::Week => "Every week",
            Self::Month => "Every month",
        }
    }
}

/// A repeating reminder: `start` (the first one) sets the local time of
/// day, the weekday and the day of the month. A monthly reminder on the
/// 31st falls on the last day of shorter months.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Repeat {
    pub every: RepeatEvery,
    pub start: DateTime<Utc>,
}

/// The first reminder of `repeat` after `after`, in the time zone `tz`
/// (None only if no day in the next 400 matches, which cannot happen).
pub fn next_occurrence<Tz: TimeZone>(
    repeat: &Repeat,
    after: DateTime<Utc>,
    tz: &Tz,
) -> Option<DateTime<Utc>> {
    let start = repeat.start.with_timezone(tz);
    let time = start.time();
    let first_day = after.with_timezone(tz).date_naive().max(start.date_naive());
    let matches = |d: NaiveDate| match repeat.every {
        RepeatEvery::Day => true,
        RepeatEvery::Weekday => !matches!(d.weekday(), Weekday::Sat | Weekday::Sun),
        RepeatEvery::Week => d.weekday() == start.weekday(),
        RepeatEvery::Month => d.day() == start.day().min(days_in_month(d)),
    };
    first_day
        .iter_days()
        .take(400)
        .filter(|d| matches(*d))
        .filter_map(|d| {
            // A time skipped by a daylight saving change moves an hour on.
            let at = d.and_time(time);
            tz.from_local_datetime(&at).earliest().or_else(|| {
                tz.from_local_datetime(&(at + chrono::Duration::hours(1)))
                    .earliest()
            })
        })
        .map(|t| t.with_timezone(&Utc))
        .find(|t| *t > after)
}

fn days_in_month(d: NaiveDate) -> u32 {
    let (y, m) = (d.year(), d.month());
    let next = if m == 12 {
        NaiveDate::from_ymd_opt(y + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(y, m + 1, 1)
    };
    next.and_then(|n| n.pred_opt()).map_or(28, |l| l.day())
}

/// A repeat from a newer version reads as none (the reminder then fires
/// once) instead of failing the whole file.
fn lenient_repeat<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Repeat>, D::Error> {
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(v.and_then(|v| serde_json::from_value(v).ok()))
}

/// A colour from a newer version, or a typo, reads as no colour.
fn lenient_color<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<NoteColor>, D::Error> {
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(v.and_then(|v| serde_json::from_value(v).ok()))
}

/// A label as stored: trimmed, inner spaces collapsed, at most
/// MAX_LABEL_CHARS characters, without a leading '#'. None when empty.
pub fn clean_label(label: &str) -> Option<String> {
    let words: Vec<&str> = label
        .trim()
        .trim_start_matches('#')
        .split_whitespace()
        .collect();
    let joined = words.join(" ");
    let cut: String = joined.chars().take(MAX_LABEL_CHARS).collect();
    let cut = cut.trim().to_string();
    (!cut.is_empty()).then_some(cut)
}

/// Clean, de-duplicate (ignoring case, first spelling wins) and cap a
/// label list.
pub fn clean_labels<S: AsRef<str>>(labels: &[S]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for l in labels.iter().filter_map(|l| clean_label(l.as_ref())) {
        if out.len() < MAX_LABELS && !out.iter().any(|o| o.to_lowercase() == l.to_lowercase()) {
            out.push(l);
        }
    }
    out
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub id: Uuid,
    /// May be empty; the UI then shows the first line of the body.
    #[serde(default)]
    pub title: String,
    /// Plain-text body (searched and copied).
    #[serde(default)]
    pub text: String,
    /// Rich body from the note editor, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    pub created_at: DateTime<Utc>,
    /// Last edit or pin change.
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub pinned: bool,
    /// When to show a reminder notification; cleared once it has been shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remind_at: Option<DateTime<Utc>>,
    #[serde(
        default,
        deserialize_with = "lenient_color",
        skip_serializing_if = "Option::is_none"
    )]
    pub color: Option<NoteColor>,
    /// Cleaned with [`clean_labels`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// When set, `remind_at` moves on to the next time instead of clearing
    /// once the reminder has been shown.
    #[serde(
        default,
        deserialize_with = "lenient_repeat",
        skip_serializing_if = "Option::is_none"
    )]
    pub repeat: Option<Repeat>,
    /// Archived notes stay out of the Notes and Pinned tabs; search still
    /// finds them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
}

impl Note {
    /// The title, or else the first non-empty line of the body (None when
    /// the note has neither; the UI shows "Untitled note").
    pub fn display_title(&self) -> Option<&str> {
        let title = self.title.trim();
        if !title.is_empty() {
            return Some(title);
        }
        self.text.lines().map(str::trim).find(|l| !l.is_empty())
    }

    /// Title, body and labels (as "#label", so both "work" and "#work"
    /// find a note labelled Work).
    fn search_text(&self) -> String {
        let labels: Vec<String> = self.labels.iter().map(|l| format!("#{l}")).collect();
        format!("{}\n{}\n{}", self.title, self.text, labels.join(" ")).to_lowercase()
    }

    fn is_blank(title: &str, text: &str) -> bool {
        title.trim().is_empty() && text.trim().is_empty()
    }

    /// Image files this note's HTML refers to.
    pub fn image_files(&self) -> Vec<String> {
        self.html
            .as_deref()
            .map(note_image_refs)
            .unwrap_or_default()
    }
}

/// A save from the editor window, waiting for the main process.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub id: Uuid,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub html: String,
}

#[derive(Serialize, Deserialize)]
struct NotesFile {
    version: u32,
    #[serde(default)]
    notes: Vec<Note>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotesLoad {
    Loaded,
    Missing,
    /// Unreadable; set aside as `quarantined_as` (if the rename worked) and
    /// started empty, so a bad file never blocks the app.
    Corrupt {
        reason: String,
        quarantined_as: Option<String>,
    },
}

/// What `save` did with an edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveOutcome {
    Created(Uuid),
    Updated(Uuid),
    /// Same title and body as before: nothing to do.
    Unchanged(Uuid),
    /// A new note with no title and no body is not kept.
    Empty,
    /// The note was deleted meanwhile.
    Missing,
}

pub struct NoteStore {
    /// Newest edit first.
    pub notes: Vec<Note>,
    path: PathBuf,
    dirty: bool,
    last_save: Option<Instant>,
    generation: u64,
}

impl NoteStore {
    pub fn new(path: PathBuf) -> Self {
        Self {
            notes: Vec::new(),
            path,
            dirty: false,
            last_save: None,
            generation: 0,
        }
    }

    /// Load `dir/notes.json`. Never fails: missing means no notes yet; an
    /// unreadable file is renamed to `notes.corrupt-<time>.json`.
    pub fn load(dir: &Path) -> (Self, NotesLoad) {
        let path = dir.join(NOTES_FILE);
        let mut store = Self::new(path.clone());
        let bytes = match fs::read(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return (store, NotesLoad::Missing),
            Err(e) => return store.quarantine(dir, format!("read failed: {e}")),
            Ok(b) => b,
        };
        let json = bytes
            .strip_prefix(&[0xEF_u8, 0xBB, 0xBF][..])
            .unwrap_or(&bytes);
        let parsed = serde_json::from_slice::<NotesFile>(json)
            .map_err(|e| e.to_string())
            .and_then(|f| match f.version {
                NOTES_SCHEMA_VERSION => Ok(f),
                v => Err(format!("unsupported notes schema version {v}")),
            });
        match parsed {
            Ok(file) => {
                store.notes = file.notes;
                store.notes.sort_by_key(|n| std::cmp::Reverse(n.updated_at));
                (store, NotesLoad::Loaded)
            }
            Err(reason) => store.quarantine(dir, reason),
        }
    }

    fn quarantine(self, dir: &Path, reason: String) -> (Self, NotesLoad) {
        let name = format!(
            "notes.corrupt-{}.json",
            Utc::now().format("%Y%m%dT%H%M%S%.3fZ")
        );
        let quarantined_as = fs::rename(dir.join(NOTES_FILE), dir.join(&name))
            .is_ok()
            .then_some(name);
        (
            self,
            NotesLoad::Corrupt {
                reason,
                quarantined_as,
            },
        )
    }

    /// Point at `dir/notes.json` after the data folder moved.
    pub fn relocate(&mut self, dir: &Path) {
        self.path = dir.join(NOTES_FILE);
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

    pub fn get(&self, id: Uuid) -> Option<&Note> {
        self.notes.iter().find(|n| n.id == id)
    }

    /// Create a note (`id` None) or update one. An edited note moves to the
    /// top. Blank new notes are dropped; an existing note emptied by the
    /// user is kept (deleting is a separate, explicit action).
    pub fn save(&mut self, id: Option<Uuid>, title: &str, text: &str) -> SaveOutcome {
        let now = Utc::now();
        let Some(id) = id else {
            if Note::is_blank(title, text) {
                return SaveOutcome::Empty;
            }
            let note = Note {
                id: Uuid::new_v4(),
                title: title.trim().to_string(),
                text: text.to_string(),
                html: None,
                created_at: now,
                updated_at: now,
                pinned: false,
                remind_at: None,
                color: None,
                labels: Vec::new(),
                repeat: None,
                archived: false,
            };
            let id = note.id;
            self.notes.insert(0, note);
            self.touch();
            return SaveOutcome::Created(id);
        };
        let Some(pos) = self.notes.iter().position(|n| n.id == id) else {
            return SaveOutcome::Missing;
        };
        let title = title.trim();
        if self.notes[pos].title == title && self.notes[pos].text == text {
            return SaveOutcome::Unchanged(id);
        }
        let mut note = self.notes.remove(pos);
        note.title = title.to_string();
        note.text = text.to_string();
        // The plain-text editor cannot keep rich formatting in step.
        note.html = None;
        note.updated_at = now;
        self.notes.insert(0, note);
        self.touch();
        SaveOutcome::Updated(id)
    }

    /// Save from the editor window: create the note with this id if it does
    /// not exist yet (a new note gets its id before the first save), else
    /// update it. An empty `html` means "no rich body".
    pub fn save_rich(&mut self, id: Uuid, title: &str, text: &str, html: &str) -> SaveOutcome {
        let now = Utc::now();
        let title = title.trim();
        let html = (!html.trim().is_empty()).then(|| html.to_string());
        let Some(pos) = self.notes.iter().position(|n| n.id == id) else {
            let has_images = html
                .as_deref()
                .is_some_and(|h| !note_image_refs(h).is_empty());
            if Note::is_blank(title, text) && !has_images {
                return SaveOutcome::Empty;
            }
            self.notes.insert(
                0,
                Note {
                    id,
                    title: title.to_string(),
                    text: text.to_string(),
                    html,
                    created_at: now,
                    updated_at: now,
                    pinned: false,
                    remind_at: None,
                    color: None,
                    labels: Vec::new(),
                    repeat: None,
                    archived: false,
                },
            );
            self.touch();
            return SaveOutcome::Created(id);
        };
        let n = &self.notes[pos];
        if n.title == title && n.text == text && n.html == html {
            return SaveOutcome::Unchanged(id);
        }
        let mut note = self.notes.remove(pos);
        note.title = title.to_string();
        note.text = text.to_string();
        note.html = html;
        note.updated_at = now;
        self.notes.insert(0, note);
        self.touch();
        SaveOutcome::Updated(id)
    }

    /// Image files any note refers to.
    pub fn referenced_images(&self) -> HashSet<String> {
        self.notes.iter().flat_map(Note::image_files).collect()
    }

    /// Returns the new pinned state. Pinning an archived note brings it
    /// back to the Notes tab.
    pub fn toggle_pin(&mut self, id: Uuid) -> Option<bool> {
        let note = self.notes.iter_mut().find(|n| n.id == id)?;
        note.pinned = !note.pinned;
        if note.pinned {
            note.archived = false;
        }
        note.updated_at = Utc::now();
        let pinned = note.pinned;
        self.touch();
        Some(pinned)
    }

    /// Set a one-off reminder, or clear the reminder (None); either way
    /// any repeat ends. The note keeps its place.
    pub fn set_reminder(&mut self, id: Uuid, at: Option<DateTime<Utc>>) -> bool {
        self.set_repeating_reminder(id, at, None)
    }

    /// Set a reminder at `at` that repeats `every` (None: once), or clear
    /// the reminder (`at` None). The note keeps its place.
    pub fn set_repeating_reminder(
        &mut self,
        id: Uuid,
        at: Option<DateTime<Utc>>,
        every: Option<RepeatEvery>,
    ) -> bool {
        let Some(note) = self.notes.iter_mut().find(|n| n.id == id) else {
            return false;
        };
        note.remind_at = at;
        note.repeat = at.zip(every).map(|(start, every)| Repeat { every, start });
        self.touch();
        true
    }

    /// Show the reminder again at `at`, keeping any repeat (the next one
    /// after the snoozed reminder still follows the schedule).
    pub fn snooze(&mut self, id: Uuid, at: DateTime<Utc>) -> bool {
        let Some(note) = self.notes.iter_mut().find(|n| n.id == id) else {
            return false;
        };
        note.remind_at = Some(at);
        self.touch();
        true
    }

    /// Archive a note (which unpins it) or bring it back. The note keeps
    /// its place, reminder, colour and labels.
    pub fn set_archived(&mut self, id: Uuid, archived: bool) -> bool {
        let Some(note) = self.notes.iter_mut().find(|n| n.id == id) else {
            return false;
        };
        if note.archived == archived {
            return false;
        }
        note.archived = archived;
        if archived {
            note.pinned = false;
        }
        self.touch();
        true
    }

    /// Set or clear a note's colour (the note keeps its place).
    pub fn set_color(&mut self, id: Uuid, color: Option<NoteColor>) -> bool {
        let Some(note) = self.notes.iter_mut().find(|n| n.id == id) else {
            return false;
        };
        if note.color == color {
            return false;
        }
        note.color = color;
        self.touch();
        true
    }

    /// Replace a note's labels, cleaned (the note keeps its place).
    pub fn set_labels<S: AsRef<str>>(&mut self, id: Uuid, labels: &[S]) -> bool {
        let labels = clean_labels(labels);
        let Some(note) = self.notes.iter_mut().find(|n| n.id == id) else {
            return false;
        };
        if note.labels == labels {
            return false;
        }
        note.labels = labels;
        self.touch();
        true
    }

    /// Add notes read from Markdown files at the top, in the order given.
    /// Blank ones are skipped. Returns the new notes' ids.
    pub fn import(&mut self, imported: Vec<crate::markdown::ImportedNote>) -> Vec<Uuid> {
        let now = Utc::now();
        let mut ids = Vec::new();
        for item in imported {
            if Note::is_blank(&item.title, &item.text) {
                continue;
            }
            let created_at = item.created_at.unwrap_or(now).min(now);
            let note = Note {
                id: Uuid::new_v4(),
                title: item.title.trim().to_string(),
                text: item.text,
                html: None,
                created_at,
                updated_at: item.updated_at.unwrap_or(created_at).clamp(created_at, now),
                pinned: item.pinned && !item.archived,
                remind_at: None,
                color: item.color,
                labels: clean_labels(&item.labels),
                repeat: None,
                archived: item.archived,
            };
            ids.push(note.id);
            self.notes.insert(ids.len() - 1, note);
        }
        if !ids.is_empty() {
            self.touch();
        }
        ids
    }

    /// Every label in use, once each (ignoring case), sorted.
    pub fn all_labels(&self) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for l in self.notes.iter().flat_map(|n| &n.labels) {
            if !all.iter().any(|a| a.to_lowercase() == l.to_lowercase()) {
                all.push(l.clone());
            }
        }
        all.sort_by_key(|l| l.to_lowercase());
        all
    }

    /// The earliest reminder still to come.
    pub fn next_reminder(&self) -> Option<DateTime<Utc>> {
        self.notes.iter().filter_map(|n| n.remind_at).min()
    }

    /// Clear and return the notes whose reminder is due at `now` (including
    /// ones missed while CopyThat was not running).
    /// A repeating reminder moves on to its next time after `now` (one
    /// notification however many were missed).
    pub fn take_due(&mut self, now: DateTime<Utc>) -> Vec<Note> {
        self.take_due_in(now, &Local)
    }

    fn take_due_in<Tz: TimeZone>(&mut self, now: DateTime<Utc>, tz: &Tz) -> Vec<Note> {
        let mut due = Vec::new();
        for n in &mut self.notes {
            if n.remind_at.is_some_and(|at| at <= now) {
                due.push(n.clone());
                n.remind_at = n.repeat.and_then(|r| next_occurrence(&r, now, tz));
                if n.remind_at.is_none() {
                    n.repeat = None;
                }
            }
        }
        if !due.is_empty() {
            self.touch();
        }
        due
    }

    pub fn remove(&mut self, id: Uuid) -> Option<Note> {
        let pos = self.notes.iter().position(|n| n.id == id)?;
        let note = self.notes.remove(pos);
        self.touch();
        Some(note)
    }

    /// Save if dirty and the debounce allows; returns when to try again.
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
            tracing::error!("saving notes failed: {e}");
            self.last_save = Some(now);
            return Some(SAVE_DEBOUNCE);
        }
        None
    }

    pub fn save_now(&mut self) -> io::Result<()> {
        let file = NotesFile {
            version: NOTES_SCHEMA_VERSION,
            notes: self.notes.clone(),
        };
        let json = serde_json::to_vec_pretty(&file).map_err(io::Error::other)?;
        write_atomic(&self.path, NOTES_TEMP_FILE, &json)?;
        self.dirty = false;
        self.last_save = Some(Instant::now());
        Ok(())
    }
}

/// Indices into `notes` matching `query` (same matching as history search),
/// pinned notes first, each group newest-edited first.
pub fn filter_notes(notes: &[Note], query: &str) -> Vec<usize> {
    use crate::smart::KindFilter;
    let query = crate::smart::Query::parse(query);
    let today = chrono::Local::now().date_naive();
    let q = query.text.as_str();
    let kind_matches = |n: &Note| match query.kind {
        None => true,
        Some(KindFilter::Image) => false,
        Some(KindFilter::Link) => crate::smart::has_link(&n.text),
        Some(KindFilter::Code) => crate::smart::looks_like_code(&n.text),
    };
    let matches = |n: &Note| {
        kind_matches(n)
            && query.day_matches(n.updated_at, today)
            && (q.is_empty() || fuzzy_match(&n.search_text(), q))
    };
    let pick = |pinned: bool| {
        notes
            .iter()
            .enumerate()
            .filter(move |(_, n)| n.pinned == pinned)
            .filter(|(_, n)| matches(n))
            .map(|(i, _)| i)
    };
    pick(true).chain(pick(false)).collect()
}

/// Read one note from `dir/notes.json` without changing anything (the
/// editor process uses this; only the main process may quarantine).
pub fn read_note(dir: &Path, id: Uuid) -> Option<Note> {
    let bytes = fs::read(dir.join(NOTES_FILE)).ok()?;
    let json = bytes
        .strip_prefix(&[0xEF_u8, 0xBB, 0xBF][..])
        .unwrap_or(&bytes);
    let file: NotesFile = serde_json::from_slice(json).ok()?;
    file.notes.into_iter().find(|n| n.id == id)
}

// ------------------------------------------------------------- drafts

pub fn drafts_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(DRAFTS_DIR)
}

/// Write a draft as `<id>.<seq>.json`. `seq` grows with every save of one
/// editor, so a newer draft never overwrites a file the main process may be
/// reading. Returns the path written.
pub fn write_draft(data_dir: &Path, draft: &Draft, seq: u64) -> io::Result<PathBuf> {
    let name = format!("{}.{seq:020}.json", draft.id);
    let path = drafts_dir(data_dir).join(&name);
    let json = serde_json::to_vec(draft).map_err(io::Error::other)?;
    write_atomic(&path, &format!("{name}.tmp"), &json)?;
    Ok(path)
}

/// Drafts on disk, oldest first, with their paths. Unreadable files are
/// skipped (and reported), never deleted, so nothing is lost silently.
pub fn pending_drafts(data_dir: &Path) -> Vec<(PathBuf, Draft)> {
    let Ok(rd) = fs::read_dir(drafts_dir(data_dir)) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    // `<id>.<zero-padded seq>.json`: sort by seq, so the last one wins.
    files.sort_by_key(|p| {
        p.file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.rsplit('.').next())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0)
    });
    files
        .into_iter()
        .filter_map(
            |p| match fs::read(&p).map(|b| serde_json::from_slice::<Draft>(&b)) {
                Ok(Ok(d)) => Some((p, d)),
                Ok(Err(e)) => {
                    tracing::warn!("ignoring unreadable note draft {}: {e}", p.display());
                    None
                }
                Err(e) => {
                    tracing::warn!("cannot read note draft {}: {e}", p.display());
                    None
                }
            },
        )
        .collect()
}

/// The newest draft for one note, if any.
pub fn latest_draft(data_dir: &Path, id: Uuid) -> Option<Draft> {
    pending_drafts(data_dir)
        .into_iter()
        .rev()
        .map(|(_, d)| d)
        .find(|d| d.id == id)
}

/// Delete every draft of one note (it was deleted, or the editor discarded).
pub fn remove_drafts(data_dir: &Path, id: Uuid) {
    let prefix = format!("{id}.");
    if let Ok(rd) = fs::read_dir(drafts_dir(data_dir)) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with(&prefix) {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

// ------------------------------------------------------------- images

pub fn note_images_dir(data_dir: &Path) -> PathBuf {
    data_dir
        .join(crate::images::IMAGES_DIR)
        .join(NOTE_IMAGES_DIR)
}

/// The image format, from the file's first bytes (never from a name or a
/// MIME type the page sent). Returns the extension.
pub fn sniff_image(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

pub fn content_type(file: &str) -> &'static str {
    match file.rsplit('.').next() {
        Some("png") => "image/png",
        Some("jpg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        _ => "application/octet-stream",
    }
}

/// Only names we generate: 64 hex chars and a known extension.
pub fn is_valid_note_image(name: &str) -> bool {
    let Some((hash, ext)) = name.split_once('.') else {
        return false;
    };
    hash.len() == 64
        && hash.bytes().all(|b| b.is_ascii_hexdigit())
        && matches!(ext, "png" | "jpg" | "gif" | "webp")
}

/// Store image bytes for a note; returns the file name. The same image
/// added twice is one file.
pub fn store_note_image(data_dir: &Path, bytes: &[u8]) -> Result<String, String> {
    if bytes.len() > MAX_NOTE_IMAGE_BYTES {
        return Err(format!("image is {} bytes", bytes.len()));
    }
    let ext = sniff_image(bytes).ok_or("not a PNG, JPEG, GIF or WebP image")?;
    let file = format!("{}.{ext}", crate::images::hash_hex(bytes));
    let path = note_images_dir(data_dir).join(&file);
    if !path.exists() {
        write_atomic(&path, &format!("{file}.tmp"), bytes).map_err(|e| e.to_string())?;
    }
    Ok(file)
}

/// The image files an HTML body refers to (`note-images/<file>`).
pub fn note_image_refs(html: &str) -> Vec<String> {
    html.match_indices(NOTE_IMAGE_URL_PREFIX)
        .filter_map(|(i, p)| {
            let rest = &html[i + p.len()..];
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '.'))
                .unwrap_or(rest.len());
            let name = &rest[..end];
            is_valid_note_image(name).then(|| name.to_string())
        })
        .collect()
}

/// Delete note images nothing refers to. Returns how many were removed.
pub fn cleanup_note_images(data_dir: &Path, referenced: &HashSet<String>) -> usize {
    let Ok(rd) = fs::read_dir(note_images_dir(data_dir)) else {
        return 0;
    };
    let mut removed = 0;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if is_valid_note_image(&name) && !referenced.contains(&name) {
            if fs::remove_file(e.path()).is_ok() {
                removed += 1;
            }
        } else if name.ends_with(".tmp") {
            let _ = fs::remove_file(e.path());
        }
    }
    removed
}

/// Note HTML for the clipboard: images become `data:` URLs, so the copy
/// pastes with its pictures into other apps. If the images are very big
/// together they are left out (the text still pastes).
pub fn clipboard_html(data_dir: &Path, html: &str) -> String {
    let mut out = html.to_string();
    let mut budget = MAX_CLIPBOARD_IMAGE_BYTES;
    let dir = note_images_dir(data_dir);
    let mut seen = HashSet::new();
    for file in note_image_refs(html) {
        if !seen.insert(file.clone()) {
            continue;
        }
        let url = format!("{NOTE_IMAGE_URL_PREFIX}{file}");
        let data = fs::read(dir.join(&file))
            .ok()
            .filter(|b| (b.len() as u64) <= budget);
        let replacement = match data {
            Some(bytes) => {
                budget -= bytes.len() as u64;
                format!(
                    "data:{};base64,{}",
                    content_type(&file),
                    base64::engine::general_purpose::STANDARD.encode(&bytes)
                )
            }
            None => String::new(),
        };
        out = out.replace(&url, &replacement);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, NoteStore) {
        let dir = tempfile::tempdir().unwrap();
        let s = NoteStore::new(dir.path().join(NOTES_FILE));
        (dir, s)
    }

    #[test]
    fn reminders_fire_once_and_survive_edits() {
        let (_d, mut s) = store();
        let SaveOutcome::Created(a) = s.save(None, "A", "x") else {
            panic!()
        };
        let SaveOutcome::Created(b) = s.save(None, "B", "y") else {
            panic!()
        };
        let now = Utc::now();
        let soon = now + chrono::Duration::minutes(10);
        assert!(s.set_reminder(a, Some(soon)));
        assert!(s.set_reminder(b, Some(now - chrono::Duration::minutes(1))));
        assert!(!s.set_reminder(Uuid::new_v4(), Some(soon)));
        assert_eq!(s.next_reminder(), Some(now - chrono::Duration::minutes(1)));
        // Only the missed one is due, and only once.
        let due = s.take_due(now);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].id, b);
        assert!(s.take_due(now).is_empty());
        // Editing a note keeps its reminder.
        s.save(Some(a), "A", "edited");
        s.save_rich(a, "A", "edited", "<p>edited</p>");
        assert_eq!(s.get(a).unwrap().remind_at, Some(soon));
        assert_eq!(s.next_reminder(), Some(soon));
        assert!(s.set_reminder(a, None));
        assert_eq!(s.next_reminder(), None);
    }

    #[test]
    fn colors_and_labels_are_kept_cleaned_and_searchable() {
        let (_d, mut s) = store();
        let SaveOutcome::Created(a) = s.save(None, "Plan", "body") else {
            panic!()
        };
        let SaveOutcome::Created(b) = s.save(None, "Other", "text") else {
            panic!()
        };
        assert!(s.set_color(a, Some(NoteColor::Blue)));
        assert!(!s.set_color(a, Some(NoteColor::Blue)));
        assert!(s.set_labels(a, &["  #Work ", "work", "home   office", ""]));
        assert_eq!(s.get(a).unwrap().labels, ["Work", "home office"]);
        assert!(s.set_labels(b, &["Home office", "Ideas"]));
        // The newest note's spelling wins (notes are newest first).
        assert_eq!(s.all_labels(), ["Home office", "Ideas", "Work"]);
        // Long labels are cut, and a note keeps at most MAX_LABELS.
        let long = "x".repeat(MAX_LABEL_CHARS + 10);
        assert_eq!(clean_label(&long).unwrap().chars().count(), MAX_LABEL_CHARS);
        let many: Vec<String> = (0..20).map(|i| format!("l{i}")).collect();
        assert_eq!(clean_labels(&many).len(), MAX_LABELS);
        // Search finds labels with or without '#'.
        let hits = |q: &str| filter_notes(&s.notes, q);
        assert_eq!(hits("#work").len(), 1);
        assert_eq!(hits("ideas").len(), 1);
        // Editing keeps the colour and labels, and the note's place.
        s.save(Some(a), "Plan", "edited");
        s.save_rich(a, "Plan", "edited", "<p>edited</p>");
        let note = s.get(a).unwrap();
        assert_eq!(note.color, Some(NoteColor::Blue));
        assert_eq!(note.labels, ["Work", "home office"]);
    }

    #[test]
    fn imported_notes_go_on_top_in_order() {
        use crate::markdown::ImportedNote;
        let (_dir, mut s) = store();
        let SaveOutcome::Created(old) = s.save(None, "Old", "body") else {
            panic!()
        };
        let future = Utc::now() + chrono::Duration::days(30);
        let ids = s.import(vec![
            ImportedNote {
                title: "First".into(),
                text: "a".into(),
                pinned: true,
                archived: true,
                created_at: Some(future),
                labels: vec!["Work".into(), "work".into()],
                ..Default::default()
            },
            ImportedNote::default(),
            ImportedNote {
                title: "Second".into(),
                ..Default::default()
            },
        ]);
        assert_eq!(ids.len(), 2, "the blank one is skipped");
        let order: Vec<Uuid> = s.notes.iter().map(|n| n.id).collect();
        assert_eq!(order, [ids[0], ids[1], old]);
        let first = s.get(ids[0]).unwrap();
        assert!(first.archived && !first.pinned);
        assert_eq!(first.labels, ["Work"]);
        assert!(first.created_at <= Utc::now(), "no dates in the future");
        assert!(s.is_dirty());
    }

    #[test]
    fn archived_notes_are_unpinned_kept_and_restored() {
        let (dir, mut s) = store();
        let SaveOutcome::Created(a) = s.save(None, "Old plan", "body") else {
            panic!()
        };
        s.toggle_pin(a);
        assert!(s.set_archived(a, true));
        assert!(!s.set_archived(a, true));
        let note = s.get(a).unwrap();
        assert!(note.archived && !note.pinned);
        // Search still finds it, and it survives a save and reload.
        assert_eq!(filter_notes(&s.notes, "old plan").len(), 1);
        s.save_now().unwrap();
        let (loaded, _) = NoteStore::load(dir.path());
        assert!(loaded.get(a).unwrap().archived);
        // Pinning brings it back; so does unarchiving.
        assert_eq!(s.toggle_pin(a), Some(true));
        assert!(!s.get(a).unwrap().archived);
        assert!(s.set_archived(a, true));
        assert!(s.set_archived(a, false));
        assert!(!s.get(a).unwrap().archived);
        // A note that is not archived does not write the field at all.
        assert!(
            !serde_json::to_string(s.get(a).unwrap())
                .unwrap()
                .contains("archived")
        );
    }

    #[test]
    fn notes_without_or_with_unknown_colors_load() {
        let id = Uuid::new_v4();
        let base = format!(
            r#""id":"{id}","title":"T","text":"x","created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z""#
        );
        // Written before colours and labels existed.
        let old: Note = serde_json::from_str(&format!("{{{base}}}")).unwrap();
        assert_eq!((old.color, old.labels.len()), (None, 0));
        // A colour from a newer version reads as none, the rest still loads.
        let newer: Note =
            serde_json::from_str(&format!(r#"{{{base},"color":"teal","labels":["A"]}}"#)).unwrap();
        assert_eq!((newer.color, newer.labels), (None, vec!["A".to_string()]));
        let known: Note = serde_json::from_str(&format!(r#"{{{base},"color":"green"}}"#)).unwrap();
        assert_eq!(known.color, Some(NoteColor::Green));
        // Nothing new is written for a note with no colour or labels.
        let json = serde_json::to_string(&old).unwrap();
        assert!(!json.contains("color") && !json.contains("labels"));
    }

    #[test]
    fn repeating_reminders_follow_their_schedule() {
        let ist = chrono::FixedOffset::east_opt(5 * 3600 + 1800).unwrap();
        let at = |y, m, d, h, min| {
            ist.with_ymd_and_hms(y, m, d, h, min, 0)
                .unwrap()
                .with_timezone(&Utc)
        };
        // Monday 2026-12-14 09:00 local.
        let start = at(2026, 12, 14, 9, 0);
        let next = |every, after| next_occurrence(&Repeat { every, start }, after, &ist);
        assert_eq!(next(RepeatEvery::Day, start), Some(at(2026, 12, 15, 9, 0)));
        // Before the start, the start itself is next.
        assert_eq!(next(RepeatEvery::Day, at(2026, 12, 1, 0, 0)), Some(start));
        // Friday's reminder is followed by Monday's.
        assert_eq!(
            next(RepeatEvery::Weekday, at(2026, 12, 18, 9, 0)),
            Some(at(2026, 12, 21, 9, 0))
        );
        assert_eq!(next(RepeatEvery::Week, start), Some(at(2026, 12, 21, 9, 0)));
        assert_eq!(next(RepeatEvery::Month, start), Some(at(2027, 1, 14, 9, 0)));
        // The 31st falls on the last day of shorter months.
        let end = at(2027, 1, 31, 9, 0);
        let monthly = Repeat {
            every: RepeatEvery::Month,
            start: end,
        };
        assert_eq!(
            next_occurrence(&monthly, end, &ist),
            Some(at(2027, 2, 28, 9, 0))
        );

        // A due repeating reminder moves on instead of clearing; many
        // missed days still give one notification.
        let (_d, mut s) = store();
        let SaveOutcome::Created(a) = s.save(None, "Standup", "") else {
            panic!()
        };
        assert!(s.set_repeating_reminder(a, Some(start), Some(RepeatEvery::Day)));
        let late = at(2026, 12, 20, 12, 0);
        assert_eq!(s.take_due_in(late, &ist).len(), 1);
        assert_eq!(s.get(a).unwrap().remind_at, Some(at(2026, 12, 21, 9, 0)));
        assert!(s.take_due_in(late, &ist).is_empty());
        // A snooze keeps the schedule for the reminder after it.
        assert!(s.snooze(a, at(2026, 12, 20, 12, 5)));
        assert_eq!(s.take_due_in(at(2026, 12, 20, 12, 5), &ist).len(), 1);
        assert_eq!(s.get(a).unwrap().remind_at, Some(at(2026, 12, 21, 9, 0)));
        // A one-off reminder or removing it ends the repeat.
        assert!(s.set_reminder(a, Some(at(2026, 12, 22, 8, 0))));
        assert_eq!(s.get(a).unwrap().repeat, None);
        assert!(s.set_repeating_reminder(a, Some(start), Some(RepeatEvery::Week)));
        assert!(s.set_reminder(a, None));
        assert_eq!(
            (s.get(a).unwrap().remind_at, s.get(a).unwrap().repeat),
            (None, None)
        );
    }

    #[test]
    fn create_update_and_order() {
        let (_d, mut s) = store();
        assert_eq!(s.save(None, "  ", "\n"), SaveOutcome::Empty);
        let SaveOutcome::Created(a) = s.save(None, "A", "first") else {
            panic!()
        };
        let SaveOutcome::Created(b) = s.save(None, "", "second\nmore") else {
            panic!()
        };
        assert_eq!(s.notes[0].id, b, "newest first");
        assert_eq!(s.get(b).unwrap().display_title(), Some("second"));
        assert_eq!(s.save(Some(a), "A", "first"), SaveOutcome::Unchanged(a));
        assert_eq!(s.save(Some(a), " A2 ", "edited"), SaveOutcome::Updated(a));
        assert_eq!(s.notes[0].id, a, "an edited note moves to the top");
        assert_eq!(s.notes[0].title, "A2");
        assert_eq!(s.save(Some(Uuid::new_v4()), "x", "y"), SaveOutcome::Missing);
    }

    #[test]
    fn pin_filter_and_remove() {
        let (_d, mut s) = store();
        let SaveOutcome::Created(a) = s.save(None, "Groceries", "milk eggs") else {
            panic!()
        };
        let SaveOutcome::Created(b) = s.save(None, "Ideas", "tabs for notes") else {
            panic!()
        };
        assert_eq!(s.toggle_pin(a), Some(true));
        let all = filter_notes(&s.notes, "");
        assert_eq!(s.notes[all[0]].id, a, "pinned first");
        let hits = filter_notes(&s.notes, "eggs");
        assert_eq!(hits.len(), 1);
        assert_eq!(s.notes[hits[0]].id, a);
        assert!(s.remove(b).is_some());
        assert!(s.get(b).is_none());
    }

    #[test]
    fn save_load_round_trip_and_corrupt_file() {
        let (dir, mut s) = store();
        let SaveOutcome::Created(a) = s.save(None, "Keep", "me") else {
            panic!()
        };
        s.toggle_pin(a);
        s.save_now().unwrap();
        let (loaded, outcome) = NoteStore::load(dir.path());
        assert_eq!(outcome, NotesLoad::Loaded);
        assert_eq!(loaded.notes, s.notes);

        fs::write(dir.path().join(NOTES_FILE), b"{ not json").unwrap();
        let (empty, outcome) = NoteStore::load(dir.path());
        assert!(empty.notes.is_empty());
        let NotesLoad::Corrupt { quarantined_as, .. } = outcome else {
            panic!("expected corrupt")
        };
        let name = quarantined_as.expect("renamed aside");
        assert!(dir.path().join(name).exists());
        assert!(!dir.path().join(NOTES_FILE).exists());
    }

    #[test]
    fn rich_save_creates_with_given_id_and_updates() {
        let (_d, mut s) = store();
        let id = Uuid::new_v4();
        assert_eq!(s.save_rich(id, "", " ", "<p><br></p>"), SaveOutcome::Empty);
        assert_eq!(
            s.save_rich(id, "T", "body", "<p>body</p>"),
            SaveOutcome::Created(id)
        );
        assert_eq!(
            s.save_rich(id, "T", "body", "<p>body</p>"),
            SaveOutcome::Unchanged(id)
        );
        assert_eq!(
            s.save_rich(id, "T", "body", "<p><b>body</b></p>"),
            SaveOutcome::Updated(id)
        );
        assert_eq!(
            s.get(id).unwrap().html.as_deref(),
            Some("<p><b>body</b></p>")
        );
        // A note holding only an image is kept.
        let img = format!("<p><img src=\"note-images/{}.png\"></p>", "a".repeat(64));
        let other = Uuid::new_v4();
        assert_eq!(
            s.save_rich(other, "", "", &img),
            SaveOutcome::Created(other)
        );
        assert_eq!(s.referenced_images().len(), 1);
    }

    #[test]
    fn drafts_apply_in_order_and_images_are_tracked() {
        let dir = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        let mk = |text: &str| Draft {
            id,
            title: "t".into(),
            text: text.into(),
            html: String::new(),
        };
        write_draft(dir.path(), &mk("two"), 2).unwrap();
        write_draft(dir.path(), &mk("ten"), 10).unwrap();
        let drafts = pending_drafts(dir.path());
        assert_eq!(drafts.len(), 2);
        assert_eq!(drafts[1].1.text, "ten", "newest last");
        assert_eq!(latest_draft(dir.path(), id).unwrap().text, "ten");
        remove_drafts(dir.path(), id);
        assert!(pending_drafts(dir.path()).is_empty());

        let png = crate::images::encode_png(&[1, 2, 3, 255], 1, 1).unwrap();
        let a = store_note_image(dir.path(), &png).unwrap();
        assert!(is_valid_note_image(&a) && a.ends_with(".png"));
        assert!(store_note_image(dir.path(), b"not an image").is_err());
        assert!(!is_valid_note_image("../../x.png"));
        let html = format!("<p>x<img src=\"note-images/{a}\" alt=\"\"></p>");
        assert_eq!(note_image_refs(&html), vec![a.clone()]);
        let copied = clipboard_html(dir.path(), &html);
        assert!(copied.contains("data:image/png;base64,"));
        assert_eq!(cleanup_note_images(dir.path(), &[a.clone()].into()), 0);
        assert_eq!(cleanup_note_images(dir.path(), &HashSet::new()), 1);
    }

    #[test]
    fn missing_file_is_fine() {
        let dir = tempfile::tempdir().unwrap();
        let (s, outcome) = NoteStore::load(dir.path());
        assert_eq!(outcome, NotesLoad::Missing);
        assert!(s.notes.is_empty());
    }
}
