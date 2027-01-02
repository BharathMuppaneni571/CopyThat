<div align="center">

<img src="assets/icon-512.png" alt="CopyThat logo" width="96" />

# CopyThat

**A fast, private clipboard history for Windows, macOS and Linux.**
Search everything you copied, including the text inside screenshots, and paste it back in a keystroke.

[![Latest release](https://img.shields.io/github/v/release/BharathMuppaneni571/CopyThat?label=release&sort=semver&display_name=tag&cacheSeconds=300)](https://github.com/BharathMuppaneni571/CopyThat/releases/latest)
[![Build](https://img.shields.io/github/actions/workflow/status/BharathMuppaneni571/CopyThat/release.yml?label=build)](https://github.com/BharathMuppaneni571/CopyThat/actions)
![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-informational)
[![License: MIT](https://img.shields.io/badge/license-MIT-green)](Cargo.toml)

[Download](#download) · [Screenshots](#screenshots) · [Features](#features) · [Shortcuts](#keyboard-shortcuts) · [Privacy](#privacy) · [Build from source](#build-from-source)

</div>

---

## Download

| Platform | Download | Notes |
| --- | --- | --- |
| **Windows** 10/11 (x64) | [copythat-windows-x64.exe](https://github.com/BharathMuppaneni571/CopyThat/releases/latest/download/copythat-windows-x64.exe) | Portable single file, no installer, no admin rights |
| **macOS** 11+ (Apple Silicon & Intel) | [CopyThat-macos-universal.dmg](https://github.com/BharathMuppaneni571/CopyThat/releases/latest/download/CopyThat-macos-universal.dmg) | Drag to Applications. First launch: right-click → **Open** |
| **Linux** x64 | [AppImage](https://github.com/BharathMuppaneni571/CopyThat/releases/latest/download/CopyThat-x86_64.AppImage) · [.deb / .rpm](https://github.com/BharathMuppaneni571/CopyThat/releases/latest) | Ubuntu, Debian, Fedora and most X11 desktops |

All versions and release notes are on the [Releases page](https://github.com/BharathMuppaneni571/CopyThat/releases).

## Screenshots

<table>
<tr>
<td align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/history-dark.webp"><img src="assets/screenshots/history-light.webp" alt="History list with a message, links, a command, a receipt picture and code, each with the app it came from" width="380"></picture><br><sub>Everything you copied, newest first</sub></td>
<td align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/search-dark.webp"><img src="assets/screenshots/search-light.webp" alt="Searching for total finds a code line and a receipt picture whose text was read offline" width="380"></picture><br><sub>Search finds text inside pictures too</sub></td>
</tr>
<tr>
<td align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/notes-dark.webp"><img src="assets/screenshots/notes-light.webp" alt="Notes list with a pinned trip checklist, reminders and labels" width="380"></picture><br><sub>Notes with colours, labels and reminders</sub></td>
<td align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/appearance-dark.webp"><img src="assets/screenshots/appearance-light.webp" alt="Appearance settings with the theme switch, colours, a preview and corner styles" width="380"></picture><br><sub>Light or dark, in your colours</sub></td>
</tr>
</table>

Screenshots show CopyThat 0.0.14 with sample data. They follow your GitHub light or dark mode.

## Features

- **Instant history.** Everything you copy is saved and searchable. Press `Ctrl+Shift+V` and start typing.
- **Search inside screenshots.** Built-in OCR reads the text in copied images, fully offline.
- **Typo-tolerant search.** Fuzzy matching finds "recieve" when you saved "receive".
- **Search filters.** `link:`, `image:`, `code:`, `today:` and `yesterday:` narrow a search; chips under the tabs add them with a click.
- **Previews that fit the copy.** Hover a long row to see all of it: links show their site, code shows with line numbers, notes show their labels and reminder. `Ctrl+Y` opens it large.
- **Quick paste and merge.** `Alt+1`–`9` pastes one of the first nine rows; pick several rows to paste them as one block.
- **Auto-paste.** Pick an entry and it is pasted straight into the app you came from.
- **Pinned snippets.** Pin what you reuse; pinned entries are never cleaned up. Add your own snippets by hand.
- **Notes.** A Notes tab with a full-window editor: headings, bold/italic, lists and checklists, links, quotes, code, tables and pasted images. Notes are searched with your history, can be pinned, and copy with their formatting.
- **Quick notes.** Press `Ctrl+Shift+N` anywhere, type, press `Esc`: the note is saved.
- **Reminders and timers.** Click the bell on a note to be reminded in 10 minutes, an hour, tomorrow morning, or after any number of minutes.
- **You decide what is saved.** Record every copy, only what you save with `Ctrl+Shift+C`, or pause.
- **Image history.** Copied pictures get thumbnails. Open one in a zoomable viewer from its row, or any stored file from Settings → Storage.
- **Storage limits.** Cap history by entries and disk space; oldest unpinned entries go first.
- **Looks native.** Follows your light/dark mode, or stays light or dark if you prefer, with your own accent colours.
- **Glass and Keep on top.** Make the window frosted glass with your own opacity and text colour, and pin it above other apps, where it shrinks to an icon you can drag until you click it.
- **16 languages.** English, Español, Français, Deutsch, Português, Italiano, 日本語, 简体中文, हिन्दी, বাংলা, ગુજરાતી, ಕನ್ನಡ, മലയാളം, मराठी, தமிழ், తెలుగు.
- **Self-contained.** One native app in the tray, OCR model included. No services, no admin rights, no runtime to install.

See [features.md](features.md) for the full list and [CHANGELOG.md](CHANGELOG.md) for what changed.

## Getting started

1. **Run CopyThat.** It lives in the system tray (menu bar on macOS). On Windows 11, new tray icons hide behind the **^** arrow; drag the icon onto the taskbar to keep it visible.
2. **Copy as usual.** CopyThat remembers it.
3. **Press `Ctrl+Shift+V`**, type to search, and press **Enter** to copy (or paste) the entry.

To start CopyThat when you sign in, turn on **Settings → General → Start with Windows** (called **Start at login** on macOS and Linux).

> **macOS:** auto-paste needs **System Settings → Privacy & Security → Accessibility** permission for CopyThat.

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+Shift+V` | Open or close the history popup |
| `Ctrl+Shift+N` | Write a quick note (`Esc` saves it and closes) |
| Type | Search (text and screenshot contents) |
| `↑` `↓` | Move the selection |
| `Enter` / click | Copy the entry, or paste it if Auto-Paste is on |
| `Ctrl+P` | Pin or unpin |
| `Delete` | Delete the entry |
| `Ctrl+Tab` / `Ctrl+1` `2` `3` | Switch between History, Pinned and Notes |
| `Alt+1` … `Alt+9` | Paste row 1 to 9 (hold `Alt` to see the numbers; `Option` on macOS) |
| `Ctrl+click` / `Shift+click` / `Shift+↑↓` | Pick several rows; `Enter` pastes them as one block |
| `Ctrl+Y` | Quick Look: the selected copy or note in a large card (`Esc` closes) |
| `Ctrl+N` | Turn the selected text entry into a note |
| `Esc` | Close, or go back |
| `Ctrl+Shift+C` | Save the clipboard (in **Hotkey only** capture mode) |

The three global hotkeys (`Ctrl+Shift+V`, `Ctrl+Shift+N`, `Ctrl+Shift+C`) can be changed in **Settings → Hotkeys**. While CopyThat runs, `Ctrl+Shift+N` is taken from other apps (browsers use it for a private window); pick another key there if you need it.

In the note editor (`Cmd` instead of `Ctrl` on macOS): `Ctrl+B` `I` `U` bold, italic, underline · `Ctrl+K` link · `Ctrl+E` inline code · `Ctrl+Shift+7` / `8` / `9` numbered list, bullets, checklist · `Ctrl+Alt+1`–`3` headings, `Ctrl+Alt+0` paragraph · `Tab` next table cell · `Ctrl+S` save now (it also saves as you type) · `Ctrl+W` close. Typing `# `, `- `, `1. `, `[] `, `> ` or ```` ``` ```` at the start of a line formats it.

## Privacy

- **Local only.** History never leaves your computer. The only network request is when you click **Check for updates**.
- **Password managers are respected.** Content marked as sensitive is never read (Windows clipboard exclusion format, macOS `org.nspasteboard` concealed types).
- **Sensitive copies clean themselves up.** Codes, card numbers, keys and passwords are deleted after a few minutes (Settings → Capture; pin one to keep it).
- **Ignore apps.** Copies made in apps you list are never saved (Settings → Capture).
- **No clipboard data in logs.** Logs contain events and sizes only.
- **Plain files you control.** History is stored unencrypted in your profile:

| OS | Data folder |
| --- | --- |
| Windows | `%APPDATA%\CopyThat` |
| macOS | `~/Library/Application Support/CopyThat` |
| Linux | `~/.config/CopyThat` |

To remove everything: quit from the tray, turn off *Start with Windows* (*Start at login* on macOS and Linux), and delete the app and its data folder.

## Build from source

Requires [Rust](https://rustup.rs) (stable).

```sh
git clone https://github.com/BharathMuppaneni571/CopyThat.git
cd CopyThat
cargo build --release      # binary in target/release/
cargo test --release
```

<details>
<summary>Platform prerequisites</summary>

- **Windows:** the MSVC toolchain (Build Tools for Visual Studio, "Desktop development with C++"), or the GNU toolchain plus a full MinGW-w64 such as [WinLibs](https://winlibs.com).
- **Linux:** a C toolchain, `pkg-config`, GTK 3 and WebKitGTK 4.1 for the note editor (`sudo apt install build-essential pkg-config libgtk-3-dev libwebkit2gtk-4.1-dev`). The tray icon uses StatusNotifierItem; on GNOME, enable the AppIndicator extension.
- **macOS:** Xcode Command Line Tools (`xcode-select --install`).

</details>

Releases are built by [GitHub Actions](.github/workflows/release.yml) when a `v*` tag is pushed.

## Contributing

Bug reports and pull requests are welcome. Translations live in [`assets/i18n/`](assets/i18n), keyed by the English text; native-speaker corrections are especially appreciated.

## Acknowledgements

CopyThat is built on great open-source work:

- **[PaddleOCR](https://github.com/PaddlePaddle/PaddleOCR)** PP-OCRv6 detection and recognition models (Apache-2.0, [license](assets/models/ppocr_v6/LICENSE)), bundled for offline screenshot text search.
- **[tract](https://github.com/sonos/tract)** by Sonos, the pure-Rust ONNX runtime that runs the OCR models (MIT / Apache-2.0).
- **[egui / eframe](https://github.com/emilk/egui)**, the user interface (MIT / Apache-2.0).
- **[tray-icon](https://github.com/tauri-apps/tray-icon)** and **[global-hotkey](https://github.com/tauri-apps/global-hotkey)** from the Tauri project (MIT / Apache-2.0).
- **[arboard](https://github.com/1Password/arboard)** for clipboard access (MIT / Apache-2.0).
- **[Inter](https://github.com/rsms/inter)** by Rasmus Andersson, the interface font on macOS and Linux (SIL Open Font License 1.1, [license](assets/fonts/Inter-LICENSE.txt)).

Each is used under its own license; the full dependency list is in [Cargo.toml](Cargo.toml).

## License

[MIT](Cargo.toml) © BreysonLabs · [breysonlabs.in](https://breysonlabs.in)
