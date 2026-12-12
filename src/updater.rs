//! Background update checker: polls GitHub Releases for a newer version and
//! downloads the new exe on request.

use std::sync::{Arc, Mutex};

const REPO: &str = "BharathMuppaneni571/CopyThat";

/// Linux installs (`/usr/bin` from .deb/.rpm, a read-only AppImage mount)
/// can't replace their own binary, so updates go through the release page.
pub const SELF_UPDATE: bool = !cfg!(target_os = "linux");

pub fn releases_page() -> String {
    format!("https://github.com/{REPO}/releases/latest")
}
const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// Largest release asset we accept (the macOS universal binary is ~60 MB).
const MAX_DOWNLOAD_BYTES: u64 = 300 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct ReleaseInfo {
    pub tag: String,
    pub version: String,
    pub asset_url: String,
}

#[derive(Clone, Debug, Default)]
pub struct UpdateState {
    pub available: Option<ReleaseInfo>,
    pub checking: bool,
    pub downloading: bool,
    pub error: Option<String>,
    pub done: bool,
    pub up_to_date: bool,
    /// Where the new version was installed (set with `done`).
    pub installed_exe: Option<std::path::PathBuf>,
}

/// Passed to the new version by "Restart now": it waits for this process
/// to exit instead of quitting as a second instance.
pub const RESTARTED_ARG: &str = "--restarted";

/// Start the installed version; the caller then quits.
pub fn launch_new_version(exe: &std::path::Path) -> Result<(), String> {
    std::process::Command::new(exe)
        .arg(RESTARTED_ARG)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub type SharedState = Arc<Mutex<UpdateState>>;

pub fn new_state() -> SharedState {
    Arc::new(Mutex::new(UpdateState::default()))
}

/// Spawn a background thread that checks GitHub for a newer release.
pub fn check_in_background(state: SharedState, ctx: eframe::egui::Context) {
    {
        let mut s = state.lock().unwrap();
        if s.checking {
            return;
        }
        s.checking = true;
        s.error = None;
    }
    std::thread::Builder::new()
        .name("update-check".into())
        .spawn(move || {
            let result = check_latest();
            let mut s = state.lock().unwrap();
            s.checking = false;
            match result {
                Ok(Some(info)) => {
                    tracing::info!("update available: {} → {}", CURRENT, info.version);
                    s.available = Some(info);
                }
                Ok(None) => {
                    tracing::info!("already on the latest version ({CURRENT})");
                    s.up_to_date = true;
                }
                Err(e) => {
                    tracing::warn!("update check failed: {e}");
                    s.error = Some(e);
                }
            }
            ctx.request_repaint();
        })
        .ok();
}

/// Download the release asset and replace the running exe.
pub fn download_and_replace(state: SharedState, ctx: eframe::egui::Context) {
    let info = {
        let mut s = state.lock().unwrap();
        let Some(info) = s.available.clone() else {
            return;
        };
        if s.downloading {
            return;
        }
        s.downloading = true;
        s.error = None;
        info
    };
    std::thread::Builder::new()
        .name("update-download".into())
        .spawn(move || {
            let result = do_replace(&info);
            let mut s = state.lock().unwrap();
            s.downloading = false;
            match result {
                Ok(exe) => {
                    tracing::info!("update downloaded: {}", info.version);
                    s.done = true;
                    s.installed_exe = Some(exe);
                }
                Err(e) => {
                    tracing::error!("update download failed: {e}");
                    s.error = Some(e);
                }
            }
            ctx.request_repaint();
        })
        .ok();
}

fn check_latest() -> Result<Option<ReleaseInfo>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let resp = agent()
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "CopyThat-Updater")
        .call();
    let mut resp = match resp {
        Ok(r) => r,
        Err(ureq::Error::StatusCode(code)) => {
            // 404 = no releases yet, 403 = rate limited — not errors worth showing.
            if code == 404 || code == 403 {
                return Ok(None);
            }
            return Err(format!("HTTP {code}"));
        }
        Err(e) => return Err(e.to_string()),
    };
    let body: String = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let tag = v["tag_name"]
        .as_str()
        .ok_or("missing tag_name")?
        .to_string();
    let version = tag.strip_prefix('v').unwrap_or(&tag).to_string();

    if !is_newer(&version, CURRENT) {
        return Ok(None);
    }

    // Find the platform-appropriate asset.
    let assets = v["assets"].as_array().ok_or("missing assets")?;
    let asset = assets
        .iter()
        .find(|a| a["name"].as_str().is_some_and(|n| is_platform_asset(n)))
        .ok_or("no matching asset for this platform in the release")?;
    let asset_url = asset["browser_download_url"]
        .as_str()
        .ok_or("missing download URL")?
        .to_string();

    Ok(Some(ReleaseInfo {
        tag,
        version,
        asset_url,
    }))
}

/// True if `name` is the right asset for the current platform.
fn is_platform_asset(name: &str) -> bool {
    let name_lower = name.to_lowercase();
    #[cfg(target_os = "windows")]
    {
        name_lower.ends_with(".exe")
    }
    #[cfg(target_os = "linux")]
    {
        name_lower.contains("linux")
            && (name_lower.ends_with(".appimage") || !name_lower.contains('.'))
    }
    // The bare universal binary; it replaces Contents/MacOS/copythat in place.
    #[cfg(target_os = "macos")]
    {
        name_lower.contains("macos") && !name_lower.contains('.')
    }
}

/// Returns the path the new version now lives at.
fn do_replace(info: &ReleaseInfo) -> Result<std::path::PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("cannot find exe directory")?;
    let (new_name, old_name) = if cfg!(target_os = "windows") {
        ("copythat_new.exe", "copythat_old.exe")
    } else {
        ("copythat_new", "copythat_old")
    };
    let new_path = dir.join(new_name);
    let old_path = dir.join(old_name);

    // Download to a temp file next to the current exe.
    let bytes = download(&info.asset_url)?;
    std::fs::write(&new_path, &bytes).map_err(|e| e.to_string())?;

    // On Linux and macOS, make the downloaded binary executable.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&new_path, perms).map_err(|e| e.to_string())?;
    }

    // Rotate: current → old, new → current.
    let _ = std::fs::remove_file(&old_path);
    std::fs::rename(&exe, &old_path).map_err(|e| format!("rename current exe: {e}"))?;
    std::fs::rename(&new_path, &exe).map_err(|e| {
        // Try to restore.
        let _ = std::fs::rename(&old_path, &exe);
        format!("rename new exe: {e}")
    })?;

    Ok(exe)
}

/// HTTP client that trusts the operating system's certificate store, like
/// a browser does. ureq's built-in root list alone fails ("invalid peer
/// certificate: UnknownIssuer") behind antivirus HTTPS scanning, company
/// proxies and other TLS inspection that installs its own root certificate.
fn agent() -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig};
    ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .new_agent()
}

/// Fetch a release asset. ureq caps bodies at 10 MB by default; the app is
/// several times that, so the limit is raised explicitly.
fn download(url: &str) -> Result<Vec<u8>, String> {
    agent()
        .get(url)
        .header("User-Agent", "CopyThat-Updater")
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .with_config()
        .limit(MAX_DOWNLOAD_BYTES)
        .read_to_vec()
        .map_err(|e| e.to_string())
}

/// True if `new` is a strictly higher semver than `current`.
fn is_newer(new: &str, current: &str) -> bool {
    let parse = |s: &str| -> Option<(u32, u32, u32)> {
        let mut parts = s.split('.');
        Some((
            parts.next()?.parse().ok()?,
            parts.next()?.parse().ok()?,
            parts.next()?.parse().ok()?,
        ))
    };
    match (parse(new), parse(current)) {
        (Some(n), Some(c)) => n > c,
        _ => false,
    }
}

/// Path to delete on next start (the old exe left behind after update).
pub fn cleanup_old_exe() {
    if let Ok(exe) = std::env::current_exe() {
        let old_name = if cfg!(target_os = "windows") {
            "copythat_old.exe"
        } else {
            "copythat_old"
        };
        let old = exe.with_file_name(old_name);
        if old.exists() {
            let _ = std::fs::remove_file(&old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison() {
        assert!(is_newer("1.0.0", "0.0.1"));
        assert!(is_newer("0.1.0", "0.0.1"));
        assert!(is_newer("0.0.2", "0.0.1"));
        assert!(!is_newer("0.0.1", "0.0.1"));
        assert!(!is_newer("0.0.0", "0.0.1"));
    }

    /// Network test (run with `--ignored`): a real release asset, well over
    /// ureq's default 10 MB body limit, downloads in full.
    #[test]
    #[ignore]
    fn downloads_full_size_release_asset() {
        let url =
            format!("https://github.com/{REPO}/releases/download/v0.0.3/copythat-windows-x64.exe");
        let bytes = download(&url).unwrap();
        assert!(bytes.len() > 10 * 1024 * 1024, "got {} bytes", bytes.len());
        assert_eq!(&bytes[..2], b"MZ");
    }
}
