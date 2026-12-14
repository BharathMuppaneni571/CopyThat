# Website reference: BreysonLabs "Showcase" style

CopyThat's look is taken from <https://breysonlabs.in>, the default
**Showcase** style (the site also offers Classic and Minimal from the style
switcher; CopyThat follows Showcase only). Values below were read from the
site's CSS variables on 2026-11-29.

## Colours

| Site variable | Light | Dark | CopyThat `Palette` field | Notes |
|---|---|---|---|---|
| `--bg-secondary` | `#ffffff` | `#1c1c1e` | `surface` | Window and text-field background |
| `--bg-card` | `#f5f5f7` | `#161617` | `card` | Sidebar, segmented track, selected row |
| `--bg-card-hover` | `#f0f0f3` | `#2c2c2e` | `card_hover` | Hovered row, pressed widget |
| `--ink` | `#1d1d1f` | `#f5f5f7` | `ink` | Primary buttons, selected segment |
| `--ink-hover` | `#424245` | `#d2d2d7` | `ink_hover` | Hovered primary button |
| `--on-ink` | `#ffffff` | `#000000` | `on_ink` | Text on ink |
| `--accent` | `#0b8a4a` | `#34c77b` | `accent` | Toggle on, selection bar, pin, focus ring |
| — | `#087a40` | `#34c77b` | `accent_text` | **Not on the site.** Light is one step darker than `--accent` so small text reaches 4.5:1 |
| `--accent-soft` | `#e3f5ea` | `rgba(52,199,123,.16)` | `accent_soft` | Pinned rows. Dark flattened over `surface` → `#20372d` |
| `--border-subtle` | `#e8e8ed` | `#2a2a2d` | `border` | Hairlines, card outlines |
| `--border-strong` | `#d2d2d7` | `#3a3a3d` | `border_strong` | Secondary button outline, window border |
| `--border-active` | `#b0b0b8` | `#56565b` | `border_active` | Input outlines, toggle off. 2.2:1, under 3:1 on the site too |
| `--text-main` | `#1d1d1f` | `#f5f5f7` | `text` | |
| `--text-muted` | `#6e6e73` | `#a1a1a6` | `text_muted` | |
| `--text-dim` | `#86868b` | `#86868b` | — | Not used: too light for text |
| `--upcoming-bg` | `#fff4e0` | `rgba(255,159,10,.14)` | `warn_bg` | Dark flattened over `surface` → `#3c2e1b` |
| `--upcoming-fg` | `#a35200` | `#ffb340` | `warn_fg` | |
| — | `#b91c1c` | `#ff6961` | `err` | **Not on the site.** Error text |
| — | `#b91c1c` | `#d9372e` | (`danger_button`) | **Not on the site.** Destructive button fill |
| `--focus-glow` | `0 0 0 4px rgba(11,138,74,.14)` | `… rgba(52,199,123,.22)` | `focus_ring()` | Drawn as a solid 2px accent ring (egui has no glow) |
| `--shadow-soft` | `0 2px 6px rgba(0,0,0,.04), 0 18px 40px -18px rgba(0,0,0,.18)` | `0 2px 6px rgba(0,0,0,.4), …` | `shadow()` | One layer in egui: `0 10px 32px` |

The site's page background (`--bg-primary`) is `#ffffff` / `#000000`;
CopyThat uses `--bg-secondary` for its window because it floats over other
apps.

## Shape

| Site variable | Value | CopyThat |
|---|---|---|
| `--radius-sm` | 12px | Not used: radii follow the corner style setting (see `radius-*` in tokens.json) |
| `--radius-md` | 18px | Not used (corner style setting) |
| `--radius-lg` | 28px | Not used (corner style setting) |
| `--radius-full` | pill | Toggle switch track only |

## Type

The site's Showcase font stack is
`-apple-system, BlinkMacSystemFont, "SF Pro Text", Inter, "Segoe UI", sans-serif`,
which resolves to **Segoe UI** on Windows, the font CopyThat uses there.
On macOS and Linux CopyThat uses **Inter** (bundled in `assets/fonts/`), the
site's own fallback, so the app looks the same on every system instead of
taking each system's default. Headings on the site are bold; CopyThat uses
Segoe UI Semibold (Inter SemiBold elsewhere) for titles and primary buttons. The site's italic serif accent (Instrument Serif) is a
marketing flourish and is not used in the app.

## Buttons on the site → in CopyThat

| Site | CopyThat |
|---|---|
| Black pill ("Contact Team", "Explore Applications", "Learn more") | `primary_button` |
| Outlined pill ("Google Play") | `secondary_button` |
| Green eyebrow labels ("Arcade & Multiplayer") | `accent_text` |
| Green check icons | `accent` |
