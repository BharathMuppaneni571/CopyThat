//! Linux platform helpers — the counterpart of `win32.rs`.
//!
//! Provides the same public API surface so the rest of the codebase can use
//! `crate::platform::*` regardless of OS.  Where a Windows concept has no
//! Linux equivalent the function is a harmless no-op or returns a sensible
//! default.

use std::path::Path;
use std::process::Command;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

// ---------------------------------------------------------------- window handle

/// A window handle (X11 window id or Wayland — stored as a plain integer so
/// callers never see platform types).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowHandle(u64);

impl WindowHandle {
    pub fn from_raw(raw: isize) -> Option<Self> {
        (raw > 0).then_some(Self(raw as u64))
    }
}

// ---------------------------------------------------------------- clipboard

/// Clipboard sequence number.  Linux has no global counter, so we always
/// return 0 and the watcher compares contents, after asking
/// [`clipboard_may_have_changed`] whether reading them is worth it.
pub fn clipboard_sequence_number() -> u32 {
    0
}

/// After a new copy, keep reading this long: the app that made it may not
/// answer the first read, and arboard waits 4 s before giving up on one.
const SETTLE: Duration = Duration::from_secs(10);

/// Told by the X server each time an app takes over the clipboard.
struct SelectionWatch {
    conn: RustConnection,
    changed_at: Instant,
}

impl SelectionWatch {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let (conn, screen) = x11rb::connect(None)?;
        conn.xfixes_query_version(5, 0)?.reply()?;
        let clipboard = conn.intern_atom(false, b"CLIPBOARD")?.reply()?.atom;
        let root = conn.setup().roots[screen].root;
        conn.xfixes_select_selection_input(
            root,
            clipboard,
            SelectionEventMask::SET_SELECTION_OWNER,
        )?
        .check()?;
        Ok(Self {
            conn,
            changed_at: Instant::now(),
        })
    }

    fn recently_changed(&mut self) -> Result<bool, Box<dyn std::error::Error>> {
        // A round trip, so every event sent before it has arrived.
        self.conn.get_input_focus()?.reply()?;
        while let Some(event) = self.conn.poll_for_event()? {
            if matches!(event, Event::XfixesSelectionNotify(_)) {
                self.changed_at = Instant::now();
            }
        }
        Ok(self.changed_at.elapsed() < SETTLE)
    }
}

/// Whether the clipboard may hold something new. Reading it on every poll is
/// costly: an image is sent over and decoded each time. Always true when
/// there are no X11 events, and on Wayland, where arboard may read the
/// Wayland clipboard and X11 events could miss a copy.
pub fn clipboard_may_have_changed() -> bool {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return true;
    }
    static WATCH: LazyLock<Mutex<Option<SelectionWatch>>> = LazyLock::new(|| {
        Mutex::new(
            SelectionWatch::new()
                .inspect_err(|e| tracing::warn!("no clipboard change events: {e}"))
                .ok(),
        )
    });
    let Ok(mut watch) = WATCH.lock() else {
        return true;
    };
    match watch.as_mut().map(SelectionWatch::recently_changed) {
        Some(Ok(changed)) => changed,
        Some(Err(e)) => {
            tracing::warn!("clipboard change events stopped: {e}");
            *watch = None;
            true
        }
        None => true,
    }
}

/// Linux has no standard "sensitive" clipboard format.  KDE's
/// `x-kde-passwordManagerHint` is the closest, but reading X selections just
/// to check a custom target is heavyweight.  Return false (never skip).
pub fn clipboard_is_marked_sensitive() -> bool {
    false
}

/// The focused window's app, by its X11 class (for example "firefox" or
/// "KeePassXC"). None on Wayland, where other apps' windows are hidden from
/// us, or when xdotool is missing.
pub fn foreground_app_name() -> Option<String> {
    let run = |cmd: &mut Command| {
        let out = cmd.output().ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
            .filter(|s| !s.is_empty())
    };
    if let Some(class) =
        run(Command::new("xdotool").args(["getactivewindow", "getwindowclassname"]))
    {
        return Some(class);
    }
    // Older xdotool has no getwindowclassname: read WM_CLASS with xprop.
    let window = foreground_window()?;
    let prop = run(Command::new("xprop").args(["-id", &window.0.to_string(), "WM_CLASS"]))?;
    wm_class_name(&prop)
}

/// The class (second string) from xprop's `WM_CLASS(STRING) = "a", "B"`.
fn wm_class_name(prop: &str) -> Option<String> {
    let (_, values) = prop.split_once('=')?;
    let names: Vec<&str> = values
        .split(',')
        .map(|v| v.trim().trim_matches('"'))
        .filter(|v| !v.is_empty())
        .collect();
    names.last().map(|s| s.to_string())
}

// ---------------------------------------------------------------- windows

/// The window that currently has keyboard focus.
pub fn foreground_window() -> Option<WindowHandle> {
    // Asked of the X server directly: a window kept on top checks this
    // once a second, and starting a program each time costs far more.
    if let Some(id) = active_window_x11() {
        return Some(WindowHandle(id));
    }
    // xdotool getactivewindow returns the X11 window id.
    let output = Command::new("xdotool")
        .arg("getactivewindow")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&output.stdout);
    let id: u64 = s.trim().parse().ok()?;
    Some(WindowHandle(id))
}

/// The active window as the window manager reports it
/// (`_NET_ACTIVE_WINDOW`), over one X connection opened on first use.
/// None where there is no X server or the window manager doesn't say.
fn active_window_x11() -> Option<u64> {
    use std::sync::{Mutex, OnceLock};
    use x11rb::protocol::xproto::AtomEnum;
    type Asker = Option<(RustConnection, u32, u32)>;
    static ASKER: OnceLock<Mutex<Asker>> = OnceLock::new();
    let asker = ASKER.get_or_init(|| {
        let opened = (|| {
            let (conn, screen) = x11rb::connect(None).ok()?;
            let root = conn.setup().roots.get(screen)?.root;
            let atom = conn
                .intern_atom(false, b"_NET_ACTIVE_WINDOW")
                .ok()?
                .reply()
                .ok()?
                .atom;
            Some((conn, root, atom))
        })();
        Mutex::new(opened)
    });
    let guard = asker.lock().ok()?;
    let (conn, root, atom) = guard.as_ref()?;
    let reply = conn
        .get_property(false, *root, *atom, AtomEnum::WINDOW, 0, 1)
        .ok()?
        .reply()
        .ok()?;
    let id = reply.value32()?.next()?;
    (id != 0).then_some(u64::from(id))
}

/// Try to bring `window` to the front.
pub fn bring_to_front(window: WindowHandle) -> bool {
    Command::new("xdotool")
        .args(["windowactivate", "--sync", &window.0.to_string()])
        .status()
        .is_ok_and(|s| s.success())
}

pub fn is_window_visible(_window: WindowHandle) -> bool {
    true
}

/// Try to give focus back to `target`.
pub fn restore_foreground(target: WindowHandle) -> bool {
    bring_to_front(target)
}

/// Not done here; the app centers the popup itself when this returns false
/// (the window starts far off-screen).
pub fn center_on_cursor_monitor(_window: WindowHandle) -> bool {
    false
}

/// Open a URL or folder with the desktop's default handler.
pub fn shell_open(target: &str) -> Result<(), String> {
    Command::new("xdg-open")
        .arg(target)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("xdg-open failed: {e}"))
}

/// No-op on Linux: the popup draws its own shape (Windows 11 needs its own
/// corner and border turned off).
pub fn style_popup_window(_window: WindowHandle) {}

/// Never made: winit blurs behind the window where the desktop can (KDE on
/// Wayland, see `app.rs`); elsewhere the glass is just see-through.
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

/// No-op — Linux desktop notifications are handled differently.
pub fn tray_notify(_tray_window: isize, _title: &str, _text: &str) -> bool {
    if let Ok(mut child) = Command::new("notify-send")
        .args(["--app-name=CopyThat", _title, _text])
        .spawn()
    {
        let _ = child.wait();
        true
    } else {
        false
    }
}

/// Ask for text files to import with the desktop's file picker (zenity,
/// else kdialog). Blocks until the picker closes. `Ok(None)` = cancelled.
pub fn pick_text_files(title: &str) -> Result<Option<Vec<std::path::PathBuf>>, String> {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
    let attempts: [(&str, Vec<String>); 2] = [
        (
            "zenity",
            vec![
                "--file-selection".into(),
                "--multiple".into(),
                "--separator=\n".into(),
                format!("--title={title}"),
                "--file-filter=Markdown and text | *.md *.markdown *.txt".into(),
            ],
        ),
        (
            "kdialog",
            vec![
                "--title".into(),
                title.into(),
                "--getopenfilename".into(),
                "--multiple".into(),
                "--separate-output".into(),
                home,
                "*.md *.markdown *.txt|Markdown and text files".into(),
            ],
        ),
    ];
    for (program, args) in attempts {
        let out = match Command::new(program)
            .args(&args)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
        {
            Ok(out) => out,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{program} failed: {e}")),
        };
        // Both exit with 1 when the picker is cancelled.
        if !out.status.success() {
            return Ok(None);
        }
        return Ok(Some(split_paths(&out.stdout)));
    }
    Err("no file picker found (install zenity or kdialog)".into())
}

/// One path per line, as the pickers print them.
fn split_paths(stdout: &[u8]) -> Vec<std::path::PathBuf> {
    String::from_utf8_lossy(stdout)
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.is_empty())
        .map(std::path::PathBuf::from)
        .collect()
}

/// True when the installed `notify-send` takes `--action` (libnotify 0.7.10
/// or newer). Asked once; older versions only show plain notifications.
fn notify_send_has_actions() -> bool {
    static HAS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HAS.get_or_init(|| {
        Command::new("notify-send")
            .arg("--help")
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("--action"))
    })
}

/// A reminder notification with one button per `(minutes, label)` in
/// `snooze`. `notify-send` waits on its own thread until the notification is
/// answered or dismissed, and prints the key of the clicked button;
/// `on_snooze` then runs on that thread. Err when `notify-send` has no
/// buttons (use `tray_notify` then).
pub fn reminder_toast(
    title: &str,
    text: &str,
    snooze: &[(u32, String)],
    on_snooze: impl Fn(u32) + Send + 'static,
) -> Result<(), String> {
    if !notify_send_has_actions() {
        return Err("notify-send without --action".into());
    }
    let mut cmd = Command::new("notify-send");
    cmd.args(["--app-name=CopyThat", "--urgency=normal", "--wait"]);
    for (minutes, label) in snooze {
        cmd.arg(format!("--action={minutes}={label}"));
    }
    // "--" so a note title that starts with "-" is not read as an option.
    cmd.args(["--", title, text])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    std::thread::Builder::new()
        .name("reminder-notification".into())
        .spawn(move || match cmd.output() {
            Ok(out) => {
                if let Ok(minutes) = String::from_utf8_lossy(&out.stdout).trim().parse() {
                    on_snooze(minutes);
                }
            }
            Err(e) => tracing::warn!("notify-send failed: {e}"),
        })
        .map(|_| ())
        .map_err(|e| format!("could not start the notification thread: {e}"))
}

/// Show an error dialog.  Falls back to stderr if no display is available.
pub fn error_box(title: &str, text: &str) {
    let msg = format!("{title}: {text}");
    // Try zenity first (GNOME), then kdialog (KDE), then stderr.
    if Command::new("zenity")
        .args(["--error", "--title", title, "--text", text])
        .status()
        .is_ok()
    {
        return;
    }
    if Command::new("kdialog")
        .args(["--error", &msg])
        .status()
        .is_ok()
    {
        return;
    }
    eprintln!("{msg}");
}

/// Yes/No confirmation dialog.
pub fn confirm(title: &str, text: &str) -> bool {
    Command::new("zenity")
        .args(["--question", "--title", title, "--text", text])
        .status()
        .is_ok_and(|s| s.success())
}

// --------------------------------------------------------- single instance

/// Holds a lockfile for the lifetime of the process.
pub struct InstanceGuard {
    _path: std::path::PathBuf,
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self._path);
    }
}

/// Acquire a file-based single instance lock. It lives in the per-user
/// runtime dir so other users on the machine can run their own copy.
pub fn acquire_single_instance() -> Option<InstanceGuard> {
    let lock = match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) => std::path::PathBuf::from(dir).join("copythat.lock"),
        None => {
            let user = std::env::var("USER").unwrap_or_default();
            std::env::temp_dir().join(format!("copythat-{user}.lock"))
        }
    };
    // Try to create exclusively.
    use std::io::Write;
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&lock)
    {
        Ok(mut f) => {
            let _ = write!(f, "{}", std::process::id());
            Some(InstanceGuard { _path: lock })
        }
        Err(_) => {
            // Check if the PID in the lock file is still alive.
            if let Ok(contents) = std::fs::read_to_string(&lock) {
                if let Ok(pid) = contents.trim().parse::<u32>() {
                    let proc = Path::new("/proc").join(pid.to_string());
                    if !proc.exists() {
                        // Stale lock — remove and retry.
                        let _ = std::fs::remove_file(&lock);
                        if let Ok(mut f) = std::fs::OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .open(&lock)
                        {
                            let _ = write!(f, "{}", std::process::id());
                            return Some(InstanceGuard { _path: lock });
                        }
                    }
                }
            }
            None
        }
    }
}

// ---------------------------------------------------------- language

/// shortcut: ISO dates here (None); use the OS locale's short date format if asked.
pub fn short_date(_year: i32, _month: u32, _day: u32) -> Option<String> {
    None
}

/// The user's preferred UI languages from the LANGUAGE / LANG environment
/// variables, as BCP-47-ish tags.
pub fn preferred_ui_languages() -> Vec<String> {
    // LANGUAGE is a colon-separated list (most preferred first).
    if let Ok(langs) = std::env::var("LANGUAGE") {
        let list: Vec<String> = langs
            .split(':')
            .filter(|s| !s.is_empty())
            .map(|s| s.replace('_', "-"))
            .collect();
        if !list.is_empty() {
            return list;
        }
    }
    // Fall back to LANG.
    if let Ok(lang) = std::env::var("LANG") {
        let code = lang.split('.').next().unwrap_or(&lang);
        if !code.is_empty() && code != "C" && code != "POSIX" {
            return vec![code.replace('_', "-")];
        }
    }
    Vec::new()
}

// ---------------------------------------------------------- theme

/// Linux: check for dark theme via the freedesktop portal or GTK settings.
/// Falls back to dark (the safer default for a tray app).
pub fn taskbar_is_light() -> bool {
    // Try the freedesktop color-scheme setting.
    if let Ok(output) = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output()
    {
        let val = String::from_utf8_lossy(&output.stdout);
        if val.contains("prefer-light") {
            return true;
        }
        if val.contains("prefer-dark") {
            return false;
        }
    }
    // Try the GTK theme name as a heuristic.
    if let Ok(output) = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "gtk-theme"])
        .output()
    {
        let val = String::from_utf8_lossy(&output.stdout).to_lowercase();
        if val.contains("dark") {
            return false;
        }
    }
    false // default to dark
}

/// App light/dark theme on Linux.
pub fn apps_use_light_theme() -> bool {
    taskbar_is_light()
}

/// Whether the desktop asks apps for fewer animations: GNOME's (and most
/// GTK desktops') "enable-animations" switched off. False when it can't be
/// read.
pub fn system_reduces_motion() -> bool {
    std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "enable-animations"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "false")
}

// ---------------------------------------------------------- start with login

/// Autostart flag for Linux.
pub const AUTOSTART_ARG: &str = "--autostart";

/// The autostart file's `Exec=` value. When running from an AppImage the
/// exe lives in a temporary mount, so the AppImage file itself is used.
pub fn run_command(exe_path: &str) -> String {
    let exe = std::env::var("APPIMAGE").unwrap_or_else(|_| exe_path.to_string());
    format!("{} {AUTOSTART_ARG}", desktop_exec_quote(&exe))
}

/// Quote one `Exec=` argument per the Desktop Entry spec: inside double
/// quotes `"` `` ` `` `$` `\` take a backslash, and the string-level escape
/// doubles every backslash again; `%` is written `%%`.
fn desktop_exec_quote(arg: &str) -> String {
    let mut out = String::from("\"");
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' => {
                out.push_str("\\\\");
                out.push(c);
            }
            '\\' => out.push_str("\\\\\\\\"),
            '%' => out.push_str("%%"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn autostart_dir() -> Option<std::path::PathBuf> {
    directories::BaseDirs::new().map(|b| b.config_dir().join("autostart"))
}

fn autostart_path() -> Option<std::path::PathBuf> {
    autostart_dir().map(|d| d.join("copythat.desktop"))
}

/// Is CopyThat set to start at login?
pub fn start_with_windows_enabled() -> std::io::Result<bool> {
    Ok(start_with_windows_command()?.is_some())
}

/// The current autostart command, if set.
pub fn start_with_windows_command() -> std::io::Result<Option<String>> {
    let path = autostart_path()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no config dir"))?;
    match std::fs::read_to_string(&path) {
        Ok(contents) => {
            for line in contents.lines() {
                if let Some(exec) = line.strip_prefix("Exec=") {
                    return Ok(Some(exec.to_string()));
                }
            }
            Ok(None)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Add or remove the autostart .desktop file.
pub fn set_start_with_windows(enable: bool, exe_path: &str) -> std::io::Result<()> {
    let path = autostart_path()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no config dir"))?;
    if enable {
        if let Some(dir) = autostart_dir() {
            std::fs::create_dir_all(dir)?;
        }
        let desktop = format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=CopyThat\n\
             Comment=Clipboard history manager\n\
             Exec={}\n\
             Terminal=false\n\
             StartupNotify=false\n\
             X-GNOME-Autostart-enabled=true\n",
            run_command(exe_path)
        );
        std::fs::write(&path, desktop)
    } else {
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_wm_class() {
        assert_eq!(
            wm_class_name(r#"WM_CLASS(STRING) = "keepassxc", "KeePassXC""#).as_deref(),
            Some("KeePassXC")
        );
        assert_eq!(
            wm_class_name(r#"WM_CLASS(STRING) = "xterm""#).as_deref(),
            Some("xterm")
        );
        assert_eq!(wm_class_name("WM_CLASS:  not found."), None);
    }
}
