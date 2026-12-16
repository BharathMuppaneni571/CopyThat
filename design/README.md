# CopyThat design

How CopyThat should look, and how to change it without drifting from the
other BreysonLabs apps. Read this before touching `src/theme.rs`,
`src/popup_ui.rs`, `src/settings.rs` or `src/about.rs`.

| File | What it is |
|---|---|
| [`README.md`](README.md) | These instructions: principles, rules, how to change things |
| [`tokens.json`](tokens.json) | Every design token (colours in light and dark, type, spacing, radii, shadows, sizes) with a usage note |
| [`website-reference.md`](website-reference.md) | The BreysonLabs website's "Showcase" values CopyThat is aligned to, and how each maps to the code |
| [`components.md`](components.md) | Guidelines for each widget: search box, history row, buttons, toggle, segmented control, spinner, icon button, warning banner |

## The one rule

**CopyThat follows the BreysonLabs website's default "Showcase" style**
(<https://breysonlabs.in>). When the website and this folder disagree, the
website wins: update [`website-reference.md`](website-reference.md) first,
then `tokens.json`, then `src/theme.rs`.

The only thing that keeps its own colours is the **logo** (navy `#0f2d4e`,
teal `#1fafa0`), the same way each app on the website keeps its own icon.
Never use the logo's navy or teal in the interface.

User colours (Settings → Appearance) are the one exception the user
controls: they replace `ink` (primary) and `accent` (secondary) at runtime.
They always go through `theme::derive`, which adjusts them until every
contrast rule below holds, so the rules stay true for any colour a user
picks (tested in `custom_colors_stay_readable_in_both_modes`).

## Principles

1. **Neutral first, one accent.** Surfaces are white / soft grey; text is
   near-black. The only colour is the green `accent`, plus amber for
   warnings and red for errors.
2. **Ink is the primary action.** Primary buttons, the selected segment and
   the selected icon button are `ink` (near-black in light, near-white in
   dark) with `on-ink` text.
3. **Corner style is a setting** (Settings → Appearance), applied live:
   *Rounded* (default) follows Apple's current style: capsule buttons,
   fields and tabs, circular icon buttons, a 20px window and 14px cards.
   *Standard* is 8px everywhere, like Windows 11. *Square* is minimal
   (square window, 2px controls). The window is transparent and draws its
   own shape, so its corner follows the style on every OS. Toggle switches
   are pills in every style.
4. **Flat.** Hairlines (`border`) separate things. Shadows only on
   floating layers.
5. **Light and dark are equal.** Every colour has both values. The popup
   follows Windows' app mode (`AppsUseLightTheme`) and switches live.
6. **Readable.** Text is at least 4.5:1 against its background in both
   modes; icons, the selection bar and the toggle are at least 3:1.

## How the code is organised

All colours live in **one place**: `src/theme.rs`.

- `Palette` holds every colour; `LIGHT` and `DARK` are the two instances.
- `theme::p()` returns the palette for the current mode. Always read
  colours through it (`theme::p().accent`), never with a hex literal in a
  screen file.
- `theme::set_dark(bool)` + `theme::apply(ctx)` switch modes. `main.rs`
  calls them at start; `app.rs` calls them on `AppEvent::AppTheme`.
- Radii: `theme::window_radius()`, `panel_radius()`, `control_radius()`
  follow `theme::set_corners(CornerStyle)`; see `radius-*` in tokens.json.
- Buttons: `theme::primary_button`, `secondary_button`, `danger_button`.
  Don't use `ui.button(...)` or build `egui::Button` by hand in screens.
- Widgets: `toggle`, `toggle_row`, `segmented`, `spinner`, `warning`,
  `icon_button_at`, `focus_ring`, `card`, `section_title`, `muted`,
  `hairline`.

Token names in `tokens.json` match the `Palette` fields, with `-` for `_`
(`accent-text` ↔ `accent_text`).

## Rules for changes

**Colours**
- Use the token whose usage note matches the job. Small green text is
  `accent_text`, not `accent` (light `accent` is only 4.4:1 on white).
- Destructive confirmations ("Delete", "Yes, clear") use
  `danger_button`; nothing else is red.
- A new colour needs a light **and** a dark value, a usage note in
  `tokens.json`, and, if it is text, a line in the
  `text_meets_contrast_in_both_modes` test in `theme.rs`.
- Prefer a value from [`website-reference.md`](website-reference.md). If
  the website has none, say so in the token's usage note.

**Shape and layout**
- Buttons are 32px tall with `radius-control` corners; one primary button
  per view.
- Header 40px: logo 28px · search box 36px · icon buttons 32px,
  6px apart. List rows: 12px × 9px padding, 26px pin column, no divider:
  the selected row is a rounded `accent-soft` panel. Footer 26px: the two or three main keys as key caps (⌘ on macOS,
  Ctrl elsewhere), with every shortcut in its tooltip.
- The popup window is 520 × 600, transparent, with a drawn `radius-window`
  corner (Windows 11's own corner and border are turned off).

**Copy**
- All UI text goes through `i18n::t("…")` / `i18n::tf("… {0}", &[…])`,
  with the English text as the key. Add every new key to `i18n::KEYS` and
  to each `assets/i18n/*.json`; tests fail otherwise (missing keys,
  unknown keys, placeholder mismatches, untranslated `t("…")` calls, and
  characters the Windows fonts cannot draw).
- Leave room for longer translations (German is often 30–40% longer):
  don't size controls to fit the English text exactly.
- Sentence case for messages ("No history yet"), Title Case for setting
  names ("Start with Windows").
- Say what happens: "Larger images are skipped."
- Keys as `Ctrl+Shift+V`; separate facts and shortcuts with ` · `.
- The About tagline is exactly "A product of BreysonLabs" (a test checks
  it).

**Motion**
- Navigation (tabs, screens, the Settings menu) uses one critically damped
  spring, `theme::spring` over `theme::NAV_SECS` (0.35 s) through
  `theme::settle_since`: it moves most of the way in the first 0.1 s and
  settles with no bounce. The tab ink block, the Settings menu's pill and
  the content all finish together.
- New content never starts invisible: it fades from 35% (`theme::fade_in`)
  and rises at most 6px, so no blank frame shows between two views.
- Labels on the tab ink block are drawn twice and clipped to the block, so
  their colour changes exactly where the block is.
- Menus still use `theme::MOTION_SECS` (0.15 s) with `theme::ease_out`,
  growing from 97% out of the button that opened them
  (`theme::grow_layer`). The popup itself opens with no animation, since it
  opens many times a day.
- Changes made from the keyboard (opening a screen or a menu) show at once;
  switching tabs moves either way.
- Reduce motion (`theme::reduce_motion`) keeps fades and drops slides and
  growth; use `theme::travel` and `theme::appear_scale` so it is respected.
- Pressable things pull in by `theme::PRESS_INSET` while pressed.
- Native dialogs stay as they are.

**Type**
- Seven sizes only, in `theme::size`: CAPTION 11.5, SECONDARY 12.5,
  CALLOUT 13.5, BODY 14, HEADLINE 15, TITLE 20, LARGE 22. Use a constant,
  never a number.

**Icons**
- Painted in code in `theme.rs`, 16px, one thin `theme::ICON_STROKE` (1.25px) stroke. No icon font, no
  emoji in the UI.

## Checklist before you merge a UI change

- [ ] Colours come from `theme::p()`, not literals.
- [ ] Checked in **light and dark** (switch Windows' app mode with the popup
      open). Debug builds can open a screen directly with
      `COPYTHAT_DEV_OPEN` (`list`, `add`, `about`, `settings:general`, …);
      `COPYTHAT_DEV_THEME=light|dark` forces a mode and
      `COPYTHAT_DEV_DATA_DIR` keeps checks away from your real history.
- [ ] `cargo test` passes (includes the contrast test).
- [ ] `cargo clippy -- -D warnings` and `cargo fmt --check` are clean.
- [ ] New or changed tokens are in `tokens.json` with a usage note.

## Keeping in sync with the website

When the website's Showcase style changes:

1. Open <https://breysonlabs.in> in Showcase mode and read its CSS
   variables under `[data-theme="showcase"]` and
   `[data-theme="showcase"][data-mode="dark"]`.
2. Update [`website-reference.md`](website-reference.md).
3. Update `tokens.json` and the `LIGHT` / `DARK` palettes in
   `src/theme.rs`.
4. Run the tests (the contrast test will catch a value that got too
   light), then check both modes in the app.

## Logo assets

The logo source and its renders live in [`../assets`](../assets); the
README's "About and branding" section explains each file and how to
regenerate them. In the UI, use `crate::icon::logo_png(dark)`: solid black
on the light popup, solid white on the dark one, no background.
