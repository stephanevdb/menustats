//! Settings, saved as JSON in %APPDATA%\MenuStats\settings.json.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const UPDATE_INTERVALS: [u64; 3] = [1, 2, 5];
pub const UNUSED_APP_DAYS: [u32; 4] = [30, 90, 180, 365];

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum BarStyle {
    Classic,
    Pills,
    Rings,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub enum OverviewCard {
    Cpu,
    Gpu,
    Memory,
    Network,
    Disk,
    Sensors,
}

impl OverviewCard {
    pub const ALL: [OverviewCard; 6] = [
        OverviewCard::Cpu,
        OverviewCard::Gpu,
        OverviewCard::Memory,
        OverviewCard::Network,
        OverviewCard::Disk,
        OverviewCard::Sensors,
    ];

    pub fn title(self) -> &'static str {
        match self {
            OverviewCard::Cpu => "CPU",
            OverviewCard::Gpu => "GPU",
            OverviewCard::Memory => "Memory",
            OverviewCard::Network => "Network",
            OverviewCard::Disk => "Disk",
            OverviewCard::Sensors => "Sensors",
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// Seconds between samples: 1, 2 (default) or 5.
    pub interval_secs: u64,
    // What the taskbar shows.
    pub bar_cpu: bool,
    pub bar_memory: bool,
    pub bar_gpu: bool,
    pub bar_disk: bool,
    pub bar_network: bool,
    pub bar_temperature: bool,
    pub bar_style: BarStyle,
    pub bar_gauges: bool,
    /// Draw the stats label on the taskbar (the tray icon is always there).
    pub show_on_taskbar: bool,
    pub check_updates: bool,
    pub install_updates: bool,
    /// The last version the updater installed, until that version is the one running.
    pub update_attempted: Option<String>,
    pub fahrenheit: bool,
    pub network_in_bytes: bool,
    pub alerts: bool,
    pub unused_app_days: u32,
    pub overview_order: Vec<OverviewCard>,
    pub overview_hidden: Vec<OverviewCard>,
    /// Executable names (lowercase, no .exe) that "Force quit all apps" leaves running.
    pub keep_running: Vec<String>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            interval_secs: 2,
            bar_cpu: true,
            bar_memory: true,
            bar_gpu: false,
            bar_disk: false,
            bar_network: true,
            bar_temperature: false,
            bar_style: BarStyle::Rings,
            bar_gauges: true,
            show_on_taskbar: true,
            check_updates: true,
            install_updates: true,
            update_attempted: None,
            fahrenheit: false,
            network_in_bytes: false,
            alerts: true,
            unused_app_days: 90,
            overview_order: OverviewCard::ALL.to_vec(),
            overview_hidden: Vec::new(),
            keep_running: Vec::new(),
        }
    }
}

impl Prefs {
    fn path() -> Option<PathBuf> {
        std::env::var_os("APPDATA").map(|dir| PathBuf::from(dir).join("MenuStats").join("settings.json"))
    }

    pub fn load() -> Self {
        let mut prefs: Prefs = Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        if !UPDATE_INTERVALS.contains(&prefs.interval_secs) {
            prefs.interval_secs = 2;
        }
        if !UNUSED_APP_DAYS.contains(&prefs.unused_app_days) {
            prefs.unused_app_days = 90;
        }
        // Cards added in later versions go at the end.
        for card in OverviewCard::ALL {
            if !prefs.overview_order.contains(&card) {
                prefs.overview_order.push(card);
            }
        }
        prefs
    }

    pub fn save(&self) {
        let Some(path) = Self::path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }
}
