//! Popup rendering and keyboard handling (F5 UI, F6 UI, F7), in the
//! CopyThat design: search box with icon, round icon buttons, two-line
//! previews with a sub-label, tinted pinned rows, and image cards.
//! Produces [`UiAction`]s; `app.rs` applies them.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use eframe::egui::{
    self, Color32, CornerRadius, Galley, Key, Modifiers, RichText, Sense, Stroke, StrokeKind,
    emath::TSTransform, pos2, vec2,
};
use uuid::Uuid;

use crate::about::About;
use crate::i18n::{t, tf};
use crate::images;
use crate::notes::{self, Note, NoteColor, NoteStore, RepeatEvery};
use crate::paste_as::PasteAs;
use crate::preview_card;
use crate::settings::{CaptureMode, PanelData, SettingsAction, SettingsPanel};
use crate::store::{self, Entry, EntryKind, Store};
use crate::theme;

const PREVIEW_CHARS: usize = 120;
/// Hover preview card: about seven lines of text, narrower than the list.
const PREVIEW_LINES: f32 = 7.0;
const PREVIEW_W: f32 = 380.0;
/// Room the card's header, footer, rules and margins take besides its body.
const CARD_CHROME_H: f32 = 92.0;
const STATUS_TTL: Duration = Duration::from_secs(5);
/// How long a delete can be undone. The clock stops while the pointer is
/// over the Undo toast.
const UNDO_TTL: Duration = Duration::from_secs(5);
/// After a row preview was on screen, the next row's preview shows at once
/// for this long (no wait, no fade).
const PREVIEW_WARM: Duration = Duration::from_millis(500);
/// Displayed thumbnail size limits (F2.4: about 64 px high).
const THUMB_MAX_H: f32 = 64.0;
const THUMB_MAX_W: f32 = 160.0;
const SEARCH_ID: &str = "copythat-search";
const EDITOR_ID: &str = "copythat-editor";
const NOTE_TITLE_ID: &str = "copythat-note-title";
const PAD_X: f32 = 12.0;
const PAD_Y: f32 = 9.0;
const FOOTER_H: f32 = 26.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    List,
    AddEntry,
    /// Write or edit a note (plain text for now; the rich editor window
    /// replaces this in a later phase).
    NoteEditor,
    Settings,
}

/// One row of the list: a copied entry or a note, by index into its store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Entry(usize),
    Note(usize),
}

/// The section a row is listed under (headers are drawn between sections).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Notes,
    PinnedEntries,
    History,
}

/// An entry or note that was just deleted: it is hidden from the list and
/// removed for good once its Undo toast runs out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingDelete {
    Entry(Uuid),
    Note(Uuid),
}

/// The Undo toast of the latest delete.
struct Removal {
    target: PendingDelete,
    /// Its title, for "Deleted \"…\"".
    title: String,
    /// Time left to undo; it only runs down while the toast is not hovered.
    left: Duration,
    /// The last frame the clock was looked at.
    ticked: Instant,
}

/// Tabs of the list view. Pinned shows notes and copied items in separate
/// sections; History shows only unpinned copied items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    History,
    Pinned,
    Notes,
}

impl Tab {
    pub const ALL: [Tab; 3] = [Tab::History, Tab::Pinned, Tab::Notes];

    fn index(self) -> usize {
        Tab::ALL.iter().position(|&t| t == self).unwrap_or(0)
    }

    fn label(self) -> &'static str {
        match self {
            Tab::History => t("History"),
            Tab::Pinned => t("Pinned"),
            Tab::Notes => t("Notes"),
        }
    }

    /// Whether a copied entry belongs on this tab.
    pub fn shows(self, entry: &Entry) -> bool {
        match self {
            Tab::History => !entry.pinned,
            Tab::Pinned => entry.pinned,
            Tab::Notes => false,
        }
    }
}

/// Which page of a note's reminder menu is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReminderPage {
    /// Presets, the custom timer and removal.
    Presets,
    /// A month calendar and the time of day.
    Picker,
}

/// What a "Paste as" choice applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteTarget {
    Entry(Uuid),
    Note(Uuid),
}

/// The open "Paste as" menu of a text entry or note.
struct PasteMenu {
    target: PasteTarget,
    /// The row (from the keyboard) or the pointer (zero size, from a right
    /// click) it opened from.
    anchor: egui::Rect,
    shown_at: Option<f64>,
}

/// The open reminder menu of one note.
struct ReminderMenu {
    id: Uuid,
    /// The bell button it opened from.
    anchor: egui::Rect,
    has_reminder: bool,
    /// The custom timer's length.
    minutes: u32,
    page: ReminderPage,
    /// The picked local day, hour and minute.
    date: chrono::NaiveDate,
    hour: u64,
    minute: u64,
    /// The first day of the month the calendar shows.
    month: chrono::NaiveDate,
    /// When the menu (or its current page) appeared, for its fade and slide.
    shown_at: Option<f64>,
    /// How the picked reminder repeats (None: once). Starts as the note's.
    repeat: Option<RepeatEvery>,
}

impl ReminderMenu {
    fn new(
        id: Uuid,
        anchor: egui::Rect,
        remind_at: Option<chrono::DateTime<Utc>>,
        repeat: Option<RepeatEvery>,
    ) -> Self {
        use chrono::Timelike;
        // The picker starts at the note's reminder, else the next whole hour.
        let now = chrono::Local::now();
        let at = remind_at
            .map(|at| at.with_timezone(&chrono::Local))
            .filter(|at| *at > now)
            .unwrap_or_else(|| now + chrono::Duration::minutes(i64::from(60 - now.minute())));
        let date = at.date_naive();
        Self {
            id,
            anchor,
            has_reminder: remind_at.is_some(),
            minutes: 25,
            page: ReminderPage::Presets,
            date,
            hour: at.hour().into(),
            minute: at.minute().into(),
            month: first_of_month(date),
            shown_at: None,
            repeat,
        }
    }

    /// The picked date and time as UTC (None for a time skipped by a
    /// daylight saving change).
    fn picked(&self) -> Option<chrono::DateTime<Utc>> {
        let hour = u32::try_from(self.hour).ok()?;
        let minute = u32::try_from(self.minute).ok()?;
        local_to_utc(self.date, hour, minute)
    }
}

/// Month names and the calendar's weekday headings (weeks start on Monday).
/// Each is an i18n key.
const MONTHS: [&str; 12] = [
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
];
const WEEKDAYS: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];

fn first_of_month(d: chrono::NaiveDate) -> chrono::NaiveDate {
    use chrono::Datelike;
    d.with_day(1).unwrap_or(d)
}

/// `hour:minute` local time on `date`, as UTC.
fn local_to_utc(date: chrono::NaiveDate, hour: u32, minute: u32) -> Option<chrono::DateTime<Utc>> {
    let local = date
        .and_hms_opt(hour, minute, 0)?
        .and_local_timezone(chrono::Local)
        .earliest()?;
    Some(local.with_timezone(&Utc))
}

/// `hour:minute` local time, `day` days from today.
fn local_at(day: u32, hour: u32, minute: u32) -> Option<chrono::DateTime<Utc>> {
    let date = chrono::Local::now()
        .date_naive()
        .checked_add_days(chrono::Days::new(day.into()))?;
    local_to_utc(date, hour, minute)
}

/// The days the calendar shows for `month` (its first day): whole weeks
/// from Monday, so 28 to 42 days, some from the months around it.
fn month_grid(month: chrono::NaiveDate) -> Vec<chrono::NaiveDate> {
    use chrono::Datelike;
    let lead = u64::from(month.weekday().num_days_from_monday());
    let start = month
        .checked_sub_days(chrono::Days::new(lead))
        .unwrap_or(month);
    let next = month
        .checked_add_months(chrono::Months::new(1))
        .unwrap_or(month);
    let mut days = Vec::with_capacity(42);
    let mut d = start;
    for _ in 0..42 {
        if d >= next && days.len() % 7 == 0 {
            break;
        }
        days.push(d);
        match d.succ_opt() {
            Some(n) => d = n,
            None => break,
        }
    }
    days
}

/// A small chevron pointing left (`dir` < 0) or right.
fn chevron(painter: &egui::Painter, center: egui::Pos2, dir: i32, color: egui::Color32) {
    let s = if dir < 0 { -1.0 } else { 1.0 };
    let stroke = Stroke::new(theme::ICON_STROKE, color);
    let tip = pos2(center.x + 2.5 * s, center.y);
    painter.line_segment([pos2(center.x - 2.5 * s, center.y - 5.0), tip], stroke);
    painter.line_segment([tip, pos2(center.x - 2.5 * s, center.y + 5.0)], stroke);
}

/// A month calendar. The chevrons change the month and a click picks a day;
/// days before `today` cannot be picked, and the calendar does not go back
/// past this month.
fn calendar(
    ui: &mut egui::Ui,
    month: &mut chrono::NaiveDate,
    date: &mut chrono::NaiveDate,
    today: chrono::NaiveDate,
) {
    use chrono::Datelike;
    let c = theme::p();
    let width = ui.available_width();
    let cell = width / 7.0;
    const NAV: f32 = 28.0;

    // Month and year between the two chevrons.
    let (head, _) = ui.allocate_exact_size(vec2(width, NAV), Sense::hover());
    let index = usize::try_from(month.month0()).unwrap_or(0);
    ui.painter().text(
        head.center(),
        egui::Align2::CENTER_CENTER,
        tf("{0} {1}", &[&t(MONTHS[index]), &month.year()]),
        theme::semibold(theme::size::CALLOUT),
        c.text,
    );
    let this_month = first_of_month(today);
    for dir in [-1, 1] {
        let rect = if dir < 0 {
            egui::Rect::from_min_size(head.min, vec2(NAV, NAV))
        } else {
            egui::Rect::from_min_size(pos2(head.right() - NAV, head.top()), vec2(NAV, NAV))
        };
        let enabled = dir > 0 || *month > this_month;
        let sense = if enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let resp = ui.interact(rect, ui.scope_id().with(("reminder-month", dir)), sense);
        if enabled && resp.hovered() {
            ui.painter()
                .circle_filled(rect.center(), NAV / 2.0 - 1.0, c.card_hover);
        }
        let color = if !enabled {
            c.border_active
        } else if resp.hovered() {
            c.text
        } else {
            c.text_muted
        };
        chevron(ui.painter(), rect.center(), dir, color);
        if enabled
            && resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
        {
            let moved = if dir < 0 {
                month.checked_sub_months(chrono::Months::new(1))
            } else {
                month.checked_add_months(chrono::Months::new(1))
            };
            *month = moved.unwrap_or(*month);
        }
    }

    // Weekday headings.
    let (row, _) = ui.allocate_exact_size(vec2(width, 20.0), Sense::hover());
    for (i, wd) in WEEKDAYS.into_iter().enumerate() {
        let x = row.left() + cell * (i as f32 + 0.5);
        ui.painter().text(
            pos2(x, row.center().y),
            egui::Align2::CENTER_CENTER,
            t(wd),
            theme::regular(theme::size::CAPTION),
            c.text_muted,
        );
    }

    // The days, one row per week.
    const DAY: f32 = 28.0;
    for week in month_grid(*month).chunks(7) {
        let (row, _) = ui.allocate_exact_size(vec2(width, DAY), Sense::hover());
        for (i, day) in week.iter().enumerate() {
            let center = pos2(row.left() + cell * (i as f32 + 0.5), row.center().y);
            let rect = egui::Rect::from_center_size(center, vec2(cell.min(DAY), DAY));
            let past = *day < today;
            let sense = if past { Sense::hover() } else { Sense::click() };
            let resp = ui.interact(rect, ui.scope_id().with(("reminder-day", *day)), sense);
            let selected = *day == *date;
            let radius = DAY / 2.0 - 1.0;
            if selected {
                ui.painter().circle_filled(center, radius, c.ink);
            } else if !past && resp.hovered() {
                ui.painter().circle_filled(center, radius, c.card_hover);
            }
            if *day == today && !selected {
                ui.painter()
                    .circle_stroke(center, radius, Stroke::new(1.5, c.accent));
            }
            let color = if selected {
                c.on_ink
            } else if past {
                c.border_active
            } else if day.month() != month.month() {
                c.text_muted
            } else {
                c.text
            };
            let font = if selected || *day == today {
                theme::semibold(theme::size::SECONDARY)
            } else {
                theme::regular(theme::size::SECONDARY)
            };
            ui.painter().text(
                center,
                egui::Align2::CENTER_CENTER,
                day.day().to_string(),
                font,
                color,
            );
            if !past
                && resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
            {
                *date = *day;
                if day.month() != month.month() {
                    *month = first_of_month(*day);
                }
            }
        }
    }
}

/// What the user asked for this frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    Choose(Uuid),
    TogglePin(Uuid),
    /// Already confirmed when the entry is pinned.
    Delete(Uuid),
    /// Open this image entry in the zoomable preview window.
    PreviewImage(Uuid),
    /// Open the editor pre-filled with this text entry for editing.
    EditEntry(Uuid),
    /// Save an edited entry (from the editor opened by `EditEntry`).
    UpdateEntry(Uuid, String),
    AddManual(String),
    /// Create (`id` None) or update a note.
    SaveNote {
        id: Option<Uuid>,
        title: String,
        text: String,
    },
    TogglePinNote(Uuid),
    /// Always confirmed first: notes are the user's own writing.
    DeleteNote(Uuid),
    /// Put the note's text on the clipboard (and paste, like Choose).
    CopyNote(Uuid),
    /// Open the note editor window on a note, or on a new note (None).
    OpenNote(Option<Uuid>),
    /// Make a new note from a text entry and open it in the editor.
    NoteFromEntry(Uuid),
    /// Set (Some) or clear (None) a note's reminder, repeating or once.
    SetReminder(Uuid, Option<chrono::DateTime<Utc>>, Option<RepeatEvery>),
    /// Set (Some) or clear (None) a note's color.
    SetNoteColor(Uuid, Option<NoteColor>),
    /// Replace a note's labels.
    SetNoteLabels(Uuid, Vec<String>),
    /// Archive (true) or unarchive a note.
    SetNoteArchived(Uuid, bool),
    /// Paste (or copy) a text entry or note changed as picked.
    PasteAs(PasteTarget, PasteAs),
    /// Paste these text entries as one block, one per line, in this order.
    PasteMerged(Vec<Uuid>),
    Close,
    Settings(SettingsAction),
}

/// Read-only inputs for one frame.
pub struct PopupData<'a> {
    pub store: &'a Store,
    pub notes: &'a NoteStore,
    pub start_with_windows: Option<bool>,
    /// Shown in the footer, e.g. "Ctrl+Shift+V".
    pub popup_hotkey: String,
    /// Language Windows asks for (Settings → Appearance shows it).
    pub system_language: crate::i18n::Lang,
    /// Entry IDs that are currently being processed by background OCR.
    pub ocr_pending: &'a std::collections::HashSet<uuid::Uuid>,
    /// Choosing an item pastes it into the previous app (else it is only
    /// copied).
    pub auto_paste: bool,
    /// The window stays open above other apps (the header's pin).
    pub keep_on_top: bool,
}

/// The row whose hover preview is shown (or about to be, after the delay).
struct HoverPreview {
    id: Uuid,
    /// The row's rectangle this frame; the preview is attached to it.
    row: egui::Rect,
    since: Instant,
    /// Another preview was showing a moment ago: this one skips the wait
    /// and the fade, so moving down the list reads each row at once.
    instant: bool,
    /// When the card first appeared (after the wait), for its scale-in.
    shown: Option<Instant>,
}

/// The color and labels menu of a note, under its tag button. Changes
/// apply as they are made.
struct LabelMenu {
    id: Uuid,
    anchor: egui::Rect,
    color: Option<NoteColor>,
    labels: Vec<String>,
    /// The "New label" field.
    input: String,
    focus_input: bool,
    shown_at: Option<f64>,
}

/// What a note row's hover button does.
#[derive(Clone)]
enum RowButton {
    Act(UiAction),
    Reminder,
    Labels,
}

pub struct PopupUi {
    pub view: View,
    /// Active list tab; kept while the app runs, so the popup reopens on it.
    pub tab: Tab,
    pub query: String,
    pub selected: usize,
    pub editor: String,
    /// When set, the editor is editing an existing entry instead of adding.
    pub editing_id: Option<Uuid>,
    pub settings_panel: SettingsPanel,
    pub about: About,
    focus_search: bool,
    /// Put the search cursor at the end on the next frame (after a filter
    /// chip rewrote the query).
    search_cursor_end: bool,
    pub focus_editor: bool,
    /// Note editor: the title field (the body uses `editor`), and the note
    /// being edited (None = a new note).
    note_title: String,
    editing_note: Option<Uuid>,
    /// The note editor was opened by the quick-note hotkey: leaving it
    /// closes the popup instead of showing the list.
    quick_note: bool,
    /// The reminder menu of a note, under the button that opened it.
    reminder_menu: Option<ReminderMenu>,
    /// The color and labels menu of a note.
    label_menu: Option<LabelMenu>,
    /// The "Paste as" menu of a text entry or note.
    paste_menu: Option<PasteMenu>,
    /// The selected row's rectangle last frame (the keyboard's anchor).
    selected_rect: Option<egui::Rect>,
    scroll_to_selected: bool,
    /// The latest delete, still undoable.
    removal: Option<Removal>,
    /// Deletes whose Undo ran out (or was replaced): carried out next frame.
    finished_removals: Vec<UiAction>,
    status: Option<(String, Instant)>,
    select_id_after_refresh: Option<Uuid>,
    // Rows for the active tab (or the search), keyed by (history
    // generation, notes generation, query, tab, archived view), plus every
    // tab's count.
    cache_key: Option<(u64, u64, String, Tab, bool, Option<PendingDelete>)>,
    cache: Vec<Row>,
    /// Text entries picked to paste together, in the order they were
    /// picked. While any are picked the list shows a check circle on each
    /// text row and a plain click picks or unpicks.
    marked: Vec<Uuid>,
    tab_counts: [usize; 3],
    /// The Notes tab shows archived notes instead of the others.
    show_archived: bool,
    archived_count: usize,
    // Hover preview of a text row, and where it was drawn last frame.
    preview: Option<HoverPreview>,
    preview_rect: Option<egui::Rect>,
    /// When a preview was last on screen (see [`PREVIEW_WARM`]).
    preview_seen: Option<Instant>,
    /// Quick Look (Ctrl+Y, ⌘Y on macOS): the selected copy or note in a
    /// large card over the list. It follows the selection.
    quick_look: bool,
    /// When the list last scrolled: its scroll bar shows only for a moment
    /// after that, like macOS overlay scroll bars.
    scrolled_at: Option<Instant>,
    // Thumbnail textures by image file name (None = failed to load).
    thumbs: HashMap<String, Option<egui::TextureHandle>>,
    // CopyThat logo for the header, with the mode it was loaded for.
    logo: Option<(bool, egui::TextureHandle)>,
    // Motion: when the current view and screen (view and tab) appeared.
    // None replays the motion on the next frame.
    view_shown: Option<(View, f64)>,
    screen_shown: Option<((View, Tab), f64)>,
    /// The last input was a key rather than a click: what it changes
    /// appears at once, with no motion.
    keyboard_last: bool,
    /// The logo is on its way to or from the icon (see `dock.rs`), which
    /// draws it.
    pub logo_away: bool,
}

impl PopupUi {
    pub fn new(panel: SettingsPanel) -> Self {
        Self {
            view: View::List,
            tab: Tab::default(),
            query: String::new(),
            selected: 0,
            editor: String::new(),
            editing_id: None,
            settings_panel: panel,
            about: About::default(),
            focus_search: false,
            search_cursor_end: false,
            focus_editor: false,
            note_title: String::new(),
            editing_note: None,
            quick_note: false,
            reminder_menu: None,
            label_menu: None,
            paste_menu: None,
            selected_rect: None,
            scroll_to_selected: false,
            removal: None,
            finished_removals: Vec::new(),
            status: None,
            select_id_after_refresh: None,
            cache_key: None,
            cache: Vec::new(),
            marked: Vec::new(),
            tab_counts: [0; 3],
            show_archived: false,
            archived_count: 0,
            preview: None,
            preview_rect: None,
            preview_seen: None,
            quick_look: false,
            scrolled_at: None,
            thumbs: HashMap::new(),
            logo: None,
            view_shown: None,
            screen_shown: None,
            keyboard_last: false,
            logo_away: false,
        }
    }

    /// Reset transient state when the popup opens.
    pub fn on_open(&mut self, view: View) {
        self.view = view;
        self.query.clear();
        self.selected = 0;
        self.scroll_to_selected = true;
        self.focus_search = view == View::List;
        self.focus_editor = view == View::AddEntry;
        self.about.open = false;
        self.editing_id = None;
        self.quick_note = false;
        self.reminder_menu = None;
        self.label_menu = None;
        self.paste_menu = None;
        self.show_archived = false;
        self.marked.clear();
        self.close_preview();
        // It opens from a hotkey many times a day, so it shows at once,
        // like whatever the hotkey opened it on.
        self.keyboard_last = true;
        self.view_shown = None;
        self.screen_shown = None;
    }

    /// Quick-note hotkey: straight into a new note; Esc or Save keeps it and
    /// closes the popup.
    pub fn start_quick_note(&mut self) {
        self.tab = Tab::Notes;
        self.open_note_editor(None);
        self.quick_note = true;
    }

    pub fn set_status(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), Instant::now()));
    }

    /// Keep the selection on this entry after the list changes (pin moves it).
    pub fn select_after_refresh(&mut self, id: Uuid) {
        self.select_id_after_refresh = Some(id);
    }

    /// Drop textures for images that no longer exist in the store.
    fn prune_thumbs(&mut self, store: &Store) {
        if self.thumbs.len() > store.entries.len() + 32 {
            let live = store.referenced_image_files();
            self.thumbs.retain(|k, _| live.contains(k));
        }
    }

    /// A search looks through every tab at once (grouped by section) instead
    /// of only the active one.
    /// A note's reminder or label menu, or a "Paste as" menu, is open.
    fn menu_open(&self) -> bool {
        self.reminder_menu.is_some() || self.label_menu.is_some() || self.paste_menu.is_some()
    }

    fn searching(&self) -> bool {
        !self.query.trim().is_empty()
    }

    /// Switch the list to another tab and put the cursor back in the search.
    /// Picking a tab while searching leaves the search for that tab.
    pub fn set_tab(&mut self, tab: Tab) {
        if self.tab != tab || self.searching() {
            if self.tab != tab {
                self.show_archived = false;
            }
            self.tab = tab;
            self.query.clear();
            self.selected = 0;
            self.close_preview();
        }
        self.scroll_to_selected = true;
        self.focus_search = true;
    }

    /// Build the rows for the active tab, or for a search (which spans all
    /// tabs: notes, then pinned entries, then history), and every tab's count.
    fn refresh_cache(&mut self, store: &Store, notes: &NoteStore) {
        let key = (
            store.generation(),
            notes.generation(),
            self.query.clone(),
            self.tab,
            self.show_archived,
            self.removal.as_ref().map(|r| r.target),
        );
        if self.cache_key.as_ref() == Some(&key) {
            return;
        }
        // A deleted row is hidden at once, while its Undo is still on.
        let hidden = key.5;
        let mut entries = store::filter_indices(&store.entries, &self.query);
        entries.retain(|&i| hidden != Some(PendingDelete::Entry(store.entries[i].id)));
        let mut note_hits = notes::filter_notes(&notes.notes, &self.query);
        note_hits.retain(|&i| hidden != Some(PendingDelete::Note(notes.notes[i].id)));
        let archived = |i: usize| notes.notes[i].archived;
        let pinned_notes = note_hits
            .iter()
            .filter(|&&i| notes.notes[i].pinned && !archived(i));
        self.archived_count = notes.notes.iter().filter(|n| n.archived).count();
        let count = |tab: Tab| {
            entries
                .iter()
                .filter(|&&i| tab.shows(&store.entries[i]))
                .count()
        };
        self.tab_counts = [
            count(Tab::History),
            count(Tab::Pinned) + pinned_notes.clone().count(),
            note_hits.iter().filter(|&&i| !archived(i)).count(),
        ];
        let show_archived = self.show_archived;

        let entry_rows = |tab: Option<Tab>| {
            entries
                .iter()
                .filter(move |&&i| tab.is_none_or(|t| t.shows(&store.entries[i])))
                .map(|&i| Row::Entry(i))
        };
        self.cache = if self.searching() {
            note_hits
                .iter()
                .map(|&i| Row::Note(i))
                .chain(entry_rows(None))
                .collect()
        } else {
            match self.tab {
                Tab::History => entry_rows(Some(Tab::History)).collect(),
                Tab::Pinned => pinned_notes
                    .map(|&i| Row::Note(i))
                    .chain(entry_rows(Some(Tab::Pinned)))
                    .collect(),
                Tab::Notes => note_hits
                    .iter()
                    .filter(|&&i| archived(i) == show_archived)
                    .map(|&i| Row::Note(i))
                    .collect(),
            }
        };
        self.cache_key = Some(key);
        if let Some(id) = self.select_id_after_refresh.take()
            && let Some(pos) = self
                .cache
                .iter()
                .position(|&r| row_id(r, store, notes) == Some(id))
        {
            self.selected = pos;
            self.scroll_to_selected = true;
        }
        if self.selected >= self.cache.len() {
            self.selected = self.cache.len().saturating_sub(1);
        }
        self.prune_thumbs(store);
    }

    fn selected_row(&self) -> Option<Row> {
        self.cache.get(self.selected).copied()
    }

    /// Open the note editor on a new, empty note.
    pub fn start_new_note(&mut self) {
        self.open_note_editor(None);
    }

    /// Open the in-popup plain-text note editor on `note`, or on a new note.
    /// The note editor window is the normal way to write notes; this is the
    /// fallback when that window cannot be opened.
    pub fn open_note_editor(&mut self, note: Option<&Note>) {
        self.editing_note = note.map(|n| n.id);
        self.note_title = note.map(|n| n.title.clone()).unwrap_or_default();
        self.editor = note.map(|n| n.text.clone()).unwrap_or_default();
        self.view = View::NoteEditor;
        self.focus_editor = true;
        self.close_preview();
    }

    /// The note being written, if the note editor is open, as a save
    /// action. Used when leaving the editor any way other than Cancel, and
    /// when the popup hides, so typed text is never lost.
    pub fn take_note_draft(&mut self) -> Option<UiAction> {
        if self.view != View::NoteEditor {
            return None;
        }
        self.view = View::List;
        Some(UiAction::SaveNote {
            id: self.editing_note.take(),
            title: std::mem::take(&mut self.note_title),
            text: std::mem::take(&mut self.editor),
        })
    }

    /// Draw the popup and return the actions for this frame.
    pub fn show(&mut self, ui: &mut egui::Ui, data: &PopupData<'_>) -> Vec<UiAction> {
        let ctx = ui.ctx().clone();
        let mut actions = Vec::new();
        // The preview window is drawn by the list and the Storage page;
        // leaving either any way (header buttons, tray, editing) closes it.
        let same_view = self.view_shown.is_some_and(|(v, _)| v == self.view);
        let draws_preview = match self.view {
            View::List => true,
            View::Settings => self.settings_panel.page == crate::settings::SettingsPage::Storage,
            _ => false,
        };
        if !(same_view && draws_preview) {
            self.settings_panel.close_preview();
        }
        self.refresh_cache(data.store, data.notes);
        self.note_input_kind(&ctx);
        self.handle_keys(&ctx, data, &mut actions);

        // Motion: the popup itself appears at once (it opens from a hotkey
        // many times a day). After a click, a new view fades in below the
        // header, and a new tab's list fades in and rises 6 px into place
        // while the tab bar's ink block slides over, all on one spring so
        // they arrive together. New content starts partly visible, so there
        // is never an empty frame. After a key, view changes happen at once;
        // tab switches still move.
        let start = motion_start(&ctx, self.keyboard_last);
        // A tab switch within the list keeps its motion even from the keyboard.
        let tab_start = if self.view_shown.is_some_and(|(v, _)| v == self.view) {
            motion_start(&ctx, false)
        } else {
            start
        };
        let view_at = since_changed(&mut self.view_shown, self.view, start);
        let screen_at = since_changed(&mut self.screen_shown, (self.view, self.tab), tab_start);
        let e_view = theme::settle_since(&ctx, view_at);
        let e_screen = theme::settle_since(&ctx, screen_at);

        self.header(ui, data.keep_on_top, &mut actions);
        ui.multiply_opacity(theme::fade_in(e_view));
        ui.add_space(4.0);
        if self.view == View::List {
            self.tab_bar(ui);
            ui.add_space(4.0);
            if self.searching() {
                self.filter_chips(ui);
                ui.add_space(4.0);
            }
        }
        // Already faded by `e_view` when the whole view is new.
        ui.multiply_opacity(if e_view < 1.0 {
            1.0
        } else {
            theme::fade_in(e_screen)
        });
        ui.add_space(theme::travel(6.0, e_screen));
        self.status_lines(ui, data, &mut actions);
        match self.view {
            View::List => self.list(ui, data, &mut actions),
            View::AddEntry => self.editor_view(ui, &mut actions),
            View::NoteEditor => self.note_editor_view(ui, &mut actions),
            View::Settings => {
                let on_storage = self.settings_panel.page == crate::settings::SettingsPage::Storage;
                let panel_data = PanelData {
                    settings: &data.store.settings,
                    start_with_windows: data.start_with_windows,
                    storage_used: data.store.total_bytes(),
                    entry_count: data.store.entries.len(),
                    system_language: data.system_language,
                    disk_usage: on_storage.then(|| store::disk_usage(data.store)),
                    large_files: on_storage.then(|| store::scan_large_files(data.store, 10)),
                    images_dir: data.store.images_dir(),
                    recent_apps: if self.settings_panel.page
                        == crate::settings::SettingsPage::Capture
                    {
                        data.store.recent_source_apps(12)
                    } else {
                        Vec::new()
                    },
                };
                let h = ui.available_height() - FOOTER_H;
                ui.allocate_ui(vec2(ui.available_width(), h), |ui| {
                    for a in self.settings_panel.show(ui, &panel_data) {
                        actions.push(UiAction::Settings(a));
                    }
                });
            }
        }
        self.footer(ui, data);
        if self.view == View::List {
            self.reminder_menu_ui(&ctx, &mut actions);
            self.label_menu_ui(&ctx, data, &mut actions);
            self.paste_menu_ui(&ctx, data, &mut actions);
            self.image_preview(&ctx, data);
        } else {
            self.reminder_menu = None;
            self.label_menu = None;
            self.paste_menu = None;
        }
        self.about.show(&ctx);
        actions.append(&mut self.finished_removals);
        actions
    }

    /// The preview window of an image opened from its row. Its Delete can be
    /// undone, like the row's own.
    fn image_preview(&mut self, ctx: &egui::Context, data: &PopupData<'_>) {
        let mut actions = Vec::new();
        self.settings_panel.preview_window(ctx, &mut actions);
        for a in actions {
            if let SettingsAction::DeleteStorageFile(name) = a
                && let Some(e) = data
                    .store
                    .entries
                    .iter()
                    .find(|e| e.image_file.as_deref() == Some(&name))
            {
                self.start_removal(PendingDelete::Entry(e.id), row_title(e));
            }
        }
    }

    /// Delete an entry or note the undoable way: hide it now, show the Undo
    /// toast, and remove it for good when that runs out. An earlier delete
    /// still waiting is carried out now, so only the latest can be undone.
    fn start_removal(&mut self, target: PendingDelete, title: String) {
        if let Some(prev) = self.removal.take() {
            self.finished_removals.push(prev.target.action());
        }
        self.removal = Some(Removal {
            target,
            title,
            left: UNDO_TTL,
            ticked: Instant::now(),
        });
        self.status = None;
        self.close_preview();
    }

    /// Bring the latest deleted entry or note back.
    fn undo_removal(&mut self) {
        if let Some(r) = self.removal.take() {
            let id = match r.target {
                PendingDelete::Entry(id) | PendingDelete::Note(id) => id,
            };
            self.select_id_after_refresh = Some(id);
            self.scroll_to_selected = true;
            self.set_status(t("Restored"));
        }
    }

    /// The delete still waiting on its Undo, to carry out now: the popup is
    /// closing (or the app quitting), and Undo goes with it.
    pub fn take_removal(&mut self) -> Option<UiAction> {
        self.removal.take().map(|r| r.target.action())
    }

    /// The reminder menu under the bell: presets, a custom timer and
    /// removal, and a second page to pick a date and time.
    fn reminder_menu_ui(&mut self, ctx: &egui::Context, out: &mut Vec<UiAction>) {
        let keyed = self.keyboard_last;
        let Some(menu) = &mut self.reminder_menu else {
            return;
        };
        let c = theme::p();
        // The calendar needs room for seven day columns.
        let w: f32 = match menu.page {
            ReminderPage::Presets => 200.0,
            ReminderPage::Picker => 252.0,
        };
        let mut chosen: Option<Option<chrono::DateTime<Utc>>> = None;
        // Only the picker sets a repeat; presets and the timer are once.
        let mut chosen_repeat: Option<RepeatEvery> = None;
        // Fades in and grows from the bell (at once after a key).
        let since = *menu
            .shown_at
            .get_or_insert_with(|| motion_start(ctx, keyed));
        let e = theme::ease_since(ctx, since, theme::MOTION_SECS);
        let area = egui::Area::new(egui::Id::unique("copythat-reminder-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(menu.anchor.right() - w, menu.anchor.bottom() + 4.0))
            .constrain(true)
            .fade_in(false)
            .show(ctx, |ui| {
                ui.multiply_opacity(theme::fade_in(e));
                egui::Frame::new()
                    .fill(c.surface)
                    .stroke(Stroke::new(1.0, c.border_strong))
                    .corner_radius(CornerRadius::same(theme::panel_radius()))
                    .inner_margin(egui::Margin::same(8))
                    .shadow(theme::shadow(&c))
                    .show(ui, |ui| {
                        ui.set_width(w - 16.0);
                        let now = Utc::now();
                        let item = |ui: &mut egui::Ui, label: &str| {
                            ui.add(
                                theme::secondary_button(label)
                                    .min_size(vec2(ui.available_width(), 28.0)),
                            )
                            .clicked()
                        };
                        match menu.page {
                            ReminderPage::Presets => {
                                ui.label(
                                    egui::RichText::new(t("Remind me"))
                                        .font(theme::semibold(theme::size::CALLOUT))
                                        .color(c.text),
                                );
                                if menu.has_reminder
                                    && let Some(r) = menu.repeat
                                {
                                    theme::muted(ui, tf("Repeats: {0}", &[&t(r.name())]));
                                }
                                ui.add_space(2.0);
                                for mins in [10, 30] {
                                    if item(ui, &tf("In {0} min", &[&mins])) {
                                        chosen = Some(Some(now + chrono::Duration::minutes(mins)));
                                    }
                                }
                                if item(ui, t("In 1 hour")) {
                                    chosen = Some(Some(now + chrono::Duration::hours(1)));
                                }
                                if let Some(at) = local_at(1, 9, 0)
                                    && item(ui, t("Tomorrow at 9:00"))
                                {
                                    chosen = Some(Some(at));
                                }
                                if item(ui, t("Pick a date and time")) {
                                    menu.page = ReminderPage::Picker;
                                    menu.shown_at = None;
                                }
                                ui.add_space(4.0);
                                ui.label(
                                    egui::RichText::new(t("Timer (minutes)"))
                                        .font(theme::regular(theme::size::SECONDARY))
                                        .color(c.text_muted),
                                );
                                ui.horizontal_top(|ui| {
                                    // The app's stepper, as in Settings and
                                    // the date picker.
                                    let mut minutes = u64::from(menu.minutes);
                                    ui.allocate_ui_with_layout(
                                        vec2(88.0, 30.0),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| {
                                            theme::spinner(
                                                ui,
                                                "reminder-timer",
                                                &mut minutes,
                                                1..=1440,
                                                5,
                                                "",
                                            )
                                        },
                                    );
                                    menu.minutes = u32::try_from(minutes).unwrap_or(1440);
                                    let h = ui.min_rect().height().max(28.0);
                                    let start = theme::primary_button(t("Start"))
                                        .min_size(vec2(ui.available_width(), h));
                                    if ui.add(start).clicked() {
                                        chosen = Some(Some(
                                            now + chrono::Duration::minutes(i64::from(
                                                menu.minutes,
                                            )),
                                        ));
                                    }
                                });
                                if menu.has_reminder {
                                    ui.add_space(4.0);
                                    if item(ui, t("Remove reminder")) {
                                        chosen = Some(None);
                                    }
                                }
                            }
                            ReminderPage::Picker => {
                                // Back to the presets, then the page title.
                                ui.horizontal(|ui| {
                                    let (rect, resp) =
                                        ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                                    let resp = resp
                                        .on_hover_text(t("Back"))
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if resp.hovered() {
                                        ui.painter().circle_filled(
                                            rect.center(),
                                            11.0,
                                            c.card_hover,
                                        );
                                    }
                                    chevron(ui.painter(), rect.center(), -1, c.text);
                                    if resp.clicked() {
                                        menu.page = ReminderPage::Presets;
                                        menu.shown_at = None;
                                    }
                                    ui.label(
                                        egui::RichText::new(t("Date and time"))
                                            .font(theme::semibold(theme::size::CALLOUT))
                                            .color(c.text),
                                    );
                                });
                                ui.add_space(2.0);
                                let today = chrono::Local::now().date_naive();
                                calendar(ui, &mut menu.month, &mut menu.date, today);
                                ui.add_space(6.0);

                                // Hour and minute, 24-hour like the rest of the app.
                                let half = (ui.available_width() - 8.0) / 2.0;
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    for (label, salt, value, max, step) in [
                                        (t("Hour"), "reminder-hour", &mut menu.hour, 23, 1),
                                        (t("Minute"), "reminder-minute", &mut menu.minute, 59, 5),
                                    ] {
                                        ui.allocate_ui(vec2(half, 52.0), |ui| {
                                            ui.vertical(|ui| {
                                                ui.label(
                                                    egui::RichText::new(label)
                                                        .font(theme::regular(
                                                            theme::size::SECONDARY,
                                                        ))
                                                        .color(c.text_muted),
                                                );
                                                theme::clock_spinner(
                                                    ui,
                                                    salt,
                                                    value,
                                                    0..=max,
                                                    step,
                                                    2,
                                                );
                                            });
                                        });
                                    }
                                });
                                ui.add_space(6.0);
                                ui.label(
                                    egui::RichText::new(t("Repeat"))
                                        .font(theme::regular(theme::size::SECONDARY))
                                        .color(c.text_muted),
                                );
                                ui.add_space(2.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                                    let choices =
                                        std::iter::once(None).chain(RepeatEvery::ALL.map(Some));
                                    for choice in choices {
                                        let name = choice.map_or(t("Once"), |r| t(r.name()));
                                        if label_chip(ui, name, menu.repeat == choice, true) {
                                            menu.repeat = choice;
                                        }
                                    }
                                });
                                ui.add_space(6.0);

                                // What will be set; red and not settable once it has passed.
                                let picked = menu.picked().filter(|at| *at > now);
                                let summary = match (menu.picked(), menu.repeat) {
                                    (Some(at), None) => {
                                        tf("Reminder {0}", &[&store::clock_time(at)])
                                    }
                                    (Some(at), Some(r)) => format!(
                                        "{} · {}",
                                        tf("Reminder {0}", &[&store::clock_time(at)]),
                                        t(r.name())
                                    ),
                                    (None, _) => t("Date and time").to_string(),
                                };
                                ui.label(
                                    egui::RichText::new(summary)
                                        .font(theme::regular(theme::size::SECONDARY))
                                        .color(if picked.is_some() { c.text } else { c.err }),
                                );
                                ui.add_space(2.0);
                                let set = theme::primary_button(t("Set"))
                                    .min_size(vec2(ui.available_width(), 28.0));
                                let clicked = ui
                                    .vertical_centered_justified(|ui| {
                                        ui.add_enabled(picked.is_some(), set).clicked()
                                    })
                                    .inner;
                                if clicked {
                                    chosen = Some(picked);
                                    chosen_repeat = menu.repeat;
                                }
                            }
                        }
                    });
            });
        theme::grow_layer(
            ctx,
            area.response.layer_id,
            area.response.rect,
            menu.anchor.center(),
            e,
        );
        let anchor = menu.anchor;
        let id = menu.id;
        let clicked_outside = ctx.input(|i| {
            i.pointer.any_click()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| !area.response.rect.contains(p) && !anchor.contains(p))
        });
        if let Some(at) = chosen {
            out.push(UiAction::SetReminder(id, at, chosen_repeat));
            self.reminder_menu = None;
        } else if clicked_outside {
            self.reminder_menu = None;
        }
    }

    /// The color and labels menu under a note's tag button: a row of
    /// swatches, the labels in use as chips to toggle, and a field for a new
    /// label. Each change is applied at once.
    fn label_menu_ui(
        &mut self,
        ctx: &egui::Context,
        data: &PopupData<'_>,
        out: &mut Vec<UiAction>,
    ) {
        let keyed = self.keyboard_last;
        let Some(menu) = &mut self.label_menu else {
            return;
        };
        let c = theme::p();
        let w: f32 = 248.0;
        let since = *menu
            .shown_at
            .get_or_insert_with(|| motion_start(ctx, keyed));
        let e = theme::ease_since(ctx, since, theme::MOTION_SECS);
        // Labels used on any note, plus ones just added to this note.
        let mut all = data.notes.all_labels();
        for l in &menu.labels {
            if !all.iter().any(|a| a.to_lowercase() == l.to_lowercase()) {
                all.push(l.clone());
            }
        }
        let mut color_changed = false;
        let mut labels_changed = false;
        let area = egui::Area::new(egui::Id::unique("copythat-label-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(menu.anchor.right() - w, menu.anchor.bottom() + 4.0))
            .constrain(true)
            .fade_in(false)
            .show(ctx, |ui| {
                ui.multiply_opacity(theme::fade_in(e));
                egui::Frame::new()
                    .fill(c.surface)
                    .stroke(Stroke::new(1.0, c.border_strong))
                    .corner_radius(CornerRadius::same(theme::panel_radius()))
                    .inner_margin(egui::Margin::same(10))
                    .shadow(theme::shadow(&c))
                    .show(ui, |ui| {
                        ui.set_width(w - 20.0);
                        let heading = |ui: &mut egui::Ui, text: &str| {
                            ui.label(
                                RichText::new(text)
                                    .font(theme::semibold(theme::size::CALLOUT))
                                    .color(c.text),
                            );
                        };
                        heading(ui, t("Color"));
                        ui.add_space(4.0);
                        // "No color" first, then the six colors.
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let choices = std::iter::once(None).chain(NoteColor::ALL.map(Some));
                            for choice in choices {
                                let (r, resp) =
                                    ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                                let resp = resp
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(match choice {
                                        Some(col) => t(col.name()),
                                        None => t("No color"),
                                    });
                                let p = ui.painter();
                                match choice {
                                    Some(col) => {
                                        p.circle_filled(r.center(), 9.0, theme::note_color(col));
                                    }
                                    None => {
                                        p.circle_stroke(
                                            r.center(),
                                            8.5,
                                            Stroke::new(1.2, c.border_active),
                                        );
                                        let d = 5.5;
                                        p.line_segment(
                                            [r.center() + vec2(-d, d), r.center() + vec2(d, -d)],
                                            Stroke::new(1.2, c.border_active),
                                        );
                                    }
                                }
                                if menu.color == choice {
                                    p.circle_stroke(r.center(), 11.5, Stroke::new(1.6, c.ink));
                                } else if resp.hovered() {
                                    p.circle_stroke(
                                        r.center(),
                                        11.5,
                                        Stroke::new(1.0, c.border_active),
                                    );
                                }
                                if resp.clicked() && menu.color != choice {
                                    menu.color = choice;
                                    color_changed = true;
                                }
                            }
                        });
                        ui.add_space(8.0);
                        heading(ui, t("Labels"));
                        ui.add_space(4.0);
                        if all.is_empty() {
                            theme::muted(ui, t("No labels yet."));
                        } else {
                            let full = menu.labels.len() >= notes::MAX_LABELS;
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                                for label in &all {
                                    let on = menu
                                        .labels
                                        .iter()
                                        .any(|l| l.to_lowercase() == label.to_lowercase());
                                    if label_chip(ui, label, on, on || !full) {
                                        if on {
                                            menu.labels.retain(|l| {
                                                l.to_lowercase() != label.to_lowercase()
                                            });
                                        } else {
                                            menu.labels.push(label.clone());
                                        }
                                        labels_changed = true;
                                    }
                                }
                            });
                        }
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            let add_w = 56.0;
                            let field = ui.add(
                                egui::TextEdit::singleline(&mut menu.input)
                                    .desired_width(ui.available_width() - add_w - 6.0)
                                    .margin(egui::Margin::symmetric(8, 6))
                                    .char_limit(notes::MAX_LABEL_CHARS)
                                    .hint_text(t("New label")),
                            );
                            if !menu.focus_input {
                                menu.focus_input = true;
                                field.request_focus();
                            }
                            let enter =
                                field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            let ready = notes::clean_label(&menu.input).is_some()
                                && menu.labels.len() < notes::MAX_LABELS;
                            let add = theme::primary_button(t("Add")).min_size(vec2(add_w, 30.0));
                            let clicked = ui.add_enabled(ready, add).clicked();
                            if ready && (clicked || enter) {
                                if let Some(l) = notes::clean_label(&menu.input) {
                                    // Re-adding a label in another case uses
                                    // the spelling already in use.
                                    let l = all
                                        .iter()
                                        .find(|a| a.to_lowercase() == l.to_lowercase())
                                        .cloned()
                                        .unwrap_or(l);
                                    if !menu
                                        .labels
                                        .iter()
                                        .any(|m| m.to_lowercase() == l.to_lowercase())
                                    {
                                        menu.labels.push(l);
                                        labels_changed = true;
                                    }
                                }
                                menu.input.clear();
                                field.request_focus();
                            }
                        });
                        if menu.labels.len() >= notes::MAX_LABELS {
                            theme::muted(
                                ui,
                                tf("A note can have up to {0} labels.", &[&notes::MAX_LABELS]),
                            );
                        }
                    });
            });
        theme::grow_layer(
            ctx,
            area.response.layer_id,
            area.response.rect,
            menu.anchor.center(),
            e,
        );
        let (anchor, id) = (menu.anchor, menu.id);
        if color_changed {
            out.push(UiAction::SetNoteColor(id, menu.color));
        }
        if labels_changed {
            out.push(UiAction::SetNoteLabels(id, menu.labels.clone()));
        }
        let clicked_outside = ctx.input(|i| {
            i.pointer.any_click()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| !area.response.rect.contains(p) && !anchor.contains(p))
        });
        if clicked_outside {
            self.label_menu = None;
        }
    }

    fn open_paste_menu(&mut self, target: PasteTarget, anchor: egui::Rect) {
        self.reminder_menu = None;
        self.label_menu = None;
        self.close_preview();
        self.paste_menu = Some(PasteMenu {
            target,
            anchor,
            shown_at: None,
        });
    }

    /// "Paste as" (or "Copy as" when auto-paste is off): the text entry or
    /// note changed one way, at the pointer or under the selected row.
    fn paste_menu_ui(
        &mut self,
        ctx: &egui::Context,
        data: &PopupData<'_>,
        out: &mut Vec<UiAction>,
    ) {
        let keyed = self.keyboard_last;
        let Some(menu) = &mut self.paste_menu else {
            return;
        };
        let (text, choices): (&str, &[PasteAs]) = match menu.target {
            PasteTarget::Entry(id) => match data.store.get(id) {
                Some(e) if e.kind == EntryKind::Text => (&e.text, &PasteAs::FOR_TEXT),
                _ => {
                    self.paste_menu = None;
                    return;
                }
            },
            PasteTarget::Note(id) => match data.notes.get(id) {
                Some(n) => (&n.text, &PasteAs::FOR_NOTES),
                None => {
                    self.paste_menu = None;
                    return;
                }
            },
        };
        let c = theme::p();
        let w: f32 = 200.0;
        let now = ctx.input(|i| i.time);
        let since = *menu
            .shown_at
            .get_or_insert_with(|| motion_start(ctx, keyed));
        let e = theme::ease_since(ctx, since, theme::MOTION_SECS);
        // From a right click the menu opens at the pointer; from the
        // keyboard it opens under the row, at its right edge.
        let pos = if menu.anchor.width() == 0.0 {
            pos2(menu.anchor.left() + 2.0, menu.anchor.top() + 2.0)
        } else {
            pos2(menu.anchor.right() - PAD_X - w, menu.anchor.bottom() + 4.0)
        };
        let mut chosen = None;
        let area = egui::Area::new(egui::Id::unique("copythat-paste-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .constrain(true)
            .fade_in(false)
            .show(ctx, |ui| {
                ui.multiply_opacity(theme::fade_in(e));
                egui::Frame::new()
                    .fill(c.surface)
                    .stroke(Stroke::new(1.0, c.border_strong))
                    .corner_radius(CornerRadius::same(theme::panel_radius()))
                    .inner_margin(egui::Margin::same(8))
                    .shadow(theme::shadow(&c))
                    .show(ui, |ui| {
                        ui.set_width(w - 16.0);
                        let title = if data.auto_paste {
                            t("Paste as")
                        } else {
                            t("Copy as")
                        };
                        ui.label(
                            RichText::new(title)
                                .font(theme::semibold(theme::size::CALLOUT))
                                .color(c.text),
                        );
                        ui.add_space(2.0);
                        for &how in choices {
                            // The tooltip shows the start of the result.
                            let preview = store::truncate_chars(&how.apply(text), 120);
                            let clicked = ui
                                .add(
                                    theme::secondary_button(t(how.name()))
                                        .min_size(vec2(ui.available_width(), 28.0)),
                                )
                                .on_hover_text(preview)
                                .clicked();
                            if clicked {
                                chosen = Some(how);
                            }
                        }
                    });
            });
        theme::grow_layer(
            ctx,
            area.response.layer_id,
            area.response.rect,
            menu.anchor.center(),
            e,
        );
        let target = menu.target;
        if let Some(how) = chosen {
            out.push(UiAction::PasteAs(target, how));
            self.paste_menu = None;
            return;
        }
        // Not on the frame it opened: that click is the one that opened it.
        let clicked_outside = now > since
            && ctx.input(|i| {
                i.pointer.any_click()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|p| !area.response.rect.contains(p))
            });
        if clicked_outside {
            self.paste_menu = None;
        }
    }

    // ---------------------------------------------------------- keyboard

    /// List keys are consumed before widgets see them, so the search box
    /// does not also react to Enter or the arrows.
    /// Remember whether the latest input was a key or a click, before the
    /// keys are handled (handling takes them out of the input).
    fn note_input_kind(&mut self, ctx: &egui::Context) {
        let (key, click) = ctx.input(|i| {
            (
                i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::Key { pressed: true, .. })),
                i.pointer.any_pressed(),
            )
        });
        if click {
            self.keyboard_last = false;
        } else if key {
            self.keyboard_last = true;
        }
    }

    fn handle_keys(&mut self, ctx: &egui::Context, data: &PopupData<'_>, out: &mut Vec<UiAction>) {
        if self.about.open || self.settings_panel.preview_open() {
            return; // the modal handles Esc itself
        }
        let esc = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));

        // A note menu takes the keyboard while it is open.
        if self.menu_open() {
            if esc {
                self.reminder_menu = None;
                self.label_menu = None;
                self.paste_menu = None;
            }
            return;
        }

        // Ctrl+Z (Cmd+Z) brings back the latest delete while its toast is
        // up, outside the text editors, which keep it for their own undo.
        if self.removal.is_some()
            && matches!(self.view, View::List | View::Settings)
            && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z))
        {
            self.undo_removal();
            return;
        }

        match self.view {
            View::AddEntry => {
                if esc {
                    self.back_to_list();
                } else if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)) {
                    self.save_editor(out);
                }
                return;
            }
            View::NoteEditor => {
                // Esc keeps the note too (like Ctrl+Enter); only Cancel
                // throws changes away.
                let save = esc || ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
                if save {
                    self.leave_note_editor(out);
                }
                return;
            }
            View::Settings => {
                if esc {
                    self.back_to_list();
                }
                return;
            }
            View::List => {}
        }
        if esc && self.quick_look {
            self.quick_look = false;
            // Esc also takes focus from the search field; give it back.
            self.focus_search = true;
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Y)) {
            self.quick_look = !self.quick_look && self.selected_card_id(data).is_some();
            if self.quick_look {
                self.preview = None;
                self.preview_rect = None;
            }
            return;
        }
        if esc && !self.marked.is_empty() {
            self.marked.clear();
            return;
        }
        if esc {
            out.push(UiAction::Close);
            return;
        }
        // Alt+1…9 (Option on macOS) pastes that row of the list at once.
        if let Some(n) = quick_paste_key(ctx) {
            match self.cache.get(n) {
                Some(Row::Entry(i)) => out.push(UiAction::Choose(data.store.entries[*i].id)),
                Some(Row::Note(i)) => out.push(UiAction::CopyNote(data.notes.notes[*i].id)),
                None => {}
            }
            return;
        }
        if let Some(tab) = tab_shortcut(ctx, self.tab) {
            self.set_tab(tab);
            return;
        }
        let len = self.cache.len();
        // Shift+Enter is taken first, so plain Enter does not also match it.
        let paste_as = ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Enter));
        // Shift+↑/↓ picks rows to paste together, like Shift-selecting.
        let (ext_down, ext_up) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::SHIFT, Key::ArrowDown),
                i.consume_key(Modifiers::SHIFT, Key::ArrowUp),
            )
        });
        if (ext_down || ext_up) && len > 0 {
            self.mark_row(self.selected, data, true);
            self.selected = if ext_down {
                (self.selected + 1).min(len - 1)
            } else {
                self.selected.saturating_sub(1)
            };
            self.mark_row(self.selected, data, true);
            self.scroll_to_selected = true;
            return;
        }
        let (down, up, enter, pin, delete, edit, to_note) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::COMMAND, Key::P),
                i.consume_key(Modifiers::NONE, Key::Delete),
                i.consume_key(Modifiers::COMMAND, Key::E),
                i.consume_key(Modifiers::COMMAND, Key::N),
            )
        });
        if down && len > 0 {
            self.selected = (self.selected + 1).min(len - 1);
            self.scroll_to_selected = true;
        }
        if up {
            self.selected = self.selected.saturating_sub(1);
            self.scroll_to_selected = true;
        }
        if paste_as && let Some(anchor) = self.selected_rect {
            let target = match self.selected_row() {
                Some(Row::Entry(i)) if data.store.entries[i].kind == EntryKind::Text => {
                    Some(PasteTarget::Entry(data.store.entries[i].id))
                }
                Some(Row::Note(i)) => Some(PasteTarget::Note(data.notes.notes[i].id)),
                _ => None,
            };
            if let Some(target) = target {
                self.open_paste_menu(target, anchor);
            }
            return;
        }
        if enter && !self.marked.is_empty() {
            out.push(UiAction::PasteMerged(self.marked.clone()));
            return;
        }
        match self.selected_row() {
            Some(Row::Entry(i)) => {
                let entry = &data.store.entries[i];
                let id = entry.id;
                if pin {
                    out.push(UiAction::TogglePin(id));
                    self.select_id_after_refresh = Some(id);
                }
                if delete {
                    // Undoable instead of asked first (F7).
                    let title = row_title(entry);
                    self.start_removal(PendingDelete::Entry(id), title);
                    return;
                }
                if edit && entry.kind == EntryKind::Text {
                    out.push(UiAction::EditEntry(id));
                }
                if to_note && entry.kind == EntryKind::Text {
                    out.push(UiAction::NoteFromEntry(id));
                }
                if enter {
                    out.push(UiAction::Choose(id));
                }
            }
            Some(Row::Note(i)) => {
                let note = &data.notes.notes[i];
                if pin {
                    out.push(UiAction::TogglePinNote(note.id));
                    self.select_id_after_refresh = Some(note.id);
                }
                if delete {
                    let (id, title) = (note.id, note_title(note));
                    self.start_removal(PendingDelete::Note(id), title);
                    return;
                }
                if edit || enter {
                    out.push(UiAction::OpenNote(Some(note.id)));
                }
            }
            None => {}
        }
    }

    /// Pick (`on`) or unpick the text entry on list row `row`. Notes and
    /// images cannot be pasted together, so they are left alone.
    fn mark_row(&mut self, row: usize, data: &PopupData<'_>, on: bool) {
        let Some(Row::Entry(i)) = self.cache.get(row) else {
            return;
        };
        let entry = &data.store.entries[*i];
        if entry.kind != EntryKind::Text {
            return;
        }
        let pos = self.marked.iter().position(|&id| id == entry.id);
        match (on, pos) {
            (true, None) => self.marked.push(entry.id),
            (false, Some(p)) => {
                self.marked.remove(p);
            }
            _ => {}
        }
    }

    fn is_marked(&self, row: usize, data: &PopupData<'_>) -> bool {
        matches!(self.cache.get(row), Some(Row::Entry(i))
            if self.marked.contains(&data.store.entries[*i].id))
    }

    /// A click on list row `row` with Ctrl/⌘ (or any click while rows are
    /// picked) picks or unpicks it; with Shift it picks every row from the
    /// current one to it. Returns false for a plain click.
    fn pick_click(&mut self, row: usize, data: &PopupData<'_>, mods: Modifiers) -> bool {
        if mods.shift {
            let (a, b) = if row < self.selected {
                (row, self.selected)
            } else {
                (self.selected, row)
            };
            for r in a..=b {
                self.mark_row(r, data, true);
            }
        } else if mods.command || !self.marked.is_empty() {
            let on = !self.is_marked(row, data);
            self.mark_row(row, data, on);
        } else {
            return false;
        }
        self.selected = row;
        true
    }

    fn back_to_list(&mut self) {
        self.view = View::List;
        self.focus_search = true;
        self.editing_id = None;
        self.editing_note = None;
        self.close_preview();
    }

    /// Leave the note editor, keeping what was written.
    fn leave_note_editor(&mut self, out: &mut Vec<UiAction>) {
        if let Some(save) = self.take_note_draft() {
            out.push(save);
        }
        self.back_to_list();
        if std::mem::take(&mut self.quick_note) {
            out.push(UiAction::Close);
        }
    }

    fn close_preview(&mut self) {
        self.preview = None;
        self.preview_rect = None;
        self.quick_look = false;
    }

    fn save_editor(&mut self, out: &mut Vec<UiAction>) {
        if self.editor.is_empty() {
            self.set_status(t("Nothing to save"));
            return;
        }
        if let Some(id) = self.editing_id.take() {
            out.push(UiAction::UpdateEntry(id, std::mem::take(&mut self.editor)));
        } else {
            out.push(UiAction::AddManual(std::mem::take(&mut self.editor)));
            self.tab = Tab::History; // new entries are unpinned
        }
        self.view = View::List;
        self.query.clear();
        self.selected = 0;
        self.scroll_to_selected = true;
        self.focus_search = true;
    }

    fn toggle_view(&mut self, view: View, out: &mut Vec<UiAction>) {
        // Leaving the note editor any way keeps the note. Going elsewhere in
        // the popup ends quick-note mode (the popup stays open).
        self.quick_note = false;
        if self.view == View::NoteEditor {
            self.leave_note_editor(out);
            if view == View::NoteEditor {
                return;
            }
        }
        if self.view == view {
            self.back_to_list();
        } else if view == View::NoteEditor {
            out.push(UiAction::OpenNote(None));
        } else {
            self.view = view;
            self.focus_editor = view == View::AddEntry;
        }
    }

    /// "+" writes a note on the Notes tab and adds a history entry elsewhere.
    fn plus_view(&self) -> View {
        if self.tab == Tab::Notes && !self.searching() {
            View::NoteEditor
        } else {
            View::AddEntry
        }
    }

    // ------------------------------------------------------------ header

    /// Header row with exact geometry so everything shares one centre line:
    /// logo · search box · [+] [⚙] [i]. Empty header space (and the logo)
    /// drags the window.
    fn header(&mut self, ui: &mut egui::Ui, keep_on_top: bool, out: &mut Vec<UiAction>) {
        const H: f32 = 40.0;
        const BTN: f32 = 32.0;
        const GAP: f32 = 6.0;
        let logo = self.logo(ui.ctx());
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), H), Sense::hover());
        let cy = rect.center().y;

        // Drag handle first, so the widgets added after it take priority.
        let drag = ui
            .interact(
                rect,
                egui::Id::unique("copythat-header-drag"),
                // With `click` a drag waits until the pointer moves. Starting it on
                // the press would swallow clicks on the buttons above (Linux).
                Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::Move);
        if drag.drag_started() {
            theme::drag_window(ui.ctx());
        }

        // Logo (part of the drag area).
        let logo_rect =
            egui::Rect::from_center_size(pos2(rect.left() + 14.0, cy), vec2(28.0, 28.0));
        if let Some(tex) = &logo
            && !self.logo_away
        {
            egui::Image::new(tex).paint_at(ui, logo_rect);
        }

        // Round buttons from the right: i, ⚙, +, and the pin that keeps the
        // window open on top of other apps.
        let plus = if self.view == View::NoteEditor {
            View::NoteEditor
        } else {
            self.plus_view()
        };
        let plus_tip = if plus == View::NoteEditor {
            t("New note")
        } else {
            t("Add entry")
        };
        let pin_tip = if keep_on_top {
            t("Stop keeping on top")
        } else {
            t("Keep on top")
        };
        let buttons: [(theme::IconPainter, &str, bool); 4] = [
            (theme::icon_info, t("About CopyThat"), self.about.open),
            (theme::icon_gear, t("Settings"), self.view == View::Settings),
            (
                theme::icon_plus,
                plus_tip,
                matches!(self.view, View::AddEntry | View::NoteEditor),
            ),
            (theme::icon_pin, pin_tip, keep_on_top),
        ];
        let mut x = rect.right();
        let mut clicked = [false; 4];
        for (i, (paint, tip, selected)) in buttons.iter().enumerate() {
            let r = egui::Rect::from_min_size(pos2(x - BTN, cy - BTN / 2.0), vec2(BTN, BTN));
            x -= BTN + GAP;
            clicked[i] = theme::icon_button_at(ui, r, *selected, *paint, tip, i).clicked();
        }
        if clicked[0] {
            self.about.open = true;
        }
        if clicked[1] {
            self.toggle_view(View::Settings, out);
        }
        if clicked[2] {
            self.toggle_view(plus, out);
        }
        if clicked[3] {
            out.push(UiAction::Settings(SettingsAction::SetKeepOnTop(
                !keep_on_top,
            )));
        }

        // Search box fills the space between logo and buttons.
        let search = egui::Rect::from_min_max(
            pos2(logo_rect.right() + 10.0, cy - 18.0),
            pos2(x + GAP - 4.0, cy + 18.0),
        );
        self.search_box(ui, search);
    }

    fn search_box(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        let id = egui::Id::unique(SEARCH_ID);
        let focused = ui.ctx().memory(|m| m.has_focus(id));
        let enabled = self.view == View::List;
        let c = theme::p();
        // A filled field with no outline at rest, like macOS and iOS search
        // fields. Typing in it adds a soft accent halo around the field and
        // a thin accent edge, instead of a heavy ring.
        let corner = CornerRadius::same(theme::control_radius());
        let painter = ui.painter();
        if focused {
            let halo = CornerRadius::same(theme::control_radius().saturating_add(3));
            if theme::glass().is_some() {
                // See-through: the halo is a ring, so the field stays glass.
                painter.rect_stroke(
                    rect,
                    halo,
                    Stroke::new(3.0, c.accent.gamma_multiply(0.28)),
                    StrokeKind::Outside,
                );
                painter.rect_filled(rect, corner, search_fill(&c));
            } else {
                painter.rect_filled(rect.expand(3.0), halo, c.accent.gamma_multiply(0.28));
                painter.rect_filled(rect, corner, c.surface);
            }
            painter.rect_stroke(
                rect,
                corner,
                Stroke::new(1.0, c.accent.gamma_multiply(0.85)),
                StrokeKind::Inside,
            );
        } else {
            painter.rect_filled(rect, corner, search_fill(&c));
        }
        let icon = egui::Rect::from_center_size(
            pos2(rect.left() + 22.0, rect.center().y),
            vec2(16.0, 16.0),
        );
        theme::icon_search(ui, icon, c.text_muted);

        // Text field: frameless, vertically centred inside the box.
        let font = theme::regular(theme::size::HEADLINE);
        let row_h = ui.fonts_mut(|f| f.row_height(&font));
        let text_rect = egui::Rect::from_min_max(
            pos2(icon.right() + 8.0, rect.center().y - row_h / 2.0 - 1.0),
            pos2(rect.right() - 16.0, rect.center().y + row_h / 2.0 + 1.0),
        );
        let resp = ui.put(
            text_rect,
            egui::TextEdit::singleline(&mut self.query)
                .id(id)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .hint_text(t("Search history and notes"))
                .font(font)
                .interactive(enabled)
                .desired_width(text_rect.width()),
        );
        if self.focus_search && enabled {
            resp.request_focus();
            self.focus_search = false;
        }
        if std::mem::take(&mut self.search_cursor_end)
            && let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id)
        {
            let end = egui::text::CCursor::new(self.query.chars().count());
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(end)));
            state.store(ui.ctx(), id);
        }
        if resp.changed() {
            self.selected = 0;
            self.scroll_to_selected = true;
        }
    }

    // ---------------------------------------------------------- tab bar

    /// History · Pinned · Notes, each with its number of (search) matches.
    fn tab_bar(&mut self, ui: &mut egui::Ui) {
        let labels: Vec<String> = Tab::ALL
            .iter()
            .map(|&tab| format!("{}  {}", tab.label(), self.tab_counts[tab.index()]))
            .collect();
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        // While searching no tab is active: results come from all of them,
        // and the counts show how many matches each tab holds.
        let active = if self.searching() {
            usize::MAX
        } else {
            self.tab.index()
        };
        if let Some(i) = theme::segmented(ui, "popup-tabs", &refs, active) {
            self.set_tab(Tab::ALL[i]);
        }
    }

    /// While searching: chips that add or remove a filter word (`link:`,
    /// `image:`, `code:`, `today:`), the same as typing it.
    fn filter_chips(&mut self, ui: &mut egui::Ui) {
        use crate::smart::{DayFilter, KindFilter, Query};
        let q = Query::parse(&self.query);
        let chips = [
            (t("Links"), "link:", q.kind == Some(KindFilter::Link)),
            (t("Images"), "image:", q.kind == Some(KindFilter::Image)),
            (t("Code"), "code:", q.kind == Some(KindFilter::Code)),
            (t("Today"), "today:", q.day == Some(DayFilter::Today)),
        ];
        let mut picked = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.add_space(2.0);
            for (label, word, on) in chips {
                if label_chip(ui, label, on, true) {
                    picked = Some((word, on));
                }
            }
        });
        if let Some((word, on)) = picked {
            self.query = toggle_filter_word(&self.query, word, !on);
            self.search_cursor_end = true;
            self.selected = 0;
            self.focus_search = true;
        }
    }

    // ------------------------------------------------------- status area

    fn status_lines(&mut self, ui: &mut egui::Ui, data: &PopupData<'_>, out: &mut Vec<UiAction>) {
        let store = data.store;
        match store.settings.capture_mode {
            CaptureMode::Paused => {
                theme::warning(
                    ui,
                    t("Capture is paused. Resume from the tray or settings."),
                );
                ui.add_space(2.0);
            }
            CaptureMode::HotkeyOnly if self.view == View::List => {
                theme::muted(
                    ui,
                    tf(
                        "Hotkey mode: press {0} to save the clipboard",
                        &[&store.settings.capture_hotkey],
                    ),
                );
            }
            _ => {}
        }
        self.undo_toast(ui, out);
        if let Some((msg, at)) = &self.status {
            if at.elapsed() < STATUS_TTL {
                ui.label(
                    RichText::new(msg.as_str())
                        .font(theme::regular(theme::size::CALLOUT))
                        .color(theme::p().accent_text),
                );
                ui.ctx().request_repaint_after(STATUS_TTL);
            } else {
                self.status = None;
            }
        }
    }

    /// Under the list while rows are picked: how many, and the buttons to
    /// paste them as one block or to stop picking. It sits at the bottom so
    /// the rows under the pointer never move when it appears.
    fn merge_bar(&mut self, ui: &mut egui::Ui, out: &mut Vec<UiAction>) {
        if self.marked.is_empty() || self.view != View::List {
            return;
        }
        ui.add_space(MERGE_BAR_GAP);
        let c = theme::p();
        let n = self.marked.len();
        let (mut paste, mut clear) = (false, false);
        egui::Frame::new()
            .fill(theme::selected_fill(&c, c.accent_soft))
            .corner_radius(CornerRadius::same(theme::panel_radius()))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tf("{0} selected", &[&n]))
                            .font(theme::semibold(theme::size::CALLOUT))
                            .color(c.text),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        paste = ui
                            .add_enabled(
                                n >= 2,
                                theme::primary_button(t("Paste together"))
                                    .min_size(vec2(0.0, 26.0)),
                            )
                            .on_hover_text("Enter")
                            .clicked();
                        clear = ui
                            .add(theme::secondary_button(t("Clear")).min_size(vec2(0.0, 26.0)))
                            .on_hover_text("Esc")
                            .clicked();
                    });
                });
            });
        if paste {
            out.push(UiAction::PasteMerged(self.marked.clone()));
        } else if clear {
            self.marked.clear();
        }
    }

    /// The Undo toast of the latest delete: "Deleted …" with an Undo
    /// button and a thin bar for the time left. The clock stops while the
    /// pointer is over it; when it runs out the delete is carried out.
    fn undo_toast(&mut self, ui: &mut egui::Ui, out: &mut Vec<UiAction>) {
        let Some(r) = &mut self.removal else {
            return;
        };
        let c = theme::p();
        let now = Instant::now();
        let elapsed = now - r.ticked;
        r.ticked = now;
        let label = tf("Deleted \"{0}\"", &[&store::truncate_chars(&r.title, 32)]);
        let left = r.left.as_secs_f32() / UNDO_TTL.as_secs_f32();
        let mut undo = false;
        let frame = egui::Frame::new()
            .fill(theme::control_fill(&c, c.card))
            .corner_radius(CornerRadius::same(theme::panel_radius()))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(label)
                                .font(theme::regular(theme::size::CALLOUT))
                                .color(c.text),
                        )
                        .truncate(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let shortcut = command_key("Z");
                        undo = ui
                            .add(theme::secondary_button(t("Undo")).min_size(vec2(0.0, 26.0)))
                            .on_hover_text(shortcut)
                            .clicked();
                    });
                });
            });
        // Time left, as a 2 px line along the bottom edge.
        let rect = frame.response.rect;
        let inset = theme::panel_radius() as f32;
        let full = egui::Rect::from_min_max(
            pos2(rect.left() + inset, rect.bottom() - 2.0),
            pos2(rect.right() - inset, rect.bottom()),
        );
        let bar = egui::Rect::from_min_max(
            full.min,
            pos2(egui::lerp(full.left()..=full.right(), left), full.bottom()),
        );
        ui.painter()
            .rect_filled(bar, CornerRadius::same(1), c.border_strong);
        ui.add_space(2.0);

        if undo {
            self.undo_removal();
            return;
        }
        if !ui.rect_contains_pointer(rect) {
            r.left = r.left.saturating_sub(elapsed);
        }
        if r.left.is_zero() {
            if let Some(done) = self.removal.take() {
                out.push(done.target.action());
            }
        } else {
            ui.ctx().request_repaint();
        }
    }

    fn footer(&self, ui: &mut egui::Ui, data: &PopupData<'_>) {
        // Two or three of the most used keys as key caps; the full list is
        // the footer's tooltip.
        let (keys, all): (Vec<(String, &'static str)>, &'static str) = match self.view {
            View::List if self.tab == Tab::Notes && !self.searching() => (
                vec![
                    ("Enter".into(), "Open"),
                    (command_key("P"), "Pin"),
                    ("Esc".into(), "Close"),
                ],
                "↑↓ select · Enter open · Ctrl+P pin · Del delete · Esc close · {0} toggles",
            ),
            View::List => (
                vec![
                    ("Enter".into(), "Copy"),
                    (command_key("P"), "Pin"),
                    ("Esc".into(), "Close"),
                ],
                "↑↓ select · Enter copy · Ctrl+P pin · Ctrl+E edit · Del delete · Esc close · {0} toggles",
            ),
            View::AddEntry | View::NoteEditor => (
                vec![(command_key("Enter"), "Save"), ("Esc".into(), "Back")],
                "Ctrl+Enter save · Esc back",
            ),
            View::Settings => (vec![("Esc".into(), "Back")], "Esc back to the list"),
        };
        let all = if self.view == View::List {
            format!(
                "{} · {} · {} · {}",
                t(all),
                t("Shift+Enter paste as"),
                t("Ctrl+Y Quick Look"),
                t("Alt+1-9 paste that row · Shift+click pick several")
            )
        } else {
            t(all).to_string()
        };
        let all = all
            .replace("Alt+", &alt_key(""))
            .replace("Ctrl+", &command_key(""))
            .replace("{0}", &data.popup_hotkey);
        // The footer strip is also a drag handle for moving the window.
        let rect = egui::Rect::from_min_max(
            pos2(ui.max_rect().left(), ui.max_rect().bottom() - FOOTER_H),
            ui.max_rect().max,
        );
        let drag = ui
            .interact(
                rect,
                egui::Id::unique("copythat-footer-drag"),
                // With `click` a drag waits until the pointer moves. Starting it on
                // the press would swallow clicks on the buttons above (Linux).
                Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::Move)
            .on_hover_text(all);
        if drag.drag_started() {
            theme::drag_window(ui.ctx());
        }
        // Shortcuts as plain text, the key a shade stronger than its label,
        // like the shortcuts in a macOS menu: no boxed key caps.
        let pal = theme::p();
        let painter = ui.painter();
        let key_color = pal.text_muted.lerp_to_gamma(pal.text, 0.35);
        let parts: Vec<(Arc<Galley>, Arc<Galley>)> = keys
            .into_iter()
            .map(|(key, label)| {
                (
                    painter.layout_no_wrap(key, theme::semibold(theme::size::CAPTION), key_color),
                    painter.layout_no_wrap(
                        t(label).to_string(),
                        theme::regular(theme::size::CAPTION),
                        pal.text_muted,
                    ),
                )
            })
            .collect();
        const LABEL_GAP: f32 = 4.0;
        const ITEM_GAP: f32 = 18.0;
        let total: f32 = parts
            .iter()
            .map(|(k, l)| k.size().x + LABEL_GAP + l.size().x)
            .sum::<f32>()
            + ITEM_GAP * parts.len().saturating_sub(1) as f32;
        let mut x = rect.center().x - total / 2.0;
        let cy = rect.center().y;
        for (key, label) in parts {
            let kw = key.size().x;
            painter.galley(pos2(x, cy - key.size().y / 2.0), key, key_color);
            x += kw + LABEL_GAP;
            let w = label.size().x;
            painter.galley(pos2(x, cy - label.size().y / 2.0), label, pal.text_muted);
            x += w + ITEM_GAP;
        }
    }

    // ------------------------------------------------------------- editor

    fn editor_view(&mut self, ui: &mut egui::Ui, out: &mut Vec<UiAction>) {
        ui.add_space(4.0);
        if self.editing_id.is_some() {
            theme::section_title(ui, t("Edit entry"));
            theme::muted(ui, t("Edit the text below. Same text is not duplicated."));
        } else {
            theme::section_title(ui, t("New entry"));
            theme::muted(
                ui,
                t("Saved as a manual entry. Same text is not duplicated."),
            );
        }
        let h = ui.available_height() - FOOTER_H - 48.0;
        egui::ScrollArea::vertical().max_height(h).show(ui, |ui| {
            let resp = ui.add(
                egui::TextEdit::multiline(&mut self.editor)
                    .id(egui::Id::unique(EDITOR_ID))
                    .hint_text(t("Type or paste text…"))
                    .desired_rows(12)
                    .margin(egui::Margin::same(10))
                    .desired_width(f32::INFINITY),
            );
            if self.focus_editor {
                resp.request_focus();
                self.focus_editor = false;
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let save_label = if self.editing_id.is_some() {
                t("Update (Ctrl+Enter)")
            } else {
                t("Save (Ctrl+Enter)")
            };
            let save = theme::primary_button(save_label).min_size(vec2(150.0, 32.0));
            if ui.add_enabled(!self.editor.is_empty(), save).clicked() {
                self.save_editor(out);
            }
            if ui
                .add(theme::secondary_button(t("Cancel")).min_size(vec2(90.0, 32.0)))
                .clicked()
            {
                self.back_to_list();
            }
        });
    }

    /// Plain-text note editor: title, body, Save and Cancel. Leaving it any
    /// way but Cancel keeps the note (see `take_note_draft`).
    fn note_editor_view(&mut self, ui: &mut egui::Ui, out: &mut Vec<UiAction>) {
        ui.add_space(4.0);
        theme::section_title(
            ui,
            if self.editing_note.is_some() {
                t("Edit note")
            } else {
                t("New note")
            },
        );
        theme::muted(
            ui,
            t("Changes are kept when you leave the editor; Cancel discards them."),
        );
        ui.add_space(4.0);
        let title = ui.add(
            egui::TextEdit::singleline(&mut self.note_title)
                .id(egui::Id::unique(NOTE_TITLE_ID))
                .hint_text(t("Title"))
                .font(theme::semibold(theme::size::HEADLINE))
                .margin(egui::Margin::symmetric(10, 8))
                .desired_width(f32::INFINITY),
        );
        // Enter in the title moves on to the body.
        if title.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            self.focus_editor = true;
        }
        ui.add_space(6.0);
        let h = ui.available_height() - FOOTER_H - 48.0;
        egui::ScrollArea::vertical().max_height(h).show(ui, |ui| {
            let resp = ui.add(
                egui::TextEdit::multiline(&mut self.editor)
                    .id(egui::Id::unique(EDITOR_ID))
                    .hint_text(t("Write your note…"))
                    .desired_rows(12)
                    .margin(egui::Margin::same(10))
                    .desired_width(f32::INFINITY),
            );
            if self.focus_editor {
                resp.request_focus();
                self.focus_editor = false;
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let save = theme::primary_button(t("Save (Ctrl+Enter)")).min_size(vec2(150.0, 32.0));
            if ui.add(save).clicked() {
                self.leave_note_editor(out);
            }
            if ui
                .add(theme::secondary_button(t("Cancel")).min_size(vec2(90.0, 32.0)))
                .clicked()
            {
                self.note_title.clear();
                self.editor.clear();
                self.back_to_list();
                if std::mem::take(&mut self.quick_note) {
                    out.push(UiAction::Close);
                }
            }
        });
    }

    // --------------------------------------------------------------- list

    fn list(&mut self, ui: &mut egui::Ui, data: &PopupData<'_>, out: &mut Vec<UiAction>) {
        let store = data.store;
        if self.tab == Tab::Notes
            && !self.searching()
            && (self.show_archived || self.archived_count > 0)
        {
            self.archive_bar(ui);
        }
        // Room for the merge bar under the list while rows are picked.
        let bar_h = if self.marked.is_empty() {
            0.0
        } else {
            MERGE_BAR_GAP + MERGE_BAR_H
        };
        let list_h = ui.available_height() - FOOTER_H - bar_h;
        let list_rect =
            egui::Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), list_h));
        let mut hovered_row: Option<(Uuid, egui::Rect)> = None;
        if self.cache.is_empty() {
            self.close_preview();
            // Nothing copied and no notes yet: a short welcome instead.
            if !self.searching()
                && self.tab == Tab::History
                && self.tab_counts.iter().all(|&n| n == 0)
            {
                ui.allocate_ui(vec2(ui.available_width(), list_h), |ui| {
                    welcome_card(ui, &data.popup_hotkey);
                });
                return;
            }
            let (icon, title, hint): (theme::IconPainter, _, _) = match self.tab {
                _ if self.searching() => (
                    theme::icon_search,
                    t("No matches"),
                    Some(t("Try a different search.")),
                ),
                Tab::Notes if self.show_archived => (
                    theme::icon_archive,
                    t("No archived notes"),
                    Some(t("Archive a note to keep it out of the way.")),
                ),
                Tab::Notes => (
                    theme::icon_note,
                    t("No notes yet"),
                    Some(t("Click + to write a note.")),
                ),
                Tab::History => (
                    theme::icon_copy,
                    t("No history yet"),
                    Some(t("Copy some text, or click + to add an entry.")),
                ),
                Tab::Pinned => (
                    theme::icon_pin,
                    t("No pinned items"),
                    Some(t("Pin an entry with Ctrl+P to keep it here.")),
                ),
            };
            ui.allocate_ui(vec2(ui.available_width(), list_h), |ui| {
                ui.add_space(36.0);
                ui.vertical_centered(|ui| {
                    empty_icon(ui, icon);
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(title)
                            .font(theme::semibold(theme::size::HEADLINE))
                            .color(theme::p().text),
                    );
                    if let Some(hint) = hint {
                        // "Ctrl+P" reads "⌘P" on macOS, like the footer.
                        theme::muted(ui, hint.replace("Ctrl+", &command_key("")));
                    }
                });
            });
            return;
        }

        let now = Utc::now();
        let mut clicked: Option<Uuid> = None;
        let mut row_actions: Vec<UiAction> = Vec::new();
        let scroll_to = std::mem::take(&mut self.scroll_to_selected);
        let images_dir = store.images_dir().to_path_buf();

        // The scroll bar shows while the list scrolls and fades out a moment
        // after; on the bar itself it still shows, so it can be dragged.
        let pointer_in_list = ui
            .input(|i| i.pointer.hover_pos())
            .is_some_and(|p| list_rect.contains(p));
        let wheel = ui.input(|i| i.smooth_scroll_delta.y != 0.0);
        if (wheel && pointer_in_list) || scroll_to {
            self.scrolled_at = Some(Instant::now());
        }
        let bar = scroll_bar_opacity(self.scrolled_at.map(|t| t.elapsed()));
        if bar > 0.0 {
            ui.ctx().request_repaint();
        }
        let saved_scroll = ui.style().spacing.scroll;
        ui.style_mut().spacing.scroll.active_handle_opacity *= bar;
        ui.style_mut().spacing.scroll.dormant_handle_opacity = 0.0;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height(list_h)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let width = ui.available_width();
                // While rows are picked to paste together, entry rows make
                // room for a check circle at the left.
                let merging = !self.marked.is_empty();
                let check_w = if merging { CHECK_W } else { 0.0 };
                let text_w = width - PAD_X * 2.0 - check_w;
                // Alt held: rows 1–9 show the digit that pastes them.
                let alt = ui.input(|i| i.modifiers.alt && !i.modifiers.command);
                let mut quick_rects: Vec<egui::Rect> = Vec::new();
                // Search results span all tabs and the Pinned tab holds
                // notes and copied items, so both get section headers.
                let searching = self.searching();
                let headers = searching || self.tab == Tab::Pinned;
                let mut last_section: Option<Section> = None;
                for row in 0..self.cache.len() {
                    let section = row_section(self.cache[row], store);
                    if headers && last_section != Some(section) {
                        let pin: Option<theme::IconPainter> = Some(theme::icon_pin);
                        let (label, icon, accent) = match section {
                            Section::Notes => (t("Notes"), Some(theme::icon_note as _), !searching),
                            Section::PinnedEntries if searching => (t("Pinned"), pin, true),
                            Section::PinnedEntries => (t("Copied items"), pin, true),
                            Section::History => (t("History"), None, false),
                        };
                        if last_section.is_some() {
                            ui.add_space(8.0);
                        }
                        section_header(ui, width, label, icon, accent);
                    }
                    last_section = Some(section);
                    let i = match self.cache[row] {
                        Row::Note(n) => {
                            let note = &data.notes.notes[n];
                            let (rect, hovered, action) =
                                self.note_row(ui, note, row, width, now, scroll_to);
                            if row < 9 {
                                quick_rects.push(rect);
                            }
                            if hovered {
                                hovered_row = Some((note.id, rect));
                            }
                            if let Some(a) = action {
                                row_actions.push(a);
                            }
                            continue;
                        }
                        Row::Entry(i) => i,
                    };
                    let entry = &store.entries[i];
                    let selected = row == self.selected;
                    let marked = self.marked.contains(&entry.id);
                    let sub = sub_label(entry, now);
                    let c = theme::p();
                    let sub_color = if entry.pinned {
                        c.accent_text
                    } else {
                        c.text_muted
                    };
                    let sub_g = ui.painter().layout_no_wrap(
                        sub,
                        theme::regular(theme::size::SECONDARY),
                        sub_color,
                    );

                    // Content above the sub-label: text (2 lines) or thumbnail.
                    // The thumbnail's space comes from the image's recorded
                    // size, so its file is only loaded once the row is seen.
                    let title_g =
                        (entry.kind == EntryKind::Text).then(|| title_galley(ui, entry, text_w));
                    let thumb_sz = thumb_size(entry.image_size.unwrap_or([20, 20]));
                    let content_h = title_g.as_ref().map_or(thumb_sz.y, |g| g.size().y);
                    let h = PAD_Y + content_h + 4.0 + sub_g.size().y + PAD_Y;
                    let (rect, resp) = ui.allocate_exact_size(vec2(width, h), Sense::click());
                    if row < 9 {
                        quick_rects.push(rect);
                    }

                    // Collect button rects so we can check if the click
                    // landed on a button vs the row body.
                    let mut btn_rects: Vec<(egui::Rect, UiAction)> = Vec::new();

                    if ui.is_rect_visible(rect) {
                        let thumb = entry
                            .image_file
                            .as_deref()
                            .and_then(|f| self.thumb(ui.ctx(), &images_dir, f));
                        let p = ui.painter();
                        let bg = row_fill(selected || marked, resp.hovered());
                        paint_row_bg(p, rect, bg);
                        let content = p.add(egui::Shape::Noop);
                        let x0 = rect.left() + PAD_X;
                        let y0 = rect.top() + PAD_Y;
                        let tx = x0 + check_w;
                        if merging && entry.kind == EntryKind::Text {
                            paint_check_circle(p, pos2(x0 + 7.0, rect.center().y), marked);
                        }
                        if let Some(g) = &title_g {
                            p.galley(pos2(tx, y0), g.clone(), c.text);
                        } else if let Some(tex) = &thumb {
                            let r = egui::Rect::from_min_size(pos2(tx, y0), thumb_sz);
                            p.image(
                                tex.id(),
                                r,
                                egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                egui::Color32::WHITE,
                            );
                            p.rect_stroke(
                                r,
                                CornerRadius::same(6),
                                Stroke::new(1.0, c.border),
                                StrokeKind::Outside,
                            );
                        }
                        let sy = y0 + content_h + 4.0;
                        let mut sx = tx;
                        if entry.kind == EntryKind::Image {
                            let ir =
                                egui::Rect::from_min_size(pos2(sx, sy + 1.0), vec2(13.0, 11.0));
                            theme::icon_image(ui, ir, c.text_muted);
                            sx += 18.0;
                        }
                        p.galley(pos2(sx, sy), sub_g, sub_color);

                        // OCR pending indicator on the right side.
                        if entry.kind == EntryKind::Image && data.ocr_pending.contains(&entry.id) {
                            let ocr_text = "OCR...";
                            let ocr_g = p.layout_no_wrap(
                                ocr_text.into(),
                                theme::regular(theme::size::CAPTION),
                                c.text_muted,
                            );
                            let ocr_x = rect.right() - PAD_X - ocr_g.size().x;
                            p.galley(pos2(ocr_x, sy + 1.0), ocr_g, c.text_muted);
                            ui.ctx()
                                .request_repaint_after(std::time::Duration::from_millis(500));
                        } else if entry.kind == EntryKind::Image
                            && entry.ocr_text.as_deref().is_some_and(|t| !t.is_empty())
                        {
                            let ocr_g = p.layout_no_wrap(
                                "OCR".into(),
                                theme::regular(theme::size::CAPTION),
                                c.accent,
                            );
                            let ocr_x = rect.right() - PAD_X - ocr_g.size().x;
                            p.galley(pos2(ocr_x, sy + 1.0), ocr_g, c.accent);
                        }

                        // ---- Hover action buttons (right edge) ----
                        // Buttons are painted here but NOT given their own
                        // `interact`. Instead we record each rect + action and
                        // use the pointer position to decide what was clicked.
                        // While Alt shows the quick-paste keys, the key cap
                        // takes the place of the buttons.
                        if (resp.hovered() || selected) && !(alt && row < 9) {
                            let btn_sz = 22.0;
                            let btn_gap = 4.0;
                            let cy = rect.center().y;
                            let is_text = entry.kind == EntryKind::Text;

                            paint_button_pill(p, rect, content, 3, btn_sz, btn_gap);

                            let pointer = ui.input(|i| i.pointer.hover_pos());
                            let mut bx = rect.right() - PAD_X;

                            // Delete
                            bx -= btn_sz;
                            let del_r = egui::Rect::from_center_size(
                                pos2(bx + btn_sz / 2.0, cy),
                                vec2(btn_sz, btn_sz),
                            );
                            paint_row_button(ui, del_r, theme::icon_trash, pointer, t("Delete"));
                            btn_rects.push((del_r, UiAction::Delete(entry.id)));
                            bx -= btn_gap;

                            // Edit (text) or Preview (image)
                            bx -= btn_sz;
                            let mid_r = egui::Rect::from_center_size(
                                pos2(bx + btn_sz / 2.0, cy),
                                vec2(btn_sz, btn_sz),
                            );
                            if is_text {
                                paint_row_button(ui, mid_r, theme::icon_edit, pointer, t("Edit"));
                                btn_rects.push((mid_r, UiAction::EditEntry(entry.id)));
                            } else {
                                paint_row_button(ui, mid_r, theme::icon_eye, pointer, t("Preview"));
                                btn_rects.push((mid_r, UiAction::PreviewImage(entry.id)));
                            }
                            bx -= btn_gap;

                            // Pin / Unpin
                            bx -= btn_sz;
                            let pin_r = egui::Rect::from_center_size(
                                pos2(bx + btn_sz / 2.0, cy),
                                vec2(btn_sz, btn_sz),
                            );
                            paint_row_button(
                                ui,
                                pin_r,
                                theme::icon_pin,
                                pointer,
                                if entry.pinned { t("Unpin") } else { t("Pin") },
                            );
                            btn_rects.push((pin_r, UiAction::TogglePin(entry.id)));
                        }
                    }
                    if resp.hovered() && self.selected != row {
                        self.selected = row;
                    }
                    if selected && scroll_to {
                        resp.scroll_to_me(None);
                    }
                    let row_clicked = resp.clicked();
                    if selected {
                        self.selected_rect = Some(rect);
                    }
                    if resp.secondary_clicked() && entry.kind == EntryKind::Text {
                        self.selected = row;
                        let at = resp.interact_pointer_pos().unwrap_or(rect.center());
                        self.open_paste_menu(
                            PasteTarget::Entry(entry.id),
                            egui::Rect::from_min_size(at, egui::Vec2::ZERO),
                        );
                    }
                    // Remember the hovered text row for the hover preview
                    // (drawn after the list, attached to this row).
                    // Only when the row cuts the text off: a short copy
                    // already shows in full.
                    let cut = title_g.as_ref().is_some_and(|g| g.elided)
                        || entry.text.trim().contains('\n')
                        || entry.text.chars().count() > PREVIEW_CHARS;
                    if resp.hovered() && entry.kind == EntryKind::Text && cut {
                        hovered_row = Some((entry.id, rect));
                    }
                    // Decide what was clicked: a button or the row itself.
                    if row_clicked {
                        let pointer = ui.input(|i| i.pointer.interact_pos());
                        let hit =
                            pointer.and_then(|pos| btn_rects.iter().find(|(r, _)| r.contains(pos)));
                        if let Some((_, action)) = hit {
                            match action {
                                // Undoable, pinned or not (F7).
                                UiAction::Delete(id) => {
                                    self.start_removal(PendingDelete::Entry(*id), row_title(entry));
                                }
                                other => row_actions.push(other.clone()),
                            }
                        } else {
                            let mods = ui.input(|i| i.modifiers);
                            if !self.pick_click(row, data, mods) {
                                self.selected = row;
                                clicked = Some(entry.id);
                            }
                        }
                    }
                }
                if alt {
                    for (n, rect) in quick_rects.iter().enumerate() {
                        paint_quick_key(ui, *rect, n + 1);
                    }
                }
            });

        ui.style_mut().spacing.scroll = saved_scroll;
        if let Some(id) = clicked {
            out.push(UiAction::Choose(id));
        }
        out.extend(row_actions);
        self.merge_bar(ui, out);
        // No row preview over an open note menu.
        let hovered_row = hovered_row.filter(|_| !self.menu_open());
        if self.quick_look {
            self.quick_look(ui, data, list_rect);
        } else {
            self.hover_preview(ui, data, hovered_row, list_rect);
        }
    }

    /// Above the Notes list: a link to the archived notes, or, while they
    /// are shown, a back arrow to the other notes.
    fn archive_bar(&mut self, ui: &mut egui::Ui) {
        const H: f32 = 32.0;
        let c = theme::p();
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), H), Sense::hover());
        let cy = rect.center().y;
        let painter = ui.painter().clone();
        let (button, label, color, font) = if self.show_archived {
            let label = t("Archived notes").to_string();
            let g = painter.layout_no_wrap(
                label.clone(),
                theme::semibold(theme::size::CALLOUT),
                c.text,
            );
            let r = egui::Rect::from_min_size(
                pos2(rect.left() + PAD_X - 6.0, rect.top() + 4.0),
                vec2(g.size().x + 34.0, H - 8.0),
            );
            (r, label, c.text, theme::semibold(theme::size::CALLOUT))
        } else {
            let label = tf("Archived ({0})", &[&self.archived_count]);
            let g = painter.layout_no_wrap(
                label.clone(),
                theme::regular(theme::size::SECONDARY),
                c.text_muted,
            );
            let w = g.size().x + 36.0;
            let r = egui::Rect::from_min_size(
                pos2(rect.right() - PAD_X + 6.0 - w, rect.top() + 4.0),
                vec2(w, H - 8.0),
            );
            (
                r,
                label,
                c.text_muted,
                theme::regular(theme::size::SECONDARY),
            )
        };
        let resp = ui
            .interact(
                button,
                egui::Id::unique("copythat-archive-bar"),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.hovered() {
            let fill = theme::control_fill(&c, c.card_hover);
            painter.rect_filled(button, CornerRadius::same(6), fill);
        }
        let color = if resp.hovered() { c.text } else { color };
        let icon_x = button.left() + 15.0;
        if self.show_archived {
            chevron(&painter, pos2(icon_x, cy), -1, color);
        } else {
            let ir = egui::Rect::from_center_size(pos2(icon_x, cy), vec2(14.0, 14.0));
            theme::icon_archive(ui, ir, color);
        }
        painter.text(
            pos2(button.left() + 27.0, cy),
            egui::Align2::LEFT_CENTER,
            label,
            font,
            color,
        );
        if resp.clicked() {
            self.show_archived = !self.show_archived;
            self.selected = 0;
            self.scroll_to_selected = true;
            self.close_preview();
        }
    }

    /// One note row: title, first line of the body, and "Pinned · 2 min
    /// ago". Clicking opens the note; the hover buttons pin, copy,
    /// archive and delete it; a right click opens "Paste as". Returns the
    /// row rect, whether it is hovered, and the action of a clicked button
    /// (opening is handled here).
    fn note_row(
        &mut self,
        ui: &mut egui::Ui,
        note: &Note,
        row: usize,
        width: f32,
        now: chrono::DateTime<Utc>,
        scroll_to: bool,
    ) -> (egui::Rect, bool, Option<UiAction>) {
        let c = theme::p();
        let text_w = width - PAD_X * 2.0;
        let selected = row == self.selected;
        let one_line = |ui: &egui::Ui, text: String, font: egui::FontId, color, max_width| {
            let mut job =
                egui::text::LayoutJob::single_section(text, theme::text_format(font, color));
            job.wrap = egui::text::TextWrapping {
                max_width,
                max_rows: 1,
                break_anywhere: true,
                overflow_character: Some('…'),
            };
            ui.fonts_mut(|f| f.layout_job(job))
        };
        // A colored note has a dot before its title.
        const DOT_W: f32 = 14.0;
        let dot_w = if note.color.is_some() { DOT_W } else { 0.0 };
        let title_g = one_line(
            ui,
            note_title(note),
            theme::semibold(theme::size::BODY),
            c.text,
            text_w - dot_w,
        );
        // The first body line that is not already the title.
        let body = note
            .text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .find(|l| Some(*l) != note.display_title())
            .map(|l| store::truncate_chars(l, PREVIEW_CHARS))
            .unwrap_or_default();
        let body_g = (!body.is_empty()).then(|| {
            one_line(
                ui,
                body,
                theme::regular(theme::size::CALLOUT),
                c.text_muted,
                text_w,
            )
        });
        // The row cuts the note off when a line is shortened or it has more
        // body lines than the one shown.
        let body_lines = note
            .text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && Some(*l) != note.display_title())
            .count();
        let cut = title_g.elided || body_g.as_ref().is_some_and(|g| g.elided) || body_lines > 1;
        let mut sub = Vec::new();
        if note.archived {
            sub.push(t("Archived").to_string());
        }
        if note.pinned {
            sub.push(t("Pinned").to_string());
        }
        if let Some(at) = note.remind_at {
            sub.push(tf("Reminder {0}", &[&store::clock_time(at)]));
            if let Some(r) = note.repeat {
                sub.push(t(r.every.name()).to_string());
            }
        }
        sub.push(store::relative_time(note.updated_at, now));
        let sub_color = if note.pinned || note.remind_at.is_some() {
            c.accent_text
        } else {
            c.text_muted
        };
        let sub_g = ui.painter().layout_no_wrap(
            sub.join(" · "),
            theme::regular(theme::size::SECONDARY),
            sub_color,
        );

        let body_h = body_g.as_ref().map_or(0.0, |g| g.size().y + 2.0);
        let h = PAD_Y + title_g.size().y + body_h + 4.0 + sub_g.size().y + PAD_Y;
        let (rect, resp) = ui.allocate_exact_size(vec2(width, h), Sense::click());
        let mut buttons: Vec<(egui::Rect, RowButton)> = Vec::new();
        if ui.is_rect_visible(rect) {
            let p = ui.painter();
            let bg = row_fill(selected, resp.hovered());
            paint_row_bg(p, rect, bg);
            let content = p.add(egui::Shape::Noop);
            let x = rect.left() + PAD_X;
            let mut y = rect.top() + PAD_Y;
            let title_h = title_g.size().y;
            if let Some(color) = note.color {
                p.circle_filled(
                    pos2(x + 4.0, y + title_h / 2.0),
                    4.0,
                    theme::note_color(color),
                );
            }
            p.galley(pos2(x + dot_w, y), title_g, c.text);
            y += title_h;
            if let Some(g) = body_g {
                p.galley(pos2(x, y + 2.0), g, c.text_muted);
                y += body_h;
            }
            let sub_w = sub_g.size().x;
            let sub_h = sub_g.size().y;
            p.galley(pos2(x, y + 4.0), sub_g, sub_color);
            // Labels as small chips after the date, as many as fit.
            let mut lx = x + sub_w + 8.0;
            for label in &note.labels {
                let g = p.layout_no_wrap(
                    label.clone(),
                    theme::regular(theme::size::CAPTION),
                    c.text_muted,
                );
                let chip = egui::Rect::from_min_size(
                    pos2(lx, y + 4.0 + (sub_h - 17.0) / 2.0),
                    vec2(g.size().x + 12.0, 17.0),
                );
                if chip.right() > rect.right() - PAD_X {
                    break;
                }
                p.rect(
                    chip,
                    CornerRadius::same(9),
                    theme::control_fill(&c, c.surface),
                    Stroke::new(1.0, c.border_strong),
                    egui::StrokeKind::Inside,
                );
                p.galley(chip.center() - g.size() / 2.0, g, c.text_muted);
                lx = chip.right() + 4.0;
            }

            // Hover buttons, right to left: delete, copy, archive, pin,
            // reminder, color and labels (same scheme as history rows:
            // painted here, hit-tested on click).
            let quick_key_shown = row < 9 && ui.input(|i| i.modifiers.alt && !i.modifiers.command);
            if (resp.hovered() || selected) && !quick_key_shown {
                let (size, gap) = (22.0, 4.0);
                let cy = rect.center().y;
                paint_button_pill(p, rect, content, 6, size, gap);
                // While a note menu is open its row buttons show no
                // hover or tooltip, so nothing is drawn over the menu.
                let pointer = ui
                    .input(|i| i.pointer.hover_pos())
                    .filter(|_| !self.menu_open());
                let pin_tip = if note.pinned { t("Unpin") } else { t("Pin") };
                let archive_tip = if note.archived {
                    t("Unarchive")
                } else {
                    t("Archive")
                };
                let items: [(theme::IconPainter, &str, RowButton); 6] = [
                    (
                        theme::icon_trash,
                        t("Delete"),
                        RowButton::Act(UiAction::DeleteNote(note.id)),
                    ),
                    (
                        theme::icon_copy,
                        t("Copy"),
                        RowButton::Act(UiAction::CopyNote(note.id)),
                    ),
                    (
                        theme::icon_archive,
                        archive_tip,
                        RowButton::Act(UiAction::SetNoteArchived(note.id, !note.archived)),
                    ),
                    (
                        theme::icon_pin,
                        pin_tip,
                        RowButton::Act(UiAction::TogglePinNote(note.id)),
                    ),
                    (theme::icon_bell, t("Remind me"), RowButton::Reminder),
                    (theme::icon_tag, t("Color and labels"), RowButton::Labels),
                ];
                let mut bx = rect.right() - PAD_X;
                for (paint, tip, action) in items {
                    bx -= size;
                    let r =
                        egui::Rect::from_center_size(pos2(bx + size / 2.0, cy), vec2(size, size));
                    paint_row_button(ui, r, paint, pointer, tip);
                    buttons.push((r, action));
                    bx -= gap;
                }
            }
        }
        if resp.hovered() && self.selected != row {
            self.selected = row;
        }
        if selected && scroll_to {
            resp.scroll_to_me(None);
        }
        if selected {
            self.selected_rect = Some(rect);
        }
        if resp.secondary_clicked() {
            self.selected = row;
            let at = resp.interact_pointer_pos().unwrap_or(rect.center());
            self.open_paste_menu(
                PasteTarget::Note(note.id),
                egui::Rect::from_min_size(at, egui::Vec2::ZERO),
            );
        }
        let mut action = None;
        if resp.clicked() {
            let pointer = ui.input(|i| i.pointer.interact_pos());
            match pointer.and_then(|pos| buttons.iter().find(|(r, _)| r.contains(pos))) {
                // Deleting a note can be undone for a few seconds.
                Some((_, RowButton::Act(UiAction::DeleteNote(id)))) => {
                    self.start_removal(PendingDelete::Note(*id), note_title(note));
                }
                Some((r, RowButton::Reminder)) => {
                    self.reminder_menu = Some(ReminderMenu::new(
                        note.id,
                        *r,
                        note.remind_at,
                        note.repeat.map(|r| r.every),
                    ));
                }
                Some((r, RowButton::Labels)) => {
                    self.label_menu = Some(LabelMenu {
                        id: note.id,
                        anchor: *r,
                        color: note.color,
                        labels: note.labels.clone(),
                        input: String::new(),
                        focus_input: false,
                        shown_at: None,
                    });
                }
                Some((_, RowButton::Act(a))) => {
                    action = Some(a.clone());
                    if matches!(a, UiAction::TogglePinNote(_)) {
                        self.select_id_after_refresh = Some(note.id);
                    }
                }
                None => {
                    self.selected = row;
                    action = Some(UiAction::OpenNote(Some(note.id)));
                }
            }
        }
        (rect, resp.hovered() && cut, action)
    }

    /// Compact hover preview of a text entry: at most TOOLTIP_LINES lines,
    /// attached to the row's bottom edge (or top edge near the bottom of the
    /// list) so the pointer can move straight into it without touching other
    /// rows. Over the preview the mouse wheel scrolls the preview, not the
    /// list. It closes when the pointer is over neither the row nor itself.
    fn hover_preview(
        &mut self,
        ui: &mut egui::Ui,
        data: &PopupData<'_>,
        hovered_row: Option<(Uuid, egui::Rect)>,
        list_rect: egui::Rect,
    ) {
        let ctx = ui.ctx().clone();
        let pointer = ctx.pointer_hover_pos();
        let over_preview =
            matches!((pointer, self.preview_rect), (Some(p), Some(r)) if r.contains(p));
        match hovered_row {
            Some((id, rect)) => match &mut self.preview {
                Some(p) if p.id == id => p.row = rect,
                _ => {
                    let instant = self
                        .preview_seen
                        .is_some_and(|at| at.elapsed() < PREVIEW_WARM);
                    self.preview = Some(HoverPreview {
                        id,
                        row: rect,
                        since: Instant::now(),
                        instant,
                        shown: None,
                    })
                }
            },
            None if over_preview => {} // keep it while the pointer is inside
            None => self.preview = None,
        }
        let Some(p) = &self.preview else {
            self.preview_rect = None;
            return;
        };
        let Some(content) = card_content(data, p.id) else {
            self.preview = None;
            self.preview_rect = None;
            return;
        };
        let delay = Duration::from_secs_f32(ui.style().interaction.tooltip_delay);
        let waited = p.since.elapsed();
        if !p.instant && waited < delay {
            ctx.request_repaint_after(delay - waited);
            self.preview_rect = None;
            return;
        }

        let body_line = ui.fonts_mut(|f| f.row_height(&theme::regular(theme::size::CALLOUT)));
        let body_max_h = body_line * PREVIEW_LINES;
        // Below the row if it fits inside the list, otherwise above it.
        // Overlap the row by 2 px so there is no gap to cross.
        let below = p.row.bottom() + body_max_h + CARD_CHROME_H <= list_rect.bottom();
        let (pos, pivot) = if below {
            (
                pos2(p.row.left() + PAD_X, p.row.bottom() - 2.0),
                egui::Align2::LEFT_TOP,
            )
        } else {
            (
                pos2(p.row.left() + PAD_X, p.row.top() + 2.0),
                egui::Align2::LEFT_BOTTOM,
            )
        };
        let width = PREVIEW_W.min(p.row.width() - PAD_X * 2.0);
        let (id, instant) = (p.id, p.instant);
        let hint = (command_key("Y"), t("Quick Look"));
        let area = egui::Area::new(egui::Id::unique("copythat-hover-preview"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .pivot(pivot)
            .interactable(true)
            .fade_in(!instant)
            .show(&ctx, |ui| {
                card_frame(ui, |ui| {
                    preview_card::show(
                        ui,
                        &content,
                        width,
                        body_max_h,
                        (&hint.0, hint.1),
                        egui::IdSalt::new(("copythat-preview-body", id)),
                    );
                });
            });

        // Grow in from 97% at the row edge it hangs from, like a macOS
        // popover. Skipped when moving between rows and with reduced motion.
        let shown = self
            .preview
            .as_mut()
            .map_or_else(Instant::now, |p| *p.shown.get_or_insert_with(Instant::now));
        let t = if instant || theme::reduce_motion() {
            1.0
        } else {
            (shown.elapsed().as_secs_f32() / theme::MOTION_SECS).min(1.0)
        };
        if t < 1.0 {
            ctx.request_repaint();
        }
        let scale = 0.97 + 0.03 * theme::ease_out(t);
        let anchor = pos.to_vec2();
        ctx.set_transform_layer(
            area.response.layer_id,
            TSTransform::from_translation(anchor)
                * TSTransform::from_scaling(scale)
                * TSTransform::from_translation(-anchor),
        );
        self.preview_rect = Some(area.response.rect);
        self.preview_seen = Some(Instant::now());
    }

    /// The selected row's id, when it can be shown as a card (a text copy
    /// or a note).
    fn selected_card_id(&self, data: &PopupData<'_>) -> Option<Uuid> {
        match self.cache.get(self.selected)? {
            Row::Entry(i) => {
                let e = &data.store.entries[*i];
                (e.kind == EntryKind::Text).then_some(e.id)
            }
            Row::Note(i) => Some(data.notes.notes[*i].id),
        }
    }

    /// Quick Look: the selected copy or note, large and centered over the
    /// list on a dimmed backdrop. Arrow keys move through the list under
    /// it; Esc, Ctrl+Y or a click outside closes it.
    fn quick_look(&mut self, ui: &mut egui::Ui, data: &PopupData<'_>, list_rect: egui::Rect) {
        let Some(content) = self
            .selected_card_id(data)
            .and_then(|id| card_content(data, id))
        else {
            self.quick_look = false;
            return;
        };
        let ctx = ui.ctx().clone();
        let c = theme::p();
        let scrim = egui::Area::new(egui::Id::unique("copythat-quick-look-scrim"))
            .order(egui::Order::Foreground)
            .fixed_pos(list_rect.min)
            .fade_in(true)
            .show(&ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(list_rect.size(), Sense::click());
                let dim = if c.dark { 0.45 } else { 0.18 };
                ui.painter()
                    .rect_filled(r, CornerRadius::ZERO, Color32::BLACK.gamma_multiply(dim));
                resp.clicked()
            });
        if scrim.inner {
            self.quick_look = false;
            return;
        }
        let inset = 12.0;
        let width = (list_rect.width() - inset * 2.0 - 28.0).max(200.0);
        let body_max_h = (list_rect.height() - inset * 2.0 - CARD_CHROME_H).max(60.0);
        egui::Area::new(egui::Id::unique("copythat-quick-look"))
            .order(egui::Order::Foreground)
            .fixed_pos(list_rect.center())
            .pivot(egui::Align2::CENTER_CENTER)
            .fade_in(true)
            .show(&ctx, |ui| {
                card_frame(ui, |ui| {
                    preview_card::show(
                        ui,
                        &content,
                        width,
                        body_max_h,
                        ("Esc", t("Close")),
                        egui::IdSalt::new("copythat-quick-look-body"),
                    );
                });
            });
    }

    // ---------------------------------------------------------- textures

    /// Load (once) and return the thumbnail texture for an image file.
    fn thumb(
        &mut self,
        ctx: &egui::Context,
        images_dir: &Path,
        file: &str,
    ) -> Option<egui::TextureHandle> {
        self.thumbs
            .entry(file.to_string())
            .or_insert_with(|| {
                let img = images::load_thumbnail(images_dir, file)?;
                let color = egui::ColorImage::from_rgba_unmultiplied(
                    [img.width() as usize, img.height() as usize],
                    img.as_raw(),
                );
                Some(ctx.load_texture(format!("thumb-{file}"), color, Default::default()))
            })
            .clone()
    }

    /// The embedded CopyThat logo as a texture: the navy original in light
    /// mode, the outlined version in dark mode (reloaded when the mode changes).
    pub fn logo(&mut self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        let dark = theme::is_dark();
        if self.logo.as_ref().map(|(d, _)| *d) != Some(dark)
            && let Ok(img) = crate::icon::decode(crate::icon::logo_png(dark))
        {
            let color = egui::ColorImage::from_rgba_unmultiplied(
                [img.width as usize, img.height as usize],
                &img.pixels,
            );
            let tex = {
                // Drawn far below its own size: without mipmaps its rings alias.
                let smooth = egui::TextureOptions::LINEAR
                    .with_mipmap_mode(Some(egui::TextureFilter::Linear));
                ctx.load_texture("copythat-header-logo", color, smooth)
            };
            self.logo = Some((dark, tex));
        }
        self.logo.as_ref().map(|(_, t)| t.clone())
    }
}

/// Room for the check circle while rows are picked to paste together.
const CHECK_W: f32 = 22.0;
/// Height of the merge bar (its frame) and the gap above it.
const MERGE_BAR_H: f32 = 38.0;
const MERGE_BAR_GAP: f32 = 6.0;

/// A 14 px pick circle: filled with a check when picked, a ring otherwise.
fn paint_check_circle(p: &egui::Painter, center: egui::Pos2, on: bool) {
    let c = theme::p();
    if on {
        p.circle_filled(center, 7.0, c.accent);
        let s = Stroke::new(1.6, egui::Color32::WHITE);
        p.line_segment([center + vec2(-3.2, 0.2), center + vec2(-0.9, 2.5)], s);
        p.line_segment([center + vec2(-0.9, 2.5), center + vec2(3.4, -2.4)], s);
    } else {
        p.circle_stroke(center, 6.5, Stroke::new(1.2, c.border_active));
    }
}

/// The digit that pastes a row (Alt+digit), as a key cap at the row's
/// right edge, drawn while Alt is held.
fn paint_quick_key(ui: &egui::Ui, row: egui::Rect, n: usize) {
    let c = theme::p();
    let p = ui.painter();
    let g = p.layout_no_wrap(
        format!("{}{n}", alt_key("")),
        theme::semibold(theme::size::CAPTION),
        c.text,
    );
    let size = vec2(g.size().x + 10.0, 18.0);
    let cap = egui::Rect::from_min_size(
        pos2(row.right() - PAD_X - size.x, row.center().y - size.y / 2.0),
        size,
    );
    p.rect(
        cap,
        4.0,
        c.card,
        Stroke::new(1.0, c.border_strong),
        StrokeKind::Inside,
    );
    p.galley(cap.center() - g.size() / 2.0, g, c.text);
}

/// How much of the list's scroll bar shows, `since` the list last
/// scrolled: all of it for a moment, then a short fade. None: hidden.
fn scroll_bar_opacity(since: Option<Duration>) -> f32 {
    const HOLD: f32 = 0.8;
    const FADE: f32 = 0.3;
    let Some(since) = since else { return 0.0 };
    let t = since.as_secs_f32();
    (1.0 - (t - HOLD) / FADE).clamp(0.0, 1.0)
}

/// The search field at rest: a soft grey well, close to Apple's system
/// fill in both modes (lighter than the window in dark mode).
fn search_fill(c: &theme::Palette) -> egui::Color32 {
    theme::control_fill(c, c.card_hover)
}

/// "Alt+" before a key, or "⌥" on macOS.
fn alt_key(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("⌥{key}")
    } else {
        format!("Alt+{key}")
    }
}

/// Alt+1…9 (Option on macOS): the list row to paste, counted from 0.
fn quick_paste_key(ctx: &egui::Context) -> Option<usize> {
    const KEYS: [Key; 9] = [
        Key::Num1,
        Key::Num2,
        Key::Num3,
        Key::Num4,
        Key::Num5,
        Key::Num6,
        Key::Num7,
        Key::Num8,
        Key::Num9,
    ];
    ctx.input_mut(|i| KEYS.iter().position(|&k| i.consume_key(Modifiers::ALT, k)))
}

/// The search text with `word` switched on or off. A kind word (`link:`,
/// `image:`, `code:`) replaces any other kind word, and a day word any other
/// day word, since only one of each can apply.
fn toggle_filter_word(query: &str, word: &str, on: bool) -> String {
    const KINDS: [&str; 5] = ["link:", "links:", "image:", "images:", "code:"];
    const DAYS: [&str; 2] = ["today:", "yesterday:"];
    let group: &[&str] = if DAYS.contains(&word) { &DAYS } else { &KINDS };
    let mut words: Vec<&str> = query
        .split_whitespace()
        .filter(|w| !group.contains(&w.to_lowercase().as_str()))
        .collect();
    if on {
        words.insert(0, word);
    }
    let mut out = words.join(" ");
    // A trailing space lets the user type the search words straight after.
    if !out.is_empty() {
        out.push(' ');
    }
    out
}

/// A label chip that toggles: ink when on, outlined when off. Returns true
/// when clicked.
pub(crate) fn label_chip(ui: &mut egui::Ui, label: &str, on: bool, enabled: bool) -> bool {
    let c = theme::p();
    let color = if on { c.on_ink } else { c.text };
    let g = ui.painter().layout_no_wrap(
        label.to_string(),
        theme::regular(theme::size::SECONDARY),
        color,
    );
    let size = vec2(g.size().x + 20.0, 24.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (r, resp) = ui.allocate_exact_size(size, sense);
    let resp = if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };
    let (fill, stroke) = match (on, resp.hovered() && enabled) {
        (true, _) => (c.ink, c.ink),
        (false, true) => (c.card_hover, c.border_strong),
        (false, false) => (c.surface, c.border_strong),
    };
    let p = ui.painter();
    p.rect(
        r,
        CornerRadius::same(12),
        fill,
        Stroke::new(1.0, stroke),
        egui::StrokeKind::Inside,
    );
    let text_color = if enabled { color } else { c.border_active };
    p.galley_with_override_text_color(r.center() - g.size() / 2.0, g, text_color);
    resp.clicked()
}

/// An empty list's icon: drawn muted in a soft 44 px circle.
fn empty_icon(ui: &mut egui::Ui, icon: theme::IconPainter) {
    let c = theme::p();
    let (r, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 22.0, c.card);
    icon(
        ui,
        egui::Rect::from_center_size(r.center(), vec2(20.0, 20.0)),
        c.text_muted,
    );
}

/// The first-run card on an empty History tab: how to open the list and
/// what the app does, until the first item is copied or written.
fn welcome_card(ui: &mut egui::Ui, popup_hotkey: &str) {
    let c = theme::p();
    ui.add_space(20.0);
    egui::Frame::new()
        .fill(c.card)
        .corner_radius(CornerRadius::same(theme::panel_radius()))
        .inner_margin(egui::Margin::same(18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(t("Welcome to CopyThat"))
                    .font(theme::semibold(theme::size::TITLE))
                    .color(c.text),
            );
            if !popup_hotkey.is_empty() {
                ui.add_space(2.0);
                theme::muted(
                    ui,
                    &tf(
                        "Press {0} to open your clipboard history.",
                        &[&popup_hotkey],
                    ),
                );
            }
            ui.add_space(12.0);
            let tips: [(theme::IconPainter, &str); 4] = [
                (
                    theme::icon_copy,
                    t("Copy text or a screenshot and it shows up here."),
                ),
                (
                    theme::icon_pin,
                    t("Pin what you use often to keep it in Pinned."),
                ),
                (
                    theme::icon_note,
                    t("Write notes and set reminders in Notes."),
                ),
                (
                    theme::icon_search,
                    t("Search everything from the box above."),
                ),
            ];
            for (icon, tip) in tips {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                    ui.painter().circle_filled(
                        r.center(),
                        14.0,
                        theme::control_fill(&c, c.surface),
                    );
                    icon(
                        ui,
                        egui::Rect::from_center_size(r.center(), vec2(15.0, 15.0)),
                        c.text,
                    );
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(tip)
                                .font(theme::regular(theme::size::CALLOUT))
                                .color(c.text),
                        )
                        .wrap(),
                    );
                });
                ui.add_space(4.0);
            }
        });
}

/// When `key` was first seen, restarting the clock at `start` when it
/// differs from the last one (a new view or tab).
fn since_changed<K: PartialEq + Copy>(last: &mut Option<(K, f64)>, key: K, start: f64) -> f64 {
    match *last {
        Some((k, at)) if k == key => at,
        _ => {
            *last = Some((key, start));
            start
        }
    }
}

/// When motion that starts now should count as started: now after a
/// click, or long done after a key, so keyboard changes skip their motion.
fn motion_start(ctx: &egui::Context, keyboard: bool) -> f64 {
    if keyboard {
        f64::NEG_INFINITY
    } else {
        ctx.input(|i| i.time)
    }
}

/// A shortcut with the command key: "⌘P" on macOS, "Ctrl+P" elsewhere
/// (egui's `Modifiers::COMMAND`). An empty key gives just the prefix.
fn command_key(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("⌘{key}")
    } else {
        format!("Ctrl+{key}")
    }
}

/// Tab switching keys: Ctrl+Tab / Ctrl+Shift+Tab cycle (real Ctrl on every
/// OS, since Cmd+Tab belongs to macOS), and Ctrl/Cmd+1, 2, 3 jump.
fn tab_shortcut(ctx: &egui::Context, current: Tab) -> Option<Tab> {
    let n = Tab::ALL.len();
    let i = current.index();
    ctx.input_mut(|inp| {
        // Shift first: `consume_key` ignores an extra Shift.
        if inp.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab) {
            return Some(Tab::ALL[(i + n - 1) % n]);
        }
        if inp.consume_key(Modifiers::CTRL, Key::Tab) {
            return Some(Tab::ALL[(i + 1) % n]);
        }
        [Key::Num1, Key::Num2, Key::Num3]
            .iter()
            .position(|&k| inp.consume_key(Modifiers::COMMAND, k))
            .map(|j| Tab::ALL[j])
    })
}

/// What a preview card shows for a text copy or a note.
fn card_content<'a>(data: &PopupData<'a>, id: Uuid) -> Option<preview_card::Content<'a>> {
    if let Some(e) = data.store.get(id) {
        return (e.kind == EntryKind::Text).then(|| preview_card::Content::of_entry(e));
    }
    data.notes.get(id).map(preview_card::Content::of_note)
}

/// A floating card: a soft wide shadow under a tight one, on the raised
/// fill with a hairline edge.
fn card_frame(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let c = theme::p();
    let radius = CornerRadius::same(theme::panel_radius());
    let edge = if c.dark {
        Color32::from_white_alpha(18)
    } else {
        c.border
    };
    egui::Frame::new()
        .corner_radius(radius)
        .shadow(theme::shadow_ambient(&c))
        .show(ui, |ui| {
            egui::Frame::new()
                .fill(theme::raised_fill(&c))
                .stroke(Stroke::new(1.0, edge))
                .corner_radius(radius)
                .shadow(theme::shadow_key(&c))
                .inner_margin(egui::Margin::symmetric(14, 10))
                .show(ui, add);
        });
}

/// Up to two lines of the 120-character preview, "…" when cut.
fn title_galley(ui: &egui::Ui, entry: &Entry, width: f32) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        store::preview(&entry.text, PREVIEW_CHARS),
        theme::text_format(theme::regular(theme::size::BODY), theme::p().text),
    );
    job.wrap = egui::text::TextWrapping {
        max_width: width,
        max_rows: 2,
        break_anywhere: false,
        overflow_character: Some('…'),
    };
    ui.fonts_mut(|f| f.layout_job(job))
}

/// Displayed thumbnail size of a `[width, height]` image: fit in
/// THUMB_MAX_W × THUMB_MAX_H.
fn thumb_size([w, h]: [u32; 2]) -> egui::Vec2 {
    let s = vec2(w as f32, h as f32);
    let scale = (THUMB_MAX_H / s.y).min(THUMB_MAX_W / s.x).min(1.0);
    s * scale
}

/// "Pinned · manual · 2 min ago", "1920×1080 · 1.2 MB · just now", ...
fn sub_label(entry: &Entry, now: chrono::DateTime<Utc>) -> String {
    let mut parts: Vec<String> = Vec::new();
    if entry.pinned {
        parts.push(t("Pinned").into());
    }
    if entry.kind == EntryKind::Image {
        let [w, h] = entry.image_size.unwrap_or([0, 0]);
        parts.push(format!("{w}×{h}"));
        parts.push(store::format_bytes(entry.image_bytes.unwrap_or(0)));
    }
    if entry.manual {
        parts.push(t("manual").into());
    }
    if let Some(at) = entry.expires_at.filter(|_| !entry.pinned) {
        // Round up, so "1 min" shows until the copy is gone.
        let minutes = ((at - now).num_seconds().max(0) + 59) / 60;
        parts.push(tf("deletes in {0} min", &[&minutes.max(1)]));
    }
    if let Some(app) = &entry.source_app {
        parts.push(tf("from {0}", &[app]));
    }
    parts.push(store::relative_time(entry.updated_at, now));
    parts.join(" · ")
}

/// Compact section header ("Notes", "Pinned", "History") inside the scroll
/// area, with an optional icon before the label. `accent` tints the icon
/// and label with the accent colour (pinned groups).
fn section_header(
    ui: &mut egui::Ui,
    width: f32,
    label: &str,
    icon: Option<theme::IconPainter>,
    accent: bool,
) {
    let c = theme::p();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let mut tx = rect.left() + PAD_X;
        if let Some(paint) = icon {
            let ir =
                egui::Rect::from_center_size(pos2(tx + 6.0, rect.center().y), vec2(12.0, 12.0));
            paint(ui, ir, if accent { c.accent } else { c.text_muted });
            tx += 18.0;
        }
        p.text(
            pos2(tx, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            theme::semibold(theme::size::CAPTION),
            if accent { c.accent_text } else { c.text_muted },
        );
    }
}

impl PendingDelete {
    /// The action that carries out the delete for good.
    fn action(self) -> UiAction {
        match self {
            Self::Entry(id) => UiAction::Delete(id),
            Self::Note(id) => UiAction::DeleteNote(id),
        }
    }
}

/// Stable id of a row's entry or note.
fn row_id(row: Row, store: &Store, notes: &NoteStore) -> Option<Uuid> {
    match row {
        Row::Entry(i) => store.entries.get(i).map(|e| e.id),
        Row::Note(i) => notes.notes.get(i).map(|n| n.id),
    }
}

fn row_section(row: Row, store: &Store) -> Section {
    match row {
        Row::Note(_) => Section::Notes,
        Row::Entry(i) if store.entries[i].pinned => Section::PinnedEntries,
        Row::Entry(_) => Section::History,
    }
}

/// A note's title as shown: its title, else its first line, else
/// "Untitled note".
fn note_title(note: &Note) -> String {
    note.display_title()
        .map(str::to_string)
        .unwrap_or_else(|| t("Untitled note").to_string())
}

/// "Image 1920×1080 · 1.2 MB" for images, the preview for text.
fn row_title(entry: &Entry) -> String {
    match entry.kind {
        EntryKind::Text => store::preview(&entry.text, PREVIEW_CHARS),
        EntryKind::Image => {
            let [w, h] = entry.image_size.unwrap_or([0, 0]);
            tf(
                "Image {0}×{1} · {2}",
                &[&w, &h, &store::format_bytes(entry.image_bytes.unwrap_or(0))],
            )
        }
    }
}

/// Paint a row action button (no interaction — the row handles all clicks
/// and uses pointer position to decide which button was hit).
/// A list row's fill: a soft accent tint when selected, light grey on
/// hover, nothing otherwise (the window shows through).
fn row_fill(selected: bool, hovered: bool) -> egui::Color32 {
    let c = theme::p();
    if selected {
        theme::selected_fill(&c, c.accent_soft)
    } else if hovered {
        theme::control_fill(&c, c.card_hover)
    } else {
        egui::Color32::TRANSPARENT
    }
}

/// The shape a row's fill takes: rounded, with a hairline of space above
/// and below so neighbouring rows read as separate without divider lines.
fn row_shape(rect: egui::Rect) -> egui::Rect {
    rect.shrink2(vec2(0.0, 1.0))
}

fn paint_row_bg(p: &egui::Painter, rect: egui::Rect, fill: egui::Color32) {
    if fill != egui::Color32::TRANSPARENT {
        p.rect_filled(
            row_shape(rect),
            CornerRadius::same(theme::row_radius()),
            fill,
        );
    }
}

/// Behind a row's hover buttons: the row's `content` fades out under them, and
/// the buttons sit together on a small raised pill, so they read as one
/// toolbar instead of icons floating over the text.
fn paint_button_pill(
    p: &egui::Painter,
    row: egui::Rect,
    content: egui::layers::ShapeIdx,
    count: usize,
    size: f32,
    gap: f32,
) {
    const FADE_W: f32 = 24.0;
    let c = theme::p();
    let span = count as f32 * size + count.saturating_sub(1) as f32 * gap;
    let cy = row.center().y;
    let pill = egui::Rect::from_min_max(
        pos2(row.right() - PAD_X - span - 3.0, cy - size / 2.0 - 3.0),
        pos2(row.right() - PAD_X + 3.0, cy + size / 2.0 + 3.0),
    );
    theme::trail_off(p, content, pill.left() - 2.0, FADE_W);
    let radius = theme::control_radius().min((pill.height() / 2.0) as u8);
    let corner = CornerRadius::same(radius);
    if theme::glass().is_none() {
        // It would show through the pill on glass.
        p.add(theme::shadow_key(&c).as_shape(pill, corner));
    }
    let fill = if c.dark {
        c.card_hover.lerp_to_gamma(c.text, 0.07)
    } else {
        c.surface
    };
    p.rect(
        pill,
        corner,
        theme::control_fill(&c, fill),
        Stroke::new(1.0, c.border.gamma_multiply(if c.dark { 0.6 } else { 1.0 })),
        StrokeKind::Inside,
    );
}

fn paint_row_button(
    ui: &egui::Ui,
    rect: egui::Rect,
    paint: theme::IconPainter,
    pointer: Option<egui::Pos2>,
    tooltip: &str,
) {
    let c = theme::p();
    let hovered = pointer.is_some_and(|p| rect.contains(p));
    // Held down: the button pulls in a little and darkens, so the click
    // feels heard before the row acts on it.
    let pressed = hovered && ui.input(|i| i.pointer.primary_down());
    // Inset 2 px inside the row, so 2 px less rounded than other controls.
    let corner = CornerRadius::same(theme::nested(theme::control_radius(), 2));
    let painter = ui.painter();
    // A wash of the text colour, so the hover shows on the pill in either
    // mode and with any accent.
    if pressed {
        painter.rect_filled(
            rect.shrink(theme::PRESS_INSET),
            corner,
            c.text.gamma_multiply(0.14),
        );
    } else if hovered {
        painter.rect_filled(rect, corner, c.text.gamma_multiply(0.08));
    }
    if hovered {
        // Tooltip: paint a small label below the button.
        let font = theme::regular(theme::size::CAPTION);
        let galley = painter.layout_no_wrap(tooltip.to_string(), font, c.text);
        let tip_pos = pos2(rect.center().x - galley.size().x / 2.0, rect.bottom() + 2.0);
        let tip_rect = egui::Rect::from_min_size(tip_pos, galley.size()).expand(3.0);
        painter.rect_filled(tip_rect, egui::CornerRadius::same(4), c.card);
        painter.rect_stroke(
            tip_rect,
            egui::CornerRadius::same(4),
            Stroke::new(1.0, c.border),
            egui::StrokeKind::Inside,
        );
        painter.galley(tip_pos, galley, c.text);
    }
    let icon = if pressed { 13.0 } else { 14.0 };
    let icon_rect = egui::Rect::from_center_size(rect.center(), vec2(icon, icon));
    paint(ui, icon_rect, if hovered { c.text } else { c.text_muted });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Source;

    #[test]
    fn picked_reminder_time_is_local() {
        use chrono::Timelike;
        let date = chrono::NaiveDate::from_ymd_opt(2030, 1, 2).unwrap();
        let at = local_to_utc(date, 18, 30).unwrap();
        let local = at.with_timezone(&chrono::Local);
        assert_eq!(local.date_naive(), date);
        assert_eq!((local.hour(), local.minute()), (18, 30));
        assert!(local_to_utc(date, 24, 0).is_none());
        assert!(local_to_utc(date, 9, 60).is_none());
    }

    #[test]
    fn month_grid_is_whole_weeks_from_monday() {
        use chrono::{Datelike, Weekday};
        for (y, m) in [(2026, 12), (2027, 2), (2028, 2), (2026, 6), (2027, 8)] {
            let first = chrono::NaiveDate::from_ymd_opt(y, m, 1).unwrap();
            let days = month_grid(first);
            assert_eq!(days.len() % 7, 0, "{y}-{m}");
            assert!((28..=42).contains(&days.len()), "{y}-{m}");
            assert_eq!(days[0].weekday(), Weekday::Mon);
            assert!(days.contains(&first));
            let last = first
                .checked_add_months(chrono::Months::new(1))
                .unwrap()
                .pred_opt()
                .unwrap();
            assert!(days.contains(&last), "{y}-{m}");
            assert!(days.windows(2).all(|w| w[1] == w[0].succ_opt().unwrap()));
        }
        // February 2027 starts on a Monday and has 28 days: four rows exactly.
        let feb = chrono::NaiveDate::from_ymd_opt(2027, 2, 1).unwrap();
        assert_eq!(month_grid(feb).len(), 28);
    }

    #[test]
    fn tabs_split_pinned_and_unpinned() {
        let mut e = Entry::new_text("x".into(), Source::Manual);
        assert!(Tab::History.shows(&e));
        assert!(!Tab::Pinned.shows(&e));
        e.pinned = true;
        assert!(!Tab::History.shows(&e));
        assert!(Tab::Pinned.shows(&e));
        assert!(!Tab::Notes.shows(&e));
    }

    #[test]
    fn filter_words_toggle() {
        assert_eq!(toggle_filter_word("vendor", "link:", true), "link: vendor ");
        assert_eq!(
            toggle_filter_word("link: vendor", "code:", true),
            "code: vendor "
        );
        assert_eq!(
            toggle_filter_word("Link: vendor", "link:", false),
            "vendor "
        );
        assert_eq!(
            toggle_filter_word("code: x", "today:", true),
            "today: code: x "
        );
        assert_eq!(toggle_filter_word("today:", "today:", false), "");
    }

    /// Rows are sized from the image, before its thumbnail is loaded.
    #[test]
    fn thumb_space_fits_the_thumbnail() {
        for (w, h) in [(640, 360), (1200, 100), (30, 20), (10, 300)] {
            let thumb = images::make_thumbnail(&image::RgbaImage::new(w, h));
            let off = thumb_size([w, h]) - thumb_size([thumb.width(), thumb.height()]);
            assert!(off.abs().max_elem() < 1.0, "{w}x{h}: off by {off:?}");
        }
    }

    #[test]
    fn sub_labels() {
        let now = Utc::now();
        let mut e = Entry::new_text("x".into(), Source::Manual);
        assert_eq!(sub_label(&e, now), "manual · just now");
        e.pinned = true;
        assert_eq!(sub_label(&e, now), "Pinned · manual · just now");

        let mut e = Entry::new_text("481 902".into(), Source::Clipboard);
        e.source_app = Some("Safari".into());
        e.expires_at = Some(now + chrono::Duration::seconds(250));
        assert_eq!(
            sub_label(&e, now),
            "deletes in 5 min · from Safari · just now"
        );
        e.pinned = true;
        assert_eq!(sub_label(&e, now), "Pinned · from Safari · just now");
    }
}
