//! Auto-paste: give focus back to the previous window and send Ctrl+V.

use std::time::Duration;

use enigo::{Direction, Enigo, Key, Keyboard, Settings};

use crate::win32::{self, WindowHandle};

/// Delay between restoring focus and sending Ctrl+V.
pub const PASTE_DELAY: Duration = Duration::from_millis(80);

/// Try to focus `target`. Must be called while CopyThat is still the
/// foreground process (i.e. before the popup has fully gone away), because
/// Windows only lets the foreground process move focus elsewhere.
pub fn restore_focus(target: WindowHandle) -> bool {
    // A couple of quick attempts; focus changes are asynchronous.
    for _ in 0..3 {
        if win32::restore_foreground(target) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    false
}

/// After `PASTE_DELAY`, send Ctrl+V on a background thread, but only if
/// `target` still has focus. Never blocks the UI thread.
pub fn send_ctrl_v_later(target: WindowHandle) {
    let spawn = std::thread::Builder::new()
        .name("auto-paste".into())
        .spawn(move || {
            std::thread::sleep(PASTE_DELAY);
            if win32::foreground_window() != Some(target) {
                tracing::info!("auto-paste skipped: target window lost focus");
                return;
            }
            if let Err(e) = send_ctrl_v() {
                tracing::error!("auto-paste failed: {e}");
            }
        });
    if let Err(e) = spawn {
        tracing::error!("cannot start auto-paste thread: {e}");
    }
}

fn send_ctrl_v() -> Result<(), String> {
    let mut enigo = Enigo::new(&Settings::default()).map_err(|e| e.to_string())?;
    enigo
        .key(Key::Control, Direction::Press)
        .map_err(|e| e.to_string())?;
    // Use the virtual key V (not a Unicode character) so apps see a real shortcut.
    let v = enigo
        .key(Key::V, Direction::Click)
        .map_err(|e| e.to_string());
    // Always release Ctrl, even if the V press failed.
    let release = enigo
        .key(Key::Control, Direction::Release)
        .map_err(|e| e.to_string());
    v.and(release)
}
