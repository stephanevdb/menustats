// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod alerts;
mod cleanup;
mod fmt;
mod icon;
mod kit;
mod monitor;
mod netinfo;
mod pdh;
mod prefs;
mod shared;
mod system;
mod taskbar;
mod tray;
mod ui;
mod updater;
mod widget;
mod winapi;

use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use shared::{Panel, Shared};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW;

/// How many times a failed start relaunches itself before giving up.
const MAX_RETRIES: u32 = 5;

/// Appends a line to %APPDATA%\MenuStats\menustats.log, keeping the file small.
pub fn log(message: &str) {
    use std::io::Write;
    let Some(dir) = std::env::var_os("APPDATA").map(|d| std::path::PathBuf::from(d).join("MenuStats")) else { return };
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("menustats.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 256 * 1024) {
        let _ = std::fs::remove_file(&path);
    }
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{secs}] {message}");
    }
}

fn main() {
    std::panic::set_hook(Box::new(|info| log(&format!("panic: {info}"))));
    let args: Vec<String> = std::env::args().collect();
    let autostart = args.iter().any(|a| a == "--autostart");
    let retry: u32 = args.iter().position(|a| a == "--retry").and_then(|i| args.get(i + 1)).and_then(|n| n.parse().ok()).unwrap_or(0);

    // Run from the install folder, so updates and the sign-in task have a fixed place.
    if updater::relocate(&args) {
        return;
    }
    // After an update or a move the previous copy is still quitting; give it a few seconds.
    let handoff = args.iter().any(|a| a == "--updated");

    // One copy at a time; a second launch just exits.
    let mut tries = 0;
    let mutex = loop {
        let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, w!("Local\\MenuStatsSingleInstance")) };
        if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
            break mutex;
        }
        unsafe { CloseHandle(mutex) };
        tries += 1;
        if !handoff || tries > 40 {
            return;
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    updater::clean_up();

    if autostart {
        wait_for_desktop();
    }
    // Keep the sign-in task pointing at this copy (and move old Run-key entries to it).
    if !cfg!(debug_assertions) {
        std::thread::spawn(winapi::migrate_autostart);
    }

    if let Err(error) = run() {
        log(&format!("start failed (attempt {}): {error}", retry + 1));
        if retry < MAX_RETRIES {
            // winit can only start once per process, so try again in a fresh one.
            unsafe { CloseHandle(mutex) };
            std::thread::sleep(Duration::from_secs(5));
            if let Ok(exe) = std::env::current_exe() {
                let mut command = std::process::Command::new(exe);
                if autostart {
                    command.arg("--autostart");
                }
                let _ = command.args(["--retry", &(retry + 1).to_string()]).spawn();
            }
        }
    }
}

/// At sign-in Windows starts apps before the taskbar and graphics are ready. Wait for the
/// taskbar (up to two minutes), then a few seconds more for the shell to settle.
fn wait_for_desktop() {
    let start = Instant::now();
    while unsafe { FindWindowW(w!("Shell_TrayWnd"), std::ptr::null()) }.is_null() && start.elapsed() < Duration::from_secs(120) {
        std::thread::sleep(Duration::from_millis(500));
    }
    std::thread::sleep(Duration::from_secs(3));
}

fn run() -> eframe::Result {
    let shared = Arc::new(Shared::new(prefs::Prefs::load()));
    updater::start(shared.clone());
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("MenuStats")
            .with_inner_size([664.0, 700.0])
            .with_decorations(false)
            .with_resizable(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_visible(false),
        ..Default::default()
    };

    eframe::run_native(
        "MenuStats",
        options,
        Box::new(move |cc| {
            let hwnd = match cc.window_handle()?.as_raw() {
                RawWindowHandle::Win32(handle) => handle.hwnd.get() as usize,
                _ => 0,
            };
            winapi::round_corners(hwnd);
            let _ = shared.panel.set(Panel { hwnd, ctx: cc.egui_ctx.clone() });
            tray::spawn(shared.clone());
            Ok(Box::new(ui::App::new(shared.clone(), &cc.egui_ctx)))
        }),
    )
}
