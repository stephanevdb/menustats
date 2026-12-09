//! Small Win32 helpers: panel placement, ending processes and start at sign-in.

use std::os::windows::process::CommandExt;
use crate::shared::Shared;
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId, OpenProcess, TerminateProcess, PROCESS_TERMINATE};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn panel_hwnd(shared: &Shared) -> Option<HWND> {
    shared.panel.get().map(|p| p.hwnd as HWND)
}

pub fn panel_visible(shared: &Shared) -> bool {
    panel_hwnd(shared).is_some_and(|h| unsafe { IsWindowVisible(h) } != 0)
}

pub fn hide_panel(shared: &Shared) {
    if let Some(hwnd) = panel_hwnd(shared) {
        shared.open.store(false, std::sync::atomic::Ordering::Relaxed);
        unsafe { ShowWindow(hwnd, SW_HIDE) };
        shared.mark_hidden();
    }
}

/// Opens the panel in the bottom-right corner of the screen the click came from.
pub fn show_panel(shared: &Shared) {
    let Some(panel) = shared.panel.get() else { return };
    let hwnd = panel.hwnd as HWND;
    unsafe {
        let mut cursor = POINT { x: 0, y: 0 };
        GetCursorPos(&mut cursor);
        let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(monitor, &mut info);
        let work = info.rcWork;

        let mut rect: RECT = std::mem::zeroed();
        GetWindowRect(hwnd, &mut rect);
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        let (x, y) = corner(work, w, h);

        shared.open.store(true, std::sync::atomic::Ordering::Relaxed);
        SetWindowPos(hwnd, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE);
        ShowWindow(hwnd, SW_SHOW);
        force_foreground(hwnd);
    }
    panel.ctx.request_repaint();
}

/// Rounded corners and a shadow on Windows 11; ignored on Windows 10.
pub fn round_corners(hwnd: usize) {
    use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
    let preference = DWMWCP_ROUND;
    unsafe {
        DwmSetWindowAttribute(
            hwnd as HWND,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &preference as *const _ as *const _,
            std::mem::size_of_val(&preference) as u32,
        );
    }
}

/// Height of the work area (screen minus taskbar) the panel is on, in physical pixels.
pub fn work_area_height(shared: &Shared) -> Option<i32> {
    let hwnd = panel_hwnd(shared)?;
    unsafe {
        let mut rect: RECT = std::mem::zeroed();
        GetWindowRect(hwnd, &mut rect);
        let monitor = MonitorFromPoint(POINT { x: rect.left, y: rect.top }, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(monitor, &mut info);
        Some(info.rcWork.bottom - info.rcWork.top)
    }
}

pub fn open(program: &str) {
    let _ = std::process::Command::new(program).spawn();
}

/// Gap between the panel and the screen edges / taskbar, in physical pixels.
const MARGIN: i32 = 12;

/// Top-left of a `w`×`h` panel in the bottom-right corner of `work`.
fn corner(work: RECT, w: i32, h: i32) -> (i32, i32) {
    ((work.right - w - MARGIN).max(work.left), (work.bottom - h - MARGIN).max(work.top))
}

/// Sets the panel's size (physical pixels), keeping it in the bottom-right corner.
/// Does nothing when it is already there at that size, so it never jitters.
pub fn set_panel_size(shared: &Shared, width: i32, height: i32) {
    let Some(hwnd) = panel_hwnd(shared) else { return };
    unsafe {
        let mut rect: RECT = std::mem::zeroed();
        GetWindowRect(hwnd, &mut rect);
        let monitor = MonitorFromPoint(POINT { x: rect.left + 1, y: rect.top + 1 }, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(monitor, &mut info);
        let work = info.rcWork;
        let height = height.min(work.bottom - work.top - 2 * MARGIN);
        let (x, y) = corner(work, width, height);
        if rect.left == x && rect.top == y && rect.right - rect.left == width && rect.bottom - rect.top == height {
            return;
        }
        SetWindowPos(hwnd, std::ptr::null_mut(), x, y, width, height, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

pub fn end_process(pid: u32) -> bool {
    unsafe {
        let handle = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if handle.is_null() {
            return false;
        }
        let ok = TerminateProcess(handle, 1) != 0;
        CloseHandle(handle);
        ok
    }
}

const RUN_KEY: windows_sys::core::PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_VALUE: windows_sys::core::PCWSTR = w!("MenuStats");
const TASK_NAME: &str = "MenuStats";

/// Whether start at sign-in is on, as last checked; menus read this instead of running schtasks.
pub static AUTOSTART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Start at sign-in uses a Task Scheduler logon task: Windows sometimes skips entries in
/// the Run registry key, and a task also lets it start a few seconds after sign-in.
pub fn autostart_enabled() -> bool {
    let on = std::process::Command::new("schtasks")
        .args(["/Query", "/TN", TASK_NAME])
        .creation_flags(crate::netinfo::CREATE_NO_WINDOW)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    AUTOSTART.store(on, Ordering::Relaxed);
    on
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Creates or removes the logon task. Returns whether start at sign-in is now on.
pub fn set_autostart(enabled: bool) -> bool {
    // Older versions used the Run key; it is no longer needed either way.
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE) };
    let schtasks = |args: &[&str]| {
        std::process::Command::new("schtasks")
            .args(args)
            .creation_flags(crate::netinfo::CREATE_NO_WINDOW)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    if !enabled {
        schtasks(&["/Delete", "/TN", TASK_NAME, "/F"]);
        return autostart_enabled();
    }
    // Always the installed copy when there is one, never a build folder or a download.
    let installed = crate::updater::install_path().filter(|p| p.exists());
    let Some(exe) = installed.or_else(|| std::env::current_exe().ok()) else { return false };
    let user = format!(
        r"{}\{}",
        std::env::var("USERDOMAIN").unwrap_or_default(),
        std::env::var("USERNAME").unwrap_or_default()
    );
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Starts MenuStats when you sign in.</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{user}</UserId>
      <Delay>PT10S</Delay>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{command}</Command>
      <Arguments>--autostart</Arguments>
    </Exec>
  </Actions>
</Task>
"#,
        user = xml_escape(&user),
        command = xml_escape(&exe.to_string_lossy()),
    );
    // schtasks reads the XML as UTF-16 with a byte-order mark.
    let path = std::env::temp_dir().join("menustats-task.xml");
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(xml.encode_utf16().flat_map(|u| u.to_le_bytes()));
    if std::fs::write(&path, bytes).is_err() {
        return false;
    }
    let ok = schtasks(&["/Create", "/TN", TASK_NAME, "/XML", &path.to_string_lossy(), "/F"]);
    let _ = std::fs::remove_file(&path);
    if !ok {
        crate::log("could not create the sign-in task");
    }
    ok && autostart_enabled()
}

/// Earlier versions registered in the Run key; move that to the logon task.
pub fn migrate_autostart() {
    if !autostart_enabled() && !run_key_present() {
        return;
    }
    set_autostart(true);
}

fn run_key_present() -> bool {
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE, RRF_RT_REG_SZ, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut())
            == ERROR_SUCCESS
    }
}

/// The taskbar label's window, so clicks on it are left to its own toggle.
pub static WIDGET_HWND: AtomicUsize = AtomicUsize::new(0);

/// Windows only lets the foreground app activate windows. The click landed on the
/// taskbar (Explorer), so borrow its input queue for a moment to bring the panel forward.
unsafe fn force_foreground(hwnd: HWND) {
    let foreground = GetForegroundWindow();
    let theirs = GetWindowThreadProcessId(foreground, std::ptr::null_mut());
    let mine = GetCurrentThreadId();
    let attached = theirs != 0 && theirs != mine && AttachThreadInput(mine, theirs, 1) != 0;
    SetForegroundWindow(hwnd);
    BringWindowToTop(hwnd);
    if attached {
        AttachThreadInput(mine, theirs, 0);
    }
}

fn contains(hwnd: HWND, point: POINT) -> bool {
    if hwnd.is_null() {
        return false;
    }
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetWindowRect(hwnd, &mut r) };
    point.x >= r.left && point.x < r.right && point.y >= r.top && point.y < r.bottom
}

/// A mouse button is down somewhere other than the panel or the taskbar label.
pub fn clicked_outside(shared: &Shared) -> bool {
    let Some(panel) = panel_hwnd(shared) else { return false };
    unsafe {
        // VK_LBUTTON, VK_RBUTTON, VK_MBUTTON
        let down = [0x01, 0x02, 0x04].iter().any(|vk| GetAsyncKeyState(*vk) as u16 & 0x8000 != 0);
        if !down {
            return false;
        }
        let mut cursor = POINT { x: 0, y: 0 };
        GetCursorPos(&mut cursor);
        let widget = WIDGET_HWND.load(Ordering::Relaxed) as HWND;
        !contains(panel, cursor) && !contains(widget, cursor)
    }
}
