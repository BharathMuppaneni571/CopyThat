//! All direct Win32 calls live here, so `unsafe` stays in one file.
//!
//! Every function here works for a normal user. Nothing touches HKLM,
//! services or system folders. The only registry access is the per-user
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` key and the toast
//! app id under `HKCU\Software\Classes\AppUserModelId`.

#![allow(unsafe_code)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, GetLastError, HANDLE, HWND, LPARAM,
    LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_FLAG, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_RESOURCE_MISC_GENERATE_MIPS, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext,
    ID3D11ShaderResourceView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dwm::{
    DWMNCRP_DISABLED, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_NCRENDERING_POLICY,
    DWMWA_TEXT_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmFlush,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION, DXGI_MODE_ROTATION_ROTATE90,
    DXGI_MODE_ROTATION_ROTATE180, DXGI_MODE_ROTATION_ROTATE270, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, IDXGIFactory1,
    IDXGIOutput1, IDXGIOutputDuplication,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, ClientToScreen, CreateCompatibleBitmap,
    CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, GetMonitorInfoW,
    HALFTONE, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MonitorFromWindow,
    ReleaseDC, SRCCOPY, SelectObject, SetStretchBltMode, StretchBlt,
};
use windows::Win32::System::DataExchange::{
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, RegisterClipboardFormatW,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
    RegSetKeyValueW,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::{
    DefSubclassProc, NIF_INFO, NIIF_NONE, NIIF_RESPECT_QUIET_TIME, NIM_MODIFY, NOTIFYICONDATAW,
    SetWindowSubclass, Shell_NotifyIconW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GA_ROOT, GWL_STYLE, GetAncestor, GetClassNameW, GetClientRect, GetCursorPos,
    GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IDYES, IsIconic,
    IsWindow, IsWindowVisible, MB_ICONERROR, MB_ICONQUESTION, MB_OK, MB_SETFOREGROUND, MB_TOPMOST,
    MB_YESNO, MINMAXINFO, MessageBoxW, SW_RESTORE, SW_SHOWNORMAL, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowPos, ShowWindow,
    WM_GETMINMAXINFO, WM_NCCALCSIZE, WS_CAPTION, WindowFromPoint,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetWindowDisplayAffinity,
    SystemParametersInfoW, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
};
use windows::core::{Interface, PCWSTR, w};

/// A window handle that can be sent between threads. Stored as an integer
/// so callers outside this module never see raw Win32 types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowHandle(isize);

impl WindowHandle {
    pub fn from_raw(raw: isize) -> Option<Self> {
        (raw != 0).then_some(Self(raw))
    }

    fn hwnd(self) -> HWND {
        HWND(self.0 as *mut c_void)
    }
}

// ---------------------------------------------------------------- clipboard

/// Clipboard sequence number; changes every time the clipboard changes.
/// Returns 0 if the process has no access to the window station.
pub fn clipboard_sequence_number() -> u32 {
    // SAFETY: no arguments, no pointers; just reads a counter.
    unsafe { GetClipboardSequenceNumber() }
}

/// Only asked when there is no sequence number (see `linux.rs`).
pub fn clipboard_may_have_changed() -> bool {
    true
}

/// True if the current clipboard content carries the
/// "ExcludeClipboardContentFromMonitorProcessing" format, which password
/// managers and other apps set to ask monitors not to record it.
pub fn clipboard_is_marked_sensitive() -> bool {
    // SAFETY: w! yields a valid, NUL-terminated, 'static UTF-16 string.
    // Registering an existing name just returns its id (0 on failure).
    let format =
        unsafe { RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")) };
    if format == 0 {
        return false;
    }
    // SAFETY: plain integer argument; does not require opening the clipboard.
    unsafe { IsClipboardFormatAvailable(format) }.is_ok()
}

/// The app that owns the foreground window, named by its program file
/// without ".exe" (for example "chrome" or "1Password"). None for our own
/// windows or when Windows will not say.
pub fn foreground_app_name() -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    use windows::core::PWSTR;

    // SAFETY: no arguments; returns a handle value or null.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return None;
    }
    let mut pid = 0u32;
    // SAFETY: `hwnd` came from the system and `pid` outlives the call.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 || pid == std::process::id() {
        return None;
    }
    // SAFETY: plain arguments; the handle is closed below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` holds `len` u16s and both outlive the call.
    let named = unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    };
    // SAFETY: `process` is an open handle we own.
    let _ = unsafe { CloseHandle(process) };
    named.ok()?;
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    std::path::Path::new(&path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
}

// ------------------------------------------------------------------ windows

/// The window that currently has keyboard focus (the user's app before the
/// popup opens).
pub fn foreground_window() -> Option<WindowHandle> {
    // SAFETY: no arguments; returns a handle value or null.
    let hwnd = unsafe { GetForegroundWindow() };
    WindowHandle::from_raw(hwnd.0 as isize)
}

/// Ask Windows to make `window` the foreground window. Allowed right after
/// our hotkey fired or our tray icon was clicked (we received the last input).
pub fn bring_to_front(window: WindowHandle) -> bool {
    // SAFETY: SetForegroundWindow accepts any handle value; failure is benign.
    unsafe { SetForegroundWindow(window.hwnd()) }.as_bool()
}

/// Take `window` off always-on-top and tuck it under the foreground window
/// (the note editor that just opened). Leaving always-on-top alone puts a
/// window above every normal one, which would cover the editor.
pub fn drop_topmost(window: WindowHandle) {
    use windows::Win32::UI::WindowsAndMessaging::HWND_NOTOPMOST;
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
    let own = window.hwnd();
    // SAFETY: z-order only; no move, size or activation. Failure is benign.
    unsafe {
        let _ = SetWindowPos(own, Some(HWND_NOTOPMOST), 0, 0, 0, 0, flags);
        let fg = GetForegroundWindow();
        if !fg.is_invalid() && fg != own {
            let _ = SetWindowPos(own, Some(fg), 0, 0, 0, 0, flags);
        }
    }
}

/// Let another process (the note editor) take the foreground from us.
pub fn allow_foreground() {
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    // SAFETY: no pointers; failure only leaves the other window behind.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

/// Is the window currently shown (WS_VISIBLE)?
pub fn is_window_visible(window: WindowHandle) -> bool {
    // SAFETY: IsWindowVisible accepts any handle value and only reads state.
    unsafe { IsWindowVisible(window.hwnd()) }.as_bool()
}

/// Try to give focus back to `target`. Returns true only if `target` is the
/// foreground window afterwards.
pub fn restore_foreground(target: WindowHandle) -> bool {
    let hwnd = target.hwnd();
    // SAFETY: IsWindow accepts any value and just validates it.
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return false;
    }
    // SAFETY: hwnd was just validated; IsIconic/ShowWindow only read/alter
    // window state and accept stale handles safely.
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
    }
    // SAFETY: hwnd validated above. Windows may refuse (foreground lock);
    // we check the outcome below instead of trusting the return value.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    // SAFETY: no arguments.
    let now = unsafe { GetForegroundWindow() };
    now == hwnd
}

/// A monitor without its taskbar, in physical pixels.
fn monitor_work_area(monitor: HMONITOR) -> Option<RECT> {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is writable and cbSize is set as the API requires.
    unsafe { GetMonitorInfoW(monitor, &mut info) }
        .as_bool()
        .then_some(info.rcWork)
}

/// The work area of the monitor at or nearest to a point: left, top, right,
/// bottom in physical pixels.
pub fn work_area_at([x, y]: [i32; 2]) -> Option<[i32; 4]> {
    // SAFETY: by-value POINT; always gives a monitor.
    let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
    monitor_work_area(monitor).map(|r| [r.left, r.top, r.right, r.bottom])
}

/// Is another app full screen on the monitor at this point: the app in
/// front, or whatever is in the middle of that monitor?
pub fn fullscreen_at([x, y]: [i32; 2]) -> bool {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: by-value POINTs; `info` is writable with cbSize set; null
    // window handles are allowed.
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return false;
        }
        let m = info.rcMonitor;
        let middle = POINT {
            x: (m.left + m.right) / 2,
            y: (m.top + m.bottom) / 2,
        };
        fills(GetForegroundWindow(), m) || fills(GetAncestor(WindowFromPoint(middle), GA_ROOT), m)
    }
}

/// Does another app's window without a title bar fill `monitor`? A maximized
/// window keeps its title bar style, so it does not count.
fn fills(hwnd: HWND, monitor: RECT) -> bool {
    /// The desktop, Start, Alt+Tab and Task View fill the screen too.
    const SHELL: [&str; 6] = [
        "Progman",
        "WorkerW",
        "Windows.UI.Core.CoreWindow",
        "XamlExplorerHostIslandWindow",
        "MultitaskingViewFrame",
        "ForegroundStaging",
    ];
    let mut r = RECT::default();
    let mut owner = 0;
    let mut class = [0u16; 64];
    // SAFETY: all out-pointers are locals; a stale or null handle only makes
    // the calls fail.
    unsafe {
        if hwnd.is_invalid()
            || !IsWindowVisible(hwnd).as_bool()
            || GetWindowRect(hwnd, &mut r).is_err()
        {
            return false;
        }
        GetWindowThreadProcessId(hwnd, Some(&mut owner));
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let n = GetClassNameW(hwnd, &mut class).max(0) as usize;
        owner != std::process::id()
            && style & WS_CAPTION.0 != WS_CAPTION.0
            && r.left <= monitor.left
            && r.top <= monitor.top
            && r.right >= monitor.right
            && r.bottom >= monitor.bottom
            && !SHELL.contains(&String::from_utf16_lossy(&class[..n]).as_str())
    }
}

/// The middle of a window, in physical pixels.
pub fn window_middle(window: WindowHandle) -> Option<[i32; 2]> {
    let mut r = RECT::default();
    // SAFETY: `r` is writable; hwnd is our own window.
    unsafe { GetWindowRect(window.hwnd(), &mut r) }.ok()?;
    Some([(r.left + r.right) / 2, (r.top + r.bottom) / 2])
}

/// Show our window in front of every other one, or hide it, without giving it
/// focus, which winit would.
pub fn show_quietly(window: WindowHandle, shown: bool) {
    use windows::Win32::UI::WindowsAndMessaging::{HWND_TOPMOST, SWP_HIDEWINDOW, SWP_SHOWWINDOW};
    let change = if shown {
        SWP_SHOWWINDOW
    } else {
        SWP_HIDEWINDOW
    };
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | change;
    // SAFETY: our own window, no pointers. Failure is benign.
    let _ = unsafe { SetWindowPos(window.hwnd(), Some(HWND_TOPMOST), 0, 0, 0, 0, flags) };
}

/// Move our window (no size, z-order or activation change), in pixels.
pub fn move_window(window: WindowHandle, [x, y]: [i32; 2]) -> bool {
    let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
    // SAFETY: our own window, no pointers.
    unsafe { SetWindowPos(window.hwnd(), None, x, y, 0, 0, flags) }.is_ok()
}

/// Center `window` on the work area of the monitor under the mouse cursor.
/// Works in physical pixels, so mixed-DPI setups are handled by Windows.
pub fn center_on_cursor_monitor(window: WindowHandle) -> bool {
    let hwnd = window.hwnd();
    let mut cursor = POINT::default();
    // SAFETY: `cursor` is a valid, writable POINT.
    if unsafe { GetCursorPos(&mut cursor) }.is_err() {
        return false;
    }
    // SAFETY: by-value POINT; with DEFAULTTONEAREST it always returns a monitor.
    let monitor = unsafe { MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST) };
    let Some(work) = monitor_work_area(monitor) else {
        return false;
    };
    let mut rect = RECT::default();
    // SAFETY: `rect` is writable; hwnd is our own window.
    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
        return false;
    }
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    let x = work.left + ((work.right - work.left) - w).max(0) / 2;
    let y = work.top + ((work.bottom - work.top) - h).max(0) / 2;
    move_window(window, [x, y])
}

/// Open a URL in the default browser, or a folder in Explorer, via the
/// shell's "open" verb (F9.2, F13.2). Returns an error text on failure.
pub fn shell_open(target: &str) -> Result<(), String> {
    let wide: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `wide` is NUL-terminated and outlives the call; the verb is a
    // static string; no parent window, parameters or directory are passed.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW returns a value > 32 on success.
    let code = result.0 as isize;
    if code > 32 {
        Ok(())
    } else {
        Err(format!("ShellExecuteW failed with code {code}"))
    }
}

/// Ask for text files to import with the standard Open dialog, shown by
/// PowerShell (Windows Forms) so no extra crate is needed. Blocks until the
/// dialog closes. `Ok(None)` = cancelled. The title goes in through an
/// environment variable, never into the script text.
pub fn pick_text_files(title: &str) -> Result<Option<Vec<std::path::PathBuf>>, String> {
    use std::os::windows::process::CommandExt;
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const SCRIPT: &str = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
        Add-Type -AssemblyName System.Windows.Forms; \
        $owner = New-Object System.Windows.Forms.Form -Property @{TopMost = $true}; \
        $d = New-Object System.Windows.Forms.OpenFileDialog; \
        $d.Title = $env:COPYTHAT_PICK_TITLE; \
        $d.Filter = 'Markdown and text (*.md;*.markdown;*.txt)|*.md;*.markdown;*.txt'; \
        $d.Multiselect = $true; \
        if ($d.ShowDialog($owner) -eq 'OK') { $d.FileNames -join \"`n\" }";
    // Let the dialog come to the front: the user just clicked our button.
    // SAFETY: no pointers; failure only leaves the dialog behind.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let out = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", SCRIPT])
        .env("COPYTHAT_PICK_TITLE", title)
        .stdin(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("could not start PowerShell: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let paths: Vec<std::path::PathBuf> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(std::path::PathBuf::from)
        .collect();
    Ok((!paths.is_empty()).then_some(paths))
}

/// The popup is transparent and draws its own rounded shape and border (the
/// corner style is a setting, and Windows 11 can only round by 8 or 4 px).
/// So turn off Windows 11's own corner clipping, border and drop shadow:
/// all three follow the square window rectangle, not the drawn shape, and
/// would show as a square outline around the transparent corners. On older
/// Windows the calls fail harmlessly.
pub fn style_popup_window(window: WindowHandle) {
    let hwnd = window.hwnd();
    let corner = DWMWCP_DONOTROUND;
    // DWMWA_COLOR_NONE: no border at all.
    let color: u32 = 0xFFFF_FFFE;
    // No non-client rendering: removes the square drop shadow.
    let policy = DWMNCRP_DISABLED;
    // SAFETY: our own window; each pointer refers to a local value of exactly
    // the size passed, which outlives the call.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            &policy as *const _ as *const c_void,
            std::mem::size_of_val(&policy) as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const c_void,
            std::mem::size_of_val(&corner) as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &color as *const u32 as *const c_void,
            4,
        );
        // Let the client area fill the whole window (see the subclass proc),
        // then make Windows recompute the frame now.
        let _ = SetWindowSubclass(hwnd, Some(popup_subclass_proc), POPUP_SUBCLASS_ID, 0);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// How much smaller than the screen [`behind_window`]'s picture is.
const BEHIND_SCALE: i32 = 8;

/// The live view behind our window, for the glass style. While it runs,
/// Windows leaves our window out of every picture of the screen (else the
/// glass would show itself), so screenshots miss it too. Dropping it stops it.
pub struct BehindFeed {
    window: WindowHandle,
    shared: Arc<FeedState>,
    send: Arc<SendPicture>,
}

/// Where a feed's pictures go.
type SendPicture = Mutex<Box<dyn Fn(image::RgbImage) + Send>>;

/// What the app and the feed's thread share.
struct FeedState {
    stop: AtomicBool,
    /// The app's window has focus: pictures come at the full pace.
    active: AtomicBool,
    /// Paused (the window is hidden); the thread sleeps until resumed.
    paused: Mutex<bool>,
    wake: Condvar,
}

/// Pictures while the window has focus: at most 30 a second, which is as
/// smooth as frosted glass needs to look.
const FRAME_ACTIVE: Duration = Duration::from_millis(33);
/// While another app has focus (a window kept on top, a note behind the
/// app it was opened from): 4 a second, enough to keep up, little work.
const FRAME_IDLE: Duration = Duration::from_millis(250);
/// Between pictures where the screen can't be followed (remote desktop).
const SLOW_FRAME: Duration = Duration::from_millis(100);
/// A paused feed keeps its hold on the screen this long, so opening the
/// window again soon is quick; then it lets go.
const PAUSED_KEEP: Duration = Duration::from_secs(30);

impl BehindFeed {
    /// Full pace while our window has focus, a slow one otherwise.
    pub fn set_active(&self, active: bool) {
        self.shared.active.store(active, Ordering::Relaxed);
    }

    /// Stop taking pictures for now (the window is hidden) without letting
    /// go of the screen at once.
    pub fn pause(&self) {
        *self.shared.paused.lock().unwrap_or_else(|e| e.into_inner()) = true;
    }

    /// Before the hidden window is shown again: one new picture of what is
    /// behind it now, then follow again.
    pub fn resume(&self) {
        if let Some(img) = behind_window(self.window) {
            (self.send.lock().unwrap_or_else(|e| e.into_inner()))(img);
        }
        *self.shared.paused.lock().unwrap_or_else(|e| e.into_inner()) = false;
        self.shared.wake.notify_all();
    }
}

impl Drop for BehindFeed {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.wake.notify_all();
        // SAFETY: our own window; failure leaves it out of screenshots.
        let _ = unsafe { SetWindowDisplayAffinity(self.window.hwnd(), WDA_NONE) };
    }
}

/// Give `send` a small picture of what is behind our window: one before
/// this returns, then a new one from another thread whenever it changes.
/// Pictures are only ever held in memory. None if it can't be followed
/// (Windows before 10 2004).
///
/// Windows' own blur is not used: it can't follow our corners, and it turns
/// opaque when transparency effects are off.
pub fn watch_behind(
    window: WindowHandle,
    send: impl Fn(image::RgbImage) + Send + 'static,
) -> Option<BehindFeed> {
    let shown = is_window_visible(window);
    // SAFETY: our own window, no pointers.
    let left_out =
        unsafe { SetWindowDisplayAffinity(window.hwnd(), WDA_EXCLUDEFROMCAPTURE) }.is_ok();
    if shown {
        if !left_out {
            return None;
        }
        // It is gone from the next frame the screen draws.
        // SAFETY: only waits.
        unsafe {
            let _ = DwmFlush();
            let _ = DwmFlush();
        }
    }
    let first = behind_window(window);
    if let Some(img) = &first {
        send(img.clone());
    }
    if !left_out {
        return None;
    }
    let send: Arc<SendPicture> = Arc::new(Mutex::new(Box::new(send)));
    let feed = BehindFeed {
        window,
        shared: Arc::new(FeedState {
            stop: AtomicBool::new(false),
            active: AtomicBool::new(true),
            paused: Mutex::new(false),
            wake: Condvar::new(),
        }),
        send: send.clone(),
    };
    let shared = feed.shared.clone();
    std::thread::Builder::new()
        .name("behind-glass".into())
        .spawn(move || follow_behind(window, &shared, first, &send))
        .ok()?;
    Some(feed)
}

/// Two small pictures that differ by less than the eye would see once
/// they are frosted (the average channel moves less than one step).
fn nearly_same(a: &image::RgbImage, b: &image::RgbImage) -> bool {
    if a.dimensions() != b.dimensions() {
        return false;
    }
    let diff: u64 = a
        .as_raw()
        .iter()
        .zip(b.as_raw())
        .map(|(x, y)| u64::from(x.abs_diff(*y)))
        .sum();
    diff < a.as_raw().len() as u64
}

fn follow_behind(
    window: WindowHandle,
    shared: &FeedState,
    mut last: Option<image::RgbImage>,
    send: &SendPicture,
) {
    let mut screen: Option<ScreenFeed> = None;
    let mut retry_in = SLOW_FRAME;
    let mut retry_at = Instant::now();
    while !shared.stop.load(Ordering::Relaxed) {
        // Paused: sleep with no work at all, letting go of the screen if
        // the pause lasts.
        {
            let mut paused = shared.paused.lock().unwrap_or_else(|e| e.into_inner());
            let mut since = None::<Instant>;
            while *paused && !shared.stop.load(Ordering::Relaxed) {
                let at = *since.get_or_insert_with(Instant::now);
                let wait = if screen.is_some() {
                    PAUSED_KEEP.saturating_sub(at.elapsed())
                } else {
                    Duration::from_secs(3600)
                };
                if screen.is_some() && wait.is_zero() {
                    screen = None;
                    continue;
                }
                paused = shared
                    .wake
                    .wait_timeout(paused, wait)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
            if since.is_some() {
                // The window may be somewhere else now; start fresh.
                last = None;
                retry_at = Instant::now();
            }
        }
        if shared.stop.load(Ordering::Relaxed) {
            break;
        }
        let started = Instant::now();
        let frame = if shared.active.load(Ordering::Relaxed) {
            FRAME_ACTIVE
        } else {
            FRAME_IDLE
        };
        // SAFETY: no pointers; always gives a monitor.
        let monitor = unsafe { MonitorFromWindow(window.hwnd(), MONITOR_DEFAULTTONEAREST) };
        if screen.as_ref().is_some_and(|s| s.monitor != monitor) {
            screen = None;
            retry_at = started;
        }
        if screen.is_none() && started >= retry_at {
            match ScreenFeed::new(monitor) {
                Ok(s) => {
                    screen = Some(s);
                    retry_in = SLOW_FRAME;
                }
                Err(e) => {
                    tracing::debug!("can't follow the screen yet: {e}");
                    retry_at = started + retry_in;
                    retry_in = (retry_in * 2).min(Duration::from_secs(5));
                }
            }
        }
        let (picture, pace) = match &mut screen {
            Some(s) => match s.wait() {
                Ok(()) => (s.behind(window), frame),
                Err(e) => {
                    // Normal after a resolution change or the lock screen.
                    tracing::debug!("screen feed ended: {e}");
                    screen = None;
                    retry_at = started + retry_in;
                    (None, frame)
                }
            },
            None => (behind_window(window), SLOW_FRAME.max(frame)),
        };
        let new = match (&picture, &last) {
            (Some(p), Some(l)) => !nearly_same(p, l),
            (Some(_), None) => true,
            _ => false,
        };
        if new
            && !shared.stop.load(Ordering::Relaxed)
            && !*shared.paused.lock().unwrap_or_else(|e| e.into_inner())
        {
            last = picture;
            if let Some(img) = &last {
                (send.lock().unwrap_or_else(|e| e.into_inner()))(img.clone());
            }
        }
        std::thread::sleep(pace.saturating_sub(started.elapsed()));
    }
}

/// Every new frame of one monitor, shrunk by the graphics card.
struct ScreenFeed {
    monitor: HMONITOR,
    area: RECT,
    rotation: DXGI_MODE_ROTATION,
    context: ID3D11DeviceContext,
    frames: IDXGIOutputDuplication,
    /// The frame and its halved copies; [`BEHIND_LEVEL`] is the one read.
    halved: ID3D11Texture2D,
    halved_view: ID3D11ShaderResourceView,
    readable: ID3D11Texture2D,
    /// The latest shrunk frame as BGRX, `size` pixels; empty before it.
    small: Vec<[u8; 4]>,
    size: (usize, usize),
}

/// Halvings that make [`BEHIND_SCALE`].
const BEHIND_LEVEL: u32 = BEHIND_SCALE.ilog2();

impl ScreenFeed {
    fn new(monitor: HMONITOR) -> windows::core::Result<Self> {
        // SAFETY: COM calls on objects made here; every out-pointer is a
        // local that outlives its call.
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            let (adapter, output, area) = (0..)
                .map_while(|i| factory.EnumAdapters1(i).ok())
                .flat_map(|a| {
                    (0..)
                        .map_while(|i| a.EnumOutputs(i).ok())
                        .map(|o| (a.clone(), o))
                        .collect::<Vec<_>>()
                })
                .find_map(|(a, o)| {
                    let desc = o.GetDesc().ok()?;
                    (desc.Monitor == monitor).then_some((a, o, desc.DesktopCoordinates))
                })
                .ok_or_else(|| windows::core::Error::from(ERROR_FILE_NOT_FOUND))?;
            let (mut device, mut context) = (None::<ID3D11Device>, None);
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                Default::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let missing = || windows::core::Error::from(ERROR_FILE_NOT_FOUND);
            let (device, context) = (device.ok_or_else(missing)?, context.ok_or_else(missing)?);
            let frames = output.cast::<IDXGIOutput1>()?.DuplicateOutput(&device)?;
            let desc = frames.GetDesc();
            let (w, h) = (desc.ModeDesc.Width, desc.ModeDesc.Height);
            let halved_desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: BEHIND_LEVEL + 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
                ..Default::default()
            };
            let (sw, sh) = ((w >> BEHIND_LEVEL).max(1), (h >> BEHIND_LEVEL).max(1));
            let readable_desc = D3D11_TEXTURE2D_DESC {
                Width: sw,
                Height: sh,
                MipLevels: 1,
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
                ..halved_desc
            };
            let (mut halved, mut readable, mut view) = (None, None, None);
            device.CreateTexture2D(&halved_desc, None, Some(&mut halved))?;
            device.CreateTexture2D(&readable_desc, None, Some(&mut readable))?;
            let halved = halved.ok_or_else(missing)?;
            device.CreateShaderResourceView(&halved, None, Some(&mut view))?;
            Ok(Self {
                monitor,
                area,
                rotation: desc.Rotation,
                context,
                frames,
                halved,
                halved_view: view.ok_or_else(missing)?,
                readable: readable.ok_or_else(missing)?,
                small: Vec::new(),
                size: (sw as usize, sh as usize),
            })
        }
    }

    /// Wait a moment for the screen to change, and keep the new frame.
    fn wait(&mut self) -> windows::core::Result<()> {
        const WAIT_MS: u32 = 100;
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut frame = None;
        // SAFETY: out-pointers are locals; a frame that was taken is always
        // given back.
        unsafe {
            match self.frames.AcquireNextFrame(WAIT_MS, &mut info, &mut frame) {
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(()),
                other => other?,
            }
            // Zero: only the mouse pointer moved.
            let read = match frame {
                Some(f) if info.LastPresentTime != 0 => {
                    f.cast::<ID3D11Texture2D>().and_then(|f| self.read(&f))
                }
                _ => Ok(()),
            };
            self.frames.ReleaseFrame()?;
            read
        }
    }

    fn read(&mut self, frame: &ID3D11Texture2D) -> windows::core::Result<()> {
        let (w, h) = self.size;
        // SAFETY: all textures belong to this device; rows are read inside
        // the mapped memory, which stays mapped until Unmap.
        unsafe {
            let ctx = &self.context;
            ctx.CopySubresourceRegion(&self.halved, 0, 0, 0, 0, frame, 0, None);
            ctx.GenerateMips(&self.halved_view);
            ctx.CopySubresourceRegion(&self.readable, 0, 0, 0, 0, &self.halved, BEHIND_LEVEL, None);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&self.readable, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            self.small.clear();
            for y in 0..h {
                let row = map.pData.cast::<u8>().add(y * map.RowPitch as usize);
                self.small
                    .extend_from_slice(std::slice::from_raw_parts(row.cast::<[u8; 4]>(), w));
            }
            ctx.Unmap(&self.readable, 0);
        }
        Ok(())
    }

    /// The part of the latest frame behind the window. Where the window
    /// hangs over the monitor's edge, the edge is repeated.
    fn behind(&self, window: WindowHandle) -> Option<image::RgbImage> {
        let r = client_area(window)?;
        let (w, h) = (
            (r.right - r.left) / BEHIND_SCALE,
            (r.bottom - r.top) / BEHIND_SCALE,
        );
        if w <= 0 || h <= 0 || self.small.is_empty() {
            return None;
        }
        let area = &self.area;
        let monitor = (area.right - area.left, area.bottom - area.top);
        let (sw, sh) = self.size;
        Some(image::RgbImage::from_fn(w as u32, h as u32, |x, y| {
            let middle = |n: u32| n as i32 * BEHIND_SCALE + BEHIND_SCALE / 2;
            let at = (
                (r.left - area.left + middle(x)).clamp(0, monitor.0 - 1),
                (r.top - area.top + middle(y)).clamp(0, monitor.1 - 1),
            );
            let (x, y) = unrotated(self.rotation, at, monitor);
            let x = ((x / BEHIND_SCALE) as usize).min(sw - 1);
            let y = ((y / BEHIND_SCALE) as usize).min(sh - 1);
            let [b, g, r, _] = self.small[y * sw + x];
            image::Rgb([r, g, b])
        }))
    }
}

/// Where the inside of our window (without a title bar) is on the screen.
fn client_area(window: WindowHandle) -> Option<RECT> {
    let mut r = RECT::default();
    let mut origin = POINT::default();
    // SAFETY: both are writable locals; hwnd is our own window.
    unsafe {
        GetClientRect(window.hwnd(), &mut r).ok()?;
        ClientToScreen(window.hwnd(), &mut origin).ok().ok()?;
    }
    Some(RECT {
        left: origin.x,
        top: origin.y,
        right: origin.x + r.right,
        bottom: origin.y + r.bottom,
    })
}

/// This program's own window with this title, if it is open.
pub fn own_window_titled(title: &str) -> Option<WindowHandle> {
    let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
    let mut owner = 0;
    // SAFETY: `title` is null-terminated and outlives the call; `owner` is
    // writable.
    unsafe {
        let hwnd = FindWindowW(None, PCWSTR(title.as_ptr())).ok()?;
        GetWindowThreadProcessId(hwnd, Some(&mut owner));
        (owner == std::process::id())
            .then(|| WindowHandle::from_raw(hwnd.0 as isize))
            .flatten()
    }
}

/// Colour a window's title bar and its text, so it goes with what is under
/// it. Windows 11 only; fails harmlessly before.
pub fn set_title_bar(window: WindowHandle, bar: [u8; 3], text: [u8; 3]) {
    for (what, [r, g, b]) in [(DWMWA_CAPTION_COLOR, bar), (DWMWA_TEXT_COLOR, text)] {
        let color = u32::from_le_bytes([r, g, b, 0]);
        // SAFETY: our own window; the pointer is to a local of the size given.
        let _ = unsafe {
            DwmSetWindowAttribute(
                window.hwnd(),
                what,
                &color as *const u32 as *const c_void,
                4,
            )
        };
    }
}

/// Where a point on a turned monitor is in its frames, which Windows gives
/// unturned. `size` is the monitor's as seen.
fn unrotated(rotation: DXGI_MODE_ROTATION, (x, y): (i32, i32), (w, h): (i32, i32)) -> (i32, i32) {
    match rotation {
        DXGI_MODE_ROTATION_ROTATE90 => (y, w - 1 - x),
        DXGI_MODE_ROTATION_ROTATE180 => (w - 1 - x, h - 1 - y),
        DXGI_MODE_ROTATION_ROTATE270 => (h - 1 - y, x),
        _ => (x, y),
    }
}

/// One small picture of the screen behind our window: an eighth of the size
/// each way, averaged down by Windows. Shows our own window too, unless it
/// is hidden or left out (see [`watch_behind`]).
fn behind_window(window: WindowHandle) -> Option<image::RgbImage> {
    let r = client_area(window)?;
    let (sw, sh) = (r.right - r.left, r.bottom - r.top);
    let (w, h) = (sw / BEHIND_SCALE, sh / BEHIND_SCALE);
    if w <= 0 || h <= 0 {
        return None;
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top row first
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bgrx = vec![0u8; (w * h * 4) as usize];
    // SAFETY: every handle made here is released here; `bgrx` holds exactly
    // the w × h 32-bit pixels that `info` describes.
    let copied = unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let before = SelectObject(mem, bitmap.into());
        SetStretchBltMode(mem, HALFTONE);
        let drawn = StretchBlt(
            mem,
            0,
            0,
            w,
            h,
            Some(screen),
            r.left,
            r.top,
            sw,
            sh,
            SRCCOPY,
        );
        SelectObject(mem, before);
        let rows = GetDIBits(
            mem,
            bitmap,
            0,
            h as u32,
            Some(bgrx.as_mut_ptr() as *mut c_void),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        drawn.as_bool() && rows == h
    };
    if !copied {
        return None;
    }
    let rgb = bgrx
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect();
    image::RgbImage::from_raw(w as u32, h as u32, rgb)
}

const POPUP_SUBCLASS_ID: usize = 0xC0_7A47;

/// egui-winit turns on winit's "undecorated shadow" for every borderless
/// window, and winit makes room for that shadow by starting the client area
/// 1 px below the window top (its own comment: "a small black 1px border on
/// the top"). With the shadow off (see `style_popup_window`) that row shows
/// as a black line. Answering WM_NCCALCSIZE here, before winit sees it,
/// makes the client area the whole window, as for any borderless window.
unsafe extern "system" fn popup_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg == WM_NCCALCSIZE && wparam.0 != 0 {
        // Returning 0 keeps the proposed rectangle (the whole window) as
        // the client area.
        return LRESULT(0);
    }
    if msg == WM_GETMINMAXINFO {
        // Windows keeps windows wide enough for a title bar; ours has none
        // and shrinks to an icon (see `dock.rs`).
        // SAFETY: for this message lparam points at a writable MINMAXINFO.
        unsafe { (*(lparam.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: 1, y: 1 } };
        return LRESULT(0);
    }
    // SAFETY: forwards the message unchanged to the next window procedure.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// Show a Windows notification (a toast on Windows 10/11) from an existing
/// tray icon. tray-icon gives each icon its own hidden window but keeps the
/// icon id private, so ids 1..=16 are tried on that window until the shell
/// accepts one (a wrong id is simply rejected). Returns false if none was
/// accepted (for example, notifications turned off).
pub fn tray_notify(tray_window: isize, title: &str, text: &str) -> bool {
    (1..=16).any(|id| tray_notify_id(tray_window, id, title, text))
}

fn tray_notify_id(tray_window: isize, icon_id: u32, title: &str, text: &str) -> bool {
    fn fill<const N: usize>(dst: &mut [u16; N], s: &str) {
        for (d, c) in dst.iter_mut().zip(s.encode_utf16().take(N - 1)) {
            *d = c;
        }
    }
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: HWND(tray_window as *mut c_void),
        uID: icon_id,
        uFlags: NIF_INFO,
        // No extra icon (Windows shows the app's); stay quiet during
        // Focus / Do Not Disturb.
        dwInfoFlags: NIIF_NONE | NIIF_RESPECT_QUIET_TIME,
        ..Default::default()
    };
    fill(&mut nid.szInfoTitle, title);
    fill(&mut nid.szInfo, text);
    // SAFETY: `nid` is fully initialised with the correct cbSize; NIM_MODIFY
    // only changes the info (balloon) fields of an icon we created.
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) }.as_bool()
}

/// A reminder toast with one button per `(minutes, label)` in `snooze`.
/// `on_snooze` runs on a system thread when a button is clicked while the
/// app is running. Err if toasts are unavailable (use `tray_notify` then).
pub fn reminder_toast(
    title: &str,
    text: &str,
    snooze: &[(u32, String)],
    on_snooze: impl Fn(u32) + Send + 'static,
) -> windows::core::Result<()> {
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{
        ToastActivatedEventArgs, ToastNotification, ToastNotificationManager,
    };
    use windows::core::{HSTRING, Interface};

    const AUMID: &str = "BreysonLabs.CopyThat";
    // An unpackaged app shows toasts under an id registered in HKCU.
    let name: Vec<u16> = "CopyThat\0".encode_utf16().collect();
    // SAFETY: HKCU only; static key strings; `name` is NUL-terminated and
    // outlives the call, and the size is its length in bytes. A failure
    // shows up as Show() failing below.
    let _ = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Classes\\AppUserModelId\\BreysonLabs.CopyThat"),
            w!("DisplayName"),
            REG_SZ.0,
            Some(name.as_ptr() as *const c_void),
            (name.len() * 2) as u32,
        )
    };

    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let actions: String = snooze
        .iter()
        .map(|(m, label)| format!(r#"<action content="{}" arguments="{m}"/>"#, esc(label)))
        .collect();
    let xml = format!(
        r#"<toast scenario="reminder"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual><actions>{actions}</actions></toast>"#,
        esc(title),
        esc(text)
    );
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml))?;
    let toast = ToastNotification::CreateToastNotification(&doc)?;
    toast.Activated(&TypedEventHandler::new(
        move |_, args: windows::core::Ref<windows::core::IInspectable>| {
            if let Some(args) = args.as_ref() {
                let args: ToastActivatedEventArgs = args.cast()?;
                if let Ok(m) = args.Arguments()?.to_string().parse() {
                    on_snooze(m);
                }
            }
            Ok(())
        },
    ))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?.Show(&toast)
}

/// Modal error message (used before the UI exists, e.g. no data folder).
pub fn error_box(title: &str, text: &str) {
    let title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let text: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: both buffers are NUL-terminated and outlive the call; no owner
    // window. The box runs its own message loop.
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONERROR | MB_TOPMOST | MB_SETFOREGROUND,
        );
    }
}

/// Modal Yes/No question box. Returns true for Yes.
pub fn confirm(title: &str, text: &str) -> bool {
    let title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let text: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: both buffers are NUL-terminated and outlive the call; no owner
    // window (None) is allowed. The box runs its own message loop.
    let answer = unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_YESNO | MB_ICONQUESTION | MB_TOPMOST | MB_SETFOREGROUND,
        )
    };
    answer == IDYES
}

// --------------------------------------------------------- single instance

/// Holds the named mutex for the lifetime of the process. The OS releases it
/// when the process exits.
pub struct InstanceGuard {
    _handle: HANDLE,
}

/// Create the per-session mutex `Local\CopyThat.SingleInstance`.
/// Returns `None` if another instance already owns it.
pub fn acquire_single_instance() -> Option<InstanceGuard> {
    // SAFETY: null security attributes = default; w! gives a static string.
    // "Local\" keeps the mutex in this user's session (no admin needed).
    let handle = unsafe { CreateMutexW(None, true, w!("Local\\CopyThat.SingleInstance")) };
    // SAFETY: reads this thread's last-error value, set by CreateMutexW.
    let last = unsafe { GetLastError() };
    match handle {
        Ok(h) if last != ERROR_ALREADY_EXISTS => Some(InstanceGuard { _handle: h }),
        Ok(h) => {
            // Our handle would keep the mutex alive after the other instance
            // exits, so a retry (see `updater::RESTARTED_ARG`) could never win.
            // SAFETY: `h` is a handle we own and do not use again.
            let _ = unsafe { windows::Win32::Foundation::CloseHandle(h) };
            None
        }
        // If the mutex cannot be created at all, do not block startup.
        Err(e) => {
            tracing::warn!("single-instance mutex failed: {e}; continuing");
            Some(InstanceGuard {
                _handle: HANDLE::default(),
            })
        }
    }
}

// ---------------------------------------------------------- language

/// A date in the user's short date format (Settings → Time & language),
/// e.g. "07-12-2026" or "12/7/2026". None if Windows cannot format it.
pub fn short_date(year: i32, month: u32, day: u32) -> Option<String> {
    use windows::Win32::Foundation::SYSTEMTIME;
    use windows::Win32::Globalization::{DATE_SHORTDATE, GetDateFormatEx};
    let st = SYSTEMTIME {
        wYear: u16::try_from(year).ok()?,
        wMonth: month as u16,
        wDay: day as u16,
        ..Default::default()
    };
    let mut buf = [0u16; 80];
    // SAFETY: `st` lives for the call; null locale = the user's default.
    let n = unsafe {
        GetDateFormatEx(
            windows::core::PCWSTR::null(),
            DATE_SHORTDATE,
            Some(&st),
            windows::core::PCWSTR::null(),
            Some(&mut buf),
            windows::core::PCWSTR::null(),
        )
    };
    // n counts the terminating null.
    (n > 1).then(|| String::from_utf16_lossy(&buf[..n as usize - 1]))
}

/// The user's Windows display languages, most preferred first, as BCP-47
/// tags ("es-MX", "zh-Hans-CN"). Empty if Windows does not say.
pub fn preferred_ui_languages() -> Vec<String> {
    let mut count = 0u32;
    let mut len = 0u32;
    // SAFETY: first call with no buffer only reports the needed length.
    if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut len) }
        .is_err()
        || len == 0
    {
        return Vec::new();
    }
    let mut buf = vec![0u16; len as usize];
    // SAFETY: `buf` is writable and holds exactly `len` UTF-16 units.
    let ok = unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            Some(windows::core::PWSTR(buf.as_mut_ptr())),
            &mut len,
        )
    }
    .is_ok();
    if !ok {
        return Vec::new();
    }
    // A double-NUL-terminated list of NUL-separated names.
    buf.split(|&c| c == 0)
        .filter(|s| !s.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

// ---------------------------------------------------------- taskbar theme

/// Is the Windows taskbar (the "system" colour mode) light? Reads
/// HKCU\...\Themes\Personalize\SystemUsesLightTheme. Defaults to dark (the
/// Windows 11 default) if the value is missing.
pub fn taskbar_is_light() -> bool {
    let mut value = 0u32;
    let mut size = 4u32;
    // SAFETY: HKCU only; static strings; `value` is a writable DWORD and
    // `size` matches it.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    rc == ERROR_SUCCESS && value != 0
}

/// Do Windows apps use light mode? Reads
/// HKCU\...\Themes\Personalize\AppsUseLightTheme (Settings ->
/// Personalization -> Colors -> "Choose your app mode"). Defaults to light
/// (the Windows default for apps) if the value is missing.
pub fn apps_use_light_theme() -> bool {
    let mut value = 1u32;
    let mut size = 4u32;
    // SAFETY: HKCU only; static strings; `value` is a writable DWORD and
    // `size` matches it.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    rc != ERROR_SUCCESS || value != 0
}

/// Whether "Animation effects" is off in Settings → Accessibility → Visual
/// effects. False when it can't be read.
pub fn system_reduces_motion() -> bool {
    // A Win32 BOOL is a 32-bit integer; non-zero means animations are on.
    let mut on: u32 = 1;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL to the pointer,
    // which points at `on` for the length of the call.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut on as *mut u32 as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_ok() && on == 0
}

// ---------------------------------------------------------- start with Windows

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: PCWSTR = w!("CopyThat");

/// Command-line flag added to the Run entry, so a start at sign-in can stay
/// silent (no "CopyThat is running" notification).
pub const AUTOSTART_ARG: &str = "--autostart";

/// The Run value for `exe_path`: `"C:\path\copythat.exe" --autostart`.
pub fn run_command(exe_path: &str) -> String {
    format!("\"{exe_path}\" {AUTOSTART_ARG}")
}

/// Is a `CopyThat` value present under HKCU\...\Run?
pub fn start_with_windows_enabled() -> std::io::Result<bool> {
    Ok(start_with_windows_command()?.is_some())
}

/// The current `CopyThat` Run value, if any.
pub fn start_with_windows_command() -> std::io::Result<Option<String>> {
    let mut size = 0u32;
    // SAFETY: HKCU is predefined; the strings are static; first call asks only
    // for the data size (null data pointer), which RegGetValueW allows.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_VALUE,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    if rc == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if rc != ERROR_SUCCESS {
        return Err(std::io::Error::from_raw_os_error(rc.0 as i32));
    }
    let mut buf = vec![0u16; (size as usize).div_ceil(2) + 1];
    let mut bytes = (buf.len() * 2) as u32;
    // SAFETY: `buf` is writable and `bytes` is its size in bytes.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_VALUE,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut c_void),
            Some(&mut bytes),
        )
    };
    if rc != ERROR_SUCCESS {
        return Err(std::io::Error::from_raw_os_error(rc.0 as i32));
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Ok(Some(String::from_utf16_lossy(&buf[..len])))
}

/// Add or remove the HKCU Run value that starts `exe_path` at logon.
pub fn set_start_with_windows(enable: bool, exe_path: &str) -> std::io::Result<()> {
    let rc = if enable {
        let wide: Vec<u16> = run_command(exe_path)
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let bytes = (wide.len() * 2) as u32; // includes the NUL terminator
        // SAFETY: HKCU only. `wide` outlives the call and is NUL-terminated,
        // and `bytes` matches its length in bytes including the terminator.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                RUN_VALUE,
                REG_SZ.0,
                Some(wide.as_ptr() as *const c_void),
                bytes,
            )
        }
    } else {
        // SAFETY: HKCU only; static strings.
        let rc = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE) };
        if rc == ERROR_FILE_NOT_FOUND {
            ERROR_SUCCESS
        } else {
            rc
        }
    };
    if rc == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(std::io::Error::from_raw_os_error(rc.0 as i32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_handle_is_rejected() {
        assert!(WindowHandle::from_raw(0).is_none());
        assert!(WindowHandle::from_raw(42).is_some());
    }

    #[test]
    fn tiny_changes_behind_the_glass_are_skipped() {
        let a = image::RgbImage::from_pixel(10, 10, image::Rgb([100, 100, 100]));
        let mut b = a.clone();
        b.put_pixel(0, 0, image::Rgb([140, 100, 100]));
        assert!(nearly_same(&a, &b), "one pixel nudged");
        let c = image::RgbImage::from_pixel(10, 10, image::Rgb([110, 100, 100]));
        assert!(!nearly_same(&a, &c), "the whole picture changed");
        let d = image::RgbImage::from_pixel(9, 10, image::Rgb([100, 100, 100]));
        assert!(!nearly_same(&a, &d), "another size");
    }

    #[test]
    fn turned_monitors_are_read_the_right_way_up() {
        // A 4 × 3 monitor as seen; its top-left and top-right corners.
        let at = |r, p| unrotated(r, p, (4, 3));
        assert_eq!(at(DXGI_MODE_ROTATION(1), (3, 0)), (3, 0));
        assert_eq!(at(DXGI_MODE_ROTATION_ROTATE90, (0, 0)), (0, 3));
        assert_eq!(at(DXGI_MODE_ROTATION_ROTATE90, (3, 0)), (0, 0));
        assert_eq!(at(DXGI_MODE_ROTATION_ROTATE180, (0, 0)), (3, 2));
        assert_eq!(at(DXGI_MODE_ROTATION_ROTATE270, (0, 0)), (2, 0));
        assert_eq!(at(DXGI_MODE_ROTATION_ROTATE270, (3, 0)), (2, 3));
    }

    #[test]
    fn sensitive_check_does_not_panic() {
        // The result depends on the live clipboard; we only check it runs.
        let _ = clipboard_is_marked_sensitive();
        let _ = clipboard_sequence_number();
    }

    #[test]
    fn run_key_query_works_without_admin() {
        // Reading HKCU must succeed for a normal user.
        assert!(start_with_windows_enabled().is_ok());
    }
}
