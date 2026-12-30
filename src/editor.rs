//! The note editor window: `copythat --note <id> --data <dir> --look <json>`.
//!
//! A separate process from the popup, so the popup stays small and fast and
//! a problem in the web view can never take the clipboard watcher down. The
//! window is a native window (tao) holding the system web view (wry: WebView2
//! on Windows, WKWebView on macOS, WebKitGTK on Linux). The page is the small
//! editor in `assets/editor/`, compiled into the binary and served through
//! the `copythat` protocol, so nothing is loaded from the network.
//!
//! Talking to the main process:
//! - saves go to draft files (`notes::write_draft`), then `saved <id>` on
//!   stdout tells the main process to apply them. If CopyThat is not running
//!   the drafts wait for its next start, so no edit is lost.
//! - stdin lines from the main process: `focus`, `discard` (the note was
//!   deleted: close without saving), `look <json>` (theme changed).

use std::borrow::Cow;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use eframe::egui::Color32;
use serde::{Deserialize, Serialize};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::{Icon, Theme, WindowBuilder};
use uuid::Uuid;
use wry::http::{Request, Response, StatusCode, header};
use wry::{WebContext, WebViewBuilder};

use crate::i18n::{self, t, tf};
use crate::notes::{self, Draft};
use crate::platform::{self, BehindFeed, WindowHandle};
use crate::theme::{self, CornerStyle};

pub const NOTE_ARG: &str = "--note";
pub const DATA_ARG: &str = "--data";
pub const LOOK_ARG: &str = "--look";
/// Web view profile (cache, local storage) inside the data folder: WebView2
/// would otherwise try to create it next to the exe, which may be read-only.
pub const WEBVIEW_DIR: &str = "webview";

const PROTOCOL: &str = "copythat";
const INDEX_HTML: &str = include_str!("../assets/editor/index.html");
const EDITOR_JS: &str = include_str!("../assets/editor/editor.js");
const EDITOR_CSS: &str = include_str!("../assets/editor/editor.css");
/// How long closing waits for the page's last save.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

/// The look of the editor, sent by the main process so the window matches
/// the popup (light/dark, user colours, corners, language).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct EditorLook {
    pub lang: String,
    pub dark: bool,
    pub primary: Option<[u8; 3]>,
    pub secondary: Option<[u8; 3]>,
    pub corners: CornerStyle,
    /// The glass style's opacity in percent; None = solid.
    #[serde(default)]
    pub glass: Option<u8>,
    #[serde(default)]
    pub glass_text: Option<[u8; 3]>,
}

impl EditorLook {
    /// Apply to this process's theme and language state.
    fn apply(&self) {
        if let Some(lang) = i18n::Lang::from_code(&self.lang) {
            i18n::set(lang);
        }
        theme::set_dark(self.dark);
        theme::set_custom(self.primary, self.secondary);
        theme::set_corners(self.corners);
        // Glass only with a picture of what is behind the window; the page
        // can't be see-through on its own.
        theme::set_glass(self.glass.filter(|_| theme::is_frosted()));
        theme::set_glass_text(self.glass_text);
    }

    /// CSS custom properties for the page.
    fn css_vars(&self) -> serde_json::Value {
        self.apply();
        let c = theme::p();
        let hex = |c: Color32| {
            let [r, g, b, a] = c.to_srgba_unmultiplied();
            format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
        };
        let wash = |solid| hex(theme::control_fill(&c, solid));
        let pane = match theme::glass() {
            None => c.surface,
            Some(_) => Color32::TRANSPARENT, // the picture shows
        };
        serde_json::json!({
            "--bg": hex(c.surface),
            "--pane": hex(pane),
            "--card": wash(c.card),
            "--card-hover": wash(c.card_hover),
            "--ink": hex(c.ink),
            "--ink-hover": hex(c.ink_hover),
            "--on-ink": hex(c.on_ink),
            "--accent": hex(c.accent),
            "--accent-text": hex(c.accent_text),
            "--accent-soft": hex(theme::selected_fill(&c, c.accent_soft)),
            "--border": wash(c.border),
            "--border-strong": hex(c.border_strong),
            "--border-active": hex(c.border_active),
            "--text": hex(c.text),
            "--muted": hex(c.text_muted),
            "--err": hex(c.err),
            "--selection": hex(c.selection),
            "--r-window": format!("{}px", theme::window_radius()),
            "--r-panel": format!("{}px", theme::panel_radius()),
            "--r-control": format!("{}px", theme::control_radius().min(18)),
            "color-scheme": if c.dark { "dark" } else { "light" },
        })
    }
}

/// Every string the editor page shows (English keys, looked up in i18n).
pub const EDITOR_KEYS: &[&str] = &[
    "Title",
    "Start writing…",
    "Undo",
    "Redo",
    "Text style",
    "Paragraph",
    "Heading 1",
    "Heading 2",
    "Heading 3",
    "Quote",
    "Code block",
    "Bold",
    "Italic",
    "Underline",
    "Strikethrough",
    "Inline code",
    "Bulleted list",
    "Numbered list",
    "Checklist",
    "Link",
    "Insert image",
    "Insert table",
    "Horizontal line",
    "Clear formatting",
    "Add row above",
    "Add row below",
    "Add column left",
    "Add column right",
    "Delete row",
    "Delete column",
    "Delete table",
    "Link address",
    "Apply",
    "Remove link",
    "Cancel",
    "Saved",
    "Saving…",
    "{0} words",
    "Ctrl+click to open the link",
    "Could not add the image: {0}",
    "Image is too large (max {0} MB).",
    "Table {0} × {1}",
];

fn strings() -> serde_json::Map<String, serde_json::Value> {
    EDITOR_KEYS
        .iter()
        .map(|k| (k.to_string(), serde_json::Value::from(i18n::t(k))))
        .collect()
}

/// Arguments of an editor launch, if this process is one.
pub struct EditorArgs {
    pub id: Uuid,
    pub data_dir: PathBuf,
    pub look: EditorLook,
}

impl EditorArgs {
    /// `None` unless `--note` is present. A bad `--note` launch is still an
    /// editor launch (it must never start a second CopyThat), so errors are
    /// returned for the caller to report.
    pub fn parse(args: &[String]) -> Option<Result<Self, String>> {
        let value = |name: &str| {
            args.iter()
                .position(|a| a == name)
                .and_then(|i| args.get(i + 1))
        };
        let id = value(NOTE_ARG)?;
        Some((|| {
            let id = Uuid::parse_str(id).map_err(|e| format!("bad note id: {e}"))?;
            let data_dir = PathBuf::from(value(DATA_ARG).ok_or("missing --data")?);
            let look = match value(LOOK_ARG) {
                Some(json) => serde_json::from_str(json).map_err(|e| format!("bad --look: {e}"))?,
                None => EditorLook {
                    lang: "en".into(),
                    dark: false,
                    primary: None,
                    secondary: None,
                    corners: CornerStyle::default(),
                    glass: None,
                    glass_text: None,
                },
            };
            Ok(Self { id, data_dir, look })
        })())
    }

    /// The command-line arguments for launching an editor.
    pub fn to_args(id: Uuid, data_dir: &Path, look: &EditorLook) -> Vec<String> {
        vec![
            NOTE_ARG.into(),
            id.to_string(),
            DATA_ARG.into(),
            data_dir.to_string_lossy().into_owned(),
            LOOK_ARG.into(),
            serde_json::to_string(look).unwrap_or_default(),
        ]
    }
}

/// Linux: the editor's own program, installed next to `copythat`.
pub const LINUX_EDITOR_EXE: &str = "copythat-note-editor";

/// Entry point of an editor process (`copythat --note ...` on Windows and
/// macOS, `copythat-note-editor` on Linux). Exits the process on failure,
/// after telling the user.
pub fn main_entry(args: Result<EditorArgs, String>) {
    let args = match args {
        Ok(a) => a,
        Err(e) => {
            crate::platform::error_box("CopyThat", &format!("Cannot open the note editor: {e}"));
            std::process::exit(2);
        }
    };
    crate::init_logging(&args.data_dir, "editor");
    tracing::info!("note editor starting for {}", args.id);
    if let Err(e) = run(args) {
        tracing::error!("note editor failed: {e}");
        crate::platform::error_box(
            "CopyThat",
            &tf("Could not open the note editor: {0}", &[&e]),
        );
        std::process::exit(1);
    }
}

/// The program to start for an editor window, with its leading arguments.
pub fn editor_program() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if cfg!(target_os = "linux") {
        let editor = exe.with_file_name(LINUX_EDITOR_EXE);
        if !editor.exists() {
            return Err(format!(
                "{LINUX_EDITOR_EXE} is not installed next to CopyThat"
            ));
        }
        return Ok(editor);
    }
    Ok(exe)
}

enum UserEvent {
    /// A message from the page (`window.ipc.postMessage`).
    Ipc(String),
    /// A line from the main process.
    Command(String),
    /// There is a new picture of what is behind the window.
    Behind,
}

/// Messages the page sends.
#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
enum PageMsg {
    Ready,
    Save {
        title: String,
        text: String,
        html: String,
        #[serde(default)]
        last: bool,
    },
    Image {
        req: u64,
        data: String,
    },
    Open {
        url: String,
    },
    /// The page drew the last glass picture.
    Painted,
    Close,
}

/// The glass behind the page: what is behind the window, blurred and tinted
/// here and drawn by the page as its background.
struct Glass {
    window: Option<WindowHandle>,
    proxy: EventLoopProxy<UserEvent>,
    feed: Option<BehindFeed>,
    next: Arc<Mutex<Option<image::RgbImage>>>,
    picture: Option<image::RgbImage>,
    /// The page is drawing; the next picture waits, so none pile up.
    drawing: bool,
    waiting: bool,
}

impl Glass {
    fn new(window: &tao::window::Window, proxy: EventLoopProxy<UserEvent>) -> Self {
        #[cfg(target_os = "windows")]
        let window = {
            use tao::platform::windows::WindowExtWindows;
            WindowHandle::from_raw(window.hwnd())
        };
        #[cfg(not(target_os = "windows"))]
        let window = {
            let _ = window;
            None
        };
        Self {
            window,
            proxy,
            feed: None,
            next: Arc::default(),
            picture: None,
            drawing: false,
            waiting: false,
        }
    }

    /// Start or stop with the window style in `look`, and restyle.
    fn set_look(&mut self, look: &EditorLook) {
        if look.glass.is_none() {
            self.feed = None;
            self.picture = None;
            self.next = Arc::default();
        } else if self.feed.is_none()
            && let Some(window) = self.window
        {
            let (next, proxy) = (self.next.clone(), self.proxy.clone());
            self.feed = platform::watch_behind(window, move |img| {
                let mut slot = next.lock().unwrap_or_else(|e| e.into_inner());
                if slot.replace(img).is_none() {
                    let _ = proxy.send_event(UserEvent::Behind);
                }
            });
            self.take();
        }
        theme::set_frosted(self.picture.is_some());
        look.apply();
        self.color_title_bar(None);
    }

    /// Take the newest picture. True if it is the first one.
    fn take(&mut self) -> bool {
        let next = self.next.lock().unwrap_or_else(|e| e.into_inner()).take();
        next.is_some_and(|img| self.picture.replace(img).is_none())
    }

    fn color_title_bar(&self, top: Option<Color32>) {
        if let Some(window) = self.window {
            let c = theme::p();
            let bar = theme::rgb(top.unwrap_or(c.surface));
            platform::set_title_bar(window, bar, theme::rgb(c.text));
        }
    }

    /// The pane as the page draws it: size and base64 RGB rows. Null: solid.
    fn pane(&self) -> serde_json::Value {
        let Some(img) = &self.picture else {
            return serde_json::Value::Null;
        };
        let mut img = theme::frost(img, theme::is_dark());
        let last = (img.height() - 1).max(1) as f32;
        for (_, y, px) in img.enumerate_pixels_mut() {
            let [r, g, b] = px.0;
            px.0 = theme::rgb(theme::pane_color(
                Color32::from_rgb(r, g, b),
                y as f32 / last,
            ));
        }
        let top = img.rows().next().into_iter().flatten();
        self.color_title_bar(Some(theme::average(
            top.map(|p| Color32::from_rgb(p[0], p[1], p[2])),
        )));
        serde_json::json!({
            "w": img.width(),
            "h": img.height(),
            "rgb": base64::engine::general_purpose::STANDARD.encode(img.as_raw()),
        })
    }

    /// Have the page draw the pane, now or once it is done with the last.
    fn draw(&mut self, webview: &wry::WebView) {
        if self.drawing {
            self.waiting = true;
            return;
        }
        self.waiting = false;
        let script = format!("CT.setGlass({})", self.pane());
        self.drawing = webview.evaluate_script(&script).is_ok();
    }
}

/// Run the editor window until it is closed. Returns an error if the window
/// or the web view could not be created (e.g. no WebView2 runtime).
pub fn run(args: EditorArgs) -> Result<(), String> {
    let started = Instant::now();
    let EditorArgs { id, data_dir, look } = args;
    look.apply();

    // The note as last saved: notes.json, or a newer draft not yet applied.
    let note = notes::latest_draft(&data_dir, id).or_else(|| {
        notes::read_note(&data_dir, id).map(|n| Draft {
            id: n.id,
            title: n.title,
            text: n.text,
            html: n.html.unwrap_or_default(),
        })
    });
    let is_new = note.is_none();
    let mut last_saved = note.clone().unwrap_or(Draft {
        id,
        title: String::new(),
        text: String::new(),
        html: String::new(),
    });

    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    // CopyThat itself is a menu-bar agent (LSUIElement). The editor is a
    // normal window: Dock icon, Cmd+Tab, and an Edit menu, without which
    // Cmd+C / Cmd+V / Cmd+Z do nothing in a macOS web view.
    #[cfg(target_os = "macos")]
    let _menu = {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        event_loop.set_activation_policy(ActivationPolicy::Regular);
        mac_menu()
    };
    let palette = theme::p();
    let bg = palette.surface;
    let window = WindowBuilder::new()
        .with_title(window_title(&last_saved, is_new))
        .with_inner_size(tao::dpi::LogicalSize::new(900.0, 720.0))
        .with_min_inner_size(tao::dpi::LogicalSize::new(480.0, 360.0))
        .with_theme(Some(if palette.dark {
            Theme::Dark
        } else {
            Theme::Light
        }))
        .with_background_color((bg.r(), bg.g(), bg.b(), 255))
        .with_window_icon(window_icon())
        // Shown once the page has painted, so there is no white flash.
        .with_visible(false)
        .build(&event_loop)
        .map_err(|e| format!("cannot create the window: {e}"))?;
    fit_and_center(&window);
    let mut look = look;
    let mut glass = Glass::new(&window, event_loop.create_proxy());
    glass.set_look(&look);
    // Until the page is ready it can't draw; it starts with this pane.
    glass.drawing = true;

    // stdin: commands from the main process.
    {
        let proxy = event_loop.create_proxy();
        std::thread::Builder::new()
            .name("editor-stdin".into())
            .spawn(move || {
                for line in std::io::stdin().lock().lines() {
                    let Ok(line) = line else { break };
                    if proxy.send_event(UserEvent::Command(line)).is_err() {
                        break;
                    }
                }
                // EOF: CopyThat quit. Keep editing; drafts wait for it.
            })
            .map_err(|e| e.to_string())?;
    }

    let init = serde_json::json!({
        "note": {
            "id": id.to_string(),
            "title": last_saved.title,
            "text": last_saved.text,
            "html": last_saved.html,
            "isNew": is_new,
        },
        "strings": strings(),
        "look": look.css_vars(),
        "glass": glass.pane(),
        "mac": cfg!(target_os = "macos"),
        "maxImageMb": notes::MAX_NOTE_IMAGE_BYTES / (1024 * 1024),
    });
    let init_script = format!("window.CT_INIT = {init};");

    let origin = if cfg!(any(target_os = "windows", target_os = "android")) {
        format!("http://{PROTOCOL}.localhost/")
    } else {
        format!("{PROTOCOL}://localhost/")
    };

    let mut web_context = WebContext::new(Some(data_dir.join(WEBVIEW_DIR)));
    let protocol_dir = data_dir.clone();
    let ipc_proxy = event_loop.create_proxy();
    let nav_origin = origin.clone();
    let builder = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_url(format!("{origin}index.html"))
        .with_initialization_script(init_script)
        .with_background_color((bg.r(), bg.g(), bg.b(), 255))
        .with_custom_protocol(PROTOCOL.into(), move |_id, req| serve(&protocol_dir, &req))
        .with_ipc_handler(move |req: Request<String>| {
            let _ = ipc_proxy.send_event(UserEvent::Ipc(req.into_body()));
        })
        // The page never navigates; links open in the browser (`Open`).
        .with_navigation_handler(move |url| url.starts_with(&nav_origin))
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_devtools(cfg!(debug_assertions))
        .with_focused(true);

    #[cfg(not(target_os = "linux"))]
    let webview = builder.build(&window);
    #[cfg(target_os = "linux")]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        match window.default_vbox() {
            Some(vbox) => builder.build_gtk(vbox),
            None => return Err("no GTK container for the web view".into()),
        }
    };
    let webview = webview.map_err(|e| format!("cannot start the web view: {e}"))?;
    let built_ms = started.elapsed().as_millis();

    let mut seq: u64 = 0;
    let mut previous_draft: Option<PathBuf> = None;
    let mut closing: Option<Instant> = None;
    let shown_by = Instant::now() + Duration::from_millis(1500);
    let mut shown = false;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = match closing {
            Some(deadline) => ControlFlow::WaitUntil(deadline),
            None if !shown => ControlFlow::WaitUntil(shown_by),
            None => ControlFlow::Wait,
        };
        let mut exit = false;
        let mut start_close = false;
        match event {
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                if closing.is_some_and(|d| Instant::now() >= d) {
                    tracing::warn!("editor: no final save from the page; closing");
                    exit = true;
                } else if !shown {
                    // The page did not report ready: show it anyway.
                    tracing::warn!("editor: page not ready after 1.5 s; showing anyway");
                    window.set_visible(true);
                    window.set_focus();
                    shown = true;
                    notify_main("shown");
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => start_close = true,
            // The glass follows at full pace only while the note is in use.
            Event::WindowEvent {
                event: WindowEvent::Focused(focused),
                ..
            } => {
                if let Some(feed) = &glass.feed {
                    feed.set_active(focused);
                }
            }
            Event::UserEvent(UserEvent::Command(cmd)) => {
                let (name, arg) = cmd.split_once(' ').unwrap_or((cmd.as_str(), ""));
                match name {
                    "focus" => {
                        window.set_minimized(false);
                        window.set_visible(true);
                        window.set_focus();
                    }
                    "discard" => {
                        // The note was deleted in the popup.
                        notes::remove_drafts(&data_dir, id);
                        exit = true;
                    }
                    "look" => {
                        if let Ok(new) = serde_json::from_str::<EditorLook>(arg) {
                            look = new;
                            glass.set_look(&look);
                            glass.draw(&webview);
                            let vars = look.css_vars();
                            let _ = webview.evaluate_script(&format!("CT.setLook({vars})"));
                            let c = theme::p().surface;
                            window.set_background_color(Some((c.r(), c.g(), c.b(), 255)));
                            window.set_theme(Some(if look.dark {
                                Theme::Dark
                            } else {
                                Theme::Light
                            }));
                        }
                    }
                    _ => {}
                }
            }
            Event::UserEvent(UserEvent::Behind) => {
                if look.glass.is_some() {
                    if glass.take() {
                        glass.set_look(&look);
                        let vars = look.css_vars();
                        let _ = webview.evaluate_script(&format!("CT.setLook({vars})"));
                    }
                    glass.draw(&webview);
                }
            }
            Event::UserEvent(UserEvent::Ipc(body)) => {
                match serde_json::from_str::<PageMsg>(&body) {
                    Ok(PageMsg::Ready) => {
                        if !shown {
                            tracing::info!(
                                "editor: shown {} ms after start (web view built at {} ms)",
                                started.elapsed().as_millis(),
                                built_ms
                            );
                            window.set_visible(true);
                            window.set_focus();
                            shown = true;
                            notify_main("shown");
                        }
                    }
                    Ok(PageMsg::Save {
                        title,
                        text,
                        html,
                        last,
                    }) => {
                        let draft = Draft {
                            id,
                            title,
                            text,
                            html,
                        };
                        if draft != last_saved {
                            seq += 1;
                            match notes::write_draft(&data_dir, &draft, seq) {
                                Ok(path) => {
                                    // Only this editor writes this note's drafts;
                                    // the older one is superseded.
                                    if let Some(old) = previous_draft.replace(path) {
                                        let _ = std::fs::remove_file(old);
                                    }
                                    window.set_title(&window_title(&draft, false));
                                    last_saved = draft;
                                    notify_main(&format!("saved {id}"));
                                    let _ = webview.evaluate_script("CT.saved(true)");
                                }
                                Err(e) => {
                                    tracing::error!("editor: cannot write draft: {e}");
                                    let _ = webview.evaluate_script("CT.saved(false)");
                                }
                            }
                        } else {
                            let _ = webview.evaluate_script("CT.saved(true)");
                        }
                        if last {
                            exit = true;
                        }
                    }
                    Ok(PageMsg::Image { req, data }) => {
                        let reply = match store_image(&data_dir, &data) {
                            Ok(file) => format!(
                                "CT.imageStored({req}, {}, null)",
                                serde_json::Value::from(format!(
                                    "{}{file}",
                                    notes::NOTE_IMAGE_URL_PREFIX
                                ))
                            ),
                            Err(e) => format!(
                                "CT.imageStored({req}, null, {})",
                                serde_json::Value::from(e)
                            ),
                        };
                        let _ = webview.evaluate_script(&reply);
                    }
                    Ok(PageMsg::Open { url }) => {
                        let lower = url.to_ascii_lowercase();
                        if ["http://", "https://", "mailto:"]
                            .iter()
                            .any(|s| lower.starts_with(s))
                            && let Err(e) = crate::platform::shell_open(&url)
                        {
                            tracing::warn!("editor: cannot open link: {e}");
                        }
                    }
                    Ok(PageMsg::Painted) => {
                        glass.drawing = false;
                        if glass.waiting {
                            glass.draw(&webview);
                        }
                    }
                    Ok(PageMsg::Close) => start_close = true,
                    Err(e) => tracing::warn!("editor: bad page message: {e}"),
                }
            }
            _ => {}
        }
        if start_close && closing.is_none() {
            // Ask the page for its last save; `last` ends the process.
            closing = Some(Instant::now() + CLOSE_TIMEOUT);
            *control_flow = ControlFlow::WaitUntil(closing.unwrap_or_else(Instant::now));
            if webview.evaluate_script("CT.flush(true)").is_err() {
                exit = true;
            }
        }
        if exit {
            notify_main(&format!("closed {id}"));
            *control_flow = ControlFlow::Exit;
        }
    });
}

/// Decode an image the page sent (base64) and store it.
fn store_image(data_dir: &Path, data: &str) -> Result<String, String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data.trim())
        .map_err(|e| e.to_string())?;
    if bytes.len() > notes::MAX_NOTE_IMAGE_BYTES {
        return Err(tf(
            "Image is too large (max {0} MB).",
            &[&(notes::MAX_NOTE_IMAGE_BYTES / (1024 * 1024))],
        ));
    }
    notes::store_note_image(data_dir, &bytes).map_err(|e| tf("Could not add the image: {0}", &[&e]))
}

/// One line to the main process. It may have quit; that is fine.
fn notify_main(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn window_title(draft: &Draft, is_new: bool) -> String {
    let title = draft.title.trim();
    let name = if !title.is_empty() {
        title.to_string()
    } else if let Some(line) = draft.text.lines().map(str::trim).find(|l| !l.is_empty()) {
        crate::store::truncate_chars(line, 60)
    } else if is_new {
        t("New note").to_string()
    } else {
        t("Untitled note").to_string()
    };
    format!("{name} — CopyThat")
}

/// The macOS menu bar for the editor: app menu and the standard Edit menu.
#[cfg(target_os = "macos")]
fn mac_menu() -> tray_icon::menu::Menu {
    use tray_icon::menu::{Menu, PredefinedMenuItem as P, Submenu};
    let app = Submenu::new("CopyThat", true);
    let _ = app.append_items(&[&P::hide(None), &P::separator(), &P::close_window(None)]);
    let edit = Submenu::new("Edit", true);
    let _ = edit.append_items(&[
        &P::undo(None),
        &P::redo(None),
        &P::separator(),
        &P::cut(None),
        &P::copy(None),
        &P::paste(None),
        &P::select_all(None),
    ]);
    let window = Submenu::new("Window", true);
    let _ = window.append_items(&[&P::minimize(None), &P::fullscreen(None)]);
    let menu = Menu::new();
    let _ = menu.append_items(&[&app, &edit, &window]);
    menu.init_for_nsapp();
    menu
}

/// Size the window to fit the monitor it opens on (small laptop screens
/// included) and put it in the middle.
fn fit_and_center(window: &tao::window::Window) {
    use tao::dpi::{LogicalPosition, LogicalSize};
    let Some(m) = window
        .current_monitor()
        .or_else(|| window.primary_monitor())
    else {
        return;
    };
    let scale = m.scale_factor();
    let screen: LogicalSize<f64> = m.size().to_logical(scale);
    let origin: LogicalPosition<f64> = m.position().to_logical(scale);
    let w = 880.0_f64.min(screen.width * 0.9);
    // Leave room for the taskbar / dock and the title bar.
    let h = 700.0_f64.min(screen.height * 0.8);
    window.set_inner_size(LogicalSize::new(w, h));
    let outer: LogicalSize<f64> = window.outer_size().to_logical(scale);
    window.set_outer_position(LogicalPosition::new(
        origin.x + ((screen.width - outer.width) / 2.0).max(0.0),
        origin.y + ((screen.height - outer.height) / 2.0 - 24.0).max(0.0),
    ));
}

fn window_icon() -> Option<Icon> {
    let img = crate::icon::decode(crate::icon::ICON_PNG).ok()?;
    Icon::from_rgba(img.pixels, img.width, img.height).ok()
}

/// The `copythat` protocol: the page's three files, the UI font and note
/// images.
fn serve(data_dir: &Path, req: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let path = req.uri().path();
    let (body, kind): (Cow<'static, [u8]>, &str) = match path {
        "/" | "/index.html" => (INDEX_HTML.as_bytes().into(), "text/html; charset=utf-8"),
        "/editor.js" => (
            EDITOR_JS.as_bytes().into(),
            "text/javascript; charset=utf-8",
        ),
        "/editor.css" => (EDITOR_CSS.as_bytes().into(), "text/css; charset=utf-8"),
        "/fonts/Inter-Regular.ttf" => (crate::theme::INTER_REGULAR.into(), "font/ttf"),
        "/fonts/Inter-SemiBold.ttf" => (crate::theme::INTER_SEMIBOLD.into(), "font/ttf"),
        _ => {
            let file = path
                .strip_prefix('/')
                .and_then(|p| p.strip_prefix(notes::NOTE_IMAGE_URL_PREFIX))
                .filter(|f| notes::is_valid_note_image(f));
            match file.and_then(|f| {
                std::fs::read(notes::note_images_dir(data_dir).join(f))
                    .ok()
                    .map(|b| (b, f))
            }) {
                Some((bytes, f)) => (bytes.into(), notes::content_type(f)),
                None => {
                    return Response::builder()
                        .status(StatusCode::NOT_FOUND)
                        .body(Cow::Borrowed(&b""[..]))
                        .unwrap_or_else(|_| Response::new(Cow::Borrowed(&b""[..])));
                }
            }
        }
    };
    Response::builder()
        .header(header::CONTENT_TYPE, kind)
        .body(body)
        .unwrap_or_else(|_| Response::new(Cow::Borrowed(&b""[..])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_strings_are_translatable() {
        for k in EDITOR_KEYS {
            assert!(i18n::KEYS.contains(k), "{k:?} is not in i18n::KEYS");
        }
    }

    #[test]
    fn args_round_trip() {
        let look = EditorLook {
            lang: "de".into(),
            dark: true,
            primary: Some([1, 2, 3]),
            secondary: None,
            corners: CornerStyle::Square,
            glass: Some(40),
            glass_text: None,
        };
        let id = Uuid::new_v4();
        let mut args = vec!["copythat".to_string()];
        args.extend(EditorArgs::to_args(id, Path::new("C:/data dir"), &look));
        let parsed = EditorArgs::parse(&args).unwrap().unwrap();
        assert_eq!(parsed.id, id);
        assert_eq!(parsed.data_dir, PathBuf::from("C:/data dir"));
        assert_eq!(parsed.look, look);
        assert!(EditorArgs::parse(&["copythat".to_string()]).is_none());
        assert!(
            EditorArgs::parse(&["x".into(), NOTE_ARG.into(), "nope".into()])
                .unwrap()
                .is_err()
        );
    }

    #[test]
    fn protocol_serves_page_and_only_valid_images() {
        let dir = tempfile::tempdir().unwrap();
        let get = |p: &str| {
            let req = Request::builder()
                .uri(format!("copythat://localhost{p}"))
                .body(Vec::new())
                .unwrap();
            serve(dir.path(), &req)
        };
        assert_eq!(get("/index.html").status(), StatusCode::OK);
        assert_eq!(get("/editor.js").status(), StatusCode::OK);
        assert_eq!(
            get("/note-images/../notes.json").status(),
            StatusCode::NOT_FOUND
        );
        let png = crate::images::encode_png(&[9, 9, 9, 255], 1, 1).unwrap();
        let file = notes::store_note_image(dir.path(), &png).unwrap();
        let resp = get(&format!("/note-images/{file}"));
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.body().as_ref(), png.as_slice());
    }
}
