//! The background thread that owns the taskbar label and the notification-area icon. It
//! samples stats on a timer and keeps both current whether or not the panel is open.

use crate::alerts::{AlertCenter, AlertKind};
use crate::fmt;
use crate::icon;
use crate::monitor::{Monitor, Snapshot};
use crate::prefs::Prefs;
use crate::shared::Shared;
use crate::taskbar::{self, TaskbarWidget};
use crate::widget::Fonts;
use crate::winapi;
use std::cell::RefCell;
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;
/// Posted by the panel after Settings change.
pub const WM_PREFS_CHANGED: u32 = WM_APP + 2;
const TIMER_SAMPLE: usize = 1;
/// Watches for clicks outside the panel while it is open.
const TIMER_WATCH: usize = 3;
const ICON_ID: u32 = 1;
const MENU_OPEN: usize = 1;
const MENU_SHOW_LABEL: usize = 2;
const MENU_AUTOSTART: usize = 3;
const MENU_TASK_MANAGER: usize = 4;
const MENU_QUIT: usize = 5;

struct Tray {
    hwnd: HWND,
    instance: HINSTANCE,
    monitor: Monitor,
    alerts: AlertCenter,
    fonts: Option<Fonts>,
    widget: Option<TaskbarWidget>,
    icon_added: bool,
    hicon: HICON,
    interval: u64,
}

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

/// Runs `f` on the tray state unless it is already in use further up the stack.
fn with_tray(f: impl FnOnce(&mut Tray)) {
    TRAY.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            if let Some(tray) = guard.as_mut() {
                f(tray);
            }
        }
    });
}

pub fn spawn(shared: Arc<Shared>) {
    let _ = SHARED.set(shared);
    std::thread::Builder::new()
        .name("tray".into())
        .spawn(run)
        .expect("start tray thread");
}

fn shared() -> &'static Shared {
    SHARED.get().expect("shared state")
}

fn run() {
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let class = w!("MenuStatsTray");
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = instance;
        wc.lpszClassName = class;
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            0,
            class,
            w!("MenuStats"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        shared().tray_hwnd.store(hwnd as usize, Ordering::Relaxed);
        let _ = TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));

        let interval = shared().prefs().interval_secs;
        TRAY.with(|cell| {
            *cell.borrow_mut() = Some(Tray {
                hwnd,
                instance,
                monitor: Monitor::new(),
                alerts: AlertCenter::default(),
                fonts: Fonts::load(),
                widget: None,
                icon_added: false,
                hicon: std::ptr::null_mut(),
                interval,
            })
        });
        SetTimer(hwnd, TIMER_SAMPLE, (interval * 1000) as u32, None);
        with_tray(|t| t.tick());

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER if wparam == TIMER_SAMPLE => with_tray(|t| t.tick()),
        WM_TIMER if wparam == TIMER_WATCH => {
            let shared = shared();
            if !winapi::panel_visible(shared) {
                KillTimer(hwnd, TIMER_WATCH);
            } else if winapi::clicked_outside(shared) {
                winapi::hide_panel(shared);
                KillTimer(hwnd, TIMER_WATCH);
            }
        }
        WM_PREFS_CHANGED => with_tray(|t| {
            t.apply_interval();
            t.tick();
        }),
        WM_TRAY => match (lparam as u32) & 0xFFFF {
            WM_LBUTTONUP => toggle_panel(),
            WM_RBUTTONUP => context_menu(hwnd),
            _ => {}
        },
        WM_SETTINGCHANGE => with_tray(|t| t.tick()), // light/dark taskbar
        WM_CLOSE => quit(),
        m if Some(&m) == TASKBAR_CREATED.get() => with_tray(|t| {
            // Explorer restarted: the label went with the old taskbar and the icon was forgotten.
            t.widget = None;
            t.icon_added = false;
            t.tick();
        }),
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Mouse input on the taskbar label.
unsafe extern "system" fn widget_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_LBUTTONUP => {
            toggle_panel();
            return 0;
        }
        WM_RBUTTONUP => {
            let tray = shared().tray_hwnd.load(Ordering::Relaxed) as HWND;
            context_menu(tray);
            return 0;
        }
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn toggle_panel() {
    let shared = shared();
    if winapi::panel_visible(shared) {
        winapi::hide_panel(shared);
    } else if !shared.hidden_just_now() {
        open_panel();
    }
}

fn open_panel() {
    winapi::show_panel(shared());
    let tray = shared().tray_hwnd.load(Ordering::Relaxed) as HWND;
    unsafe { SetTimer(tray, TIMER_WATCH, 80, None) };
}

/// Right-click menu, shared by the label and the notification-area icon.
fn context_menu(hwnd: HWND) {
    let prefs = shared().prefs();
    let autostart = winapi::AUTOSTART.load(Ordering::Relaxed);
    let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
    unsafe {
        let menu = CreatePopupMenu();
        AppendMenuW(menu, MF_STRING, MENU_OPEN, w!("Open MenuStats"));
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, MF_STRING | check(prefs.show_on_taskbar), MENU_SHOW_LABEL, w!("Show stats on taskbar"));
        AppendMenuW(menu, MF_STRING | check(autostart), MENU_AUTOSTART, w!("Start at sign-in"));
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, MF_STRING, MENU_TASK_MANAGER, w!("Task Manager"));
        AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quit MenuStats"));
        SetMenuDefaultItem(menu, MENU_OPEN as u32, 0);
        let mut cursor = POINT { x: 0, y: 0 };
        GetCursorPos(&mut cursor);
        // Without this the menu won't close when you click elsewhere.
        SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, cursor.x, cursor.y, 0, hwnd, std::ptr::null());
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        match command as usize {
            MENU_OPEN => open_panel(),
            MENU_SHOW_LABEL => {
                set_show_on_taskbar(!prefs.show_on_taskbar);
            }
            MENU_AUTOSTART => {
                // schtasks takes a moment; don't hold up the message loop.
                std::thread::spawn(move || winapi::set_autostart(!autostart));
            }
            MENU_TASK_MANAGER => winapi::open("taskmgr.exe"),
            MENU_QUIT => quit(),
            _ => {}
        }
    }
}

pub fn set_show_on_taskbar(on: bool) {
    let shared = shared();
    {
        let mut prefs = shared.prefs.lock().unwrap();
        prefs.show_on_taskbar = on;
        prefs.save();
    }
    shared.poke();
}

/// Removes the label and icon first, or they linger until the mouse passes over them.
pub fn quit() {
    with_tray(|t| {
        if let Some(widget) = t.widget.take() {
            widget.destroy();
        }
        t.remove_icon();
    });
    std::process::exit(0);
}

impl Tray {
    fn apply_interval(&mut self) {
        let interval = shared().prefs().interval_secs;
        if interval != self.interval {
            self.interval = interval;
            unsafe { SetTimer(self.hwnd, TIMER_SAMPLE, (interval * 1000) as u32, None) };
        }
    }

    fn tick(&mut self) {
        let shared = shared();
        let prefs = shared.prefs();
        let visible = winapi::panel_visible(shared);
        let detail = shared.want_processes.load(Ordering::Relaxed);
        let snapshot = self.monitor.sample(self.interval, visible && detail, visible);
        let (active, started) = self.alerts.evaluate(&snapshot, prefs.alerts);

        if prefs.show_on_taskbar {
            self.update_widget(&snapshot, &prefs, !active.is_empty());
        } else if let Some(widget) = self.widget.take() {
            widget.destroy();
        }
        self.update_icon(&snapshot, &prefs, &active);
        if let Some(kind) = started.first() {
            self.notify(*kind);
        }

        *shared.alerts.lock().unwrap() = active;
        *shared.snapshot.lock().unwrap() = snapshot;
        if visible {
            if let Some(panel) = shared.panel.get() {
                panel.ctx.request_repaint();
            }
        }
    }

    fn update_widget(&mut self, s: &Snapshot, prefs: &Prefs, alert: bool) {
        let Some(fonts) = self.fonts.as_ref() else { return };
        if self.widget.as_ref().is_some_and(|w| !w.is_alive()) {
            self.widget = None;
        }
        if self.widget.is_none() {
            self.widget = TaskbarWidget::create(self.instance, Some(widget_proc));
        }
        if let Some(widget) = &self.widget {
            widget.update(s, prefs, fonts, alert);
        }
    }

    /// The notification-area icon: live CPU and memory rings, with stats in its tooltip.
    fn update_icon(&mut self, s: &Snapshot, prefs: &Prefs, active: &[AlertKind]) {
        let color = if !active.is_empty() {
            [255, 69, 58]
        } else if taskbar::light_taskbar() {
            [0, 0, 0]
        } else {
            [255, 255, 255]
        };
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) };
        let hicon = icon::rings(s.cpu, s.mem_fraction(), color, size);
        let mut nid = self.nid();
        nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = hicon;
        copy_wide(&mut nid.szTip, &tooltip(s, prefs, active));
        unsafe {
            if !self.icon_added || Shell_NotifyIconW(NIM_MODIFY, &nid) == 0 {
                self.icon_added = Shell_NotifyIconW(NIM_ADD, &nid) != 0;
            }
            if !self.hicon.is_null() {
                DestroyIcon(self.hicon);
            }
        }
        self.hicon = hicon;
    }

    /// A Windows notification from the tray icon.
    fn notify(&mut self, kind: AlertKind) {
        if !self.icon_added {
            return;
        }
        let mut nid = self.nid();
        nid.uFlags = NIF_INFO;
        nid.dwInfoFlags = NIIF_WARNING;
        copy_wide(&mut nid.szInfoTitle, "MenuStats");
        copy_wide(&mut nid.szInfo, kind.message());
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
    }

    fn remove_icon(&mut self) {
        let nid = self.nid();
        unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
        self.icon_added = false;
    }

    fn nid(&self) -> NOTIFYICONDATAW {
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = self.hwnd;
        nid.uID = ICON_ID;
        nid
    }
}

fn tooltip(s: &Snapshot, prefs: &Prefs, active: &[AlertKind]) -> String {
    let mut lines = vec![format!(
        "CPU {} · Mem {}{}",
        fmt::percent(s.cpu),
        fmt::percent(s.mem_fraction()),
        s.gpu.map(|g| format!(" · GPU {}", fmt::percent(g))).unwrap_or_default()
    )];
    lines.push(format!(
        "↓ {}  ↑ {}",
        fmt::rate(s.net_down, false, prefs.network_in_bytes),
        fmt::rate(s.net_up, false, prefs.network_in_bytes)
    ));
    if let Some(alert) = active.first() {
        lines.push(alert.message().to_string());
    }
    lines.join("\n")
}

/// Copies text into a fixed UTF-16 buffer, truncating and null-terminating.
fn copy_wide<const N: usize>(dest: &mut [u16; N], text: &str) {
    let mut i = 0;
    for unit in text.encode_utf16() {
        if i >= N - 1 {
            break;
        }
        dest[i] = unit;
        i += 1;
    }
    dest[i] = 0;
}
