//! macOS platform helpers: the counterpart of `win32.rs` and `linux.rs`,
//! with the same public API so the rest of the code uses `crate::platform`.
//!
//! `WindowHandle` holds an `NSView` pointer for our own window and a process
//! id for other apps: macOS focuses applications, not windows.

// One raw-pointer dereference (our own NSView in `is_window_visible`).
#![allow(unsafe_code)]

use std::process::Command;

use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationOptions, NSPasteboard, NSRunningApplication, NSView,
    NSWorkspace,
};
use objc2_foundation::{NSLocale, NSString, NSUserDefaults};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowHandle(isize);

impl WindowHandle {
    pub fn from_raw(raw: isize) -> Option<Self> {
        (raw != 0).then_some(Self(raw))
    }
}

// ---------------------------------------------------------------- clipboard

/// NSPasteboard's change count: bumps on every copy, like Windows' sequence
/// number.
pub fn clipboard_sequence_number() -> u32 {
    NSPasteboard::generalPasteboard().changeCount() as u32
}

/// Only asked when there is no sequence number (see `linux.rs`).
pub fn clipboard_may_have_changed() -> bool {
    true
}

/// Password managers mark secrets with the nspasteboard.org conventions.
pub fn clipboard_is_marked_sensitive() -> bool {
    let Some(types) = NSPasteboard::generalPasteboard().types() else {
        return false;
    };
    types.iter().any(|t| {
        let t = t.to_string();
        t == "org.nspasteboard.ConcealedType" || t == "org.nspasteboard.TransientType"
    })
}

/// The frontmost app's name as macOS shows it (for example "Safari" or
/// "1Password"). None when it is our own app.
pub fn foreground_app_name() -> Option<String> {
    let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
    if app.processIdentifier() as u32 == std::process::id() {
        return None;
    }
    app.localizedName()
        .map(|n| n.to_string())
        .filter(|n| !n.is_empty())
}

// ---------------------------------------------------------------- windows

/// The frontmost app other than ourselves, by process id.
pub fn foreground_window() -> Option<WindowHandle> {
    let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
    let pid = app.processIdentifier();
    (pid as u32 != std::process::id()).then_some(WindowHandle(pid as isize))
}

/// Activate our own app (the popup lives in it).
pub fn bring_to_front(_window: WindowHandle) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    #[allow(deprecated)] // `activate()` needs macOS 14
    NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    true
}

pub fn is_window_visible(window: WindowHandle) -> bool {
    if MainThreadMarker::new().is_none() {
        return true;
    }
    // SAFETY: `window` came from eframe's AppKit handle for our own NSView,
    // which lives as long as the app, and we are on the main thread.
    let view = unsafe { &*(window.0 as *const NSView) };
    view.window().is_some_and(|w| w.isVisible())
}

/// Re-activate the app the user came from.
pub fn restore_foreground(target: WindowHandle) -> bool {
    NSRunningApplication::runningApplicationWithProcessIdentifier(target.0 as i32)
        .is_some_and(|app| app.activateWithOptions(NSApplicationActivationOptions::empty()))
}

/// Not done here; the app centers the popup itself when this returns false.
pub fn center_on_cursor_monitor(_window: WindowHandle) -> bool {
    false
}

pub fn shell_open(target: &str) -> Result<(), String> {
    Command::new("open")
        .arg(target)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("open failed: {e}"))
}

pub fn style_popup_window(_window: WindowHandle) {}

/// Never made: winit blurs behind the window live here (see `app.rs`).
pub struct BehindFeed;

impl BehindFeed {
    pub fn set_active(&self, _active: bool) {}
    pub fn pause(&self) {}
    pub fn resume(&self) {}
}

/// Only needed for the live glass of extra windows (Windows).
pub fn own_window_titled(_title: &str) -> Option<WindowHandle> {
    None
}

/// The system draws its own title bars.
pub fn set_title_bar(_window: WindowHandle, _bar: [u8; 3], _text: [u8; 3]) {}

pub fn watch_behind(
    _window: WindowHandle,
    _send: impl Fn(image::RgbImage) + Send + 'static,
) -> Option<BehindFeed> {
    None
}

/// Strings go in as `argv`, never into the script text.
fn osascript(script: &[&str], args: &[&str]) -> bool {
    let mut cmd = Command::new("osascript");
    for line in script {
        cmd.args(["-e", line]);
    }
    cmd.args(args).status().is_ok_and(|s| s.success())
}

/// Ask for text files to import with the system's Open panel. Blocks
/// until it closes. `Ok(None)` = cancelled. The prompt goes in as `argv`.
pub fn pick_text_files(title: &str) -> Result<Option<Vec<std::path::PathBuf>>, String> {
    let mut cmd = Command::new("osascript");
    for line in [
        "on run argv",
        "set picked to choose file with prompt (item 1 of argv) of type {\"public.plain-text\", \"net.daringfireball.markdown\"} with multiple selections allowed",
        "set out to \"\"",
        "repeat with f in picked",
        "set out to out & POSIX path of f & linefeed",
        "end repeat",
        "return out",
        "end run",
    ] {
        cmd.args(["-e", line]);
    }
    cmd.arg(title).stdin(std::process::Stdio::null());
    let out = cmd.output().map_err(|e| format!("osascript failed: {e}"))?;
    if !out.status.success() {
        // Cancel ends the script with error -128.
        if String::from_utf8_lossy(&out.stderr).contains("-128") {
            return Ok(None);
        }
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(Some(
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|l| !l.is_empty())
            .map(std::path::PathBuf::from)
            .collect(),
    ))
}

pub fn tray_notify(_tray_window: isize, title: &str, text: &str) -> bool {
    osascript(
        &[
            "on run argv",
            "display notification (item 2 of argv) with title (item 1 of argv)",
            "end run",
        ],
        &[title, text],
    )
}

/// A reminder alert with one button per `(minutes, label)` in `snooze` and
/// `done` as the default button (an alert takes at most three buttons, so
/// only the first two snooze choices are used). The alert waits on its own
/// thread and closes by itself after 10 minutes; a click on a snooze button
/// runs `on_snooze` on that thread. Strings go in as `argv`.
pub fn reminder_toast(
    title: &str,
    text: &str,
    done: &str,
    snooze: &[(u32, String)],
    on_snooze: impl Fn(u32) + Send + 'static,
) -> Result<(), String> {
    let snooze: Vec<(u32, String)> = snooze.iter().take(2).cloned().collect();
    let mut cmd = Command::new("osascript");
    for line in [
        "on run argv",
        "set btns to {}",
        "repeat with i from 4 to count of argv",
        "set end of btns to item i of argv",
        "end repeat",
        "set end of btns to item 3 of argv",
        "set r to display alert (item 1 of argv) message (item 2 of argv) buttons btns default button (item 3 of argv) giving up after 600",
        "return button returned of r",
        "end run",
    ] {
        cmd.args(["-e", line]);
    }
    cmd.args([title, text, done]);
    cmd.args(snooze.iter().map(|(_, label)| label.as_str()));
    cmd.stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    std::thread::Builder::new()
        .name("reminder-alert".into())
        .spawn(move || match cmd.output() {
            Ok(out) => {
                let clicked = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if let Some((minutes, _)) = snooze.iter().find(|(_, label)| *label == clicked) {
                    on_snooze(*minutes);
                }
            }
            Err(e) => tracing::warn!("osascript failed: {e}"),
        })
        .map(|_| ())
        .map_err(|e| format!("could not start the alert thread: {e}"))
}

pub fn error_box(title: &str, text: &str) {
    let shown = osascript(
        &[
            "on run argv",
            "display alert (item 1 of argv) message (item 2 of argv) as critical",
            "end run",
        ],
        &[title, text],
    );
    if !shown {
        eprintln!("{title}: {text}");
    }
}

/// Cancel makes osascript exit non-zero.
pub fn confirm(title: &str, text: &str) -> bool {
    osascript(
        &[
            "on run argv",
            "display dialog (item 2 of argv) with title (item 1 of argv) buttons {\"Cancel\", \"OK\"} default button \"OK\"",
            "end run",
        ],
        &[title, text],
    )
}

// --------------------------------------------------------- single instance

pub struct InstanceGuard {
    path: std::path::PathBuf,
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn pid_alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status()
        .is_ok_and(|s| s.success())
}

pub fn acquire_single_instance() -> Option<InstanceGuard> {
    use std::io::Write;
    let lock = std::env::temp_dir().join("copythat.lock");
    let create = || {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)
    };
    let mut file = match create() {
        Ok(f) => f,
        Err(_) => {
            let stale = std::fs::read_to_string(&lock)
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok())
                .is_none_or(|pid| !pid_alive(pid));
            if !stale {
                return None;
            }
            let _ = std::fs::remove_file(&lock);
            create().ok()?
        }
    };
    let _ = write!(file, "{}", std::process::id());
    Some(InstanceGuard { path: lock })
}

// ---------------------------------------------------------- language

/// shortcut: ISO dates here (None); use the OS locale's short date format if asked.
pub fn short_date(_year: i32, _month: u32, _day: u32) -> Option<String> {
    None
}

pub fn preferred_ui_languages() -> Vec<String> {
    NSLocale::preferredLanguages()
        .iter()
        .map(|s| s.to_string())
        .collect()
}

// ---------------------------------------------------------- theme

/// `AppleInterfaceStyle` is "Dark" in dark mode and unset in light mode.
pub fn taskbar_is_light() -> bool {
    // Read from the user defaults in memory: the theme is checked every two
    // seconds, and running `defaults` each time costs far more.
    let key = NSString::from_str("AppleInterfaceStyle");
    !NSUserDefaults::standardUserDefaults()
        .stringForKey(&key)
        .is_some_and(|style| style.to_string().contains("Dark"))
}

pub fn apps_use_light_theme() -> bool {
    taskbar_is_light()
}

/// Whether "Reduce motion" is on in System Settings → Accessibility →
/// Display. False when it can't be read.
pub fn system_reduces_motion() -> bool {
    std::process::Command::new("defaults")
        .args(["read", "com.apple.universalaccess", "reduceMotion"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "1")
}

// ---------------------------------------------------------- start at login

pub const AUTOSTART_ARG: &str = "--autostart";
const AGENT_LABEL: &str = "com.breysonlabs.copythat";

pub fn run_command(exe_path: &str) -> String {
    format!("{exe_path} {AUTOSTART_ARG}")
}

fn agent_path() -> std::io::Result<std::path::PathBuf> {
    directories::BaseDirs::new()
        .map(|b| {
            b.home_dir()
                .join("Library/LaunchAgents")
                .join(format!("{AGENT_LABEL}.plist"))
        })
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no home directory"))
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

pub fn start_with_windows_enabled() -> std::io::Result<bool> {
    Ok(start_with_windows_command()?.is_some())
}

/// The command in our LaunchAgent, in `run_command`'s form.
pub fn start_with_windows_command() -> std::io::Result<Option<String>> {
    let plist = match std::fs::read_to_string(agent_path()?) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let Some(args) = plist
        .split("<key>ProgramArguments</key>")
        .nth(1)
        .and_then(|rest| rest.split("</array>").next())
    else {
        return Ok(None);
    };
    let parts: Vec<String> = args
        .split("<string>")
        .skip(1)
        .filter_map(|s| s.split("</string>").next())
        .map(xml_unescape)
        .collect();
    Ok((!parts.is_empty()).then(|| parts.join(" ")))
}

pub fn set_start_with_windows(enable: bool, exe_path: &str) -> std::io::Result<()> {
    let path = agent_path()?;
    if !enable {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{AGENT_LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{}</string>
        <string>{AUTOSTART_ARG}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
</dict>
</plist>
"#,
        xml_escape(exe_path)
    );
    std::fs::write(path, plist)
}
