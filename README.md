# ClipSnip

A clipboard history manager for Windows with pinned snippets, optional image
history, and optional capture modes. It runs as a normal user: no
administrator rights, no services, no HKLM writes, nothing written to Program
Files, and no network access (no telemetry, no update checks).

A product of BreysonLabs · <https://breysonlabs.in>

- Records text you copy (and, if you turn it on, images) into a searchable
  history.
- `Ctrl+Shift+V` opens a popup. Search, pick an entry, and it goes back on the
  clipboard, or is pasted straight into the window you came from (optional).
- Pin entries so they are never removed. Add your own snippets by hand.
- Choose what gets recorded: everything, only what you save with
  `Ctrl+Shift+C`, or nothing (paused).

The full feature list with status is in [features.md](features.md).
The design rules, tokens and website alignment are in [design/](design/README.md).

## Install Rust (user-level, no admin)

1. Download `rustup-init.exe` from <https://rustup.rs> and run it as your
   normal user. It installs into `%USERPROFILE%\.rustup` and
   `%USERPROFILE%\.cargo`, which needs no admin.
2. Pick one of the two toolchains below.

### Option A: MSVC (`x86_64-pc-windows-msvc`, rustup's default)

Needs the Microsoft C++ linker from "Build Tools for Visual Studio" (workload
"Desktop development with C++"). Installing the Build Tools usually requires
admin. Use this option if they are already installed or IT can install them.

```powershell
rustup default stable-x86_64-pc-windows-msvc
cargo build --release
```

### Option B: GNU (`x86_64-pc-windows-gnu`), no Visual Studio

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu
```

The Rust GNU toolchain bundles `gcc`, `ld` and `dlltool`, but **not the
assembler `as.exe`**. The `windows` crates link through `raw-dylib`, so
`dlltool` has to run, and it needs `as.exe`. Without it the build fails with
`error calling dlltool` or `dlltool ... CreateProcess`. Install a full
MinGW-w64 into your user profile (no admin):

- with winget (per-user install):
  `winget install --id BrechtSanders.WinLibs.POSIX.UCRT --scope user`
- or download a WinLibs zip from <https://winlibs.com>, extract it to a
  folder in your profile (for example `%USERPROFILE%\mingw64`), and add its
  `bin` folder to your **user** PATH.

Then, in a new terminal:

```powershell
cargo +stable-x86_64-pc-windows-gnu build --release --target-dir target\gnu
.\target\gnu\release\clipsnip.exe
```

## Build, test, run

```powershell
cd clipsnip
cargo build --release
.\target\release\clipsnip.exe
```

```powershell
cargo test                        # unit + integration tests
cargo clippy -- -D warnings       # lints
cargo fmt                         # formatting
cargo run                         # debug build (no console; logs go to the log file)
```

The app to run is always `target\release\clipsnip.exe`. Debug builds are for
development only: they show egui's developer warnings (in red). In a
debug build, `CLIPSNIP_DEV_OPEN` opens a screen at start, for checking the UI
without clicking: `list`, `add`, `about`, or `settings:general`,
`settings:capture`, `settings:storage`, `settings:hotkeys`. Release builds
ignore it.

```powershell
$env:CLIPSNIP_DEV_OPEN = "settings:general"; cargo run
```

Starting the app shows the tray icon and a Windows notification ("ClipSnip is
running · Press Ctrl+Shift+V to open your clipboard history."). The
notification is skipped when Windows starts ClipSnip at sign-in, and Windows
holds it back during Focus / Do Not Disturb. **Windows 11 hides new tray icons
behind the ^ arrow.** To keep ClipSnip visible, drag its icon from the ^
overflow onto the taskbar, or turn it on in Settings → Personalization →
Taskbar → Other system tray icons. There is no installer; copy
`clipsnip.exe` anywhere in your profile, for example
`%LOCALAPPDATA%\Programs\ClipSnip\`.

## Using it

| Key / action           | Effect                                                         |
|------------------------|----------------------------------------------------------------|
| `Ctrl+Shift+V`         | Open the popup (press again to close)                          |
| Type                   | Filter (case-insensitive substring). Images match "image" or "1920x1080" |
| `↑` / `↓`              | Move the selection                                             |
| `Enter` or click       | Copy to the clipboard and close (or paste, if auto-paste is on) |
| `Esc`                  | Close (in Add entry or Settings: back to the list)             |
| `Ctrl+P`               | Pin or unpin the selected entry                                |
| `Delete`               | Delete the selected entry. Pinned entries ask for confirmation (Del/Enter confirms, Esc cancels) |
| Hover                  | Full text (up to about 1000 characters)                        |
| `Ctrl+Shift+C`         | In **Hotkey only** mode: save the current clipboard            |

The popup is a rounded card in the BreysonLabs website's "Showcase" style
(near-black pill buttons, one green accent, soft grey surfaces), light or
dark to follow Windows' app mode (Settings → Personalization → Colors). It
has a pill search box, then round buttons for
**+** (add an entry; `Ctrl+Enter` saves), **⚙** settings and **i** (About).
Each row shows up to two lines of the entry and a sub-label such as
"Pinned · 2 min ago". Pinned entries are listed first with a pin and a green
tint, then the rest, newest first. Image entries show a thumbnail with their
size. Manually added entries say "manual". Settings has four pages (General,
Capture, Storage, Hotkeys) with switches and a capture-mode selector. Drag the
header or footer to move the window. The popup centers on
the monitor under the mouse and closes when it loses focus. `Delete` always
acts on the list, so use Backspace to edit the search text.

**Tray menu** (right-click the icon): Open ClipSnip, Pause Capture (check
mark while paused), Manual Entry…, Capture Mode (Always / Hotkey only /
Paused), Clear Unpinned History, Open Data Folder, Open Logs Folder,
Settings…, About ClipSnip, Quit. It is a native Windows menu, so it follows
the system look.
Closing the popup never quits the app. Only *Quit* does.

### Capture modes

- **Always** (default): every copy is recorded.
- **Hotkey only**: nothing is recorded automatically. Copy as usual, then
  press `Ctrl+Shift+C` to save the clipboard. The tray tooltip confirms
  ("Saved to history at 10:42:07" or why nothing was saved). The capture
  hotkey is registered **only in this mode**, so other apps keep
  `Ctrl+Shift+C` (terminals, browser dev tools) the rest of the time.
- **Paused**: nothing is recorded. *Resume* returns to the mode you were in
  before pausing. The tray icon turns grey while paused.

### Changing the hotkeys

Open ⚙ Settings, type a combination such as `Ctrl+Alt+V`, `Alt+Space` or
`Ctrl+Shift+F9`, and press Apply. At least one modifier is required and the
two hotkeys must differ. The old hotkey is unregistered first. If another
program holds the new combination, an error is shown and the old one is
registered again. You can also edit `hotkey` / `capture_hotkey` in
`history.json` while ClipSnip is not running.

### Other settings

- **Capture images** (off by default) and **max size per image** (default
  10 MB of PNG; larger images are skipped and the skip is logged).
- **Auto-paste**: after you pick an entry, ClipSnip gives focus back to the
  window that was active when you pressed the hotkey, waits about 80 ms, and
  sends `Ctrl+V`. If focus cannot be restored it only copies. From the tray
  there is no previous window, so it only copies.
- **Max entries**: 20–1000 (default 200), or **Unlimited**. Unlimited shows
  a warning: history then grows until the storage limit.
- **Max storage**: default 500 MB (text plus image files), or Unlimited. The
  oldest unpinned entries go first. **Pinned entries are never removed by
  either limit.**
- **Start with Windows** (Settings → General): starts ClipSnip when you sign
  in. It adds or removes a `ClipSnip` value under
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (HKCU only, no admin)
  with the `--autostart` flag, so the sign-in start shows no notification. If
  the exe it points to no longer exists (you moved ClipSnip), the entry is
  repaired the next time you start ClipSnip.
- Clear unpinned history, Open data folder.

## About and branding

The About dialog (popup **i** button, or tray *About ClipSnip*) shows the
name, the version from `Cargo.toml`, the text "A product of BreysonLabs", and
a link to <https://breysonlabs.in> that opens in your default browser.
The browser is opened only when you click; ClipSnip makes no network
requests itself.

The logo comes from `assets/icon-source.svg` (the supplied `Icon.svg`).
`tools/icon-gen` renders it with a transparent background to:

| File | Used for |
|---|---|
| `assets/icon.png`, `icon-512.png` | The artwork exactly (navy): popup header, About |
| `assets/icon-outlined.png` | Window icon (Alt+Tab); thin light outline so it reads on dark and light |
| `assets/tray-light.png` | Tray icon on a **dark** taskbar (navy parts recoloured near-white) |
| `assets/tray-dark.png` | Tray icon on a **light** taskbar (navy original) |
| `assets/clipsnip.ico` | The exe's own icon (Explorer, shortcuts, pins), 16–256 px, outlined |

The tray follows the Windows light/dark setting and switches within a couple
of seconds when you change it. `build.rs` embeds `clipsnip.ico` into the exe
with `rc.exe` from the Windows SDK (MSVC) or `windres` (GNU); if neither is
available the build still succeeds, just without the exe icon. To change the
logo, replace the SVG and run:

```powershell
cd tools\icon-gen
cargo run --release -- ..\..\assets\icon-source.svg ..\..\assets
```

The tool treats the artwork's background colour `#F1F5F9` (also used for
the gaps inside it) as transparent. Then rebuild ClipSnip.

## Where data is stored

Everything lives in `%APPDATA%\ClipSnip\` (for example
`C:\Users\you\AppData\Roaming\ClipSnip`). Tray → *Open data folder* opens it.

| Path                                   | Contents                                     |
|----------------------------------------|----------------------------------------------|
| `history.json`                         | Entries and all settings (schema version 2)  |
| `images\<hash>.png`                    | Captured images, named by BLAKE3 hash        |
| `images\thumbs\<hash>.png`             | Small thumbnails for the popup               |
| `logs\clipsnip.YYYY-MM-DD.log`         | Daily logs, 7 kept. No clipboard contents    |
| `history.corrupt-<timestamp>.json`     | A `history.json` that could not be read      |
| `history.v1.bak.json`                  | Your v0.1 file, kept when it was upgraded    |

Saves are atomic (temp file in the same folder, then rename) and limited to
about one write per second. A corrupt file is set aside and ClipSnip starts
with an empty history instead of crashing. v0.1 files are upgraded to v2
automatically. Every entry has a stable `id` and an `updated_at` time.

**To delete all data:** quit ClipSnip from the tray, turn off Start with
Windows if you enabled it (or delete the `ClipSnip` value under
`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`), then delete the folder
`%APPDATA%\ClipSnip`.

## Privacy notes

- **History is stored in plain text** (`history.json`) and images as plain
  PNG files. Anyone who can read your user profile can read them.
- **Sensitive content is skipped.** Before reading the clipboard, ClipSnip
  checks for the `ExcludeClipboardContentFromMonitorProcessing` format
  (`RegisterClipboardFormatW` + `IsClipboardFormatAvailable`). Some password
  managers (KeePass, for example) set it. Such content is never read or
  stored, including by the capture hotkey. Apps that do not set the marker
  are not protected.
- **Image capture is off by default**, because screenshots often contain
  private information.
- **Paused** and **Hotkey only** modes let you control what is saved. Copies
  made while paused or in hotkey-only mode are never recorded later.
- Clipboard content is never written to the log, only sizes and events.
- Nothing is sent over the network.

## Known limitations

- Text and bitmap images only. Files, HTML and RTF are ignored. When the
  clipboard holds text *and* an image (for example cells copied from Excel),
  only the text is recorded.
- Polling (500 ms), so a value replaced within half a second may be missed.
- Choosing an entry does not move it to the top (ClipSnip ignores its own
  clipboard writes to avoid loops).
- Auto-paste sends a real `Ctrl+V`. Apps using another paste shortcut (some
  terminals) will not paste. Apps running as administrator do not accept
  keystrokes from a normal app (Windows UIPI), so the paste is silently
  dropped there; the entry is still on the clipboard.
- If Windows refuses to give the popup focus, ClipSnip falls back to winit's
  focus method, which taps the Alt key once.
- The popup is a fixed 520×600 window. You can move it by dragging the
  header (around the logo and search box) or the footer line, but it opens
  centred on the mouse's monitor again next time. Rounded corners need
  Windows 11 (Windows 10 shows square corners).
- History is not encrypted. Deleted entries leave no tombstone yet (needed
  before a sync feature).
- Windows caches file icons; if Explorer shows the old icon for
  `clipsnip.exe`, it updates after a while or after signing out.

## Manual test checklist

Needs a real Windows desktop session:

1. Copy three texts; confirm they appear.
2. Copy an image; confirm a thumbnail appears; select it and paste it into
   Paint. (Turn on *Capture images* in settings first.)
3. Switch to hotkey_only mode; copy text (not recorded); press Ctrl+Shift+C;
   confirm it is recorded.
4. Add a manual entry from the popup and from the tray; confirm it is listed
   and marked manual.
5. Pin an entry, add 200+ more entries, confirm the pinned entry remains.
6. Set max_entries to 0 and confirm the warning appears and history keeps
   growing.
7. Turn on auto-paste; choose an entry with Notepad in front; confirm the
   text is pasted.
8. Open About from the popup and from the tray; confirm the text "A product
   of BreysonLabs" and that the link opens https://breysonlabs.in.
9. Change the popup hotkey; confirm the new one works and the old one does
   not.
10. Start the app twice; confirm only one instance runs.
11. Quit from the tray; confirm no process remains.

## Project layout

```
src/
  main.rs       startup, data folder, logging, single instance, wiring
  lib.rs        module list (lets tests/ reach every module)
  store.rs      history model (schema v2), load/save, v1 migration, limits
  images.rs     PNG encode, BLAKE3 hash, size limit, thumbnails, cleanup
  clipboard.rs  watcher thread, capture modes, own-write detection
  app.rs        app state, hotkey/tray/clipboard events, applying actions
  popup_ui.rs   popup rendering and keyboard handling
  settings.rs   settings model and settings panel
  hotkey.rs     both hotkeys: parsing, registration, change handling
  paste.rs      focus restore and Ctrl+V
  tray.rs       tray icon and menu
  about.rs      About dialog
  icon.rs       embedded logo
  theme.rs      colours, fonts, switches, segmented control, icons
  win32.rs      every unsafe Win32 call, each with a SAFETY comment
tests/
  store_tests.rs, images_tests.rs
assets/         logo source SVG and generated PNGs
tools/icon-gen/ renders the SVG to transparent PNGs and clipsnip.ico
build.rs        embeds assets/clipsnip.ico as the exe icon
```
