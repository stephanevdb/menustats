//! Alert conditions. Each one posts a notification when it starts and tints the icons red.

use crate::monitor::Snapshot;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AlertKind {
    Cpu,
    Memory,
    Disk,
}

impl AlertKind {
    pub fn message(self) -> &'static str {
        match self {
            AlertKind::Cpu => "CPU has been above 90% for over a minute.",
            AlertKind::Memory => "Memory is almost full. Close some apps to free memory.",
            AlertKind::Disk => "Less than 10 GB of disk space is left.",
        }
    }
}

#[derive(Default)]
pub struct AlertCenter {
    active: Vec<AlertKind>,
    cpu_high_since: Option<Instant>,
}

impl AlertCenter {
    /// Returns the active alerts and the ones that just started.
    pub fn evaluate(&mut self, s: &Snapshot, enabled: bool) -> (Vec<AlertKind>, Vec<AlertKind>) {
        if !enabled {
            self.active.clear();
            self.cpu_high_since = None;
            return (Vec::new(), Vec::new());
        }
        let mut now = Vec::new();

        // Hysteresis: start at 90% sustained, clear once it drops under 80%.
        if s.cpu >= 0.9 {
            self.cpu_high_since.get_or_insert_with(Instant::now);
        } else if s.cpu < 0.8 {
            self.cpu_high_since = None;
        }
        if self.cpu_high_since.is_some_and(|since| since.elapsed().as_secs() >= 60) {
            now.push(AlertKind::Cpu);
        }
        if s.mem_fraction() >= 0.95 {
            now.push(AlertKind::Memory);
        }
        if s.system_disk().is_some_and(|d| d.total > 0 && d.free < 10_000_000_000) {
            now.push(AlertKind::Disk);
        }

        let started = now.iter().copied().filter(|k| !self.active.contains(k)).collect();
        self.active = now.clone();
        (now, started)
    }
}
