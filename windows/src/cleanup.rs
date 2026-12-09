//! The Cleanup tab's data: what can be freed and how. Sizes are measured on a worker thread.

use crate::system;
use std::os::windows::fs::MetadataExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::Shell::*;

#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    EmptyRecycleBin,
    /// Delete what's inside the folders; files in use are skipped.
    DeleteContents,
    /// Send what's inside the folders to the Recycle Bin.
    RecycleContents,
}

#[derive(Clone)]
pub struct Item {
    pub title: String,
    pub subtitle: String,
    pub paths: Vec<PathBuf>,
    pub size: u64,
    pub action: Action,
}

#[derive(Clone)]
pub struct DockerUsage {
    pub kind: String,
    pub count: String,
    pub reclaimable: u64,
    pub total: String,
}

#[derive(Clone)]
pub struct App {
    pub name: String,
    pub size: u64,
    pub last_used: Option<SystemTime>,
    pub installed: Option<String>,
    pub uninstall: String,
}

#[derive(Clone)]
pub struct SpaceEntry {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub is_dir: bool,
}

#[derive(Clone, Default)]
pub struct State {
    pub scanning: bool,
    pub general: Vec<Item>,
    pub developer: Vec<Item>,
    /// None: Docker isn't running.
    pub docker: Option<Vec<DockerUsage>>,
    pub apps: Vec<App>,
    pub space_root: Option<PathBuf>,
    pub space: Vec<SpaceEntry>,
    pub space_scanning: bool,
    pub busy: Vec<String>,
}

pub type Shared = Arc<Mutex<State>>;

fn env(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).unwrap_or_default())
}

fn home() -> PathBuf {
    env("USERPROFILE")
}

/// Total size of a file or folder, not following links.
pub fn size_of(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return 0 };
    // FILE_ATTRIBUTE_REPARSE_POINT: junctions and symlinks would double count or loop.
    if meta.file_attributes() & 0x400 != 0 {
        return 0;
    }
    if !meta.is_dir() {
        return meta.len();
    }
    let mut total = 0;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if meta.file_attributes() & 0x400 != 0 {
                continue;
            }
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                total += meta.len();
            }
        }
    }
    total
}

fn recycle_bin_size() -> u64 {
    let mut info: SHQUERYRBINFO = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHQUERYRBINFO>() as u32;
    if unsafe { SHQueryRecycleBinW(std::ptr::null(), &mut info) } == 0 {
        info.i64Size as u64
    } else {
        0
    }
}

fn existing(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    paths.into_iter().filter(|p| p.exists()).collect()
}

/// Cache folders of Chromium browsers and Firefox, per profile.
fn browser_caches() -> Vec<PathBuf> {
    let local = env("LOCALAPPDATA");
    let mut out = Vec::new();
    for browser in ["Google\\Chrome", "Microsoft\\Edge", "BraveSoftware\\Brave-Browser", "Vivaldi"] {
        let data = local.join(browser).join("User Data");
        let Ok(profiles) = std::fs::read_dir(&data) else { continue };
        for profile in profiles.flatten() {
            for cache in ["Cache", "Code Cache", "GPUCache", "Service Worker\\CacheStorage"] {
                let p = profile.path().join(cache);
                if p.exists() {
                    out.push(p);
                }
            }
        }
    }
    if let Ok(profiles) = std::fs::read_dir(local.join("Mozilla\\Firefox\\Profiles")) {
        for profile in profiles.flatten() {
            let p = profile.path().join("cache2");
            if p.exists() {
                out.push(p);
            }
        }
    }
    out
}

fn general_items() -> Vec<Item> {
    let local = env("LOCALAPPDATA");
    let mut items = vec![Item {
        title: "Recycle Bin".into(),
        subtitle: "Permanently deleted".into(),
        paths: vec![],
        size: recycle_bin_size(),
        action: Action::EmptyRecycleBin,
    }];
    let mut add = |title: &str, subtitle: &str, paths: Vec<PathBuf>, action: Action| {
        let paths = existing(paths);
        if paths.is_empty() {
            return;
        }
        let size = paths.iter().map(|p| size_of(p)).sum();
        items.push(Item { title: title.into(), subtitle: subtitle.into(), paths, size, action });
    };
    add("Temporary files", "Left behind by apps and installers", vec![env("TEMP")], Action::DeleteContents);
    add("Browser caches", "Rebuilt by browsers as needed", browser_caches(), Action::DeleteContents);
    add(
        "Logs",
        "Old crash dumps and error reports",
        vec![local.join("CrashDumps"), local.join("Microsoft\\Windows\\WER\\ReportArchive"), local.join("Microsoft\\Windows\\WER\\ReportQueue")],
        Action::DeleteContents,
    );
    add("Downloads", "Moved to Recycle Bin, restorable", vec![home().join("Downloads")], Action::RecycleContents);
    items
}

fn developer_items() -> Vec<Item> {
    let local = env("LOCALAPPDATA");
    let h = home();
    let caches: Vec<(&str, PathBuf)> = vec![
        ("npm", local.join("npm-cache")),
        ("pnpm", local.join("pnpm\\store")),
        ("Yarn", local.join("Yarn\\Cache")),
        ("Bun", h.join(".bun\\install\\cache")),
        ("pip", local.join("pip\\Cache")),
        ("uv", local.join("uv\\cache")),
        ("Cargo", h.join(".cargo\\registry")),
        ("NuGet", h.join(".nuget\\packages")),
        ("Gradle", h.join(".gradle\\caches")),
        ("Maven", h.join(".m2\\repository")),
        ("Go build cache", local.join("go-build")),
    ];
    caches
        .into_iter()
        .filter(|(_, p)| p.exists())
        .map(|(title, path)| Item {
            title: title.into(),
            subtitle: path.to_string_lossy().replace(&h.to_string_lossy().to_string(), "~"),
            size: size_of(&path),
            paths: vec![path],
            action: Action::DeleteContents,
        })
        .filter(|i| i.size > 0)
        .collect()
}

/// Parses "392.2MB (12%)" or "1.06GB".
fn parse_docker_size(text: &str) -> u64 {
    let number: String = text.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let value: f64 = number.parse().unwrap_or(0.0);
    let unit = text[number.len()..].trim_start().to_ascii_uppercase();
    let factor = if unit.starts_with("TB") {
        1e12
    } else if unit.starts_with("GB") {
        1e9
    } else if unit.starts_with("MB") {
        1e6
    } else if unit.starts_with("KB") || unit.starts_with("KB") {
        1e3
    } else {
        1.0
    };
    (value * factor) as u64
}

fn docker_usage() -> Option<Vec<DockerUsage>> {
    let text = system::run("docker", &["system", "df", "--format", "{{.Type}}\t{{.TotalCount}}\t{{.Size}}\t{{.Reclaimable}}"])?;
    Some(
        text.lines()
            .filter_map(|l| {
                let mut p = l.split('\t');
                Some(DockerUsage {
                    kind: p.next()?.into(),
                    count: p.next()?.into(),
                    total: p.next()?.into(),
                    reclaimable: parse_docker_size(p.next()?),
                })
            })
            .collect(),
    )
}

pub fn docker_prune(kind: &str) {
    let args: &[&str] = match kind {
        "Images" => &["image", "prune", "-a", "-f"],
        "Containers" => &["container", "prune", "-f"],
        "Local Volumes" => &["volume", "prune", "-a", "-f"],
        "Build Cache" => &["builder", "prune", "-a", "-f"],
        _ => return,
    };
    let _ = system::run("docker", args);
}

fn rot13(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'a'..='z' => (((c as u8 - b'a') + 13) % 26 + b'a') as char,
            'A'..='Z' => (((c as u8 - b'A') + 13) % 26 + b'A') as char,
            _ => c,
        })
        .collect()
}

/// When each program was last started from the Start menu, taskbar or Explorer, from the
/// UserAssist history Windows keeps per user. Paths are lowercase.
fn user_assist() -> Vec<(String, SystemTime)> {
    let mut out = Vec::new();
    let known = [
        ("{6D809377-6AF0-444B-8957-A3773F02200E}", env("ProgramFiles")),
        ("{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}", env("ProgramFiles(x86)")),
        ("{F38BF404-1D43-42F2-9305-67DE0B28FC23}", env("windir")),
        ("{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}", env("windir").join("System32")),
    ];
    let key: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\UserAssist\\{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}\\Count\0".encode_utf16().collect();
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return out;
        }
        let mut index = 0;
        loop {
            let mut name = vec![0u16; 1024];
            let mut name_len = name.len() as u32;
            let mut data = vec![0u8; 128];
            let mut data_len = data.len() as u32;
            let status = RegEnumValueW(hkey, index, name.as_mut_ptr(), &mut name_len, std::ptr::null(), std::ptr::null_mut(), data.as_mut_ptr(), &mut data_len);
            index += 1;
            if status == 259 {
                break; // ERROR_NO_MORE_ITEMS
            }
            if status != 0 || data_len < 68 {
                continue;
            }
            let mut path = rot13(&String::from_utf16_lossy(&name[..name_len as usize]));
            for (guid, folder) in &known {
                if let Some(rest) = path.strip_prefix(guid) {
                    path = format!("{}{}", folder.to_string_lossy(), rest);
                }
            }
            let filetime = u64::from_le_bytes(data[60..68].try_into().unwrap());
            if filetime == 0 {
                continue;
            }
            // FILETIME counts 100 ns since 1601.
            let unix = filetime / 10_000_000;
            if unix < 11_644_473_600 {
                continue;
            }
            let time = SystemTime::UNIX_EPOCH + Duration::from_secs(unix - 11_644_473_600);
            out.push((path.to_lowercase(), time));
        }
        RegCloseKey(hkey);
    }
    out
}

fn installed_apps(unused_days: u32) -> Vec<App> {
    let usage = user_assist();
    let mut apps: Vec<App> = Vec::new();
    let roots = [
        (HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (HKEY_LOCAL_MACHINE, "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
        (HKEY_CURRENT_USER, "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
    ];
    for (root, base) in roots {
        let wide: Vec<u16> = format!("{base}\0").encode_utf16().collect();
        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(root, wide.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
                continue;
            }
            let mut index = 0;
            loop {
                let mut name = vec![0u16; 512];
                let mut len = name.len() as u32;
                let status = RegEnumKeyExW(hkey, index, name.as_mut_ptr(), &mut len, std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
                index += 1;
                if status != 0 {
                    break;
                }
                let sub = format!("{base}\\{}", String::from_utf16_lossy(&name[..len as usize]));
                let Some(display) = system::reg_string(root, &sub, "DisplayName") else { continue };
                if system::reg_u64(root, &sub, "SystemComponent") == Some(1) || system::reg_string(root, &sub, "ParentKeyName").is_some() {
                    continue;
                }
                let Some(uninstall) = system::reg_string(root, &sub, "UninstallString") else { continue };
                let location = system::reg_string(root, &sub, "InstallLocation").unwrap_or_default().trim_matches('"').trim_end_matches('\\').to_lowercase();
                let size_kb = system::reg_u64(root, &sub, "EstimatedSize").unwrap_or(0);
                let installed = system::reg_string(root, &sub, "InstallDate");
                let last_used = (!location.is_empty())
                    .then(|| usage.iter().filter(|(p, _)| p.starts_with(&location)).map(|(_, t)| *t).max())
                    .flatten();
                if apps.iter().any(|a| a.name == display) {
                    continue;
                }
                apps.push(App { name: display, size: size_kb * 1024, last_used, installed, uninstall });
            }
            RegCloseKey(hkey);
        }
    }
    let cutoff = SystemTime::now() - Duration::from_secs(unused_days as u64 * 86_400);
    apps.retain(|a| match a.last_used {
        Some(t) => t < cutoff,
        // Never started from Start/Explorer: only count it if it was installed before the cutoff.
        None => a.installed.as_deref().and_then(install_date).is_some_and(|t| t < cutoff),
    });
    apps.retain(|a| a.size > 0);
    apps.sort_by(|a, b| b.size.cmp(&a.size));
    apps
}

/// "20240317" → that day.
fn install_date(text: &str) -> Option<SystemTime> {
    let (y, m, d): (i64, i64, i64) = (text.get(..4)?.parse().ok()?, text.get(4..6)?.parse().ok()?, text.get(6..8)?.parse().ok()?);
    // Days from 1970-01-01 to y-m-d (proleptic Gregorian).
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    (days > 0).then(|| SystemTime::UNIX_EPOCH + Duration::from_secs(days as u64 * 86_400))
}

pub fn uninstall(app: &App) {
    let _ = std::process::Command::new("cmd").arg("/C").raw_arg(&app.uninstall).creation_flags(crate::netinfo::CREATE_NO_WINDOW).spawn();
}

/// Measures everything; runs on a worker thread.
pub fn scan(state: Shared, unused_days: u32) {
    {
        let mut s = state.lock().unwrap();
        if s.scanning {
            return;
        }
        s.scanning = true;
    }
    std::thread::spawn(move || {
        let general = general_items();
        state.lock().unwrap().general = general;
        let developer = developer_items();
        state.lock().unwrap().developer = developer;
        let docker = docker_usage();
        state.lock().unwrap().docker = docker;
        let apps = installed_apps(unused_days);
        let mut s = state.lock().unwrap();
        s.apps = apps;
        s.scanning = false;
    });
}

pub fn perform(state: Shared, item: Item, unused_days: u32) {
    state.lock().unwrap().busy.push(item.title.clone());
    std::thread::spawn(move || {
        match item.action {
            Action::EmptyRecycleBin => unsafe {
                SHEmptyRecycleBinW(std::ptr::null_mut(), std::ptr::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND);
            },
            Action::DeleteContents => {
                for dir in &item.paths {
                    if let Ok(entries) = std::fs::read_dir(dir) {
                        for e in entries.flatten() {
                            let p = e.path();
                            let _ = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
                        }
                    }
                }
            }
            Action::RecycleContents => {
                for dir in &item.paths {
                    if let Ok(entries) = std::fs::read_dir(dir) {
                        for e in entries.flatten() {
                            recycle(&e.path());
                        }
                    }
                }
            }
        }
        state.lock().unwrap().busy.retain(|b| b != &item.title);
        let general = general_items();
        let developer = developer_items();
        let mut s = state.lock().unwrap();
        s.general = general;
        s.developer = developer;
        let _ = unused_days;
    });
}

pub fn prune_docker(state: Shared, kind: String) {
    state.lock().unwrap().busy.push(kind.clone());
    std::thread::spawn(move || {
        docker_prune(&kind);
        let docker = docker_usage();
        let mut s = state.lock().unwrap();
        s.docker = docker;
        s.busy.retain(|b| b != &kind);
    });
}

/// Sends a file or folder to the Recycle Bin.
fn recycle(path: &Path) {
    let mut from: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().collect();
    from.extend([0, 0]); // double-null terminated list
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.wFunc = FO_DELETE;
    op.pFrom = from.as_ptr();
    op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI) as u16;
    unsafe { SHFileOperationW(&mut op) };
}

/// Sizes of a folder's direct children, largest first.
pub fn scan_space(state: Shared, root: PathBuf) {
    {
        let mut s = state.lock().unwrap();
        s.space_root = Some(root.clone());
        s.space.clear();
        s.space_scanning = true;
    }
    std::thread::spawn(move || {
        let mut entries: Vec<SpaceEntry> = std::fs::read_dir(&root)
            .map(|rd| {
                rd.flatten()
                    .map(|e| {
                        let path = e.path();
                        let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                        SpaceEntry { name: e.file_name().to_string_lossy().to_string(), size: 0, is_dir, path }
                    })
                    .collect()
            })
            .unwrap_or_default();
        for entry in entries.iter_mut() {
            entry.size = size_of(&entry.path);
            // Show progress as folders finish.
            let mut s = state.lock().unwrap();
            if s.space_root.as_ref() != Some(&root) {
                return;
            }
            s.space = entries_snapshot(&s.space, entry);
        }
        let mut s = state.lock().unwrap();
        if s.space_root.as_ref() == Some(&root) {
            entries.sort_by(|a, b| b.size.cmp(&a.size));
            entries.retain(|e| e.size > 0);
            s.space = entries;
            s.space_scanning = false;
        }
    });
}

fn entries_snapshot(current: &[SpaceEntry], done: &SpaceEntry) -> Vec<SpaceEntry> {
    let mut v = current.to_vec();
    if done.size > 0 {
        v.push(done.clone());
    }
    v.sort_by(|a, b| b.size.cmp(&a.size));
    v
}

pub fn open_in_explorer(path: &Path) {
    let _ = std::process::Command::new("explorer.exe").arg(path).spawn();
}

pub fn open_storage_settings() {
    let _ = std::process::Command::new("cmd").args(["/C", "start", "", "ms-settings:storagesense"]).creation_flags(crate::netinfo::CREATE_NO_WINDOW).spawn();
}
