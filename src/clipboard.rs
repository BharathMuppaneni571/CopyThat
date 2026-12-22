//! Clipboard watcher thread (F1, F2 capture, F3 modes), sensitive-content
//! check, and writing entries back without recording them again.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::i18n::{t, tf};
use crate::images::{self, ImageRef};
use crate::platform as win32;
use crate::settings::{CaptureMode, Settings};

pub const POLL_INTERVAL: Duration = Duration::from_millis(500);
/// How long a value written by CopyThat is remembered as "ours".
const OWN_WRITE_TTL: Duration = Duration::from_secs(5);

/// What the watcher found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Captured {
    Text(String),
    /// Already written to the images folder.
    Image(ImageRef),
    /// Manual capture found nothing to save; the reason is for the user.
    Nothing(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipEvent {
    pub captured: Captured,
    /// True when triggered by the capture hotkey (F3 hotkey_only).
    pub manual: bool,
    /// The app in front when the copy was found, as the system names it.
    pub source_app: Option<String>,
}

/// Commands from the UI thread to the watcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatcherCmd {
    /// Save whatever is on the clipboard now (capture hotkey).
    CaptureNow,
}

struct OwnWrite {
    /// Clipboard sequence number right after our write.
    seq: u32,
    text: Option<String>,
    at: Instant,
}

/// State shared between the UI thread and the watcher thread.
pub struct WatcherShared {
    mode: AtomicU8,
    capture_images: AtomicBool,
    max_image_bytes: AtomicU64,
    images_dir: Mutex<PathBuf>,
    last_written_by_us: Mutex<Option<OwnWrite>>,
    /// Apps whose copies are never saved (Settings::ignored_apps).
    ignored_apps: Mutex<Vec<String>>,
}

impl WatcherShared {
    pub fn new(settings: &Settings, images_dir: PathBuf) -> Self {
        let s = Self {
            mode: AtomicU8::new(0),
            capture_images: AtomicBool::new(false),
            max_image_bytes: AtomicU64::new(0),
            images_dir: Mutex::new(images_dir),
            last_written_by_us: Mutex::new(None),
            ignored_apps: Mutex::new(Vec::new()),
        };
        s.apply_settings(settings);
        s
    }

    /// Push the capture-related settings to the watcher.
    pub fn apply_settings(&self, settings: &Settings) {
        self.mode
            .store(settings.capture_mode.as_u8(), Ordering::Relaxed);
        self.capture_images
            .store(settings.capture_images, Ordering::Relaxed);
        self.max_image_bytes
            .store(settings.max_image_bytes(), Ordering::Relaxed);
        if let Ok(mut g) = self.ignored_apps.lock() {
            g.clone_from(&settings.ignored_apps);
        }
    }

    /// True when `app` is on the "Ignore apps" list.
    fn ignores(&self, app: &str) -> bool {
        self.ignored_apps
            .lock()
            .is_ok_and(|list| crate::settings::app_is_ignored(&list, app))
    }

    pub fn mode(&self) -> CaptureMode {
        CaptureMode::from_u8(self.mode.load(Ordering::Relaxed))
    }

    fn remember_own_write(&self, text: Option<&str>) {
        if let Ok(mut g) = self.last_written_by_us.lock() {
            *g = Some(OwnWrite {
                seq: win32::clipboard_sequence_number(),
                text: text.map(str::to_string),
                at: Instant::now(),
            });
        }
    }

    fn forget_own_write(&self) {
        if let Ok(mut g) = self.last_written_by_us.lock() {
            *g = None;
        }
    }

    /// True (once) if the current clipboard content is what we wrote:
    /// same sequence number, or (as a fallback) the same text.
    fn images_dir(&self) -> PathBuf {
        self.images_dir
            .lock()
            .map(|d| d.clone())
            .unwrap_or_else(|e| e.into_inner().clone())
    }

    /// Store new captures in `dir` (after the data folder moved).
    pub fn set_images_dir(&self, dir: PathBuf) {
        match self.images_dir.lock() {
            Ok(mut d) => *d = dir,
            Err(e) => *e.into_inner() = dir,
        }
    }

    fn take_if_own_write(&self, seq: u32, text: Option<&str>) -> bool {
        let Ok(mut g) = self.last_written_by_us.lock() else {
            return false;
        };
        let ours = match &*g {
            Some(w) if w.at.elapsed() < OWN_WRITE_TTL => {
                (seq != 0 && seq == w.seq) || (text.is_some() && w.text.as_deref() == text)
            }
            _ => false,
        };
        if ours {
            *g = None;
        }
        ours
    }
}

/// Why a clipboard change was or was not recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Record,
    SkipSensitive,
    SkipOwnWrite,
    SkipMode,
}

/// Pure decision logic (unit tested). `manual` = capture hotkey pressed.
/// A manual capture records even our own write: the user asked for it.
pub fn decide(mode: CaptureMode, manual: bool, sensitive: bool, own_write: bool) -> Decision {
    if sensitive {
        Decision::SkipSensitive
    } else if manual {
        if mode == CaptureMode::Paused {
            Decision::SkipMode
        } else {
            Decision::Record
        }
    } else if own_write {
        Decision::SkipOwnWrite
    } else if mode != CaptureMode::Always {
        Decision::SkipMode
    } else {
        Decision::Record
    }
}

/// Start the watcher thread. Results go over `tx`; `wake` is called after
/// each send so the (possibly hidden) UI thread processes it.
pub fn spawn_watcher(
    shared: Arc<WatcherShared>,
    tx: Sender<ClipEvent>,
    cmds: Receiver<WatcherCmd>,
    wake: impl Fn() + Send + 'static,
) -> std::io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("clipboard-watcher".into())
        .spawn(move || watch_loop(&shared, &tx, &cmds, &wake))
}

fn watch_loop(
    shared: &WatcherShared,
    tx: &Sender<ClipEvent>,
    cmds: &Receiver<WatcherCmd>,
    wake: &dyn Fn(),
) {
    let mut clipboard: Option<arboard::Clipboard> = None;
    // Whatever is already on the clipboard at startup is not recorded.
    let mut last_seq = win32::clipboard_sequence_number();
    // Without a change counter (seq 0, Linux) changes are found by content:
    // a hash of what was last read. None until the first read, which only
    // primes it, so startup content is skipped like on the other platforms.
    let mut last_content: Option<blake3::Hash> = None;
    tracing::info!("clipboard watcher started");

    loop {
        // Wait for the next poll, or wake early for a capture command.
        let manual = match cmds.recv_timeout(POLL_INTERVAL) {
            Ok(WatcherCmd::CaptureNow) => true,
            Err(RecvTimeoutError::Timeout) => false,
            Err(RecvTimeoutError::Disconnected) => {
                tracing::info!("UI gone; watcher exiting");
                return;
            }
        };

        // Cheap change detection; only open the clipboard when needed.
        // A sequence number of 0 means "unknown": ask for a hint instead,
        // once a first read has primed `last_content`.
        let seq = win32::clipboard_sequence_number();
        let changed = if seq == 0 {
            last_content.is_none() || win32::clipboard_may_have_changed()
        } else {
            seq != last_seq
        };
        let mode = shared.mode();
        if !manual && (!changed || mode != CaptureMode::Always) {
            last_seq = seq; // changes made while not capturing stay unrecorded
            continue;
        }

        let cb = match clipboard.as_mut() {
            Some(cb) => cb,
            None => match arboard::Clipboard::new() {
                Ok(cb) => clipboard.insert(cb),
                Err(e) => {
                    tracing::warn!("cannot open clipboard: {e}");
                    continue; // retry on the next tick, keep last_seq
                }
            },
        };

        // Check the sensitive marker before reading any data.
        let sensitive = win32::clipboard_is_marked_sensitive();
        let text = if sensitive {
            None
        } else {
            match cb.get_text() {
                Ok(t) if !t.is_empty() => Some(t),
                Ok(_) | Err(arboard::Error::ContentNotAvailable) => None,
                Err(arboard::Error::ClipboardOccupied) if !manual => continue, // retry
                Err(e) => {
                    tracing::debug!("clipboard text read failed: {e}");
                    None
                }
            }
        };
        last_seq = seq;

        let by_content = seq == 0 && !manual;
        if by_content
            && let Some(t) = &text
            && !content_changed(&mut last_content, b"t", t.as_bytes())
        {
            continue;
        }

        let own = shared.take_if_own_write(seq, text.as_deref());
        let decision = decide(mode, manual, sensitive, own);
        // Only look up the app for a copy that would be saved: it costs a
        // process lookup (Windows, macOS) or a helper run (Linux).
        let source_app = if decision == Decision::Record {
            win32::foreground_app_name()
        } else {
            None
        };
        let ignored = source_app.as_deref().filter(|app| shared.ignores(app));
        let captured = match decision {
            Decision::Record if ignored.is_some() => {
                tracing::debug!("skipped a copy from an ignored app");
                manual.then(|| {
                    Captured::Nothing(tf(
                        "{0} is on the Ignore Apps list",
                        &[&ignored.unwrap_or_default()],
                    ))
                })
            }
            Decision::Record => match text {
                Some(t) => Some(Captured::Text(t)),
                None => capture_image(shared, cb, manual, by_content.then_some(&mut last_content)),
            },
            Decision::SkipSensitive => {
                tracing::debug!("skipped content marked sensitive");
                manual.then(|| Captured::Nothing(t("Content is marked sensitive").into()))
            }
            Decision::SkipMode if manual => Some(Captured::Nothing(t("Capture is paused").into())),
            other => {
                tracing::trace!("clipboard change skipped: {other:?}");
                None
            }
        };

        if let Some(captured) = captured {
            match &captured {
                Captured::Text(t) => tracing::debug!("captured text, {} chars", t.chars().count()),
                Captured::Image(i) => {
                    tracing::debug!("captured image {}x{}, {} bytes", i.width, i.height, i.bytes)
                }
                Captured::Nothing(why) => tracing::info!("manual capture: {why}"),
            }
            let event = ClipEvent {
                captured,
                manual,
                source_app,
            };
            if tx.send(event).is_err() {
                tracing::info!("UI channel closed; watcher exiting");
                return;
            }
            wake();
        }
    }
}

/// Remember a hash of `kind` + `bytes`. True when it differs from the last
/// one; the very first call only primes and returns false.
fn content_changed(last: &mut Option<blake3::Hash>, kind: &[u8], bytes: &[u8]) -> bool {
    let mut hasher = blake3::Hasher::new();
    hasher.update(kind);
    hasher.update(bytes);
    let hash = hasher.finalize();
    let changed = last.is_some_and(|prev| prev != hash);
    *last = Some(hash);
    changed
}

/// Try to capture a bitmap (F2). Returns None when there is nothing to
/// record and this was not a manual capture.
/// `last_content` is set when changes are detected by content (see
/// `watch_loop`): an unchanged image is skipped before the PNG encode.
fn capture_image(
    shared: &WatcherShared,
    cb: &mut arboard::Clipboard,
    manual: bool,
    last_content: Option<&mut Option<blake3::Hash>>,
) -> Option<Captured> {
    let nothing = |why: &str| manual.then(|| Captured::Nothing(why.to_string()));
    if !shared.capture_images.load(Ordering::Relaxed) {
        return nothing(t("No text on the clipboard (image capture is off)"));
    }
    let img = match cb.get_image() {
        Ok(img) => img,
        Err(arboard::Error::ContentNotAvailable) => return nothing(t("Clipboard is empty")),
        Err(e) => {
            tracing::debug!("clipboard image read failed: {e}");
            return nothing(t("Could not read the clipboard image"));
        }
    };
    if let Some(last) = last_content
        && !content_changed(last, b"i", &img.bytes)
    {
        return None;
    }
    let limit = shared.max_image_bytes.load(Ordering::Relaxed);
    match images::store_image(
        &shared.images_dir(),
        &img.bytes,
        img.width as u32,
        img.height as u32,
        limit,
    ) {
        Ok(r) => Some(Captured::Image(r)),
        Err(images::StoreImageError::TooLarge { bytes, limit }) => {
            tracing::info!(
                "skipped image {}x{}: {bytes} bytes exceeds the {limit}-byte limit",
                img.width,
                img.height
            );
            nothing(t("Image is larger than the size limit"))
        }
        Err(e) => {
            tracing::warn!("storing clipboard image failed: {e}");
            nothing(t("Could not store the image"))
        }
    }
}

/// Put `text` on the clipboard and mark it so the watcher ignores it.
pub fn write_text(shared: &WatcherShared, text: &str) -> Result<(), String> {
    let result = arboard::Clipboard::new().and_then(|mut cb| cb.set_text(text.to_string()));
    finish_write(shared, Some(text), result)
}

/// Put formatted text on the clipboard: HTML for apps that take it, and
/// `alt_text` as the plain-text form. Marked so the watcher ignores it.
pub fn write_html(shared: &WatcherShared, html: &str, alt_text: &str) -> Result<(), String> {
    let result = arboard::Clipboard::new()
        .and_then(|mut cb| cb.set_html(html.to_string(), Some(alt_text.to_string())));
    finish_write(shared, Some(alt_text), result)
}

/// Put an image (straight RGBA) on the clipboard as a bitmap.
pub fn write_image(
    shared: &WatcherShared,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
) -> Result<(), String> {
    let data = arboard::ImageData {
        width: width as usize,
        height: height as usize,
        bytes: rgba.into(),
    };
    let result = arboard::Clipboard::new().and_then(|mut cb| cb.set_image(data));
    finish_write(shared, None, result)
}

fn finish_write(
    shared: &WatcherShared,
    text: Option<&str>,
    result: Result<(), arboard::Error>,
) -> Result<(), String> {
    match result {
        Ok(()) => {
            // Recorded after the write so the sequence number is the new one.
            shared.remember_own_write(text);
            Ok(())
        }
        Err(e) => {
            shared.forget_own_write();
            tracing::error!("writing clipboard failed: {e}");
            Err(e.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use CaptureMode::*;

    #[test]
    fn content_change_detection() {
        let mut last = None;
        assert!(
            !content_changed(&mut last, b"t", b"a"),
            "first read only primes"
        );
        assert!(!content_changed(&mut last, b"t", b"a"));
        assert!(content_changed(&mut last, b"t", b"b"));
        assert!(
            content_changed(&mut last, b"i", b"b"),
            "same bytes, other kind"
        );
    }

    #[test]
    fn decisions_always_mode() {
        assert_eq!(decide(Always, false, false, false), Decision::Record);
        assert_eq!(decide(Always, false, true, false), Decision::SkipSensitive);
        assert_eq!(decide(Always, false, false, true), Decision::SkipOwnWrite);
    }

    #[test]
    fn decisions_hotkey_only_and_paused() {
        assert_eq!(decide(HotkeyOnly, false, false, false), Decision::SkipMode);
        assert_eq!(decide(HotkeyOnly, true, false, false), Decision::Record);
        // The user asked explicitly, so even our own write is recorded.
        assert_eq!(decide(HotkeyOnly, true, false, true), Decision::Record);
        assert_eq!(
            decide(HotkeyOnly, true, true, false),
            Decision::SkipSensitive
        );
        assert_eq!(decide(Paused, false, false, false), Decision::SkipMode);
        assert_eq!(decide(Paused, true, false, false), Decision::SkipMode);
    }

    #[test]
    fn own_write_is_consumed_once() {
        let s = WatcherShared::new(&Settings::default(), PathBuf::new());
        *s.last_written_by_us.lock().unwrap() = Some(OwnWrite {
            seq: 77,
            text: Some("abc".into()),
            at: Instant::now(),
        });
        assert!(!s.take_if_own_write(5, Some("other")));
        assert!(s.take_if_own_write(77, None), "sequence number match");
        assert!(!s.take_if_own_write(77, None), "consumed");
        *s.last_written_by_us.lock().unwrap() = Some(OwnWrite {
            seq: 1,
            text: Some("abc".into()),
            at: Instant::now(),
        });
        assert!(s.take_if_own_write(9, Some("abc")), "text fallback");
    }

    #[test]
    fn settings_reach_the_watcher() {
        let mut st = Settings::default();
        let s = WatcherShared::new(&st, PathBuf::new());
        assert_eq!(s.mode(), Always);
        st.set_capture_mode(HotkeyOnly);
        st.capture_images = true;
        s.apply_settings(&st);
        assert_eq!(s.mode(), HotkeyOnly);
        assert!(s.capture_images.load(Ordering::Relaxed));
        assert_eq!(s.max_image_bytes.load(Ordering::Relaxed), 200 * 1024 * 1024);
    }
}
