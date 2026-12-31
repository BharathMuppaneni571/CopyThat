# CopyThat components

Guidelines for each widget. All are drawn in Rust/egui; the source file is named in each section. Colours and sizes refer to [`tokens.json`](tokens.json).

## SearchBox

The popup's search field: a pill with a magnifier icon and a frameless text input, focused when the popup opens.

Source: `src/popup_ui.rs` (`search_box`). 36px tall, `radius-control` corners. At rest a `card-hover` fill with no outline, like a macOS search field. When focused the fill turns `surface` with a 1px `accent` edge (85%) inside a 3px `accent` halo (28%), corners `radius-control` + 3. Icon and placeholder `text-muted`; input 15px.

- Placeholder: "Search clipboard history". Filtering is a case-insensitive substring match.
- Arrow keys, Enter and Delete act on the list, not the field; Backspace edits the text.

## HistoryRow

One entry in the clipboard history list: a two-line preview (or an image thumbnail) above a sub-label of stacked facts.

Source: `src/popup_ui.rs` (`list`, `sub_label`). Padding `space-row-x` × `space-row-y`, 26px pin column, no divider. Hover and selection are rounded panels inset 1px top and bottom (`row_radius`, the panel radius nested by 2px): `card-hover` on hover, `accent-soft` (on glass `theme.rs::selected_fill`, a see-through accent tint as strong as 4.5:1 text allows) when selected, nothing otherwise. Pinned rows show an `accent` pin and an `accent-text` sub-label.

- The preview is the first 120 characters, two lines, cut with "…"; images show a thumbnail up to 160×64 with a `radius-thumb` outline.
- Sub-label: "Pinned · manual · 2 min ago" or "1920×1080 · 1.2 MB · just now".
- Hover shows a PreviewCard, only when the row cuts the text off (see below).
- On hover or selection the row buttons sit on a pill: `card-hover` mixed 7% toward `text` in dark mode (`surface` in light), 1px `border`, the tight key shadow, with a 24px fade on its left so the text under it fades out instead of being cut.

## Button

Buttons in three roles: an `ink` primary for the one committing action, an outlined secondary for everything else, and a red danger button for deleting data.

Source: `src/theme.rs` (`primary_button`, `secondary_button`, `danger_button`), All 32px tall with `radius-control` corners (capsules in the Rounded style), `space-button-x` padding.

- **Primary**: `ink` fill, `on-ink` semibold label ("Save (Ctrl+Enter)", "Apply", "Close"). One per view.
- **Secondary**: `surface` fill, `border-strong` outline, `text` label ("Cancel", "Pause capture", "Open data folder").
- **Danger**: `danger-fill` with a white semibold label, only to confirm deleting data ("Delete", "Yes, clear").
- Disabled buttons (Save with an empty editor) are dimmed.

## IconButton

A round 32px icon-only button for the popup header: Add entry (+), Settings (gear) and About (i).

Source: `src/theme.rs` (`icon_button_at` and the painted icons). Icon 16px in `ink`; `card-hover` circle on hover; `ink` circle with an `on-ink` icon while its view is open; `accent` ring on keyboard focus.

- The consumer supplies the icon and a tooltip, which is the only label ("Add entry", "Settings", "About CopyThat").
- Placed right to left, 6px (`space-gap-header`) apart.

## Toggle

An iOS-style on/off switch, green when on, used at the right of a full-width setting row.

Source: `src/theme.rs` (`toggle`, `toggle_row`). 40×22px pill track, 16px white knob; track `border-active` off, `accent` on; animates between them. Keyboard focus shows the 2px `accent` focus ring.

- Use for settings that apply immediately (Auto-Paste, Capture Images, Start with Windows).
- The consumer supplies the label (Title Case) and an optional `text-muted` hint underneath.
- The off track is the website's `border-active` (2.2:1); the knob position also carries the state.

## SegmentedControl

A segmented control (`radius-control` corners) for picking one of a few options; the selected segment is an `ink` block (nested 3px tighter) with `on-ink` semibold text.

Source: `src/theme.rs` (`segmented`). Full width, 34px tall, `card` track with a 3px inset, `card-hover` on a hovered segment. The ink block springs to a newly picked segment (`theme::spring`, `NAV_SECS`) with no overshoot. Labels are drawn in `text`, then the on-ink labels are drawn again, semibold, clipped to the moving block, so the colour changes exactly at its edge.

- Used for Capture Mode: Always / Hotkey / Paused, and the popup's History / Pinned / Notes tabs.
- The consumer supplies the labels and the selected index; keep to 2–4 short labels.

## Spinner

A number box with up/down chevrons inside, for bounded numeric settings.

Source: `src/theme.rs` (`spinner`). `surface` box, `border-active` outline, `radius-panel`; chevrons `text-muted`, `ink` on hover, with 20px-wide click areas. Value drags or steps (step size per setting) and clamps to its range.

- Used for Max entries, Max storage and Max size per image.
- The consumer supplies the range, step and a unit suffix such as " MB"; put the label above in `text-muted`, e.g. "Max entries (0 = unlimited)".

## WarningBanner

An amber rounded banner with a warning triangle, for states the user should notice but that are not errors.

Source: `src/theme.rs` (`warning`). `warn-bg` fill (the website's "upcoming" amber), `radius-panel`, 7×10px padding, 14px triangle and 12.5px text in `warn-fg` (5.1:1 light, 7.4:1 dark).

- Used for "Capture is paused…" above the list and for unlimited-storage warnings in Settings.
- Keep it to one sentence that says what is happening and where to change it.

## NoteEditor

The full-window note editor: a native window with the system web view, running as its own process (`copythat --note <id>`).

Source: `src/editor.rs` (window, protocol, saving) and `assets/editor/` (page). The app passes its palette and radii in as CSS variables (`--bg`, `--card`, `--ink`, `--accent`, `--border`, `--text`, `--muted`, `--r-panel`, `--r-control`, …), so the editor follows light/dark, the user's colours and the Corners setting, and changes live with them.

- Toolbar: 32px icon buttons with `radius-control`, `card-hover` on hover, `accent-soft` with `accent-text` when the format is active; thin `border` separators between groups; a text-style dropdown.
- Page: a 820px column, title in 28px semibold, body in 15px/1.6. Quotes have a 3px `accent` bar, code uses `card` with a `border`, tables use `border-strong` lines with a `card` header row, checklist boxes fill with `accent` when done.
- Table bar: appears under the toolbar while the caret is in a table, with outlined text buttons; "Delete table" in `err`.
- Status line: word count and "Saved" in 12px `text-muted`; the link address and "Ctrl+click to open" show at its left while the caret is in a link.

## EmptyState

Source: `src/popup_ui.rs` (`list`, `empty_icon`, `welcome_card`). An empty list shows a 20px muted icon in a 44px `card` circle, a 15px semibold title and a muted hint. With nothing copied and no notes yet, History shows the welcome card instead: a `card` panel (`radius-panel`, 18px padding) with an 18px semibold title, the popup hotkey and four tips, each with a 15px icon in a 28px `surface` circle.

## NoteColorsAndLabels

Source: `src/popup_ui.rs` (`note_row`, `label_menu_ui`, `label_chip`), `src/theme.rs` (`note_color`, `icon_tag`). Note colors are fixed mid tones (red, orange, yellow, green, blue, purple), a little brighter in dark mode, used only as an 8px dot before the title and as 18px swatches in the menu (selected: a 1.6px `ink` ring). Labels on a row are 17px pills, `surface` with a `border-strong` outline and 11.5px `text-muted` text, after the date, as many as fit. In the menu, labels are 24px chips: `ink` with `on-ink` text when on, outlined when off.

## RepeatChips

Source: `src/popup_ui.rs` (reminder menu, picker page). Under the hour and minute steppers, a muted "Repeat" caption and five wrapped chips (Once, Every day, Weekdays, Every week, Every month) in the same style as label chips: `ink` with `on-ink` text when picked, outlined otherwise. The summary line above Set adds the repeat after the time ("Reminder 2026-12-19 09:00 · Weekdays"), and the note row adds it after the reminder time.

## ArchiveBar

Source: `src/popup_ui.rs` (`archive_bar`), `src/theme.rs` (`icon_archive`). A 32px bar above the Notes list, shown only when there are archived notes or they are open, with a `border` line under it. Closed: a right-aligned "Archived (n)" link, 12.5px `text-muted` with a 14px archive icon, `card-hover` background and `text` color on hover. Open: a left chevron and "Archived notes" in 13px semibold `text`; the whole label is the back button. Note rows get a sixth hover button (archive box) between copy and pin, and an archived note's sub line starts with "Archived".

## PasteAsMenu

Source: `src/popup_ui.rs` (`paste_menu_ui`). A 200px menu in the same frame as the reminder menu (`surface`, `border-strong`, `radius-panel`, shadow, 8px padding, the same fade, growing from 97% out of the row or pointer that opened it). It opens at the pointer after a right click, or under the selected row at its right edge after Shift+Enter. A 13.5px semibold title ("Paste as", or "Copy as" when auto-paste is off), then one full-width secondary button per choice, 28px high; each button's tooltip shows the start of the result.

## NotesTransferSection

Source: `src/settings.rs` (Storage page, "Notes" section). Between History and Data Location, after a hairline: the section title, then "Export notes as Markdown" and "Import notes" as secondary buttons on one line, a muted line saying what each does, and the last result under it (`accent-text` for done, `err` for a problem). While the file picker is open the popup is hidden; it comes back on the Notes tab with "Imported n notes" in the status line, or on this page when the picker is cancelled.

## FilterChips

Source: `src/popup_ui.rs` (`filter_chips`, `label_chip`). Shown under the tabs only while searching: four 24px chips (Links, Images, Code, Today) in the label chip style, `ink` with `on-ink` text when the filter is in the query, outlined otherwise. A click rewrites the query, keeps focus in the search box and puts the cursor at the end.

## QuickKeyCaps

Source: `src/popup_ui.rs` (`paint_quick_key`). While Alt (Option) is held, each of the first nine rows shows a key cap at its right edge ("Alt+1", "⌥1"): `text` on `card` with a 1px `border-strong` outline. The row's hover buttons are hidden while the caps show, so nothing overlaps.

## MergeBar

Source: `src/popup_ui.rs` (`merge_bar`, `paint_check_circle`). While rows are picked, text rows get a check circle before the title (filled `accent` with a white check when picked, a `border-active` ring otherwise) and picked rows use the selection tint. A 38px `accent-soft` bar with the panel radius sits under the list, above the footer, so rows under the pointer never move: "n selected" in 13.5px semibold on the left, then "Clear" (secondary) and "Paste together" (primary, enabled from 2 rows) on the right.

## SensitiveAndIgnoredApps

Source: `src/settings.rs` (Capture page: `clear_sensitive_control`, `SettingsPanel::ignored_apps`). After Auto-Paste and a hairline: "Clear Sensitive Copies" as a five-part segmented control (Off, 1 min, 5 min, 15 min, 1 hour) with a muted line under it. After another hairline: "Ignore Apps", a muted line, the listed apps as removable chips ("Slack ×"), a text field with an "Add" primary button, and "Recently copied from:" with "+ app" chips. On Linux a muted line says it works on X11 only. History rows add "deletes in n min" and "from app" to their sub line.

## PreviewCard

Source: `src/preview_card.rs`, placed by `popup_ui.rs` (`hover_preview`, `quick_look`, `card_frame`). A floating card on `raised_fill` (`card-hover` dark, `surface` light) with a 1px edge (white 7% in dark, `border` in light), `radius-panel` corners and two shadows: a wide soft one (0 10 28) and a tight one (0 1 4).

- Header, 12.5px `text-muted`: a kind icon (globe, `</>`, note, copy) and the source app or the kind name; the time on the right. A 1px rule under it.
- Body by kind. Link: host in semibold body over the address path in secondary. Code: 12px monospace with muted line numbers on a well (`surface` dark, `card` light, 6px corners); lines are not wrapped and scroll sideways. Note: colour dot, semibold title, a reminder chip (bell and time in `accent-text` on `accent-soft`), `#labels` in caption, then the text. Text: 14px, wrapped.
- Footer, 11px `text-muted`: "317 characters · 1 line"; the shortcut on the right ("Ctrl+Y Quick Look", or "Esc Close" in Quick Look).
- Hover: shown after the tooltip delay, only when the row is cut off. Hangs from the row's bottom edge (top edge near the end of the list) and grows from 97% at that edge over 0.15 s with an ease-out fade. The next row's card within 0.5 s shows at once. No growth with reduced motion. About 7 lines tall, 380px wide at most.
- Quick Look (Ctrl+Y, ⌘Y): the selected row's card centered over the list, nearly its full width, on a black scrim (45% dark, 18% light). It follows the selection; Esc, Ctrl+Y or a click on the scrim closes it.

## ScrollBar

Source: `src/theme.rs` (global `ScrollStyle`) and `popup_ui.rs` (`scroll_bar_opacity`). A floating 3px handle (7px under the pointer) with no track, 45% opacity, 75% when used. In the list it shows only while scrolling: full for 0.8 s after the last wheel move or keyboard jump, then fades out over 0.3 s.

## Footer

Source: `src/popup_ui.rs` (`footer`). Two or three keys as plain text, not key caps: the key in 11px semibold `text-muted` mixed 35% toward `text`, its label in `text-muted`, 4px apart, 18px between pairs. The full list is the tooltip.

## GlassWindow

Source: `src/theme.rs` (`apply_glass`, `frost`, `glass_pane`, `window_fill`, `window_edge`, `glass_rim`, `control_fill`), `src/app.rs` (`look_behind`, popup frame), `src/win32.rs` (`behind_window`). Solid by default. Glass is drawn in layers, back to front:

1. **Frost**: what is behind the window, blurred and 1.5× more saturated. Windows: exposed like a photo so its brightest channel reaches 112 of 255 (dark; mirrored from white in light), brought up at most 2.5×, and dimmed a little in dark mode under a tint below about 40% (`frost_depth`); an eighth of the size, renewed whenever the screen behind changes, up to about 60 times a second (`win32.rs::watch_behind`); the window is left out of screenshots meanwhile. The image window (`settings.rs::PreviewGlass`) and the note editor (`editor.rs::Glass`, drawn by the page on `#glass`) use the same pane without rim or corners, and colour their title bar from its top edge. macOS and KDE on Wayland: the system's live blur. Other Linux: none.
2. **Tint**: `surface` at the chosen opacity (Windows 10–95%, default 55%; elsewhere 70–95%, default 80%), then, over a frost picture only, white light from the top edge down (11% dark, 30% light, to 0).
3. **Edge**: a dark hairline (47% dark, 18% light) so the pane keeps its shape over white, and just inside it a rim of white light, bright at the top (34% dark, 95% light) and fading down (7%, 30%).
4. **Controls**: tracks, fields, number boxes, secondary buttons, the settings sidebar and hairlines are a wash of `text` at 10% (dark) or 7% (light), not solid blocks. The focused search keeps its accent halo as a 3px ring.

List row fills, menus, popovers and preview cards stay solid: they hold content, and glass on glass blurs the hierarchy.

Text (`text`, `text-muted`, `accent-text`, `err`) is adjusted to 4.5:1 on both the pane and a control, with the brightest frost (Windows) or white behind it in dark mode, and the darkest or black in light mode. A picked glass text colour replaces `text` (`text-muted` is that colour mixed 35% toward `surface`) and gets the same adjustment. The slider stops where no text colour would pass any more.

Source: `src/popup_ui.rs` (`header`). A fourth round icon button, left of +: the pin icon, filled `ink` when on. Tooltip "Keep on top" / "Stop keeping on top". Same setting as the switch in Appearance → Window.

Settings → Appearance → Window: Solid or Glass, then (Glass only) a muted line on Windows that glass windows don't show in screenshots or screen sharing, the Opacity slider, and Text color with only the quick picks that reach 4.5:1 on the mode's surface (five light picks in dark mode, five dark ones in light mode). On Windows the live picture comes at most 30 times a second while the window has focus and 4 while it doesn't; closing the popup pauses it.

The window it pins shrinks to its 44px logo (`src/dock.rs`) on a 35px disc of solid `surface`, inside the logo's own outline: no ring, no hairline. Pointer: move. At a screen edge it keeps 10px, and so does the window that grows out of it. Size, corners and logo move together on the navigation spring (0.35 s) while the content fades out in the first two thirds; growing is the same backwards. Under the pointer the icon grows 6% (0.12 s); a saved copy makes it swell 12% and shows a 2px `accent` ring for 0.6 s. No animation when Reduce motion is turned on in the app, except the ring's fade.
