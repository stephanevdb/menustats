//! Process-level helpers: listening ports, which processes have windows, closing apps,
//! the GPU's name, app icons and Docker.

use crate::netinfo::CREATE_NO_WINDOW;
use crate::pdh::pwstr_to_string;
use std::collections::{HashMap, HashSet};
use std::os::windows::process::CommandExt;
use std::process::Command;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::NetworkManagement::IpHelper::*;
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::Shell::ExtractIconExW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone)]
pub struct Port {
    pub port: u16,
    pub pid: u32,
    /// Listening on every interface (reachable from the network) rather than only this PC.
    pub public: bool,
}

/// TCP listeners, IPv4 and IPv6, one entry per port and process.
pub fn listening_ports() -> Vec<Port> {
    let mut ports: HashMap<(u16, u32), bool> = HashMap::new();
    for family in [AF_INET, AF_INET6] {
        unsafe {
            let mut size = 0u32;
            GetExtendedTcpTable(std::ptr::null_mut(), &mut size, 0, family as u32, TCP_TABLE_OWNER_PID_LISTENER, 0);
            if size == 0 {
                continue;
            }
            let mut buffer = vec![0u64; size as usize / 8 + 1];
            if GetExtendedTcpTable(buffer.as_mut_ptr() as *mut _, &mut size, 0, family as u32, TCP_TABLE_OWNER_PID_LISTENER, 0) != 0 {
                continue;
            }
            if family == AF_INET {
                let table = &*(buffer.as_ptr() as *const MIB_TCPTABLE_OWNER_PID);
                let rows = std::slice::from_raw_parts(table.table.as_ptr(), table.dwNumEntries as usize);
                for r in rows {
                    let port = u16::from_be((r.dwLocalPort & 0xffff) as u16);
                    let public = r.dwLocalAddr != u32::from_ne_bytes([127, 0, 0, 1]);
                    let e = ports.entry((port, r.dwOwningPid)).or_insert(false);
                    *e |= public;
                }
            } else {
                let table = &*(buffer.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID);
                let rows = std::slice::from_raw_parts(table.table.as_ptr(), table.dwNumEntries as usize);
                for r in rows {
                    let port = u16::from_be((r.dwLocalPort & 0xffff) as u16);
                    let loopback = r.ucLocalAddr[..15].iter().all(|b| *b == 0) && r.ucLocalAddr[15] == 1;
                    let e = ports.entry((port, r.dwOwningPid)).or_insert(false);
                    *e |= !loopback;
                }
            }
        }
    }
    let mut out: Vec<Port> = ports.into_iter().filter(|((_, pid), _)| *pid > 4).map(|((port, pid), public)| Port { port, pid, public }).collect();
    out.sort_by_key(|p| p.port);
    out
}

/// Processes that own a visible, titled top-level window: the "apps".
pub fn pids_with_windows() -> HashSet<u32> {
    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let set = &mut *(lparam as *mut HashSet<u32>);
        if IsWindowVisible(hwnd) != 0 && GetWindow(hwnd, GW_OWNER).is_null() && GetWindowTextLengthW(hwnd) > 0 {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            set.insert(pid);
        }
        1
    }
    let mut set = HashSet::new();
    unsafe { EnumWindows(Some(each), &mut set as *mut _ as LPARAM) };
    set
}

/// Asks an app to close, like clicking its X; it can still ask to save.
pub fn close_windows(pids: &[u32]) {
    unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let pids = &*(lparam as *const Vec<u32>);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pids.contains(&pid) && IsWindowVisible(hwnd) != 0 && GetWindow(hwnd, GW_OWNER).is_null() {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
        1
    }
    let pids = pids.to_vec();
    unsafe { EnumWindows(Some(each), &pids as *const _ as LPARAM) };
}

#[derive(Clone, Default)]
pub struct GpuInfo {
    pub name: String,
    pub memory: u64,
}

/// The display adapter with the most memory, from the driver's registry entry.
pub fn gpu_info() -> Option<GpuInfo> {
    let mut best: Option<GpuInfo> = None;
    for i in 0..10 {
        let key = format!("SYSTEM\\CurrentControlSet\\Control\\Class\\{{4d36e968-e325-11ce-bfc1-08002be10318}}\\{i:04}");
        let Some(name) = reg_string(HKEY_LOCAL_MACHINE, &key, "DriverDesc") else { continue };
        if name.contains("Basic Render") || name.contains("Basic Display") || name.contains("Remote") || name.contains("Parsec") || name.contains("Virtual") {
            continue;
        }
        let memory = reg_u64(HKEY_LOCAL_MACHINE, &key, "HardwareInformation.qwMemorySize").unwrap_or(0);
        if best.as_ref().is_none_or(|b| memory > b.memory) {
            best = Some(GpuInfo { name, memory });
        }
    }
    best
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn reg_string(root: HKEY, key: &str, value: &str) -> Option<String> {
    let (key, value) = (wide(key), wide(value));
    let mut buffer = vec![0u16; 1024];
    let mut size = (buffer.len() * 2) as u32;
    let status = unsafe { RegGetValueW(root, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ, std::ptr::null_mut(), buffer.as_mut_ptr() as *mut _, &mut size) };
    (status == ERROR_SUCCESS).then(|| unsafe { pwstr_to_string(buffer.as_ptr()) })
}

pub fn reg_u64(root: HKEY, key: &str, value: &str) -> Option<u64> {
    let (key, value) = (wide(key), wide(value));
    let mut data = 0u64;
    let mut size = 8u32;
    let status = unsafe { RegGetValueW(root, key.as_ptr(), value.as_ptr(), RRF_RT_ANY, std::ptr::null_mut(), &mut data as *mut u64 as *mut _, &mut size) };
    (status == ERROR_SUCCESS).then_some(if size == 4 { data & 0xffff_ffff } else { data })
}

/// The program's icon as `size`×`size` RGBA pixels.
pub fn exe_icon(path: &str, size: i32) -> Option<Vec<u8>> {
    unsafe {
        let path = wide(path);
        let mut large: HICON = std::ptr::null_mut();
        let mut small: HICON = std::ptr::null_mut();
        if ExtractIconExW(path.as_ptr(), 0, &mut large, &mut small, 1) == 0 {
            return None;
        }
        let icon = if !large.is_null() { large } else { small };
        if icon.is_null() {
            return None;
        }
        let result = icon_pixels(icon, size);
        if !large.is_null() {
            DestroyIcon(large);
        }
        if !small.is_null() {
            DestroyIcon(small);
        }
        result
    }
}

unsafe fn icon_pixels(icon: HICON, size: i32) -> Option<Vec<u8>> {
    let screen = GetDC(std::ptr::null_mut());
    let memory = CreateCompatibleDC(screen);
    let mut info: BITMAPINFO = std::mem::zeroed();
    info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = size;
    info.bmiHeader.biHeight = -size;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let bitmap = CreateDIBSection(memory, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
    let mut out = None;
    if !bitmap.is_null() && !bits.is_null() {
        let old = SelectObject(memory, bitmap);
        DrawIconEx(memory, 0, 0, icon, size, size, 0, std::ptr::null_mut(), DI_NORMAL);
        SelectObject(memory, old);
        let bgra = std::slice::from_raw_parts(bits as *const u8, (size * size * 4) as usize);
        let has_alpha = bgra.chunks_exact(4).any(|p| p[3] != 0);
        let mut rgba = Vec::with_capacity(bgra.len());
        for p in bgra.chunks_exact(4) {
            // Old icons without an alpha channel: treat drawn pixels as opaque.
            let a = if has_alpha { p[3] } else if p[0] | p[1] | p[2] != 0 { 255 } else { 0 };
            rgba.extend_from_slice(&[p[2], p[1], p[0], a]);
        }
        out = Some(rgba);
        DeleteObject(bitmap);
    }
    DeleteDC(memory);
    ReleaseDC(std::ptr::null_mut(), screen);
    out
}

pub fn run(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).creation_flags(CREATE_NO_WINDOW).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).to_string())
}

#[derive(Clone)]
pub struct Container {
    pub name: String,
    pub image: String,
    pub status: String,
}

/// None when Docker isn't installed or its engine isn't running.
pub fn docker_containers() -> Option<Vec<Container>> {
    let text = run("docker", &["ps", "--format", "{{.Names}}\t{{.Image}}\t{{.Status}}"])?;
    Some(
        text.lines()
            .filter_map(|l| {
                let mut parts = l.split('\t');
                Some(Container { name: parts.next()?.into(), image: parts.next()?.into(), status: parts.next().unwrap_or("").into() })
            })
            .collect(),
    )
}

pub fn launch_task_manager() {
    let _ = Command::new("taskmgr.exe").spawn();
}
