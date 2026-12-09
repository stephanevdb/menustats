//! State shared between the tray thread (which samples) and the panel (which draws).

use crate::alerts::AlertKind;
use crate::monitor::Snapshot;
use crate::prefs::Prefs;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

pub struct Panel {
    /// The panel's HWND, stored as an integer so it can cross threads.
    pub hwnd: usize,
    pub ctx: eframe::egui::Context,
}

pub struct Shared {
    pub snapshot: Mutex<Snapshot>,
    pub prefs: Mutex<Prefs>,
    pub alerts: Mutex<Vec<AlertKind>>,
    /// The Processes tab is open, so samples should include processes, ports and Docker.
    pub want_processes: AtomicBool,
    pub panel: OnceLock<Panel>,
    pub tray_hwnd: AtomicUsize,
    pub update: Mutex<crate::updater::State>,
    pub update_checked: Mutex<Option<Instant>>,
    /// The panel was opened on purpose; eframe sometimes shows its window by itself.
    pub open: AtomicBool,
    start: Instant,
    last_hide_ms: AtomicU64,
}

impl Shared {
    pub fn new(prefs: Prefs) -> Self {
        Self {
            snapshot: Mutex::new(Snapshot::default()),
            prefs: Mutex::new(prefs),
            alerts: Mutex::new(Vec::new()),
            want_processes: AtomicBool::new(false),
            panel: OnceLock::new(),
            tray_hwnd: AtomicUsize::new(0),
            update: Mutex::new(crate::updater::State::Idle),
            update_checked: Mutex::new(None),
            open: AtomicBool::new(false),
            start: Instant::now(),
            last_hide_ms: AtomicU64::new(0),
        }
    }

    pub fn prefs(&self) -> Prefs {
        self.prefs.lock().unwrap().clone()
    }

    fn now_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    pub fn mark_hidden(&self) {
        self.last_hide_ms.store(self.now_ms(), Ordering::Relaxed);
    }

    /// Clicking the label while the panel is open first takes focus away from the panel,
    /// which hides it; this keeps that same click from reopening it.
    pub fn hidden_just_now(&self) -> bool {
        let hidden = self.last_hide_ms.load(Ordering::Relaxed);
        hidden > 0 && self.now_ms().saturating_sub(hidden) < 400
    }

    /// Redraws the panel if it is open (after an update check, say).
    pub fn repaint(&self) {
        if let Some(panel) = self.panel.get() {
            panel.ctx.request_repaint();
        }
    }

    /// Asks the sampling thread to sample now (after Settings change or a tab switch).
    pub fn poke(&self) {
        let tray = self.tray_hwnd.load(Ordering::Relaxed);
        if tray != 0 {
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(tray as _, crate::tray::WM_PREFS_CHANGED, 0, 0);
            }
        }
    }
}
