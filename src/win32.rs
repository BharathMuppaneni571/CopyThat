//! All direct Win32 calls live here, so `unsafe` stays in one file.
//!
//! Every function here works for a normal user. Nothing touches HKLM,
//! services or system folders. The only registry access is the per-user
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` key and the toast
//! app id under `HKCU\Software\Classes\AppUserModelId`.

#![allow(unsafe_code)]

use std::ffi::c_void;

use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, GetLastError, HANDLE, HWND, LPARAM,
    LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
use windows::Win32::Graphics::Dwm::{
    DWMNCRP_DISABLED, DWMWA_BORDER_COLOR, DWMWA_NCRENDERING_POLICY, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_DONOTROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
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
    GetCursorPos, GetForegroundWindow, GetWindowRect, IDYES, IsIconic, IsWindow, IsWindowVisible,
    MB_ICONERROR, MB_ICONQUESTION, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW,
    SW_RESTORE, SW_SHOWNORMAL, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SetForegroundWindow, SetWindowPos, ShowWindow, WM_NCCALCSIZE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{PCWSTR, w};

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
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is writable and cbSize is set as the API requires.
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return false;
    }
    let mut rect = RECT::default();
    // SAFETY: `rect` is writable; hwnd is our own window.
    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
        return false;
    }
    let work = info.rcWork;
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    let x = work.left + ((work.right - work.left) - w).max(0) / 2;
    let y = work.top + ((work.bottom - work.top) - h).max(0) / 2;
    // SAFETY: our own window; moves only (no size, z-order or activation change).
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
    }
    .is_ok()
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
