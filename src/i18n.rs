//! UI translations. CopyThat picks its language from the Windows display
//! language (Settings → Time & language), with an override in Settings →
//! Appearance. Translations are built in (`assets/i18n/<code>.json`, keyed by
//! the English text) because CopyThat never uses the network.
//!
//! Use [`t`] for fixed text and [`tf`] for text with `{0}`, `{1}` …
//! placeholders. A key that has no translation falls back to English.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

/// Languages with a built-in translation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang {
    En,
    Es,
    Fr,
    De,
    Pt,
    It,
    Hi,
    Ja,
    Zh,
    Te,
    Ta,
    Kn,
    Bn,
    Mr,
    Gu,
    Ml,
}

impl Lang {
    pub const ALL: [Lang; 16] = [
        Lang::En,
        Lang::Es,
        Lang::Fr,
        Lang::De,
        Lang::Pt,
        Lang::It,
        Lang::Hi,
        Lang::Ja,
        Lang::Zh,
        Lang::Te,
        Lang::Ta,
        Lang::Kn,
        Lang::Bn,
        Lang::Mr,
        Lang::Gu,
        Lang::Ml,
    ];

    /// Code stored in settings and used for the JSON file name.
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Es => "es",
            Lang::Fr => "fr",
            Lang::De => "de",
            Lang::Pt => "pt",
            Lang::It => "it",
            Lang::Hi => "hi",
            Lang::Ja => "ja",
            Lang::Zh => "zh",
            Lang::Te => "te",
            Lang::Ta => "ta",
            Lang::Kn => "kn",
            Lang::Bn => "bn",
            Lang::Mr => "mr",
            Lang::Gu => "gu",
            Lang::Ml => "ml",
        }
    }

    /// The language's own name, shown in the language picker.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Es => "Español",
            Lang::Fr => "Français",
            Lang::De => "Deutsch",
            Lang::Pt => "Português",
            Lang::It => "Italiano",
            Lang::Hi => "हिन्दी",
            Lang::Ja => "日本語",
            Lang::Zh => "简体中文",
            Lang::Te => "తెలుగు",
            Lang::Ta => "தமிழ்",
            Lang::Kn => "ಕನ್ನಡ",
            Lang::Bn => "বাংলা",
            Lang::Mr => "मराठी",
            Lang::Gu => "ગુજરાતી",
            Lang::Ml => "മലയാളം",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        Lang::ALL.into_iter().find(|l| l.code() == code)
    }

    /// Map a Windows / BCP-47 language tag ("es-MX", "zh-Hans-CN", "pt-BR")
    /// to a supported language. Traditional Chinese is not supported, so
    /// "zh-TW", "zh-HK" and "zh-Hant" return `None` (English is used).
    pub fn from_tag(tag: &str) -> Option<Lang> {
        let tag = tag.to_ascii_lowercase().replace('_', "-");
        let mut parts = tag.split('-');
        let primary = parts.next()?;
        if primary == "zh" {
            let rest: Vec<&str> = parts.collect();
            let traditional = rest
                .iter()
                .any(|p| matches!(*p, "hant" | "tw" | "hk" | "mo"));
            return (!traditional).then_some(Lang::Zh);
        }
        Lang::from_code(primary)
    }

    fn json(self) -> Option<&'static str> {
        match self {
            Lang::En => None,
            Lang::Es => Some(include_str!("../assets/i18n/es.json")),
            Lang::Fr => Some(include_str!("../assets/i18n/fr.json")),
            Lang::De => Some(include_str!("../assets/i18n/de.json")),
            Lang::Pt => Some(include_str!("../assets/i18n/pt.json")),
            Lang::It => Some(include_str!("../assets/i18n/it.json")),
            Lang::Hi => Some(include_str!("../assets/i18n/hi.json")),
            Lang::Ja => Some(include_str!("../assets/i18n/ja.json")),
            Lang::Zh => Some(include_str!("../assets/i18n/zh.json")),
            Lang::Te => Some(include_str!("../assets/i18n/te.json")),
            Lang::Ta => Some(include_str!("../assets/i18n/ta.json")),
            Lang::Kn => Some(include_str!("../assets/i18n/kn.json")),
            Lang::Bn => Some(include_str!("../assets/i18n/bn.json")),
            Lang::Mr => Some(include_str!("../assets/i18n/mr.json")),
            Lang::Gu => Some(include_str!("../assets/i18n/gu.json")),
            Lang::Ml => Some(include_str!("../assets/i18n/ml.json")),
        }
    }

    fn index(self) -> usize {
        Lang::ALL.iter().position(|l| *l == self).unwrap_or(0)
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

pub fn set(lang: Lang) {
    CURRENT.store(lang.index() as u8, Ordering::Relaxed);
}

pub fn current() -> Lang {
    Lang::ALL[CURRENT.load(Ordering::Relaxed) as usize % Lang::ALL.len()]
}

/// The first supported language in the user's preferred list (as Windows
/// returns it, most preferred first), else English.
pub fn detect(preferred: &[String]) -> Lang {
    preferred
        .iter()
        .find_map(|t| Lang::from_tag(t))
        .unwrap_or(Lang::En)
}

/// The language to use for a settings value: "auto" follows Windows,
/// otherwise a language code.
pub fn resolve(setting: &str, preferred: &[String]) -> Lang {
    Lang::from_code(setting).unwrap_or_else(|| detect(preferred))
}

type Table = HashMap<String, String>;

fn tables() -> &'static Vec<Table> {
    static TABLES: OnceLock<Vec<Table>> = OnceLock::new();
    TABLES.get_or_init(|| {
        Lang::ALL
            .iter()
            .map(|l| match l.json() {
                None => Table::new(),
                Some(src) => serde_json::from_str(src).unwrap_or_else(|e| {
                    tracing::error!("translation file for {} is invalid: {e}", l.code());
                    Table::new()
                }),
            })
            .collect()
    })
}

/// Translate `key` (the English text) into the current language.
pub fn t(key: &'static str) -> &'static str {
    lookup(current(), key)
}

/// Translate `key` into `lang` (English if there is no translation).
pub fn lookup(lang: Lang, key: &'static str) -> &'static str {
    if lang == Lang::En {
        return key;
    }
    tables()[lang.index()]
        .get(key)
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(key)
}

/// Translate and fill `{0}`, `{1}` … placeholders.
pub fn tf(key: &'static str, args: &[&dyn Display]) -> String {
    fill(t(key), args)
}

fn fill(template: &str, args: &[&dyn Display]) -> String {
    let mut s = template.to_string();
    for (i, a) in args.iter().enumerate() {
        s = s.replace(&format!("{{{i}}}"), &a.to_string());
    }
    s
}

/// Every key the UI uses, in English. Each `assets/i18n/*.json` must
/// translate all of them (checked by tests).
pub const KEYS: &[&str] = &[
    "A product of BreysonLabs",
    "About CopyThat",
    "Add entry",
    "Always",
    "Appearance",
    "Apply",
    "Auto-Paste",
    "The image file was deleted, so the entry was removed.",
    "Automatic updates are not available on Linux yet. The download page has been opened in your browser.",
    "Automatic ({0})",
    "Both limits are off: history grows without a limit and uses disk space.",
    "Button",
    "Buttons, the selected mode and active icons",
    "Cancel",
    "Cannot create folder: {0}",
    "Cannot parse hotkey \"{0}\": {1}",
    "Data moved back to the default location.",
    "Data moved to the new location.",
    "Move all data to the new location?",
    "Capture",
    "Capture Images",
    "Capture Mode",
    "Capture clipboard",
    "Check for updates",
    "Checking for updates…",
    "Capture hotkey: {0}",
    "Capture is paused",
    "Capture is paused. Resume from the tray or settings.",
    "Clear Unpinned History",
    "Clear unpinned history",
    "Click to preview",
    "CopyThat (capture paused)",
    "CopyThat (hotkey-only capture)",
    "CopyThat is running",
    "CopyThat lives in the system tray. If you don't see it, click ^ on the taskbar.",
    "Clipboard is empty",
    "Close",
    "Colors",
    "Colors are adjusted where needed so text stays readable.",
    "Content is marked sensitive",
    "Copy some text, or click + to add an entry.",
    "Could not change the startup setting: {0}",
    "Could not copy to the clipboard: {0}",
    "Could not move data: {0}",
    "Could not open folder: {0}",
    "Could not read the clipboard image",
    "Could not register {0}: {1}",
    "Could not store the image",
    "Ctrl+Enter save · Esc back",
    "Current: {0}",
    "Custom folder path",
    "Data Location",
    "Default",
    "Default: {0}",
    "Delete",
    "Delete all unpinned entries?",
    "Delete all unpinned history entries?\nPinned entries are kept.",
    "Disk usage: {0}",
    "Downloading update…",
    "Edit",
    "Edit entry",
    "Edit the text below. Same text is not duplicated.",
    "Entry added",
    "Entry updated",
    "Esc back to the list",
    "Every copy is saved to history.",
    "Extract text from screenshots for search",
    "Fit",
    "General",
    "Global hotkeys are unavailable (see the log)",
    "History",
    "Hotkey",
    "Hotkey is empty",
    "Hotkey mode: press {0} to save the clipboard",
    "Hotkey only",
    "Hotkeys",
    "Image is larger than the size limit",
    "Largest files:",
    "Image {0}×{1} · {2}",
    "In use: {0} in {1} entries. Pinned entries are never removed.",
    "Language",
    "Larger images are skipped.",
    "Leave empty to use the default location.",
    "Link",
    "Manual Entry…",
    "Max entries (0 = unlimited)",
    "Max size per image",
    "Max storage (0 = unlimited)",
    "New entry",
    "New version available: v{0}",
    "No history yet",
    "No matches",
    "No text on the clipboard (image capture is off)",
    "Not saved: {0}",
    "Nothing is saved automatically. Copy, then press the capture hotkey.",
    "Nothing is saved until you resume.",
    "Nothing to save",
    "OCR (Text Search in Images)",
    "Open CopyThat",
    "Open Data Folder",
    "Open Logs Folder",
    "Open data folder",
    "Open in your browser",
    "Open popup",
    "Paste into the window you came from",
    "Pause Capture",
    "Pause capture",
    "Paused",
    "Pick a color",
    "Pin",
    "Pinned",
    "Notes",
    "Copied items",
    "No pinned items",
    "Pin an entry with Ctrl+P to keep it here.",
    "Moved to Pinned",
    "Moved to History",
    "No notes yet",
    "Click + to write a note.",
    "New note",
    "Edit note",
    "Title",
    "Write your note…",
    "Untitled note",
    "Note saved",
    "Copy",
    "Unpinned",
    "Changes are kept when you leave the editor; Cancel discards them.",
    "↑↓ select · Enter open · Ctrl+P pin · Del delete · Esc close · {0} toggles",
    "Corners",
    "Rounded",
    "Standard",
    "Square",
    "Rounded follows Apple's current style, Standard matches Windows 11, Square is sharp and minimal.",
    "Press {0} to open your clipboard history.",
    "Preview",
    "Primary color",
    "Quit",
    "Removed {0} unpinned entries",
    "Reset to default",
    "Resume capture ({0})",
    "Save (Ctrl+Enter)",
    "Saved as PNG files in the data folder",
    "Saved as a manual entry. Same text is not duplicated.",
    "Search history and notes",
    "Secondary color",
    "Settings",
    "Settings…",
    "Start CopyThat when you sign in",
    "Start with Windows",
    "Start with Windows is unavailable (registry not readable).",
    "Storage",
    "Storage Details",
    "Storage Limits",
    "Switches, the selected row, pins and links",
    "That is already the current location.",
    "The hotkey could not be registered; open CopyThat from the tray icon.",
    "Try a different search.",
    "Type or paste text…",
    "Unlimited entries: history grows until the storage limit and uses disk space.",
    "Unlimited storage: image history can use a lot of disk space.",
    "Unpin",
    "Update installed. Restart CopyThat to use the new version.",
    "Update now",
    "Update (Ctrl+Enter)",
    "Yes, clear",
    "You are on the latest version.",
    "\"{0}\" has no modifier; use at least one of Ctrl, Alt, Shift or Win",
    "just now",
    "manual",
    "yesterday",
    "{0} days ago",
    "{0} h ago",
    "{0} is active",
    "{0} is already in use by another application",
    "{0} is already used by the other CopyThat hotkey",
    "{0} min ago",
    "{0} saved; active in \"Hotkey only\" mode",
    "{0}. Current: {1}",
    "↑↓ select · Enter copy · Ctrl+P pin · Ctrl+E edit · Del delete · Esc close · {0} toggles",
    // Note editor window (editor.rs, assets/editor).
    "Start writing…",
    "Undo",
    "Redo",
    "Text style",
    "Paragraph",
    "Heading 1",
    "Heading 2",
    "Heading 3",
    "Quote",
    "Code block",
    "Bold",
    "Italic",
    "Underline",
    "Strikethrough",
    "Inline code",
    "Bulleted list",
    "Numbered list",
    "Checklist",
    "Insert image",
    "Insert table",
    "Horizontal line",
    "Clear formatting",
    "Add row above",
    "Add row below",
    "Add column left",
    "Add column right",
    "Delete row",
    "Delete column",
    "Delete table",
    "Link address",
    "Remove link",
    "Saved",
    "Saving…",
    "{0} words",
    "Ctrl+click to open the link",
    "Could not add the image: {0}",
    "Image is too large (max {0} MB).",
    "Table {0} × {1}",
    "Could not open the note editor: {0}",
    "Close the note editor windows first.",
    "Quick note",
    "Reminder",
    "Reminder set for {0}",
    "Reminder removed",
    "Reminder {0}",
    "Remind me",
    "In {0} min",
    "In 1 hour",
    "Tomorrow at 9:00",
    "Timer (minutes)",
    "Start",
    "Remove reminder",
    "Date and time",
    "Set",
    "Snooze {0} min",
    "Restart now",
    "Could not restart: {0}",
    // Reminder date and time picker.
    "Pick a date and time",
    "Back",
    "Hour",
    "Minute",
    // A month and its year in the calendar heading.
    "{0} {1}",
    "Open",
    "Save",
    "Welcome to CopyThat",
    "Copy text or a screenshot and it shows up here.",
    "Pin what you use often to keep it in Pinned.",
    "Write notes and set reminders in Notes.",
    "Search everything from the box above.",
    "Color and labels",
    "Color",
    "No color",
    "Red",
    "Orange",
    "Yellow",
    "Green",
    "Blue",
    "Purple",
    "Labels",
    "No labels yet.",
    "New label",
    "Add",
    "A note can have up to {0} labels.",
    "Repeat",
    "Once",
    "Every day",
    "Weekdays",
    "Every week",
    "Every month",
    "Repeats: {0}",
    "Archive",
    "Unarchive",
    "Archived",
    "Archived notes",
    "Archived ({0})",
    "No archived notes",
    "Archive a note to keep it out of the way.",
    "Note archived",
    "Note moved back to Notes",
    "Paste as",
    "Copy as",
    "Plain text",
    "Trimmed",
    "One line",
    "UPPERCASE",
    "lowercase",
    "Nothing to paste",
    "Shift+Enter paste as",
    "Export notes as Markdown",
    "Import notes",
    "Export saves each note as a .md file in a new folder in Documents. Import adds .md and .txt files as new notes.",
    "There are no notes to export.",
    "Could not find your Documents folder.",
    "Exported {0} notes to {1}",
    "Could not export notes: {0}",
    "Imported {0} notes",
    "Imported {0} notes. {1} files could not be read.",
    "Could not open the file picker: {0}",
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
    "Mo",
    "Tu",
    "We",
    "Th",
    "Fr",
    "Sa",
    "Su",
    "Deleted \"{0}\"",
    "Restored",
    "Motion",
    "Reduce motion",
    "Things fade but don't slide or grow. Follows your system setting.",
    "Things fade but don't slide or grow. Follows your system setting, except when the pinned window shrinks and grows.",
    "Stop that animation too",
    "Things fade but don't slide or grow.",
    "Follow system setting",
    "{0} is on the Ignore Apps list",
    "Links",
    "Images",
    "Code",
    "Today",
    "{0} selected",
    "Paste together",
    "Clear",
    "deletes in {0} min",
    "from {0}",
    "Off",
    "{0} min",
    "1 hour",
    "Ignore Apps",
    "Copies made in these apps are never saved.",
    "No apps yet.",
    "App name, like 1Password",
    "Recently copied from:",
    "On Linux this works on X11, not Wayland.",
    "Clear Sensitive Copies",
    "Codes, card numbers, keys and passwords are kept like any other copy.",
    "Copies that look like a one-time code, card number, key or password are deleted after this time. Pin one to keep it.",
    "Alt+1-9 paste that row · Shift+click pick several",
    "Note",
    "Text",
    "{0} characters",
    "{0} lines",
    "1 line",
    "Quick Look",
    "Ctrl+Y Quick Look",
    "Theme",
    "System",
    "Light",
    "Dark",
    "System follows your device's light or dark mode.",
    "Window",
    "Solid",
    "Glass",
    "Glass lets your desktop show softly through the window.",
    "Opacity",
    "Lower lets more of the desktop show through.",
    "Text color",
    "Keep on top",
    "The window stays above other apps and shrinks to an icon you can drag while you are not using it. The pin at the top does the same.",
    "Stop keeping on top",
    "Copied",
    "CopyThat always looks light.",
    "CopyThat always looks dark.",
    "On Windows, glass windows don't show in screenshots or screen sharing. Solid ones do.",
    "Start at login",
    "Start at login is unavailable.",
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn placeholders(s: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let b = s.as_bytes();
        for i in 0..b.len() {
            if b[i] == b'{' && i + 2 < b.len() && b[i + 1].is_ascii_digit() && b[i + 2] == b'}' {
                out.insert(s[i..i + 3].to_string());
            }
        }
        out
    }

    #[test]
    fn every_language_translates_every_key_with_the_same_placeholders() {
        let keys: BTreeSet<&str> = KEYS.iter().copied().collect();
        assert_eq!(keys.len(), KEYS.len(), "duplicate key in KEYS");
        for lang in Lang::ALL {
            let Some(src) = lang.json() else { continue };
            let table: Table = serde_json::from_str(src)
                .unwrap_or_else(|e| panic!("{}.json is not valid JSON: {e}", lang.code()));
            for key in KEYS {
                let v = table
                    .get(*key)
                    .unwrap_or_else(|| panic!("{}.json is missing {key:?}", lang.code()));
                assert!(!v.trim().is_empty(), "{}.json: empty {key:?}", lang.code());
                assert_eq!(
                    placeholders(key),
                    placeholders(v),
                    "{}.json: placeholders differ for {key:?}",
                    lang.code()
                );
            }
            for k in table.keys() {
                assert!(
                    keys.contains(k.as_str()),
                    "{}.json has unknown key {k:?}",
                    lang.code()
                );
            }
        }
    }

    /// Every `t("…")` / `tf("…", …)` call in the source must have a key, so
    /// nothing is left untranslated by accident.
    #[test]
    fn every_key_used_in_the_source_is_listed() {
        let keys: BTreeSet<&str> = KEYS.iter().copied().collect();
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("rs") || path.ends_with("i18n.rs")
            {
                continue;
            }
            let src = std::fs::read_to_string(&path).unwrap();
            for marker in ["t(\"", "tf(\""] {
                let mut rest = src.as_str();
                while let Some(pos) = rest.find(marker) {
                    // Only whole-word calls (not e.g. `print(`).
                    let before = rest[..pos].chars().last();
                    rest = &rest[pos + marker.len()..];
                    if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    let mut key = String::new();
                    let mut chars = rest.chars();
                    while let Some(c) = chars.next() {
                        match c {
                            '"' => break,
                            '\\' => match chars.next() {
                                Some('n') => key.push('\n'),
                                Some(o) => key.push(o),
                                None => break,
                            },
                            c => key.push(c),
                        }
                    }
                    assert!(
                        keys.contains(key.as_str()),
                        "{}: {key:?} is not in i18n::KEYS",
                        path.display()
                    );
                }
            }
        }
    }

    #[test]
    fn language_detection() {
        let v = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(detect(&v(&["es-MX", "en-US"])), Lang::Es);
        assert_eq!(detect(&v(&["pt-BR"])), Lang::Pt);
        assert_eq!(detect(&v(&["zh-Hans-CN"])), Lang::Zh);
        assert_eq!(detect(&v(&["zh-CN"])), Lang::Zh);
        // Traditional Chinese is not supported: fall through to the next.
        assert_eq!(detect(&v(&["zh-TW", "ja-JP"])), Lang::Ja);
        assert_eq!(detect(&v(&["hi-IN"])), Lang::Hi);
        assert_eq!(detect(&v(&["te-IN", "en-IN"])), Lang::Te);
        assert_eq!(detect(&v(&["ko-KR"])), Lang::En);
        assert_eq!(detect(&[]), Lang::En);
        assert_eq!(resolve("de", &v(&["fr-FR"])), Lang::De);
        assert_eq!(resolve("auto", &v(&["fr-FR"])), Lang::Fr);
    }

    // Uses `lookup` with an explicit language: other tests run in parallel
    // and expect English, so the global language is never changed here.
    #[test]
    fn translation_and_placeholders() {
        assert_eq!(lookup(Lang::Es, "Settings"), "Configuración");
        assert_eq!(fill(lookup(Lang::Es, "{0} min ago"), &[&5]), "hace 5 min");
        assert_eq!(lookup(Lang::En, "Settings"), "Settings");
        assert_eq!(fill(lookup(Lang::En, "{0} min ago"), &[&5]), "5 min ago");
        assert_eq!(lookup(Lang::Ja, "not a key"), "not a key");
    }
}
