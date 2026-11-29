# ClipSnip components

Guidelines for each widget. All are drawn in Rust/egui; the source file is named in each section. Colours and sizes refer to [`tokens.json`](tokens.json). See [`screenshots/`](screenshots) for how they look together.

## SearchBox

The popup's search field: a pill with a magnifier icon and a frameless text input, focused when the popup opens.

Source: `src/popup_ui.rs` (`search_box`). 36px tall pill, `surface` fill; outline 1px `border-active` at rest, 2px `accent` when focused; icon and placeholder `text-muted`; input 15px.

- Placeholder: "Search clipboard history". Filtering is a case-insensitive substring match.
- Arrow keys, Enter and Delete act on the list, not the field; Backspace edits the text.

## HistoryRow

One entry in the clipboard history list: a two-line preview (or an image thumbnail) above a sub-label of stacked facts.

Source: `src/popup_ui.rs` (`list`, `sub_label`). Padding `space-row-x` × `space-row-y`, 26px pin column, hairline `border` below. Backgrounds: `surface`, `card-hover` on hover, `card` when selected, `accent-soft` when pinned (selected or not). The selected row also gets a 3px `accent` bar on the left, which is what marks selection on a pinned row. Pinned rows show an `accent` pin and an `accent-text` sub-label.

- The preview is the first 120 characters, two lines, cut with "…"; images show a thumbnail up to 160×64 with a `radius-thumb` outline.
- Sub-label: "Pinned · manual · 2 min ago" or "1920×1080 · 1.2 MB · just now".
- Hover shows the full text (about 1000 characters).

## Button

Pill buttons in three roles: an `ink` primary for the one committing action, an outlined secondary for everything else, and a red danger button for deleting data.

Source: `src/theme.rs` (`primary_button`, `secondary_button`, `danger_button`), matching the website's black and outlined pill buttons. All 32px tall, `radius-full`, `space-button-x` padding.

- **Primary**: `ink` fill, `on-ink` semibold label ("Save (Ctrl+Enter)", "Apply", "Close"). One per view.
- **Secondary**: `surface` fill, `border-strong` outline, `text` label ("Cancel", "Pause capture", "Open data folder").
- **Danger**: `danger-fill` with a white semibold label, only to confirm deleting data ("Delete", "Yes, clear").
- Disabled buttons (Save with an empty editor) are dimmed.

## IconButton

A round 32px icon-only button for the popup header: Add entry (+), Settings (gear) and About (i).

Source: `src/theme.rs` (`icon_button_at` and the painted icons). Icon 16px in `ink`; `card-hover` circle on hover; `ink` circle with an `on-ink` icon while its view is open; `accent` ring on keyboard focus.

- The consumer supplies the icon and a tooltip, which is the only label ("Add entry", "Settings", "About ClipSnip").
- Placed right to left, 6px (`space-gap-header`) apart.

## Toggle

An iOS-style on/off switch, green when on, used at the right of a full-width setting row.

Source: `src/theme.rs` (`toggle`, `toggle_row`). 40×22px pill track, 16px white knob; track `border-active` off, `accent` on; animates between them. Keyboard focus shows the 2px `accent` focus ring.

- Use for settings that apply immediately (Auto-Paste, Capture Images, Start with Windows).
- The consumer supplies the label (Title Case) and an optional `text-muted` hint underneath.
- The off track is the website's `border-active` (2.2:1); the knob position also carries the state.

## SegmentedControl

A pill-shaped segmented control for picking one of a few modes; the selected segment is an `ink` pill with `on-ink` semibold text.

Source: `src/theme.rs` (`segmented`). Full width, 34px tall, `card` track with a 3px inset, `card-hover` on a hovered segment.

- Used for Capture Mode: Always / Hotkey / Paused.
- The consumer supplies the labels and the selected index; keep to 2–4 short labels.

## Spinner

A number box with up/down chevrons inside, for bounded numeric settings.

Source: `src/theme.rs` (`spinner`). `surface` box, `border-active` outline, `radius-sm`; chevrons `text-muted`, `ink` on hover, with 20px-wide click areas. Value drags or steps (step size per setting) and clamps to its range.

- Used for Max entries, Max storage and Max size per image.
- The consumer supplies the range, step and a unit suffix such as " MB"; put the label above in `text-muted`, e.g. "Max entries (0 = unlimited)".

## WarningBanner

An amber rounded banner with a warning triangle, for states the user should notice but that are not errors.

Source: `src/theme.rs` (`warning`). `warn-bg` fill (the website's "upcoming" amber), `radius-sm`, 7×10px padding, 14px triangle and 12.5px text in `warn-fg` (5.1:1 light, 7.4:1 dark).

- Used for "Capture is paused…" above the list and for unlimited-storage warnings in Settings.
- Keep it to one sentence that says what is happening and where to change it.
