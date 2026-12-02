//! System tray icon and menu (F10.1, F3.4, F13.2), plus the "CopyThat is
//! running" notification shown at start.
//!
//! The menu is a native Windows menu, so it follows the system's look; the
//! design's "Pause Capture" switch is a check item here.

use tray_icon::menu::{
    CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::i18n::{t, tf};
use crate::settings::CaptureMode;

/// What the user picked in the tray menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    Open,
    SetMode(CaptureMode),
    TogglePause,
    AddEntry,
    ClearUnpinned,
    OpenDataFolder,
    OpenLogsFolder,
    Settings,
    About,
    Quit,
}

// Menu labels (English keys; translated with `t`).
const OPEN: &str = "Open CopyThat";
const PAUSE: &str = "Pause Capture";
const MANUAL: &str = "Manual Entry…";
const MODE: &str = "Capture Mode";
const CLEAR: &str = "Clear Unpinned History";
const DATA: &str = "Open Data Folder";
const LOGS: &str = "Open Logs Folder";
const SETTINGS: &str = "Settings…";
const ABOUT: &str = "About CopyThat";
const QUIT: &str = "Quit";

pub struct Tray {
    icon: TrayIcon,
    mode_items: Vec<(CaptureMode, CheckMenuItem)>,
    pause_item: CheckMenuItem,
    mode: std::cell::Cell<CaptureMode>,
    /// Is the Windows taskbar light? Picks the dark or light tray icon.
    light_taskbar: std::cell::Cell<bool>,
    ids: Vec<(MenuId, TrayCommand)>,
    /// Plain items with their English label key, for `relabel`.
    labelled: Vec<(MenuItem, &'static str)>,
    mode_menu: Submenu,
}

impl Tray {
    /// Create the tray icon. Call on the main (event loop) thread.
    pub fn new(mode: CaptureMode, light_taskbar: bool) -> Result<Self, String> {
        let open = MenuItem::new(t(OPEN), true, None);
        let pause = CheckMenuItem::new(t(PAUSE), true, mode == CaptureMode::Paused, None);
        let manual = MenuItem::new(t(MANUAL), true, None);

        let mode_items: Vec<(CaptureMode, CheckMenuItem)> = CaptureMode::ALL
            .into_iter()
            .map(|m| (m, CheckMenuItem::new(m.label(), true, m == mode, None)))
            .collect();
        let mode_refs: Vec<&dyn tray_icon::menu::IsMenuItem> = mode_items
            .iter()
            .map(|(_, i)| i as &dyn tray_icon::menu::IsMenuItem)
            .collect();
        let mode_menu =
            Submenu::with_items(t(MODE), true, &mode_refs).map_err(|e| e.to_string())?;
        let clear = MenuItem::new(t(CLEAR), true, None);
        let data = MenuItem::new(t(DATA), true, None);
        let logs = MenuItem::new(t(LOGS), true, None);

        let settings = MenuItem::new(t(SETTINGS), true, None);
        let about = MenuItem::new(t(ABOUT), true, None);
        let quit = MenuItem::new(t(QUIT), true, None);

        let menu = Menu::new();
        menu.append_items(&[
            &open,
            &pause,
            &manual,
            &PredefinedMenuItem::separator(),
            &mode_menu,
            &clear,
            &data,
            &logs,
            &PredefinedMenuItem::separator(),
            &settings,
            &about,
            &quit,
        ])
        .map_err(|e| e.to_string())?;

        let icon = TrayIconBuilder::new()
            .with_tooltip(tooltip(mode))
            .with_icon(make_icon(mode == CaptureMode::Paused, light_taskbar)?)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .map_err(|e| e.to_string())?;

        let mut ids = vec![
            (open.id().clone(), TrayCommand::Open),
            (pause.id().clone(), TrayCommand::TogglePause),
            (manual.id().clone(), TrayCommand::AddEntry),
            (clear.id().clone(), TrayCommand::ClearUnpinned),
            (data.id().clone(), TrayCommand::OpenDataFolder),
            (logs.id().clone(), TrayCommand::OpenLogsFolder),
            (settings.id().clone(), TrayCommand::Settings),
            (about.id().clone(), TrayCommand::About),
            (quit.id().clone(), TrayCommand::Quit),
        ];
        for (m, item) in &mode_items {
            ids.push((item.id().clone(), TrayCommand::SetMode(*m)));
        }
        let labelled = vec![
            (open, OPEN),
            (manual, MANUAL),
            (clear, CLEAR),
            (data, DATA),
            (logs, LOGS),
            (settings, SETTINGS),
            (about, ABOUT),
            (quit, QUIT),
        ];
        Ok(Self {
            icon,
            mode_items,
            pause_item: pause,
            labelled,
            mode_menu,
            mode: std::cell::Cell::new(mode),
            light_taskbar: std::cell::Cell::new(light_taskbar),
            ids,
        })
    }

    pub fn command_for(&self, event: &MenuEvent) -> Option<TrayCommand> {
        self.ids
            .iter()
            .find(|(id, _)| id == event.id())
            .map(|(_, c)| *c)
    }

    /// Reflect the capture mode: radio-style checks, the Pause check,
    /// tooltip, and a greyed icon while paused.
    pub fn set_mode(&self, mode: CaptureMode) {
        for (m, item) in &self.mode_items {
            // Windows toggles a check item on click; always reset all of them.
            item.set_checked(*m == mode);
        }
        self.pause_item.set_checked(mode == CaptureMode::Paused);
        let _ = self.icon.set_tooltip(Some(tooltip(mode)));
        self.mode.set(mode);
        self.refresh_icon();
    }

    /// The UI language changed: re-label every menu item and the tooltip.
    pub fn relabel(&self) {
        for (item, key) in &self.labelled {
            item.set_text(t(key));
        }
        self.pause_item.set_text(t(PAUSE));
        self.mode_menu.set_text(t(MODE));
        for (m, item) in &self.mode_items {
            item.set_text(m.label());
        }
        let _ = self.icon.set_tooltip(Some(tooltip(self.mode.get())));
    }

    /// The taskbar switched between light and dark: swap the icon variant.
    pub fn set_taskbar_theme(&self, light: bool) {
        if self.light_taskbar.replace(light) != light {
            self.refresh_icon();
        }
    }

    fn refresh_icon(&self) {
        let paused = self.mode.get() == CaptureMode::Paused;
        if let Ok(icon) = make_icon(paused, self.light_taskbar.get()) {
            let _ = self.icon.set_icon(Some(icon));
        }
    }

    /// Short feedback in the tooltip, e.g. after a hotkey capture.
    pub fn set_note(&self, mode: CaptureMode, note: &str) {
        let _ = self
            .icon
            .set_tooltip(Some(format!("{}\n{note}", tooltip(mode))));
    }

    /// Windows notification from the tray icon (a toast on Windows 10/11).
    pub fn notify(&self, title: &str, text: &str) -> bool {
        // tray-icon only exposes the window handle on Windows.
        #[cfg(target_os = "windows")]
        let hwnd = self.icon.window_handle() as isize;
        #[cfg(not(target_os = "windows"))]
        let hwnd = 0;
        crate::platform::tray_notify(hwnd, title, text)
    }
}

/// Text of the start notification.
pub fn started_message(popup_hotkey: Option<&str>, first_run: bool) -> (String, String) {
    let title = t("CopyThat is running").to_string();
    let mut text = match popup_hotkey {
        Some(hk) => tf("Press {0} to open your clipboard history.", &[&hk]),
        None => t("The hotkey could not be registered; open CopyThat from the tray icon.").into(),
    };
    if first_run {
        text.push(' ');
        text.push_str(t(
            "CopyThat lives in the system tray. If you don't see it, click ^ on the taskbar.",
        ));
    }
    (title, text)
}

fn tooltip(mode: CaptureMode) -> String {
    match mode {
        CaptureMode::Always => "CopyThat".to_string(),
        CaptureMode::HotkeyOnly => t("CopyThat (hotkey-only capture)").to_string(),
        CaptureMode::Paused => t("CopyThat (capture paused)").to_string(),
    }
}

/// The CopyThat logo (32×32, transparent): the light variant on a dark
/// taskbar and the navy original on a light one; greyed while paused.
fn make_icon(paused: bool, light_taskbar: bool) -> Result<Icon, String> {
    let logo = crate::icon::decode(crate::icon::tray_png(light_taskbar))?;
    let img = if paused {
        crate::icon::greyed(&logo)
    } else {
        logo
    };
    Icon::from_rgba(img.pixels, img.width, img.height).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_builds() {
        for paused in [false, true] {
            for light in [false, true] {
                assert!(make_icon(paused, light).is_ok());
            }
        }
    }

    #[test]
    fn tooltips_follow_mode() {
        assert!(tooltip(CaptureMode::Paused).contains("paused"));
        assert!(tooltip(CaptureMode::HotkeyOnly).contains("hotkey"));
    }

    #[test]
    fn started_message_mentions_hotkey_and_tray() {
        let (t, m) = started_message(Some("Ctrl+Shift+V"), true);
        assert_eq!(t, "CopyThat is running");
        assert!(m.contains("Ctrl+Shift+V") && m.contains("system tray"));
        let (_, m) = started_message(None, false);
        assert!(m.contains("tray icon"));
        // Shell limits: title < 64, text < 256 UTF-16 units.
        assert!(m.encode_utf16().count() < 256);
    }
}
