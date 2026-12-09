//! Checks GitHub for a newer release with a Windows build, and installs it by swapping the
//! running executable (Windows allows renaming a running .exe) and restarting.

use crate::netinfo::CREATE_NO_WINDOW;
use crate::shared::Shared;
use sha2::{Digest, Sha256};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

const REPO: &str = "stephanevdb/menustats";
/// The release asset the GitHub Actions workflow attaches.
pub const ASSET: &str = "MenuStats-windows-x64.exe";
const CHECK_EVERY: Duration = Duration::from_secs(6 * 3600);

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[derive(Clone, PartialEq)]
pub enum State {
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Updating,
    Failed(String),
}

#[derive(Clone, PartialEq)]
pub struct Release {
    pub version: String,
    url: String,
    sha256: Option<String>,
}

/// "1.0.10" > "1.0.9": compares the numbers, not the text.
fn newer(candidate: &str, current: &str) -> bool {
    let parse = |v: &str| -> Vec<u64> { v.trim_start_matches('v').split('.').map(|p| p.parse().unwrap_or(0)).collect() };
    parse(candidate) > parse(current)
}

fn latest_release() -> Result<Option<Release>, String> {
    // Debug builds can be pointed at a local file to test installing an update.
    if cfg!(debug_assertions) {
        if let Ok(url) = std::env::var("MENUSTATS_TEST_UPDATE_URL") {
            return Ok(Some(Release { version: "9.9.9".into(), url, sha256: std::env::var("MENUSTATS_TEST_UPDATE_SHA256").ok() }));
        }
    }
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let output = Command::new("curl.exe")
        .args(["-s", "-L", "--max-time", "20", "-H", "Accept: application/vnd.github+json", "-H", "User-Agent: MenuStats-Windows", &url])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("couldn't run curl: {e}"))?;
    if !output.status.success() {
        return Err("couldn't reach GitHub".into());
    }
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).map_err(|_| "unexpected reply from GitHub".to_string())?;
    let Some(tag) = json["tag_name"].as_str() else {
        return Err(json["message"].as_str().unwrap_or("no releases found").to_string());
    };
    let version = tag.trim_start_matches('v').to_string();
    if !newer(&version, current_version()) {
        return Ok(None);
    }
    // A newer release without a Windows build (Mac-only) isn't an update for us.
    let asset = json["assets"].as_array().and_then(|assets| assets.iter().find(|a| a["name"].as_str() == Some(ASSET)));
    Ok(asset.and_then(|a| {
        Some(Release {
            version,
            url: a["browser_download_url"].as_str()?.to_string(),
            sha256: a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).map(|d| d.to_lowercase()),
        })
    }))
}

/// Checks now, on a worker thread. With `install`, a found update is installed at once.
pub fn check(shared: Arc<Shared>, install: bool) {
    {
        let mut state = shared.update.lock().unwrap();
        if matches!(*state, State::Checking | State::Updating) {
            return;
        }
        *state = State::Checking;
    }
    shared.repaint();
    std::thread::spawn(move || {
        let result = latest_release();
        *shared.update_checked.lock().unwrap() = Some(Instant::now());
        match result {
            // Already installed this version once and it still isn't running: the download
            // reports an older version, so installing it again would restart forever.
            Ok(Some(release)) if install && shared.prefs().update_attempted.as_deref() == Some(release.version.as_str()) => {
                crate::log(&format!("not reinstalling {}: the last install of it didn't take", release.version));
                *shared.update.lock().unwrap() = State::Failed(format!("updating to {} didn't take effect", release.version));
            }
            Ok(Some(release)) if install => self::install(shared.clone(), release),
            Ok(Some(release)) => *shared.update.lock().unwrap() = State::Available(release),
            Ok(None) => *shared.update.lock().unwrap() = State::UpToDate,
            Err(e) => {
                crate::log(&format!("update check failed: {e}"));
                *shared.update.lock().unwrap() = State::Failed(e);
            }
        }
        shared.repaint();
    });
}

/// Downloads, verifies and swaps in the new build, then restarts into it.
pub fn install(shared: Arc<Shared>, release: Release) {
    *shared.update.lock().unwrap() = State::Updating;
    shared.repaint();
    match download_and_swap(&release) {
        Ok(()) => {
            crate::log(&format!("updated to {}", release.version));
            // Remembered so a build that doesn't report the new version isn't installed again.
            {
                let mut prefs = shared.prefs.lock().unwrap();
                prefs.update_attempted = Some(release.version.clone());
                prefs.save();
            }
            if let Ok(exe) = std::env::current_exe() {
                let _ = Command::new(exe).arg("--updated").spawn();
            }
            crate::tray::quit();
        }
        Err(e) => {
            crate::log(&format!("update to {} failed: {e}", release.version));
            *shared.update.lock().unwrap() = State::Failed(e);
            shared.repaint();
        }
    }
}

fn download_and_swap(release: &Release) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("no install folder")?;
    let download = dir.join("MenuStats.download");
    let status = Command::new("curl.exe")
        .args(["-s", "-L", "--fail", "--max-time", "300", "-H", "User-Agent: MenuStats-Windows", "-o"])
        .arg(&download)
        .arg(&release.url)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| format!("couldn't run curl: {e}"))?;
    if !status.success() {
        let _ = std::fs::remove_file(&download);
        return Err("download failed".into());
    }
    let bytes = std::fs::read(&download).map_err(|e| e.to_string())?;
    // A Windows program starts with "MZ"; anything else is an error page or a broken file.
    let valid = bytes.len() > 100_000 && bytes.starts_with(b"MZ");
    let digest_ok = release.sha256.as_ref().is_none_or(|expected| {
        let actual: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        &actual == expected
    });
    if !valid || !digest_ok {
        let _ = std::fs::remove_file(&download);
        return Err(if valid { "download didn't match its checksum".into() } else { "download isn't a Windows program".into() });
    }
    // Move the running exe aside, put the new one in its place; roll back if that fails.
    let old = old_path(&exe);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).map_err(|e| format!("couldn't replace the app: {e}"))?;
    if let Err(e) = std::fs::rename(&download, &exe) {
        let _ = std::fs::rename(&old, &exe);
        return Err(format!("couldn't install the update: {e}"));
    }
    Ok(())
}

fn old_path(exe: &Path) -> PathBuf {
    exe.with_extension("old.exe")
}

/// Removes the previous version left behind by an update.
pub fn clean_up() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(old_path(&exe));
        if let Some(dir) = exe.parent() {
            let _ = std::fs::remove_file(dir.join("MenuStats.download"));
        }
    }
}

/// Checks shortly after launch and then every 6 hours, while automatic checks are on.
pub fn start(shared: Arc<Shared>) {
    // An update that did take effect no longer needs remembering.
    {
        let mut prefs = shared.prefs.lock().unwrap();
        if prefs.update_attempted.as_deref().is_some_and(|v| !newer(v, current_version())) {
            prefs.update_attempted = None;
            prefs.save();
        }
    }
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(15));
        loop {
            let prefs = shared.prefs();
            if prefs.check_updates {
                check(shared.clone(), prefs.install_updates);
            }
            std::thread::sleep(CHECK_EVERY);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::newer;

    #[test]
    fn compares_versions_numerically() {
        assert!(newer("1.0.10", "1.0.9"));
        assert!(newer("v1.1.0", "1.0.4"));
        assert!(!newer("1.0.4", "1.0.4"));
        assert!(!newer("1.0.3", "1.0.4"));
    }
}

/// Where MenuStats lives, so updates and the sign-in task have one fixed place:
/// %LOCALAPPDATA%\Programs\MenuStats\MenuStats.exe.
pub fn install_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Programs").join("MenuStats").join("MenuStats.exe"))
}

/// When started from anywhere else (a download, a build folder), copies itself to the
/// install folder and restarts from there. Returns true when this copy should exit.
/// Debug builds are left alone so development runs stay where they are.
pub fn relocate(args: &[String]) -> bool {
    if cfg!(debug_assertions) {
        return false;
    }
    let (Ok(exe), Some(target)) = (std::env::current_exe(), install_path()) else { return false };
    let same = |a: &Path, b: &Path| {
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        canon(a).to_string_lossy().eq_ignore_ascii_case(&canon(b).to_string_lossy())
    };
    if same(&exe, &target) {
        return false;
    }
    if let Some(dir) = target.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = std::fs::copy(&exe, &target) {
        // Keep running from here rather than not at all.
        crate::log(&format!("couldn't install to {}: {e}", target.display()));
        return false;
    }
    let mut command = Command::new(&target);
    command.arg("--updated");
    if args.iter().any(|a| a == "--autostart") {
        command.arg("--autostart");
    }
    command.spawn().is_ok()
}
