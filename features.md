# CopyThat feature list (v0.2.0)

This file is the plan and the status board. Every feature from the v0.2.0 spec
is listed with: ID, description, default behavior, settings it depends on,
status, and the file(s) that implement it.

Status values: **planned** · **in progress** · **done** · **deferred**.

## Audit of the existing tree (before any v0.2.0 code)

The folder already contains CopyThat v0.1.0 (text-only). Audit result:

| Area | Exists? | Evidence |
|---|---|---|
| Text polling, dedupe, own-write skip, sensitive skip | yes | `clipboard.rs::watch_loop`, `clipboard.rs::decide`, `WatcherShared::take_if_own_write`, `win32.rs::clipboard_is_marked_sensitive`, `store.rs::Store::add_text` |
| Storage v1 (atomic save, debounce, quarantine) | yes, needs v2 | `store.rs::Store::save_now`, `Store::maybe_save`, `Store::load` (quarantine name is `history.corrupt.json`, v2 wants a timestamp) |
| Eviction by count, pinned exempt | yes, needs 0 = unlimited + storage limit | `store.rs::Store::evict` |
| Pin / unpin | yes | `store.rs::Store::toggle_pin`, `app.rs::toggle_pin_selected` |
| Popup, search, keys, tooltip, focus-loss close, centering | yes, needs header buttons, image rows, pinned-delete confirm | `app.rs::handle_keys`, `app.rs::draw_list`, `app.rs::ui`, `win32.rs::center_on_cursor_monitor`, `store.rs::filter_indices` |
| Auto-paste | yes | `paste.rs::restore_focus`, `paste.rs::send_ctrl_v_later`, `app.rs::choose_selected` |
| Tray | yes, needs new menu | `tray.rs::Tray::new` |
| Single instance | yes | `win32.rs::acquire_single_instance` |
| Start with Windows (HKCU Run) | yes | `win32.rs::set_start_with_windows`, `win32.rs::start_with_windows_enabled` |
| Popup hotkey + change handling | yes, needs second hotkey | `hotkey.rs::Hotkeys::set`, `hotkey.rs::parse` |
| Logging, daily rotation, 7 files | yes | `main.rs::init_logging` |
| Images, capture modes, manual entry, About, storage limit, icon asset | no | — |

Existing features are kept and extended, not rebuilt.

## Features

### F1. Text clipboard history
| ID | Description | Default | Settings | Status | Files |
|---|---|---|---|---|---|
| F1.1 | Background thread polls about every 500 ms (reads only when the clipboard sequence number changes) and sends entries to the UI thread over a channel | on | `capture_mode` | done (v0.1: `clipboard.rs::watch_loop`) | clipboard.rs |
| F1.2 | Record non-empty text exactly, no trimming | on | — | done (`store.rs::Store::add_text`) | store.rs |
| F1.3 | Skip if identical to the newest entry | on | — | done (`Store::add_text`) | store.rs |
| F1.4 | Identical entry elsewhere moves to the top (and gets a new `updated_at`) | on | — | done (`Store::add`, text and image) | store.rs |
| F1.5 | Ignore our own clipboard writes ("last written by us") | on | — | done (`clipboard.rs::WatcherShared::take_if_own_write`: sequence number or text; test `own_write_is_consumed_once`) | clipboard.rs |
| F1.6 | Skip content marked `ExcludeClipboardContentFromMonitorProcessing` (RegisterClipboardFormatW + IsClipboardFormatAvailable) | on | — | done (`win32.rs::clipboard_is_marked_sensitive`), applies to images too | win32.rs, clipboard.rs |

### F2. Image clipboard support
Default: **off**. Images can be screenshots of private content and use much
more disk than text, so capturing them is opt-in.

| ID | Description | Default | Settings | Status | Files |
|---|---|---|---|---|---|
| F2.1 | Capture bitmap images when there is no text on the clipboard | off | `capture_images` | done (`clipboard.rs::capture_image`; text wins when both are present) | clipboard.rs |
| F2.2 | Store as PNG at `%APPDATA%\CopyThat\images\<hash>.png`; history.json keeps only hash and metadata | — | — | done (`images.rs::store_image`, `store.rs::Store::add_image`; test `image_entries_survive_save_and_reload`) | images.rs, store.rs |
| F2.3 | Dedupe by BLAKE3 hash of the PNG bytes | — | — | done (`images.rs::hash_hex`; tests `same_bytes_give_same_hash`, `same_image_twice_is_one_entry_and_one_file`) | images.rs, store.rs |
| F2.4 | Thumbnail about 64 px high plus dimensions in the popup. A small thumbnail PNG is cached in `images\thumbs\<hash>.png` so the popup never decodes full-size images | — | — | done (`images.rs::make_thumbnail`, `load_thumbnail`; `popup_ui.rs::PopupUi::thumb`) | images.rs, popup_ui.rs |
| F2.5 | Choosing an image puts it back on the clipboard as an image | — | — | done (`app.rs::choose`, `clipboard.rs::write_image`) | clipboard.rs, app.rs |
| F2.6 | Per-image size limit (PNG bytes); larger images are skipped and the skip is logged | 10 MB | `max_image_mb` | done (`images.rs::store_image`; tests `oversize_images_are_skipped`, `oversize_image_is_skipped_and_nothing_recorded`) | images.rs |
| F2.7 | Evicting or deleting an entry deletes its PNG (and thumbnail) | — | — | done (`Store::evict`, `Store::remove`, `Store::clear_unpinned` call `images::delete_files`; tests `deleting_an_entry_deletes_its_png`, `evicting_and_clearing_delete_pngs_but_pinned_survive`) | store.rs, images.rs |
| F2.8 | Startup cleanup of PNG files no entry refers to (for example after a crash) | — | — | done (`images.rs::cleanup_orphans`, called in `main.rs`; skipped if history was corrupt; test `orphans_are_cleaned_but_other_files_kept`) | images.rs, main.rs |

### F3. Capture modes
| ID | Description | Default | Settings | Status | Files |
|---|---|---|---|---|---|
| F3.1 | `always`: every copy is recorded | **always** | `capture_mode` | done (`clipboard.rs::decide`, `watch_loop`) | clipboard.rs |
| F3.2 | `hotkey_only`: nothing recorded automatically; the capture hotkey saves the current clipboard. The capture hotkey is registered **only in this mode**, so `Ctrl+Shift+C` (used by terminals and browser dev tools) is not taken away from other apps the rest of the time | — | `capture_mode`, `capture_hotkey` | done (`clipboard.rs::WatcherCmd::CaptureNow`, `app.rs::sync_capture_hotkey`; test `decisions_hotkey_only_and_paused`) | clipboard.rs, hotkey.rs, app.rs |
| F3.3 | `paused`: nothing recorded until resumed. The pause toggle returns to the last non-paused mode (`resume_capture_mode`) | — | `capture_mode`, `resume_capture_mode` | done (`settings.rs::Settings::toggle_pause`, `app.rs::toggle_pause`) | clipboard.rs, app.rs |
| F3.4 | Mode choice and pause toggle visible in the tray (radio-style submenu plus Pause/Resume item) and the settings panel | — | — | done (`tray.rs::Tray::set_mode`, `settings.rs::SettingsPanel::show`) | tray.rs, settings.rs |

### F4. Limits
| ID | Description | Default | Settings | Status | Files |
|---|---|---|---|---|---|
| F4.1 | `max_entries`: 20–1000, or 0 = unlimited | 200 | `max_entries` | done (`settings.rs::clamp_max_entries`, `store.rs::Store::evict`) | settings.rs, store.rs |
| F4.2 | Warning in settings when unlimited is chosen | — | `max_entries` | done (`settings.rs::SettingsPanel::show`, also warns when both limits are off) | settings.rs |
| F4.3 | `max_storage_mb` (0 = unlimited): evict oldest unpinned entries while text bytes + image file bytes exceed it | 500 | `max_storage_mb` | done (`Store::evict`, `Store::total_bytes`; test `unlimited_entries_still_respect_max_storage`) | store.rs |
| F4.4 | Pinned entries are exempt from both limits | — | — | done (`Store::evict`) | store.rs |

### F5. Manual entry
| ID | Description | Default | Settings | Status | Files |
|---|---|---|---|---|---|
| F5.1 | "Add entry" button in the popup opens a multi-line box (Ctrl+Enter saves, Esc cancels) | — | — | done (`popup_ui.rs::editor_view`, `save_editor`) | popup_ui.rs, app.rs |
| F5.2 | Saved as a normal text entry with `"manual": true`, `"source": "manual"`, through the same dedupe rules. If the text already exists, that entry moves to the top and is marked manual | — | — | done (`Store::add_text` with `Source::Manual`; test `manual_entry_goes_through_dedupe`) | store.rs |
| F5.3 | Tray "Add entry" opens the same box | — | — | done (`TrayCommand::AddEntry` -> `app.rs::show_popup(View::AddEntry)`) | tray.rs, app.rs |

### F6. Pinned entries
| ID | Description | Default | Settings | Status | Files |
|---|---|---|---|---|---|
| F6.1 | Ctrl+P pins or unpins the selected entry | — | — | done (`app.rs::handle_keys`, `Store::toggle_pin`) | popup_ui.rs, store.rs |
| F6.2 | Pinned shown first with a 📌 marker | — | — | done (`store.rs::filter_indices`, `app.rs::draw_list`) | store.rs, popup_ui.rs |
| F6.3 | Exempt from eviction | — | — | done (see F4.4) | store.rs |

### F7. Popup window
| ID | Description | Default | Settings | Status | Files |
|---|---|---|---|---|---|
| F7.1 | Opens on hotkey, centered on the cursor's monitor, always on top, closes on focus loss; app start shows no popup | Ctrl+Shift+V | `hotkey` | done (`app.rs::show_popup`, `enforce_hidden`, `win32.rs::center_on_cursor_monitor`) | app.rs, win32.rs |
| F7.2 | Search box focused on open, case-insensitive substring, empty = all | — | — | done (`store.rs::filter_indices`, `popup_ui.rs::header`) | popup_ui.rs, store.rs |
| F7.3 | List: pinned first then newest; 120-char preview with ↵, or a thumbnail plus dimensions; relative time | — | — | done (`popup_ui.rs::list`, `row_title`) | popup_ui.rs |
| F7.4 | Keys: Up/Down, Enter, Esc, Ctrl+P, Delete | — | — | done (`popup_ui.rs::handle_keys`) | popup_ui.rs |
| F7.5 | Delete (an entry, pinned or not, or a note) is instant with a 5 s Undo toast and Ctrl+Z; the delete is finished when the toast runs out, the popup hides or the app quits (before: a confirm bar for pinned entries and notes) | — | — | done (`popup_ui.rs::{start_removal, undo_removal, undo_toast, take_removal}`, `app.rs::finish_removal`) | popup_ui.rs, app.rs |
| F7.6 | Click chooses; hover tooltip with full text (about 1000 chars) | — | — | done (`popup_ui.rs::list`) | popup_ui.rs |
| F7.7 | Header "i" button (About) and "Add entry" button | — | — | done (`popup_ui.rs::header`) | popup_ui.rs |

### F8. Auto-paste
| ID | Description | Default | Settings | Status | Files |
|---|---|---|---|---|---|
| F8.1 | Store the foreground window before the popup opens | — | — | done (`main.rs` hotkey handler calls `win32::foreground_window`) | main.rs, win32.rs |
| F8.2 | On choose: hide, restore focus, wait about 80 ms, send Ctrl+V via enigo; copy only if focus restore fails | off | `auto_paste` | done (`paste.rs`, `app.rs::choose_selected`); also used for images | paste.rs, app.rs |

### F9. About dialog and branding
| ID | Description | Default | Settings | Status | Files |
|---|---|---|---|---|---|
| F9.1 | About dialog from the popup "i" button and the tray "About CopyThat" | — | — | done (`about.rs::About::show`, `popup_ui.rs::header`, `TrayCommand::About`) | about.rs, popup_ui.rs, tray.rs |
| F9.2 | Shows name, version (`CARGO_PKG_VERSION`), the text exactly `A product of BreysonLabs`, and a link `https://breysonlabs.in` opened with ShellExecuteW | — | — | done (`about.rs` constants, `win32.rs::shell_open`; test `branding_text_is_exact`) | about.rs, win32.rs |
| F9.3 | Tray and window icon from the user-supplied logo `Icon.svg` (copied to `assets/icon-source.svg`). `tools/icon-gen` renders it with a **transparent background** (every `#F1F5F9` background/gap area becomes see-through, by difference matting) to `assets/icon.png` (256), `assets/icon-512.png`, `assets/tray.png` (32). Embedded at compile time; the tray shows a greyed copy while paused. The tray, window, header and About use outlined variants (`assets/icon-outlined.png`, `assets/tray.png`) with a thin `#F1F5F9` outline, because the plain navy art was nearly invisible on the dark taskbar and popup (checked by screenshot). The popup header also shows the logo. The exe file icon is embedded by build.rs (F14.7) | — | — | done (`icon.rs::decode`, `icon.rs::greyed`, `tray.rs::make_icon`, `main.rs::window_icon`; tests `embedded_icons_decode_with_transparency`, `greyed_keeps_shape`). About-dialog logo: planned with F9.1 | assets/, tools/icon-gen, icon.rs, tray.rs, main.rs |

### F10. Tray and lifecycle
| ID | Description | Default | Settings | Status | Files |
|---|---|---|---|---|---|
| F10.1 | Tray menu: Open CopyThat, Capture mode (Always / Hotkey only / Paused), Pause/Resume, Add entry, Clear unpinned history, Open data folder, Open logs folder, Settings, About CopyThat, Quit | — | — | done (`tray.rs::Tray::new`) | tray.rs |
| F10.2 | Start shows no popup | — | — | done (`app.rs::enforce_hidden`) | app.rs, main.rs |
| F10.3 | Single instance, `Local\` mutex, second launch exits quietly | — | — | done (`win32.rs::acquire_single_instance`) | win32.rs, main.rs |
| F10.4 | Start with Windows (HKCU Run only), shown as a switch on Settings → General. The Run value is `"<exe>" --autostart`; a sign-in start shows no notification. At startup the entry is repaired if its exe no longer exists or it lacks the flag | off | registry value, not history.json (the registry is the source of truth) | done (`win32.rs::set_start_with_windows`, `run_command`, `start_with_windows_command`; `main.rs::repair_autostart_entry`) | win32.rs, settings.rs, main.rs |

### F11. Hotkeys and settings
| ID | Description | Default | Settings | Status | Files |
|---|---|---|---|---|---|
| F11.1 | Popup hotkey | Ctrl+Shift+V | `hotkey` | done (`hotkey.rs::Hotkeys::set`) | hotkey.rs |
| F11.2 | Capture hotkey (active in hotkey_only mode) | Ctrl+Shift+C | `capture_hotkey` | done (`hotkey.rs::Slot::Capture`, `Hotkeys::set`, `hotkey::validate`) | hotkey.rs |
| F11.3 | Changing a hotkey unregisters the old one first and shows an error if another app holds it; the two hotkeys may not be equal | — | — | done (`hotkey.rs::Hotkeys::set` restores the old hotkey on failure; `app.rs::apply_hotkey`; test `validate_rejects_duplicate_of_other_hotkey`) | hotkey.rs, settings.rs |
| F11.6 | Quick note hotkey: opens the popup on a new note; Esc or Save keeps it and closes the popup. Hotkeys must all differ | Ctrl+Shift+N | `quick_note_hotkey` | done (`hotkey.rs::Slot::QuickNote`, `popup_ui.rs::start_quick_note`) | hotkey.rs, popup_ui.rs, app.rs |
| F11.7 | Note reminders: bell on a note row; presets, a custom timer, a date and time picker (month calendar from Monday, past days disabled, hour and minute steppers), remove. A notification when due (missed ones at the next start), with Snooze 5/10 min buttons (Windows toast; Linux notify-send actions when libnotify has them, else a plain notification; macOS alert with Close that gives up after 10 min); "Reminder 15:30" on the row | — | note `remind_at` | done (`notes.rs::take_due`, `app.rs::fire_reminders`, `platform::reminder_toast`; `popup_ui.rs::calendar`, `month_grid`; tests `reminders_fire_once_and_survive_edits`, `picked_reminder_time_is_local`, `month_grid_is_whole_weeks_from_monday`) | notes.rs, popup_ui.rs, app.rs, win32.rs, linux.rs, macos.rs |
| F11.8 | Note colors and labels: tag button on a note row; six colors or none; labels in use as toggle chips, a field to add one (at most 8 per note, 24 characters, case-insensitive duplicates merged); dot before the title, label chips on the row; search matches labels ("work" or "#work") | — | note `color`, `labels` (optional; unknown color reads as none) | done (`notes.rs::{NoteColor, clean_labels, set_color, set_labels, all_labels}`, `popup_ui.rs::label_menu_ui`, `label_chip`, `theme.rs::{note_color, icon_tag}`; tests `colors_and_labels_are_kept_cleaned_and_searchable`, `notes_without_or_with_unknown_colors_load`) | notes.rs, popup_ui.rs, theme.rs, app.rs |
| F11.9 | Repeating reminders: Repeat chips in the date and time picker (Once, Every day, Weekdays, Every week, Every month); when due, the reminder moves to the next occurrence in local time (one notification even if several runs were missed; monthly falls on the month's last day when it is shorter; a time skipped by a clock change moves an hour later); the row and the bell menu show the repeat; Snooze keeps it, presets and the timer clear it | — | note `repeat` (`every`, `start`; optional, unknown reads as none) | done (`notes.rs::{RepeatEvery, Repeat, next_occurrence, set_repeating_reminder, snooze, take_due_in}`, `popup_ui.rs` picker Repeat chips; test `repeating_reminders_follow_their_schedule`) | notes.rs, popup_ui.rs, app.rs |
| F11.10 | Archive notes: archive button on a note row (unpins the note); archived notes leave the Notes count and the Notes and Pinned tabs; an "Archived (n)" link above the Notes list opens them, with a back arrow; unarchive with the same button or by pinning; search still finds them, marked "Archived"; reminder, color and labels are kept | — | note `archived` (optional, written only when true) | done (`notes.rs::set_archived`, `toggle_pin`; `popup_ui.rs::{archive_bar, refresh_cache}`, `theme.rs::icon_archive`; test `archived_notes_are_unpinned_kept_and_restored`) | notes.rs, popup_ui.rs, theme.rs, app.rs |
| F11.11 | Paste as: right-click a text entry or note, or Shift+Enter on the selected row, opens a menu ("Paste as", or "Copy as" when auto-paste is off): Trimmed (no spaces at line ends or blank lines around the text; keeps \r\n), One line (all whitespace runs become one space), UPPERCASE, lowercase, and for notes Plain text; each choice's tooltip previews the result; the result goes on the clipboard as plain text and is pasted like choosing the item; the stored item is unchanged; an empty result shows "Nothing to paste" | Shift+Enter | — | done (`paste_as.rs::PasteAs`, `popup_ui.rs::{paste_menu_ui, open_paste_menu}`, `app.rs::paste_as`; test `each_choice_changes_only_what_it_says`) | paste_as.rs, popup_ui.rs, app.rs |
| F11.12 | Markdown export and import in Settings → Storage → Notes. Export writes every note (archived too) to a new folder "CopyThat notes YYYY-MM-DD HHMM" in Documents (home if none) as `<title>.md`: front matter with `created`, `updated`, and when set `pinned`, `archived`, `color`, `labels`; then `# Title` and the body; rich notes are converted from the editor's HTML (h1–h3, bold, italic, strikethrough, code, pre, quotes, lists, checklists, tables, links, line breaks, hr) and their images are copied to `images/`; file names are made safe on every system and never overwrite (" (2)"); reminders are not exported; the folder opens. Import opens the system file picker (Windows: Open dialog via PowerShell; macOS: Open panel via osascript; Linux: zenity, else kdialog), reads .md/.markdown/.txt files up to 5 MB as UTF-8, takes title from front matter, a first `# ` heading or the file name, keeps the body as plain text, adds the notes at the top in order and shows them on the Notes tab ("Imported {0} notes"); cancel returns to Settings | — | — | done (`markdown.rs::{note_to_markdown, html_to_markdown, export_notes, parse_markdown_note, read_markdown_file}`, `notes.rs::NoteStore::import`, `platform::pick_text_files`, `app.rs::{export_notes, start_import, finish_import}`; tests `editor_html_becomes_markdown`, `export_then_import_keeps_the_note`, `plain_markdown_files_import`, `exported_file_names_are_safe_and_unique`, `imported_notes_go_on_top_in_order`) | markdown.rs, notes.rs, app.rs, settings.rs, linux.rs, macos.rs, win32.rs |
| F11.4 | Settings panel: hotkeys, capture mode, pause, auto_paste, max_entries, max_storage_mb, image capture, image size limit, clear history, open data folder, start with Windows | — | all | done (`settings.rs::SettingsPanel::show`, `app.rs::apply_settings_action`) | settings.rs |
| F11.5 | Every setting is stored under `"settings"` in history.json and survives restarts | — | all | done (`settings.rs::Settings`; test `all_settings_survive_a_restart`) | settings.rs, store.rs |

### F12. Storage
| ID | Description | Default | Settings | Status | Files |
|---|---|---|---|---|---|
| F12.1 | Schema version 2 (`kind`, `text`, `image_file`, `image_size`, `created_at`, `updated_at`, `pinned`, `manual`, `source`). One extra field, `image_bytes`, is added to image entries for the storage limit | — | — | done (`store.rs::Entry`, `HistoryFile`) | store.rs |
| F12.2 | Stable UUID plus `updated_at` (set on create, move-to-top, pin change, manual flag change) so a future sync can merge | — | — | done (`Store::add`, `Store::toggle_pin`) | store.rs |
| F12.3 | Atomic writes (temp file in the same folder, then rename) | — | — | done (`Store::save_now`) | store.rs |
| F12.4 | Corrupt file renamed to `history.corrupt-<timestamp>.json`, start empty, never crash | — | — | done (`Store::quarantine`, `corrupt_file_name`) | store.rs |
| F12.5 | Debounced saves (about 1/s) | — | — | done (`Store::maybe_save`) | store.rs |
| F12.6 | **Migration v1 → v2.** v0.1.0 wrote version 1 files, so this is needed. Each v1 entry becomes `kind: "text"`, `updated_at = created_at`, `manual: false`, `source: "clipboard"`. `capture_paused: true` becomes `capture_mode: "paused"`. The v1 file is kept as `history.v1.bak.json` before the first v2 save | — | — | done (`store.rs::migrate_v1`; test `v1_file_is_migrated`) | store.rs |

### F14. Visual design and start feedback (user requests after v0.2.0 spec)
| ID | Description | Default | Settings | Status | Files |
|---|---|---|---|---|---|
| F14.1 | Redesign to the supplied mockup: light theme, Segoe UI, rounded popup with navy border (DWM rounded corners on Windows 11), search box with icon, round icon buttons, two-line previews with sub-labels, teal-tinted pinned rows, image cards, hairline separators | — | — | done (`theme.rs`, `popup_ui.rs`, `win32.rs::style_popup_window`; checked by screenshot) | theme.rs, popup_ui.rs, app.rs, win32.rs |
| F14.2 | Settings with sidebar (General, Capture, Storage, Hotkeys), segmented capture-mode control, switches, spinners with chevrons, warning banner | — | — | done (`settings.rs::SettingsPanel::show`, `theme::segmented`, `theme::toggle`, `theme::spinner`); screenshot-verified | settings.rs, theme.rs |
| F14.3 | About as a centred card (logo, name, version, tagline, teal underlined link, Close) | — | — | done (`about.rs::About::show`); screenshot-verified | about.rs |
| F14.4 | Tray menu ordered as in the mockup; "Pause Capture" is a native check item (Windows menus cannot show a switch) | — | — | done (`tray.rs::Tray::new`) | tray.rs |
| F14.5 | Start notification "CopyThat is running · Press <hotkey>…" from the tray icon; first run also explains the ^ overflow; skipped with `--autostart`; respects quiet time | on | — | done (`tray.rs::started_message`, `Tray::notify`, `win32.rs::tray_notify`; verified by screenshot) | tray.rs, win32.rs, main.rs |
| F14.6 | Tray icon follows the Windows light/dark setting: light glyph on a dark taskbar, navy on a light one; switches live (registry poll every 2 s) | — | — | done (`icon.rs::tray_png`, `tray.rs::Tray::set_taskbar_theme`, `win32.rs::taskbar_is_light`, `main.rs::spawn_taskbar_theme_watcher`) | icon.rs, tray.rs, win32.rs, main.rs |
| F14.7 | Exe file icon (multi-size .ico, 16-256 px) | — | — | done (`build.rs`, `assets/copythat.rc`; verified by extracting from the exe) | build.rs, assets/ |
| F14.8 | Move the popup by dragging the header or footer | — | — | done (`popup_ui.rs::header`, `footer`: `ViewportCommand::StartDrag`) | popup_ui.rs |
| F14.9 | Settings fixes: sidebar items laid out vertically (were overprinted), unique widget ids for spinners (removed the red "First use of widget ID" debug errors), frameless spinner value, aligned hotkey rows; exact header geometry (logo, search, buttons on one centre line) | — | — | done; all four settings pages and About checked by screenshot (debug build) | settings.rs, theme.rs, popup_ui.rs |
| F14.11 | Align the look with the BreysonLabs website's "Showcase" style (https://breysonlabs.in): its palette (ink `#1d1d1f` primary, green accent `#0b8a4a` / `#34c77b`, `#f5f5f7` surfaces, amber warning), radii (12 / 18 / 28 px, pill buttons, pill search box and segmented control), soft shadow and focus ring; light and dark palettes following the Windows app mode, switching live; outlined logo in dark mode; destructive confirms in red. The logo keeps its navy and teal | follows Windows | — | done (`theme.rs::{LIGHT, DARK, p, set_dark, primary_button, secondary_button, danger_button}`, `win32.rs::apps_use_light_theme`, `main.rs::spawn_theme_watcher`, `app.rs` `AppEvent::AppTheme`; test `text_meets_contrast_in_both_modes`) | theme.rs, popup_ui.rs, settings.rs, about.rs, app.rs, main.rs, win32.rs, icon.rs |
| F14.10 | Debug-only `COPYTHAT_DEV_OPEN` switch to open a screen at start for UI checks; compiled out of release | — | — | done (`app.rs::dev_open_page`) | app.rs |
| F14.12 | One font on every system: Inter (bundled, SIL OFL) on macOS and Linux in the popup and the note editor; Segoe UI on Windows | — | — | done (`theme.rs::install_fonts`, `editor.rs::serve` font routes, `editor.css` `@font-face`) | theme.rs, editor.rs, editor.css |
| F14.13 | Footer shows the two or three main keys as key caps, every shortcut in its tooltip; ⌘ on macOS | — | — | done (`popup_ui.rs::footer`, `command_key`) | popup_ui.rs |
| F14.14 | Motion: no fade when the popup opens; tabs, screens and Settings pages share one 0.35 s no-bounce spring, fading from 35% (no blank frame) and rising 6 px, the tab bar's ink block and the Settings menu's pill slide, menus fade and grow from 97% out of their button; all instant after a key press; no row preview over an open menu | — | — | done (`theme.rs::{NAV_SECS, spring, settle_since, fade_in, slide_position, MOTION_SECS, ease_since, ease_out, ease_in_out, segmented_with, grow_layer}`, `popup_ui.rs::{show, motion_start}`) | theme.rs, popup_ui.rs |
| F14.17 | Press feedback: buttons and row icons pull in 1 px while pressed | — | — | done (`theme.rs::{PressButton, PRESS_INSET, icon_button_at}`, `popup_ui.rs::paint_row_button`) | theme.rs, popup_ui.rs |
| F14.18 | Warm previews: within 0.5 s of a row preview, the next one shows at once with no fade | — | — | done (`popup_ui.rs::hover_preview`, `PREVIEW_WARM`) | popup_ui.rs |
| F14.19 | Reduce motion: fades stay, slides and growth go; follows the system setting until set in Settings → Appearance → Motion | system | Appearance | done (`theme.rs::{set_reduce_motion, travel, appear_scale}`, `settings.rs` `reduce_motion`, `{win32,macos,linux}.rs::system_reduces_motion`) | theme.rs, settings.rs, app.rs, main.rs, win32.rs, macos.rs, linux.rs |
| F14.15 | One control style: the reminder timer uses the app's stepper | — | — | done (`popup_ui.rs::reminder_menu_ui`, `theme::spinner`) | popup_ui.rs |
| F14.16 | Welcome card on an empty History tab (hotkey and four tips) and icons on empty lists | — | — | done (`popup_ui.rs::welcome_card`, `empty_icon`) | popup_ui.rs |

### F13. Logging and diagnostics
| ID | Description | Default | Settings | Status | Files |
|---|---|---|---|---|---|
| F13.1 | Logs in `%APPDATA%\CopyThat\logs\`, daily rotation, 7 kept; clipboard contents never logged | — | — | done (`main.rs::init_logging`) | main.rs |
| F13.2 | Tray "Open data folder" and "Open logs folder" | — | — | done (`TrayCommand::OpenDataFolder`, `OpenLogsFolder` -> `app.rs::open_folder`) | tray.rs, app.rs |

### Build and toolchains
| ID | Description | Status | Files |
|---|---|---|---|
| B1 | Builds with x86_64-pc-windows-msvc | done (v0.2.0 `cargo build --release` succeeded, 8.2 MB exe) | Cargo.toml |
| B2 | Builds with x86_64-pc-windows-gnu | **blocked, needs your action.** The whole crate type-checks with the GNU toolchain (`cargo +stable-x86_64-pc-windows-gnu check --all-targets`, rustc 1.100.1, clean). Linking needs `as.exe` from a full MinGW-w64, because rustup's `rust-mingw` ships `dlltool` without it and the raw-dylib `windows` crates need it. Installing WinLibs with `winget --scope user` was refused twice by this session's permission classifier, so it was not done and not worked around. Steps are in README.md, Option B | README.md |


### F15. Colours and language (user requests)
| ID | Description | Default | Settings | Status | Files |
|---|---|---|---|---|---|
| F15.1 | Pick primary (`ink`) and secondary (`accent`) colours: picker, 6 swatches each, Default, live preview; applies in both modes | design colours | `primary_color`, `secondary_color` | done (`settings.rs::color_row`, `theme::set_custom`, `theme::derive`; screenshot-verified) | settings.rs, theme.rs, app.rs |
| F15.2 | Any picked colour stays readable: partner colours derived and the colour darkened/lightened only as needed to meet the design's contrast rules | — | — | done (`theme::derive`, `ensure_contrast`; test `custom_colors_stay_readable_in_both_modes`) | theme.rs |
| F15.3 | UI language follows the Windows display language; built-in translations for en, es, fr, de, pt, it, hi, ja, zh (no network); other languages fall back to English; RTL not supported | auto | `language` | done (`i18n.rs`, `win32::preferred_ui_languages`; tests `language_detection`, `every_language_translates_every_key_with_the_same_placeholders`, `every_key_used_in_the_source_is_listed`, `every_translation_renders_with_system_fonts`; de, hi, ja, zh screenshot-verified). Translations need a native-speaker review | i18n.rs, assets/i18n/, win32.rs |
| F15.4 | Language override in Settings → Appearance, applied live (tray menu re-labelled) | Automatic | `language` | done (`app.rs` `SetLanguage`, `tray.rs::Tray::relabel`) | settings.rs, app.rs, tray.rs |

### F16. Search filters, quick paste, merge, sensitive copies and ignored apps (user requests, Dec 2026)
| ID | Description | Default | Settings | Status | Files |
|---|---|---|---|---|---|
| F16.1 | Filter words in the search: `link:`, `image:`, `code:`, `today:`, `yesterday:` (any case, anywhere in the query, with other words). Links are words starting with http(s):// or www.; code is guessed from how the text starts and its symbols | — | — | done (`smart.rs::Query::parse`, `has_link`, `looks_like_code`; `store.rs::filter_indices`, `notes.rs::filter_notes`; tests `parses_filter_words`, `day_filter`, `links_and_code`) | smart.rs, store.rs, notes.rs |
| F16.2 | Filter chips (Links, Images, Code, Today) under the tabs while searching; a click adds or removes the word, one kind and one day at a time | — | — | done (`popup_ui.rs::filter_chips`, `toggle_filter_word`; test `filter_words_toggle`) | popup_ui.rs |
| F16.3 | Quick paste: Alt+1…9 (Option on macOS) chooses row 1…9; holding Alt shows key caps on those rows in place of the row buttons. Ctrl+1…3 keep switching tabs | — | — | done (`popup_ui.rs::quick_paste_key`, `paint_quick_key`) | popup_ui.rs |
| F16.4 | Merge copies: Ctrl/Cmd+click toggles a text row, Shift+click picks a range, Shift+↑↓ extends; check circles show; a bar under the list says how many and offers "Paste together" (Enter) and "Clear" (Esc). Text is joined with new lines in the order picked | — | — | done (`popup_ui.rs::pick_click`, `mark_row`, `merge_bar`; `app.rs::paste_merged`) | popup_ui.rs, app.rs |
| F16.5 | Clear sensitive copies: a new clipboard copy that looks like a 6–8 digit code, a card number (Luhn), a known API key prefix or a password is deleted after the chosen time, also while the popup is hidden. Pinning keeps it; capture-hotkey copies and older history are never affected; turning it off keeps waiting copies | 5 min | `clear_sensitive_minutes` (0 = off, max 60) | done (`smart.rs::looks_sensitive`; `store.rs::mark_latest`, `remove_expired`, `next_expiry`, `reset_expiry`; `app.rs::expire_sensitive`; tests `sensitive_copies`, `sensitive_copies_expire_unless_pinned`, `expiry_follows_the_setting_and_skips_manual_copies`) | smart.rs, store.rs, app.rs, settings.rs |
| F16.6 | Ignore apps: copies made while a listed app is in front are not saved (name matched in any case, also "Name 7"); a capture-hotkey copy there says why. Suggestions come from the apps that history copies came from | empty | `ignored_apps` | done (`clipboard.rs::watch_loop`, `settings.rs::app_is_ignored`, `SettingsPanel::ignored_apps`; test `ignored_apps_match_by_name`). Checked on Linux only; the Windows and macOS code compiles but needs a test on those machines | clipboard.rs, settings.rs, win32.rs, macos.rs, linux.rs |
| F16.7 | Each copy keeps the app it came from: Windows program name (chrome, 1Password), macOS app name, Linux X11 window class (none on Wayland). Shown as "from …" on the row | — | — | done (`platform::foreground_app_name`, `Entry::source_app`; tests `sub_labels`, `reads_wm_class`) | win32.rs, macos.rs, linux.rs, store.rs, popup_ui.rs |
| F16.8 | Hover preview card: shown only when the row cuts the text off; fits the kind (link: site and path; code: monospace with line numbers, no wrap; note: colour, title, labels, reminder chip, text; text: wrapped); header with source app and time, footer with character and line counts. Grows from 97% at the row edge (skipped with reduced motion) | — | — | done (`preview_card.rs`; `popup_ui.rs::hover_preview`, `card_frame`; tests `kinds`, `links_split_into_site_and_path`, `stats_count_characters_and_lines`) | preview_card.rs, popup_ui.rs |
| F16.9 | Quick Look: Ctrl+Y (⌘Y) shows the selected text copy or note in a large card over the list; follows the selection; Esc, Ctrl+Y or a click outside closes | — | — | done (`popup_ui.rs::quick_look`, `selected_card_id`) | popup_ui.rs |
| F16.10 | Preview button (eye) next to Pin on image rows: opens the image in the zoomable window of the Storage page; Delete there can be undone, like the row's own | — | — | done (`popup_ui.rs::image_preview`, `UiAction::PreviewImage`, `settings.rs::preview_window`) | popup_ui.rs, app.rs, settings.rs |
| F16.11 | Glass window style: Solid or Glass (Settings → Appearance → Window); glass tints the window at the chosen opacity (10–95% on Windows, 70–95% elsewhere) over a blurred picture of what is behind it (Windows: live, `win32.rs::watch_behind`, also for the note editor and the image window (`behind.rs`, `editor.rs::Glass`), which are left out of screenshots and screen sharing meanwhile, as the popup is; macOS and KDE Wayland: the system's live blur; other Linux: no blur) and, if picked, uses the user's text colour (muted text mixed 35% toward the tint). Text keeps 4.5:1 over any background. Tabs, search, settings sidebar, buttons and fields become a text-coloured wash; scroll edge fades are off on glass | Solid, 55% (Windows) / 80% (macOS) / 88% (Linux) | `window_style`, `glass_opacity`, `glass_text_color` | done (`theme.rs::set_glass`, `set_glass_text`, `window_fill`, `apply_glass`, `frost`, `window_edge`, `glass_rim`, `glass_pane`, `control_fill`, `win32.rs::behind_window`, `app.rs::look_behind`; tests `window_style_and_keep_on_top_default_and_round_trip`, `glass_fill_is_see_through`, `glass_text_is_readable_over_any_desktop`, `frost_blurs_shapes_and_keeps_plain_colours`) | theme.rs, settings.rs, app.rs, popup_ui.rs |
| F16.12 | Keep on top: a pin button in the header and a switch in Appearance keep the popup above other apps. Pinned, and whenever the pointer has been away for 0.4 s and the user is not working in it, it shrinks to a 44 px round icon at its top left corner. Dragging moves the icon; dropped within 48 px of a screen edge it goes to 10 px from it. A click or the hotkey grows it back with focus, on screen and over the icon. Where the icon was left is saved (`dock_at`, pixels): opening a pinned window opens it there, and pinning a centred one sends the icon there. An icon or pinned window whose centre is on no screen comes back to the nearest one within a second, without changing the saved place. It pulses for 0.6 s when a copy is saved and grows 6% under the pointer (only the ring fades with Reduce motion on). On Windows, once a second, the icon hides while another app is full screen on its monitor and is put back in front of other topmost windows; the hotkey still opens it. The animation is skipped only when Reduce motion is turned on in CopyThat, not by the system setting. On Wayland apps can't place windows, so there it can be dragged but does not go to the edge. It remembers the app that has focus (checked when focus leaves, then once a second) and pastes there; without Auto-Paste it copies and says "Copied". Esc closes. The hotkey or tray click brings a kept window forward instead of closing it | off | `keep_on_top`, `dock_at` | done (`app.rs::track_other_app`, `kept_in_background`, `refocus_kept_popup`, `paste_or_close`, `move_dock`, `unfold`; `dock.rs`; tests `the_window_unfolds_on_screen_and_over_its_icon`, `an_icon_dropped_near_an_edge_goes_to_it`, `a_window_dragged_while_open_shrinks_to_its_own_corner`, `what_a_lost_monitor_leaves_off_screen_comes_back`, `the_largest_icon_fits_its_window`). The icon is checked on Windows and Linux (X11); on macOS it only compiles | app.rs, dock.rs, popup_ui.rs |
| F16.13 | Theme: System, Light or Dark (Settings → Appearance → Theme). System follows the device's mode live; the note editor uses the same choice | system | `theme` | done (`settings.rs::ThemeChoice`, `app.rs::theme_changed`; test `theme_follows_the_system_unless_picked`) | settings.rs, app.rs |
| F16.14 | Glass costs little: the Windows feed takes at most 30 pictures a second while the window has focus and 4 while it doesn't (popup, note editor), skips pictures that barely differ, and pauses when the popup closes (keeping its hold on the screen for 30 s, then letting go). macOS reads the theme from user defaults, Linux every 5 s with one `gsettings` run; Linux asks the X server for the active window. Glass text presets are filtered to the mode; Windows shows a line about screenshots and screen sharing | — | — | done (`win32.rs::BehindFeed::{set_active,pause,resume}`, `nearly_same`; `behind.rs`; `main.rs::THEME_CHECK`; `macos.rs::taskbar_is_light`; `linux.rs::active_window_x11`; tests `tiny_changes_behind_the_glass_are_skipped`, `glass_text_presets_suit_each_mode`) | win32.rs, behind.rs, app.rs, editor.rs, main.rs, macos.rs, linux.rs, settings.rs |

## Verification status

**Covered by automated tests** (`cargo test`, 58 tests): store eviction with
pinned entries, unlimited count with storage limit, dedupe and move-to-top,
manual-entry dedupe, v1 to v2 migration, corrupt-file quarantine, atomic save
with no temp files left, settings round-trip, search (case-insensitive, empty
query returns all, images matched by size), PNG hashing, size limit,
thumbnails, PNG deletion on delete/evict/clear, orphan cleanup, capture-mode
decisions, own-write detection, hotkey parsing and duplicate check, embedded
logo transparency, branding text, and system-font coverage of UI symbols.

**Checked on this machine:** release build (MSVC); a v0.2.0 second launch
exits quietly without touching history.json. In v0.1.0 (unchanged code
paths): hidden start, popup centering, focus, hotkey toggle.

**Needs manual testing on Windows** (README checklist): real hotkey presses
(both hotkeys), image capture and paste into Paint, hotkey-only capture and
its tray tooltip note, Add entry from popup and tray, unlimited warning,
auto-paste into Notepad, About link opening the browser, tray menu
(including the capture-mode check marks), focus-loss close, quit, v1 to v2
migration of a real history file, and tray icon appearance on light and
dark taskbars.

## Crate choices

All crates from the suggested stack are kept, at the latest versions on
crates.io (checked with `cargo add`/`cargo search`): eframe 0.37.0, arboard
3.7.0, global-hotkey 0.10.0, enigo 0.6.1, tray-icon 0.27.0, windows 0.62.2,
serde 1.0.229, serde_json 1.0.154, chrono 0.4.45, uuid 1.29.3, tracing 0.1.44,
tracing-appender 0.2.5, tracing-subscriber 0.3.23, directories 6.0.0. New:
image 0.25.10 (PNG feature only), blake3 1.8.8. Logo tool only (separate crate in `tools/icon-gen`, not part of the app): resvg 0.50.0.

No crate was replaced. Notes:
- eframe uses the `glow` renderer (lighter than wgpu for a tray app) and
  `system_fonts`, because the bundled fonts lack ↵, 📌, ⚙ and most non-Latin
  scripts.
- The website link and folders open through `ShellExecuteW` (in win32.rs),
  not the `open` crate, so all OS calls stay in one place.

## Execution note

The spec describes parallel agents A–E for Phase 1. This work is done by one
agent, in the Phase 0 → 1 → 2 order, while keeping the file ownership
boundaries (each module only changes through its own public interface). The
reasons: the codebase is small, every module shares one Cargo build (parallel
builds would block on the same target folder), and the interfaces are tightly
coupled through the Phase 0 store model. Interface changes are still recorded
below.

## Interface requests

Changes to another module's public interface, as the spec requires:

- **New shared module `src/icon.rs`** (owned with Agent E files): `ICON_PNG`, `TRAY_PNG`, `decode`, `greyed`. Used by tray.rs, main.rs and about.rs. Added because three owners need the same logo.
- **store.rs API (Phase 0, consumed by A, B, C):** `add_text(text, Source)`, `add_image(&ImageRef)`, `remove(id)` (pinned allowed; UI confirms), `referenced_image_files()`, `total_bytes()`, `set_max_storage_mb`, `set_max_image_mb`, `images_dir()`.
- **images.rs contract (Phase 0):** `ImageRef`, `is_valid_file_name`, `image_path`, `thumb_path`, `delete_files`.

## Deferred

- **D1. Exe file icon: done in v0.2.0** (was deferred). `build.rs` embeds `assets/copythat.ico` with embed-resource (rc.exe from the Windows SDK, already installed here). Verified by extracting the icon from the built exe.

## Suggested for later (suggested, not built)

- **Cloud sync** (Google Drive / Outlook or OneDrive): device-to-device sync of
  history.json and images using the stable IDs and `updated_at` from F12. Not
  built now. Note for that work: deletions would need tombstones (for example
  a `deleted_at` field) so a delete on one device is not undone by a merge.
  The v2 schema allows adding that field without breaking old files.
- Snippets with placeholders such as `{date}` or `{clipboard}` that expand when
  chosen.
- Text transforms on selection: trim, case change, JSON pretty-print, URL
  encode/decode.
- Export and import of history as a JSON or CSV file.
- Global search across pinned snippets with categories or tags.
- Dark and light themes, and a compact mode.
