//! Global hotkey parsing, registration and change handling.

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyManager, HotKeyState};

use crate::i18n::{t, tf};

/// Parse strings such as "Ctrl+Shift+V" or "Alt+Space" (case-insensitive).
/// At least one modifier is required so normal typing is never captured.
pub fn parse(s: &str) -> Result<HotKey, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err(t("Hotkey is empty").into());
    }
    let hk: HotKey = s
        .parse()
        .map_err(|e| tf("Cannot parse hotkey \"{0}\": {1}", &[&s, &e]))?;
    let mods = hk.mods & (Modifiers::CONTROL | Modifiers::ALT | Modifiers::SHIFT | Modifiers::META);
    if mods.is_empty() {
        return Err(tf(
            "\"{0}\" has no modifier; use at least one of Ctrl, Alt, Shift or Win",
            &[&s],
        ));
    }
    Ok(hk)
}

/// Canonical display form, e.g. "Ctrl+Shift+V".
pub fn hotkey_label(hk: &HotKey) -> String {
    let mut parts: Vec<String> = Vec::new();
    if hk.mods.contains(Modifiers::CONTROL) {
        parts.push("Ctrl".into());
    }
    if hk.mods.contains(Modifiers::ALT) {
        parts.push("Alt".into());
    }
    if hk.mods.contains(Modifiers::SHIFT) {
        parts.push("Shift".into());
    }
    if hk.mods.contains(Modifiers::META) {
        parts.push("Win".into());
    }
    parts.push(key_name(hk.key));
    parts.join("+")
}

fn key_name(code: Code) -> String {
    let raw = code.to_string();
    if let Some(rest) = raw.strip_prefix("Key") {
        rest.to_string()
    } else if let Some(rest) = raw.strip_prefix("Digit") {
        rest.to_string()
    } else {
        raw
    }
}

/// The two global hotkeys (F11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// Opens the popup (default Ctrl+Shift+V).
    Popup,
    /// Saves the current clipboard in hotkey_only mode (default Ctrl+Shift+C).
    Capture,
    /// Opens the popup on a new note (default Ctrl+Shift+N).
    QuickNote,
}

impl Slot {
    pub const ALL: [Slot; 3] = [Slot::Popup, Slot::Capture, Slot::QuickNote];

    pub fn label(self) -> &'static str {
        match self {
            Slot::Popup => t("Open popup"),
            Slot::Capture => t("Capture clipboard"),
            Slot::QuickNote => t("Quick note"),
        }
    }
}

/// Validate a spec without registering it, also rejecting a combination
/// equal to one of `others` (CopyThat's hotkeys must differ). Returns the
/// canonical form.
pub fn validate(spec: &str, others: &[&str]) -> Result<String, String> {
    let hk = parse(spec)?;
    if others.iter().any(|o| parse(o).is_ok_and(|o| o == hk)) {
        return Err(tf(
            "{0} is already used by the other CopyThat hotkey",
            &[&hotkey_label(&hk)],
        ));
    }
    Ok(hotkey_label(&hk))
}

/// Owns the OS registration of CopyThat's hotkeys.
pub struct Hotkeys {
    manager: GlobalHotKeyManager,
    popup: Option<HotKey>,
    capture: Option<HotKey>,
    quick_note: Option<HotKey>,
}

impl Hotkeys {
    /// Must be called on the thread that runs the Win32 message loop
    /// (the eframe main thread).
    pub fn new() -> Result<Self, String> {
        let manager = GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
        Ok(Self {
            manager,
            popup: None,
            capture: None,
            quick_note: None,
        })
    }

    fn slot(&mut self, slot: Slot) -> &mut Option<HotKey> {
        match slot {
            Slot::Popup => &mut self.popup,
            Slot::Capture => &mut self.capture,
            Slot::QuickNote => &mut self.quick_note,
        }
    }

    fn registered(&self, slot: Slot) -> Option<HotKey> {
        match slot {
            Slot::Popup => self.popup,
            Slot::Capture => self.capture,
            Slot::QuickNote => self.quick_note,
        }
    }

    /// Which of our hotkeys was pressed (releases are ignored).
    pub fn which(&self, event: &global_hotkey::GlobalHotKeyEvent) -> Option<Slot> {
        if event.state != HotKeyState::Pressed {
            return None;
        }
        Slot::ALL
            .into_iter()
            .find(|&s| self.registered(s).is_some_and(|hk| hk.id() == event.id))
    }

    pub fn current_label(&self, slot: Slot) -> Option<String> {
        self.registered(slot).as_ref().map(hotkey_label)
    }

    /// Unregister a slot (used when leaving hotkey_only mode).
    pub fn clear(&mut self, slot: Slot) {
        if let Some(old) = self.slot(slot).take()
            && let Err(e) = self.manager.unregister(old)
        {
            tracing::warn!("unregistering {} failed: {e}", hotkey_label(&old));
        }
    }

    /// Register `spec` for `slot`, replacing that slot's previous hotkey. The
    /// old one is unregistered first. If the new one fails (for example
    /// because another app holds it), the old one is registered again and an
    /// error returned. On success returns the canonical string for settings.
    pub fn set(&mut self, slot: Slot, spec: &str) -> Result<String, String> {
        let new = parse(spec)?;
        if Slot::ALL
            .into_iter()
            .any(|s| s != slot && self.registered(s) == Some(new))
        {
            return Err(tf(
                "{0} is already used by the other CopyThat hotkey",
                &[&hotkey_label(&new)],
            ));
        }
        if self.registered(slot) == Some(new) {
            return Ok(hotkey_label(&new));
        }
        let old = self.slot(slot).take();
        if let Some(old) = old
            && let Err(e) = self.manager.unregister(old)
        {
            tracing::warn!("unregistering {} failed: {e}", hotkey_label(&old));
        }
        match self.manager.register(new) {
            Ok(()) => {
                *self.slot(slot) = Some(new);
                tracing::info!(
                    "{:?} hotkey registered: {} (id {})",
                    slot,
                    hotkey_label(&new),
                    new.id()
                );
                Ok(hotkey_label(&new))
            }
            Err(e) => {
                let msg = match e {
                    global_hotkey::Error::AlreadyRegistered(_) => tf(
                        "{0} is already in use by another application",
                        &[&hotkey_label(&new)],
                    ),
                    other => tf(
                        "Could not register {0}: {1}",
                        &[&hotkey_label(&new), &other],
                    ),
                };
                tracing::warn!("{msg}");
                // Put the previous hotkey back so the user is not left without one.
                if let Some(old) = old
                    && self.manager.register(old).is_ok()
                {
                    *self.slot(slot) = Some(old);
                }
                Err(msg)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default() {
        let hk = parse("Ctrl+Shift+V").unwrap();
        assert_eq!(hotkey_label(&hk), "Ctrl+Shift+V");
        assert_eq!(
            hotkey_label(&parse("ctrl+shift+v").unwrap()),
            "Ctrl+Shift+V"
        );
    }

    #[test]
    fn parses_other_keys() {
        assert_eq!(hotkey_label(&parse("Alt+Space").unwrap()), "Alt+Space");
        assert_eq!(hotkey_label(&parse("Ctrl+Alt+F9").unwrap()), "Ctrl+Alt+F9");
        assert_eq!(hotkey_label(&parse("Ctrl+1").unwrap()), "Ctrl+1");
    }

    #[test]
    fn rejects_bad_input() {
        assert!(parse("").is_err());
        assert!(parse("V").is_err(), "no modifier");
        assert!(parse("Ctrl+Nope").is_err());
    }

    #[test]
    fn validate_rejects_duplicate_of_other_hotkey() {
        assert_eq!(
            validate("ctrl+shift+c", &["Ctrl+Shift+V", "Ctrl+Shift+N"]).unwrap(),
            "Ctrl+Shift+C"
        );
        assert!(validate("Ctrl+Shift+V", &["ctrl+shift+v"]).is_err());
        assert!(validate("Ctrl+Shift+N", &["Ctrl+Shift+V", "ctrl+shift+n"]).is_err());
        assert!(validate("Ctrl+Shift+C", &["garbage"]).is_ok());
    }
}
