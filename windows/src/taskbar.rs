//! The stats label on the taskbar, just left of the notification area. It is a transparent
//! child window of the taskbar itself, so it moves, hides and auto-hides along with it.

use crate::monitor::Snapshot;
use crate::prefs::Prefs;
use crate::widget::{self, Fonts};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub struct TaskbarWidget {
    hwnd: HWND,
    taskbar: HWND,
}

impl TaskbarWidget {
    pub fn create(instance: HINSTANCE, proc: WNDPROC) -> Option<Self> {
        unsafe {
            let taskbar = FindWindowW(w!("Shell_TrayWnd"), std::ptr::null());
            if taskbar.is_null() {
                return None;
            }
            let class = w!("MenuStatsTaskbar");
            let mut wc: WNDCLASSW = std::mem::zeroed();
            wc.lpfnWndProc = proc;
            wc.hInstance = instance;
            wc.lpszClassName = class;
            wc.hCursor = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                class,
                w!("MenuStats"),
                WS_CHILD | WS_CLIPSIBLINGS,
                0,
                0,
                1,
                1,
                taskbar,
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            crate::winapi::WIDGET_HWND.store(hwnd as usize, std::sync::atomic::Ordering::Relaxed);
            (!hwnd.is_null()).then_some(Self { hwnd, taskbar })
        }
    }

    pub fn is_alive(&self) -> bool {
        unsafe { IsWindow(self.hwnd) != 0 && IsWindow(self.taskbar) != 0 }
    }

    pub fn destroy(&self) {
        unsafe { DestroyWindow(self.hwnd) };
    }

    /// Redraws the label and moves it next to the notification area. False if it couldn't.
    pub fn update(&self, s: &Snapshot, prefs: &Prefs, fonts: &Fonts, alert: bool) -> bool {
        unsafe {
            let mut bar: RECT = std::mem::zeroed();
            GetWindowRect(self.taskbar, &mut bar);
            let bar_height = (bar.bottom - bar.top) as f32;
            // A vertical taskbar has no room for a horizontal label.
            if bar.right - bar.left < bar.bottom - bar.top {
                ShowWindow(self.hwnd, SW_HIDE);
                return true;
            }
            let dpi = GetDpiForWindow(self.taskbar).max(96) as f32;
            // Mac points scaled up a bit: the taskbar is twice as tall as the menu bar.
            let scale = (dpi / 96.0 * 1.5).min(bar_height * 0.72 / 22.0);
            let Some(pm) = widget::render(s, prefs, fonts, scale, light_taskbar(), alert) else { return false };
            let (w, h) = (pm.width() as i32, pm.height() as i32);

            let tray = FindWindowExW(self.taskbar, std::ptr::null_mut(), w!("TrayNotifyWnd"), std::ptr::null());
            let mut right = bar.right;
            if !tray.is_null() {
                let mut r: RECT = std::mem::zeroed();
                GetWindowRect(tray, &mut r);
                if r.left > bar.left && r.left < bar.right {
                    right = r.left;
                }
            }
            let gap = (14.0 * dpi / 96.0) as i32;
            let mut pos = POINT { x: right - w - gap, y: bar.top + (bar.bottom - bar.top - h) / 2 };
            ScreenToClient(self.taskbar, &mut pos);
            SetWindowPos(self.hwnd, HWND_TOP, pos.x, pos.y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);

            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w;
            info.bmiHeader.biHeight = -h;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            let screen = GetDC(std::ptr::null_mut());
            let memory = CreateCompatibleDC(screen);
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let bitmap = CreateDIBSection(memory, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            let mut ok = false;
            if !bitmap.is_null() && !bits.is_null() {
                let bgra = widget::to_bgra(&pm);
                std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits as *mut u8, bgra.len());
                let old = SelectObject(memory, bitmap);
                let size = SIZE { cx: w, cy: h };
                let src = POINT { x: 0, y: 0 };
                let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
                ok = UpdateLayeredWindow(self.hwnd, screen, std::ptr::null(), &size, memory, &src, 0, &blend, ULW_ALPHA) != 0;
                SelectObject(memory, old);
                DeleteObject(bitmap);
            }
            DeleteDC(memory);
            ReleaseDC(std::ptr::null_mut(), screen);
            ok
        }
    }
}

pub fn light_taskbar() -> bool {
    let mut value = 0u32;
    let mut size = 4u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut value as *mut u32 as *mut _,
            &mut size,
        )
    };
    status == ERROR_SUCCESS && value == 1
}
