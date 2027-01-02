# Changelog

## Unreleased

Changed
- On macOS and Linux the startup switch is now called Start at login. It
  said Start with Windows there before. Windows keeps its name.
- Release builds use the current versions of the GitHub build tools, so the
  build no longer warns that Node.js 20 is going away.

## v0.0.14 — Keep on top shrinks to an icon

Changed
- Keep on top now saves space: the window shrinks into a small round icon,
  at its top left corner, when you pin it and whenever you are not using it.
  Drag the icon anywhere; near an edge or corner of the screen it lines up
  with it. Click the icon, or press the hotkey, and the window grows out of
  it, always fully on screen, and stays open while you work in it. The
  animation plays unless Reduce motion is turned on in CopyThat itself, and
  the Reduce motion switch now says so and offers to stop it.
- The icon stays where you left it, also after Esc or a restart, and comes
  back on screen when a monitor is unplugged or changes size.
- The icon pulses when a copy is saved and grows a little under the pointer.
- On Windows the icon hides while another app is full screen, and stays in
  front of other windows that are always on top.

Fixed
- The logo at the top of the window is drawn smoothly.
- On Linux, clicks on the buttons at the top of the window are no longer
  lost, and the window can be dragged again right after a drag.

## v0.0.13 — Live glass everywhere and a Theme switch

Added
- Theme, in Settings → Appearance: System, Light or Dark. System follows your
  device as before.

Changed
- Glass is now frosted. What is behind the window is blurred, with slightly
  livelier colours, instead of showing sharp through the tint; light falls
  on the pane from the top. On Windows a dark desktop is brought up and a
  bright one toned down, so the glass shows over either. The glass is live:
  it follows whatever moves or changes behind the window. The picture stays
  in memory and is never saved. macOS and KDE on Wayland use the system's
  live blur; other Linux desktops stay plain see-through.
- The note editor and the image window are glass too, with a title bar to
  match (Windows; the title bar on Windows 11).
- On Windows CopyThat's windows are left out of screenshots, recordings and
  screen sharing while they use Glass, because the live glass would otherwise
  show itself. Use Solid to capture them.
- Text on glass is readable over any desktop. All text, including a picked
  Text color, is adjusted to at least 4.5:1 against the worst background.
  Opacity now goes from 10% on Windows, starting at 55%, and from 70% on
  macOS and Linux, starting at 80%; lower saved values move up to that.
- Buttons, number boxes and divider lines are part of the glass too.
- Settings → Appearance says on Windows that glass windows don't show in
  screenshots or screen sharing, right under the Glass switch.
- The Text color quick picks show only colours that read well in the
  current mode (light ones in dark mode, dark ones in light mode).
- The line under Theme says what the picked choice does.
- On Linux, where most desktops don't blur, glass starts at 88% opacity.

Faster
- The live glass on Windows does less work: at most 30 pictures a second
  while CopyThat is in use, 4 a second while another app is in front (a
  window kept on top, a note), and nearly identical pictures are skipped.
  Closing the popup pauses the glass instead of stopping it, so opening it
  again is quicker; after 30 seconds closed it lets go of the screen.
- macOS reads the light or dark setting from memory instead of running a
  program every two seconds. Linux reads it once every five seconds
  instead of up to four times every two.
- Linux: a window kept on top asks the X server which app is in front
  instead of starting `xdotool` every second.

Fixed
- What is selected on glass (a row, the Settings page, picked rows) is a
  see-through tint of the secondary color instead of a solid block. Row
  buttons, hovers and the list of largest files are part of the glass too.
- Group titles in Pinned and in search results no longer sit on a solid strip
  on glass, and have a little room above them.
- A light Text color on glass no longer disappears in menus and previews.
- Placeholders use the design's muted text colour instead of a fainter one.

## v0.0.12 — Glass window and Keep on top

Added
- Glass window style (Settings → Appearance → Window). Pick Solid or
  Glass; with Glass your desktop shows softly through the window. An
  Opacity slider (50% to 95%) sets how see-through it is, and a Text
  color picker sets the text colour used on glass (with six quick picks).
  The tabs, search field and settings panels become a light wash on the
  glass instead of solid blocks.
- Keep on top. The new pin button at the top of the window (or the switch
  in Settings → Appearance → Window) keeps CopyThat open above other apps
  when you click somewhere else. Choosing a copy then pastes it into the
  app you were just in (with Auto-Paste) or copies it, and the window
  stays open. Esc still closes it; the pin stays on for next time. While
  it is kept on top behind another app, the hotkey or tray icon brings it
  forward instead of closing it.

## v0.0.11 — Image preview button and a faster popup

Added
- A Preview button (eye) next to Pin on image rows. It opens the image in
  the zoomable window that Settings → Storage uses.

Faster
- The popup opens faster with many images: a thumbnail loads only when its
  row is seen, and checking for deleted image files reads the folder once.
- Linux (X11): an image on the clipboard is no longer read and decoded
  twice a second; CopyThat waits for the X server to report a new copy.

## v0.0.10 — Search filters, quick paste, Quick Look and a softer look

Added
- Search filters. Start a search with `link:`, `image:`, `code:`, `today:`
  or `yesterday:` to show only links, pictures, code or what was copied that
  day, alone or with other words ("code: cargo"). While you search, chips
  under the tabs add or remove the filters with one click.
- Quick paste. Hold Alt (Option on macOS) to see a key on each of the first
  nine rows, then press Alt+1 to Alt+9 to paste that row. Ctrl+1 to 3 still
  switch tabs.
- Paste several copies as one. Ctrl+click (Cmd+click on macOS) or
  Shift+click rows, or use Shift+↑↓, then press Enter or "Paste together".
  The copies are joined line by line in the order you picked them. Esc or
  "Clear" stops picking.
- Clear sensitive copies (Settings → Capture). A copy that looks like a
  one-time code, a card number, an API key or a password is deleted after
  5 minutes by default (Off, 1, 5, 15 or 60 minutes). The row shows
  "deletes in n min". Pinning a copy keeps it. Copies made with the capture
  hotkey and copies already in history are never deleted this way.
- Ignore apps (Settings → Capture). Copies made in apps on this list are
  never saved. Apps you copied from recently are offered as one-click
  suggestions. Works on Windows, macOS and Linux (X11 only; Wayland does not
  say which app is in front).
- Each copy remembers the app it came from, shown on the row ("from
  Safari").
- A new hover preview. It shows only when the row cuts the text off, and it
  fits the kind of copy: a link shows its site in bold over the full
  address, code shows in a code font with line numbers, and a note shows
  its colour, labels, reminder and whole text. A header says where it came
  from and when, and a footer counts characters and lines.
- Quick Look. Press Ctrl+Y (⌘Y on macOS) to see the selected copy or note
  in a large card over the list. ↑↓ move through the list under it; Esc,
  Ctrl+Y or a click outside closes it.

Changed
- Navigation feels smoother. Tabs, screens and the Settings menu now move
  with one soft spring (0.35 s, no bounce) that does most of its travel in
  the first tenth of a second, and the content finishes at the same moment
  as the tab block.
- No more blank frame when switching tabs or screens: new content starts
  partly visible and fades in.
- Tab labels change colour exactly where the sliding block is, so a label
  no longer turns white on a white background mid-slide.
- The Settings side menu has a pill that slides to the picked page, and the
  page fades and rises into place.
- A softer, Apple-like look: the selected row is a rounded tinted panel
  instead of a grey row with a green bar, row dividers are gone, icons use
  a thinner stroke, and Rounded corners are larger (20px window, 14px
  cards).
- Text uses seven sizes instead of about twenty, so headings, body text and
  captions read more clearly.
- More Apple-like details: the search field is a soft grey field with a
  green focus ring, the footer shows its keys as plain text, a row's
  buttons sit on a small raised pill, the list's scroll bar is thin and
  shows only while scrolling, larger text is set a little tighter, and in
  dark mode the window has a faint light edge. Floating cards (menus and
  previews) use a soft two-layer shadow.

Fixed
- Pressing + in the Notes tab opens the note editor in front of the popup
  instead of behind it (Windows).
- The About window's dimmed background follows the popup's rounded corners
  instead of showing square edges.

## v0.0.9 — Undoable delete, springy tabs and a calmer new note

Changed
- Delete is instant and can be undone: the row goes at once and a toast
  shows "Deleted …" with an Undo button and a thin bar for the time left
  (5 seconds, paused while the pointer is over the toast). Ctrl+Z (⌘Z on
  macOS) also undoes. This replaces the "Delete pinned entry?" and "Delete
  note?" confirmations. Leaving the popup or quitting finishes the delete.
- The popup opens at once, with no fade, since it is opened many times a
  day.
- Changes made from the keyboard (opening a screen or a menu) show at once.
  The same changes made with the mouse still slide. Switching tabs moves
  either way.
- Menus (reminder, label, paste as) open in 0.15 s, growing from 97% out of
  the button that opened them instead of dropping in.
- Buttons and row icons pull in slightly while pressed.
- Once one row preview has shown, moving to the next row shows its preview
  at once, with no wait or fade, for half a second.
- A stronger ease-out curve for things that appear. The tab bar's block
  springs to the new tab, overshooting a little before it settles.
- Pressing + for a new note no longer flashes the popup: it stays put until
  the note window is on screen, then moves under it.
- A long hint under a switch in Settings now wraps instead of running under
  the switch.

Added
- Reduce motion, in Settings → Appearance → Motion: things still fade but
  don't slide or grow. It follows the system setting (Windows "Animation
  effects", macOS "Reduce motion", GNOME "Animations") until it is changed
  here, and "Follow system setting" goes back to that.

## v0.0.8 — Note labels, archive, repeating reminders and Markdown export

Changed
- The reminder's date and time is picked, not typed: "Pick a date and time"
  in the bell menu opens a month calendar (past days can't be picked) with
  hour and minute steppers, a line showing the reminder that will be set,
  and a Back arrow to the presets. It starts at the note's reminder or the
  next whole hour; a time that has passed shows in red and can't be set.
  Month and weekday names are translated.
- One font on every system: macOS and Linux now use Inter, bundled with
  the app, in the popup and the note editor, instead of each system's
  default font. Windows keeps Segoe UI.
- A cleaner footer: the two or three main keys for the current screen are
  shown as key caps (Enter Copy, Ctrl+P Pin, Esc Close); hover the footer
  for every shortcut. On macOS the keys read ⌘ instead of Ctrl, which is
  the key the app listens for there.
- Motion: the popup fades in when it opens, a new screen or tab fades in
  and rises into place, the tab bar's dark block slides to the picked tab,
  and the reminder menu fades in and drops into place under the bell.
- The row's preview and button labels no longer show on top of an open
  reminder menu.
- The reminder timer uses the app's stepper, like Settings and the date
  picker, with up and down arrows that move it by 5 minutes.

Added
- A welcome card on the History tab until the first item is copied or
  written: the popup hotkey and four short tips (copy, pin, notes, search).
- Empty lists (Pinned, Notes, a search with no results) show an icon above
  their message.
- Note colors and labels: a tag button on a note row opens a menu with six
  colors and the labels in use, plus a field to add a new one (up to 8 per
  note). A colored note shows a dot before its title; labels show as small
  chips on the row. Search finds notes by label, with or without "#".
  Both are optional fields in notes.json, so older files load unchanged.
- Repeating reminders: the date and time picker has a Repeat row (Once,
  Every day, Weekdays, Every week, Every month). When a repeating reminder
  is due it moves on to the next time; a monthly one on the 31st falls on
  the last day of shorter months. The row shows the repeat after the time,
  and Snooze keeps it. A preset or the timer sets a one-time reminder.
- Snooze on macOS and Linux: a due reminder offers "Snooze 5 min" and
  "Snooze 10 min", like on Windows. Linux shows them as buttons on the
  desktop notification (needs libnotify 0.7.10 or newer; older versions
  keep the plain notification). macOS shows an alert with the two snooze
  buttons and Close; it closes by itself after 10 minutes.
- Archive notes: a box button on a note row moves it out of Notes and
  Pinned (archiving unpins it). "Archived (n)" above the Notes list opens
  the archived notes, where the same button brings one back; pinning an
  archived note also brings it back. Search still finds archived notes,
  marked "Archived". Reminders, colors and labels are kept.
- Paste as: right-click a text entry or a note, or press Shift+Enter on
  the selected one, to paste it trimmed, on one line, in UPPERCASE or in
  lowercase; a note can also be pasted as plain text, without its
  formatting. Hover a choice to see the result. The stored item is not
  changed. With auto-paste off the menu reads "Copy as".
- Markdown export and import (Settings → Storage → Notes). Export writes
  every note, archived ones too, as a .md file in a new "CopyThat notes"
  folder in Documents and opens it: dates, pin, color and labels go in a
  short front matter block, then the title and the body. Formatting
  (headings, bold, lists, checklists, quotes, code, tables, links) becomes
  Markdown and images are copied into an images folder. Reminders are not
  exported. Import opens the system file picker and adds the chosen .md,
  .markdown and .txt files as new notes at the top of the Notes tab,
  reading the same front matter when it is there; a file's first "# "
  heading or its name becomes the title. Files over 5 MB are skipped.

## v0.0.7 — Reminder dates, snooze and restart after update

Added
- Reminders at a date and time: the bell menu has a "Date and time" field
  (`YYYY-MM-DD HH:MM`, local time) with a Set button. It starts at the
  note's reminder or the next whole hour; a past or unreadable time is
  shown in red and cannot be set.
- Snooze on Windows: reminder notifications have "Snooze 5 min" and
  "Snooze 10 min" buttons. Other systems keep the tray notification.
- "Restart now" in About once an update is installed: starts the new
  version and closes this one. Note editor windows must be closed first.

## v0.0.6 — Quick notes and reminders

Added
- Quick note hotkey, `Ctrl+Shift+N` by default (Settings → Hotkeys): opens
  the popup straight on a new note. `Esc` or Save keeps it and closes the
  popup; Cancel discards it.
- Note reminders and timers: the bell on a note row sets a reminder in
  10 min, 30 min, 1 hour, tomorrow at 9:00, or after any number of minutes.
  When it is due, a notification shows the note's title. Reminders missed
  while CopyThat was closed are shown at the next start.

Changed
- Entries and notes a day old or more show the date in the system's short
  date format with the age, for example "05-12-2026 (2 days ago)".
- Settings → Storage lists the 10 largest files (was 20), each with the
  date it last changed.
- About: "A product of BreysonLabs", with BreysonLabs as the website link.

## v0.0.5 — Tabs and notes

Added
- Tabs in the popup: History (unpinned), Pinned (pinned notes and pinned
  copied items) and Notes, each with its count. Search looks through all of
  them at once and ignores spacing ("Iam the repo" finds "I am the repo").
- Notes, stored in `notes.json` next to the history and never evicted.
  Notes open in a full editor window with headings, bold, italic,
  underline, strikethrough, inline code, code blocks, quotes, bulleted and
  numbered lists, checklists, links, horizontal lines, tables (add/remove
  rows and columns) and images (paste, drop or pick a file; stored in
  `images/notes`). The editor saves as you type; nothing is lost if the
  window or CopyThat closes. The popup stays open behind the editor.
- Copying a note puts formatted HTML (with its images) and plain text on
  the clipboard. `Ctrl+N` turns a copied text entry into a note.
- Settings → Appearance → Corners: Rounded (default, like current Apple
  apps), Standard or Square.
- A compact, scrollable hover preview of long entries.

Changed
- Linux: the note editor is a separate program, `copythat-note-editor`
  (in the .deb, .rpm and AppImage). It needs WebKitGTK 4.1; CopyThat itself
  does not.

Fixed
- The square shadow and the dark line at the top of the rounded popup on
  Windows 11.
- The README release badge now refreshes within an hour of a release.

## v0.0.1 — Initial CopyThat release

- Rebranded the application, executable, Windows resources and documentation as CopyThat.
- Publish the portable Windows x64 executable on the GitHub Releases page.
- Keep the repository source-only; distribute executables through GitHub Releases.

## Unreleased

Changed
- The popup, Settings and About now follow the BreysonLabs website's
  "Showcase" style: near-black pill buttons, a green accent for toggles,
  the selection bar and links, soft grey surfaces, larger rounding, a pill
  search box and segmented control, and an amber warning banner.
- Dark mode: the popup follows the Windows app mode (light or dark) and
  switches live when it changes. The header and About use the outlined logo
  in dark mode.
- Delete and "Yes, clear" confirmations use a red button.

Added
- Settings → Appearance: pick the primary colour (buttons, selected mode,
  active icons) and the secondary colour (switches, selection bar, pins,
  links) with a colour picker or swatches, with a live preview and
  "Default" to go back. Colours are adjusted automatically where needed so
  text stays readable in light and dark mode.
- The interface follows the Windows display language: English, Spanish,
  French, German, Portuguese, Italian, Hindi, Japanese and Simplified
  Chinese, with a manual override in Settings → Appearance. Built-in
  translations (`assets/i18n/`), no network.

Fixed
- A `history.json` saved with a UTF-8 byte-order mark (Notepad, PowerShell)
  was treated as corrupt and set aside. It now loads normally.
- After a corrupt history file was set aside, the next start deleted every
  saved image as "orphaned", although the set-aside file still referred to
  them. Unreferenced images are now only cleaned up when a history file
  loaded normally and no `history.corrupt-*.json` is waiting to be
  recovered.

Added (debug builds only)
- `COPYTHAT_DEV_THEME` (light/dark) and `COPYTHAT_DEV_DATA_DIR` (separate
  data folder) for checking the UI in both modes without touching real
  data.

## v0.2.0 — 2026-11-29

Added
- Image history (off by default): bitmaps are saved as PNG files in
  `images\<blake3>.png`, deduplicated by hash, shown with a thumbnail and
  their dimensions, and copied back as images. Per-image size limit
  (default 10 MB). Files are deleted with their entries, and orphaned files
  are cleaned up at startup.
- Capture modes: Always (default), Hotkey only (save with `Ctrl+Shift+C`,
  registered only in this mode), and Paused. Available in the tray and in
  settings; Resume returns to the previous mode.
- Manual entries: "+ Add entry" in the popup and "Add entry…" in the tray.
  Marked `manual` and deduplicated like copies.
- Storage limit `max_storage_mb` (default 500, 0 = unlimited);
  `max_entries` accepts 0 = unlimited, with a warning in settings.
- About dialog (popup "i" button and tray) with version, "A product of
  BreysonLabs" and a link to https://breysonlabs.in.
- CopyThat logo with a transparent background for the tray, window, popup
  header and About dialog, generated from the supplied SVG by
  `tools/icon-gen`. Tray and in-app copies have a thin light outline so they
  stay visible on dark backgrounds.
- Tray: Capture mode submenu, Add entry, Open logs folder, Settings, About.
- Settings: second hotkey, capture mode, pause, image capture and size
  limit, storage limit, open data folder.
- features.md: feature list with status, interface notes, and suggestions
  for later.

Changed
- history.json schema version 2: `kind`, `updated_at`, `manual`, `source`,
  and image fields. Version 1 files are migrated automatically and kept as
  `history.v1.bak.json`.
- A corrupt history file is now set aside as
  `history.corrupt-<timestamp>.json`.
- Deleting a pinned entry asks for confirmation (v0.1 refused).
- Re-copying an entry keeps its `created_at` and updates `updated_at`; the
  list shows `updated_at`.
- Own-write detection also compares the clipboard sequence number, so
  images written by CopyThat are not recorded again.
- Folders and the website open through `ShellExecuteW`.
- New look: light, rounded popup (520×600) with a navy border, Segoe UI,
  search box with icon, round icon buttons, two-line previews with
  sub-labels, teal-tinted pinned rows, and image cards. Settings has a
  sidebar (General, Capture, Storage, Hotkeys) with switches, a segmented
  capture-mode control and spinners. About is a centred card.
- Start notification "CopyThat is running" (skipped at sign-in, respects
  Focus / Do Not Disturb).
- Start with Windows is on the General settings page; the Run entry carries
  `--autostart` and is repaired if the exe was moved.
- Tray menu reordered: Open, Pause Capture (check), Manual Entry…, …,
  Settings…, About, Quit.
- Website link is https://breysonlabs.in.
- The exe now has the CopyThat icon (multi-size .ico embedded by build.rs).
- Tray icon follows the Windows light/dark setting (light glyph on a dark
  taskbar, navy on a light one) and switches live.
- The popup can be moved by dragging its header or footer.
- Settings fixes: sidebar pages were drawn on top of each other; number
  boxes had clashing widget ids (red errors in debug builds); header
  alignment tightened.

## v0.1.0 — 2026-11-28

First release.

- Clipboard history for text: polls about every 500 ms (only reads the
  clipboard when its sequence number changes), stores text exactly as copied,
  skips empty text, skips a copy identical to the newest entry, and moves an
  existing identical entry to the top instead of duplicating it.
- Skips clipboard content marked with
  `ExcludeClipboardContentFromMonitorProcessing` (used by password managers).
- Ignores CopyThat's own clipboard writes, so re-copying an entry does not
  create a loop.
- Pause/Resume capture from the tray.
- Popup on a global hotkey (default `Ctrl+Shift+V`), centered on the monitor
  under the mouse, always on top, closes when it loses focus.
- Search (case-insensitive substring), pinned entries listed first, one-line
  previews with `↵` for newlines, relative times, full-text tooltips.
- Keyboard: Up/Down, Enter, Esc, Ctrl+P (pin/unpin), Delete (unpinned only).
- Optional auto-paste: restores focus to the previous window and sends Ctrl+V
  after about 80 ms; copies only if focus cannot be restored.
- Pinned entries are never evicted; oldest unpinned entries are evicted past
  `max_entries` (20–1000, default 200).
- Storage in `%APPDATA%\CopyThat\history.json` with atomic writes, a debounce
  of about 1 s, and quarantine of corrupt files to `history.corrupt.json`.
- Tray menu: Open, Pause/Resume capture, Clear unpinned history, Open data
  folder, Quit.
- Settings: hotkey (with conflict reporting), auto-paste, max entries, clear
  history, and Start with Windows (HKCU Run key only).
- Single instance through a `Local\` named mutex.
- Daily log files in `%APPDATA%\CopyThat\logs\`, 7 kept. Clipboard contents
  are never logged.
