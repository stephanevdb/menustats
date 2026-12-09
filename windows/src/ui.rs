//! The panel that opens when you click the taskbar label, laid out like the Mac app:
//! header, tab bar, two columns of cards, footer.

use crate::cleanup;
use crate::fmt;
use crate::kit::{self, icon, CardHeader, Icons, Series, Theme};
use crate::monitor::{Pressure, Process, ProcessGroup, Snapshot};
use crate::netinfo::AdapterKind;
use crate::prefs::{BarStyle, OverviewCard, Prefs, UNUSED_APP_DAYS, UPDATE_INTERVALS};
use crate::shared::Shared;
use crate::{system, tray, updater, winapi};
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, CornerRadius, Layout, Rect, Sense, Ui};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const COLUMN: f32 = 316.0;
const GAP: f32 = 8.0;
const PADDING: f32 = 12.0;
/// The panel's fixed height in points (less on short screens).
const PANEL_HEIGHT: f32 = 900.0;
const TABS: [&str; 4] = ["Overview", "Processes", "Cleanup", "Settings"];
const OVERVIEW: usize = 0;
const PROCESSES: usize = 1;
const CLEANUP: usize = 2;
const SETTINGS: usize = 3;

/// Apps "Force quit all apps" never touches: the shell and this app.
const NEVER_QUIT: [&str; 8] = ["explorer", "menustats", "textinputhost", "applicationframehost", "shellexperiencehost", "startmenuexperiencehost", "searchhost", "systemsettings"];

pub struct App {
    shared: Arc<Shared>,
    tab: usize,
    card_heights: HashMap<OverviewCard, f32>,
    expanded: HashSet<OverviewCard>,
    by_process: bool,
    search: String,
    ports_expanded: bool,
    apps_expanded: bool,
    /// Process waiting for a second click on its × before it is ended.
    pending_end: Option<(u32, Instant)>,
    cleanup: cleanup::Shared,
    cleanup_scanned: Option<Instant>,
    icons: Icons,
    was_visible: bool,
    shown_at: Instant,
    /// The panel has had keyboard focus since it opened; only then does losing it close the panel.
    had_focus: bool,
    computer_name: String,
}

impl App {
    pub fn new(shared: Arc<Shared>, ctx: &egui::Context) -> Self {
        kit::load_fonts(ctx);
        ctx.style_mut(|style| {
            style.spacing.item_spacing = vec2(8.0, 8.0);
            style.interaction.selectable_labels = false;
        });
        Self {
            shared,
            tab: OVERVIEW,
            card_heights: HashMap::new(),
            expanded: HashSet::new(),
            by_process: false,
            search: String::new(),
            ports_expanded: false,
            apps_expanded: false,
            pending_end: None,
            cleanup: Arc::new(Mutex::new(cleanup::State::default())),
            cleanup_scanned: None,
            icons: Icons::default(),
            was_visible: false,
            shown_at: Instant::now(),
            had_focus: false,
            computer_name: std::env::var("COMPUTERNAME").unwrap_or_else(|_| "This PC".into()),
        }
    }

    fn update_prefs(&self, change: impl FnOnce(&mut Prefs)) {
        {
            let mut prefs = self.shared.prefs.lock().unwrap();
            change(&mut prefs);
            prefs.save();
        }
        self.shared.poke();
    }
}

impl eframe::App for App {
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        Theme::new(visuals.dark_mode).background.to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let visible = winapi::panel_visible(&self.shared);
        if visible && !self.shared.open.load(Ordering::Relaxed) {
            // eframe showed the window by itself at launch; it only opens from the taskbar.
            winapi::hide_panel(&self.shared);
            return;
        }
        if visible && !self.was_visible {
            self.shown_at = Instant::now();
            self.had_focus = false;
            self.shared.poke();
        }
        self.was_visible = visible;
        if visible {
            let focused = ctx.input(|i| i.viewport().focused);
            if focused == Some(true) {
                self.had_focus = true;
            }
            let lost_focus = self.had_focus && focused == Some(false);
            let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
            let popup_open = ctx.memory(|m| m.any_popup_open());
            if escape || (lost_focus && !popup_open && self.shown_at.elapsed() > Duration::from_millis(300)) {
                winapi::hide_panel(&self.shared);
                self.was_visible = false;
                return;
            }
        }
        let wants = visible && self.tab == PROCESSES;
        if self.shared.want_processes.swap(wants, Ordering::Relaxed) != wants && wants {
            self.shared.poke();
        }
        if visible && self.tab == CLEANUP && self.cleanup_scanned.is_none_or(|t| t.elapsed() > Duration::from_secs(120)) {
            self.cleanup_scanned = Some(Instant::now());
            cleanup::scan(self.cleanup.clone(), self.shared.prefs().unused_app_days);
        }
        if self.tab == CLEANUP && (self.cleanup.lock().unwrap().scanning || self.cleanup.lock().unwrap().space_scanning) {
            ctx.request_repaint_after(Duration::from_millis(300));
        }
        self.icons.begin_frame();

        let snapshot = self.shared.snapshot.lock().unwrap().clone();
        let alerts = self.shared.alerts.lock().unwrap().clone();
        let prefs = self.shared.prefs();
        let t = Theme::new(ctx.style().visuals.dark_mode);
        let ppp = ctx.pixels_per_point();

        // One fixed size for every tab, so the panel never resizes or moves while open:
        // 900 pt tall, or the screen height if that is smaller. Content scrolls inside.
        let screen = winapi::work_area_height(&self.shared).map(|h| h as f32 / ppp).unwrap_or(1000.0);
        let width = COLUMN * 2.0 + GAP + 2.0 * PADDING;
        let height = PANEL_HEIGHT.min(screen - 24.0);
        winapi::set_panel_size(&self.shared, (width * ppp).round() as i32, (height * ppp).round() as i32);

        let frame = egui::Frame::new().fill(t.background).inner_margin(egui::Margin::same(PADDING as i8));
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            ui.spacing_mut().item_spacing = vec2(GAP, 10.0);
            self.header(ui, &snapshot, &alerts);
            if kit::tab_bar(ui, &TABS, &mut self.tab) {
                self.shared.poke();
            }
            // Fill the space between the tabs and the footer.
            let footer = 16.0 + 10.0;
            egui::ScrollArea::vertical()
                .max_height((ui.available_height() - footer).max(100.0))
                .auto_shrink([false, false])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                .show(ui, |ui| {
                    ui.set_width(COLUMN * 2.0 + GAP);
                    match self.tab {
                        OVERVIEW => self.overview(ui, &snapshot, &prefs),
                        PROCESSES => self.processes(ui, &snapshot, &prefs),
                        CLEANUP => self.cleanup_tab(ui, &snapshot, &prefs),
                        SETTINGS => self.settings(ui, &prefs),
                        _ => {}
                    }
                });
            self.footer(ui);
        });
    }
}

// MARK: Header and footer

impl App {
    fn header(&self, ui: &mut Ui, s: &Snapshot, alerts: &[crate::alerts::AlertKind]) {
        let t = Theme::of(ui);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
        let left = rect.left() + 2.0;
        ui.painter().text(pos2(left, rect.top() + 9.0), Align2::LEFT_CENTER, &self.computer_name, kit::semibold(14.0), t.text);
        ui.painter().text(pos2(left, rect.top() + 26.0), Align2::LEFT_CENTER, format!("Up {}", fmt::duration(s.uptime)), kit::regular(11.0), t.secondary);

        let (status, color) = match status(s) {
            Pressure::Normal => ("Normal", kit::GREEN),
            Pressure::Elevated => ("Elevated", kit::YELLOW),
            Pressure::Critical => ("Critical", kit::RED),
        };
        let mut right = rect.right() - 2.0;
        let w = kit::text_width(ui, status, kit::semibold(10.0)) + 26.0;
        right -= w;
        kit::pill(ui, pos2(right, rect.center().y), status, color);
        right -= self.update_button(ui, pos2(right - 6.0, rect.center().y));
        if !alerts.is_empty() {
            let text = format!("{} alert{}", alerts.len(), if alerts.len() == 1 { "" } else { "s" });
            let w = kit::text_width(ui, &text, kit::semibold(10.0)) + 26.0;
            right -= w + 6.0;
            kit::pill(ui, pos2(right, rect.center().y), &text, kit::RED);
            let hover = Rect::from_min_size(pos2(right, rect.center().y - 9.0), vec2(w, 18.0));
            let messages: Vec<&str> = alerts.iter().map(|a| a.message()).collect();
            ui.interact(hover, ui.id().with("alerts"), Sense::hover()).on_hover_text(messages.join("\n"));
        }
    }

    fn footer(&self, ui: &mut Ui) {
        let t = Theme::of(ui);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
        let left = Rect::from_min_size(pos2(rect.left() + 4.0, rect.top()), vec2(100.0, rect.height()));
        let hovered = ui.rect_contains_pointer(left);
        let color = if hovered { t.text } else { t.secondary };
        ui.painter().text(left.left_center(), Align2::LEFT_CENTER, icon::PULSE, kit::icons(12.0), color);
        ui.painter().text(pos2(left.left() + 18.0, left.center().y), Align2::LEFT_CENTER, "Task Manager", kit::semibold(11.0), color);
        if ui.interact(left, ui.id().with("taskmgr"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            system::launch_task_manager();
            winapi::hide_panel(&self.shared);
        }
        let quit = Rect::from_min_max(pos2(rect.right() - 40.0, rect.top()), pos2(rect.right() - 4.0, rect.bottom()));
        let color = if ui.rect_contains_pointer(quit) { t.text } else { t.secondary };
        ui.painter().text(quit.right_center(), Align2::RIGHT_CENTER, "Quit", kit::semibold(11.0), color);
        if ui.interact(quit, ui.id().with("quit"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            tray::quit();
        }
    }
}

fn status(s: &Snapshot) -> Pressure {
    let memory = s.pressure();
    if memory == Pressure::Critical || s.cpu >= 0.97 {
        Pressure::Critical
    } else if memory == Pressure::Elevated || s.cpu >= 0.85 {
        Pressure::Elevated
    } else {
        Pressure::Normal
    }
}

/// Lays out cards in two columns, each new card going to the shorter one.
fn two_columns(ui: &mut Ui, mut column: impl FnMut(&mut Ui, usize)) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        for i in 0..2 {
            ui.allocate_ui_with_layout(vec2(COLUMN, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(COLUMN);
                ui.spacing_mut().item_spacing = vec2(GAP, GAP);
                column(ui, i);
            });
        }
    });
}

// MARK: Overview

impl App {
    fn overview(&mut self, ui: &mut Ui, s: &Snapshot, p: &Prefs) {
        let cards: Vec<OverviewCard> = p
            .overview_order
            .iter()
            .copied()
            .filter(|c| !p.overview_hidden.contains(c))
            .filter(|c| match c {
                OverviewCard::Gpu => s.gpu.is_some(),
                OverviewCard::Sensors => !s.temperatures.is_empty(),
                _ => true,
            })
            .collect();
        let mut columns: [Vec<OverviewCard>; 2] = [vec![], vec![]];
        let mut heights = [0.0f32; 2];
        for card in cards {
            let column = if heights[0] <= heights[1] { 0 } else { 1 };
            heights[column] += self.card_heights.get(&card).copied().unwrap_or(160.0) + GAP;
            columns[column].push(card);
        }
        let [left, right] = columns;
        let mut measured = Vec::new();
        two_columns(
            ui,
            |ui, column| {
                if column == 0 {
                for card in left.iter().copied() {
                    let rect = self.overview_card(ui, card, s, p);
                    measured.push((card, rect.height()));
                }
            } else {
                for card in right.iter().copied() {
                    let rect = self.overview_card(ui, card, s, p);
                    measured.push((card, rect.height()));
                }
            }
            },
        );
        for (card, h) in measured {
            self.card_heights.insert(card, h);
        }
    }

    fn overview_card(&mut self, ui: &mut Ui, card: OverviewCard, s: &Snapshot, p: &Prefs) -> Rect {
        let expanded = self.expanded.contains(&card);
        let (rect, clicked) = match card {
            OverviewCard::Cpu => cpu_card(ui, s, expanded),
            OverviewCard::Gpu => gpu_card(ui, s, expanded),
            OverviewCard::Memory => memory_card(ui, s, expanded),
            OverviewCard::Network => network_card(ui, s, p, expanded),
            OverviewCard::Disk => disk_card(ui, s, expanded),
            OverviewCard::Sensors => sensors_card(ui, s, p),
        };
        if clicked && !self.expanded.remove(&card) {
            self.expanded.insert(card);
        }
        rect
    }
}

fn chart(ui: &mut Ui, series: &[Series], capacity: usize, max: f32, expanded: bool) {
    kit::sparkline(ui, series, capacity, max, if expanded { 80.0 } else { 34.0 });
    if expanded {
        kit::chart_caption(ui, "2 min ago");
    }
}

fn cpu_card(ui: &mut Ui, s: &Snapshot, expanded: bool) -> (Rect, bool) {
    let header = CardHeader::new("CPU", icon::CPU, kit::BLUE).value(fmt::percent(s.cpu)).expandable(expanded);
    kit::card(ui, header, |ui| {
        if !s.cpu_name.is_empty() {
            kit::caption(ui, &format!("{} · {} threads", s.cpu_name, s.cores.len()));
        }
        chart(ui, &[Series { values: &s.history.cpu, tint: kit::BLUE, filled: true }], s.history.capacity, 1.0, expanded);
        kit::info_pair(ui, ("User", &fmt::percent(s.cpu_user)), ("System", &fmt::percent(s.cpu_system)));
        let cores: Vec<(String, f32, Color32)> = s.cores.iter().enumerate().map(|(i, v)| (format!("{}", i + 1), *v, kit::BLUE)).collect();
        kit::core_grid(ui, &cores);
        kit::info(ui, "Speed", &format!("{:.2} GHz", s.cpu_ghz));
        kit::info_pair(ui, ("Processes", &s.process_count.to_string()), ("Threads", &s.thread_count.to_string()));
    })
}

fn gpu_card(ui: &mut Ui, s: &Snapshot, expanded: bool) -> (Rect, bool) {
    let header = CardHeader::new("GPU", icon::GPU, kit::MINT).value(fmt::percent(s.gpu.unwrap_or(0.0))).expandable(expanded);
    kit::card(ui, header, |ui| {
        if let Some(info) = &s.gpu_info {
            let text = if info.memory > 0 { format!("{} · {}", info.name, fmt::bytes(info.memory)) } else { info.name.clone() };
            kit::caption(ui, &text);
        }
        chart(ui, &[Series { values: &s.history.gpu, tint: kit::MINT, filled: true }], s.history.capacity, 1.0, expanded);
        let total = s.gpu_info.as_ref().map(|i| i.memory).unwrap_or(0);
        if total > 0 {
            kit::info(ui, "Memory in use", &format!("{} of {}", fmt::bytes(s.gpu_dedicated), fmt::bytes(total)));
        } else {
            kit::info(ui, "Memory in use", &fmt::bytes(s.gpu_dedicated));
        }
        kit::info(ui, "Shared memory", &fmt::bytes(s.gpu_shared));
    })
}

fn memory_card(ui: &mut Ui, s: &Snapshot, expanded: bool) -> (Rect, bool) {
    let pressure = s.pressure();
    let color = match pressure {
        Pressure::Normal => kit::GREEN,
        Pressure::Elevated => kit::YELLOW,
        Pressure::Critical => kit::RED,
    };
    let header = CardHeader::new("Memory", icon::MEMORY, kit::PURPLE).value(fmt::percent(s.mem_fraction())).badge(pressure.title(), color).expandable(expanded);
    kit::card(ui, header, |ui| {
        if expanded {
            chart(ui, &[Series { values: &s.history.memory, tint: kit::PURPLE, filled: true }], s.history.capacity, 1.0, true);
        }
        let total = s.mem_total.max(1) as f32;
        let apps = s.mem_used.saturating_sub(s.mem_kernel).saturating_sub(s.mem_modified);
        kit::segmented_bar(ui, &[(apps as f32 / total, kit::PURPLE), (s.mem_kernel as f32 / total, kit::ORANGE), (s.mem_modified as f32 / total, kit::PINK)]);
        kit::legend_pair(ui, (kit::PURPLE, "Apps", &fmt::bytes(apps)), (kit::ORANGE, "Kernel", &fmt::bytes(s.mem_kernel)));
        let (l, r) = kit::row_pair(ui);
        kit::paint_legend(ui, l, kit::PINK, "Modified", &fmt::bytes(s.mem_modified));
        kit::paint_info(ui, r, "Page file", &fmt::bytes(s.swap_used));
        kit::info(ui, "Used", &format!("{} of {}", fmt::bytes(s.mem_used), fmt::bytes(s.mem_total)));
        kit::divider(ui);
        kit::info(ui, "Cached", &fmt::bytes(s.mem_standby));
        if s.commit_limit > 0 {
            kit::info(ui, "Committed", &format!("{} of {}", fmt::bytes(s.committed), fmt::bytes(s.commit_limit)));
        }
    })
}

fn network_card(ui: &mut Ui, s: &Snapshot, p: &Prefs, expanded: bool) -> (Rect, bool) {
    let bytes = p.network_in_bytes;
    let header = CardHeader::new("Network", icon::NETWORK, kit::TEAL).expandable(expanded);
    kit::card(ui, header, |ui| {
        let peak = s.history.net_down.iter().chain(s.history.net_up.iter()).cloned().fold(1024.0, f32::max);
        chart(
            ui,
            &[Series { values: &s.history.net_down, tint: kit::TEAL, filled: true }, Series { values: &s.history.net_up, tint: kit::ORANGE, filled: false }],
            s.history.capacity,
            peak,
            expanded,
        );
        kit::legend_pair(ui, (kit::TEAL, "↓ Down", &fmt::rate(s.net_down, false, bytes)), (kit::ORANGE, "↑ Up", &fmt::rate(s.net_up, false, bytes)));
        kit::divider(ui);

        let n = &s.net;
        let has_wifi_adapter = n.adapters.iter().any(|a| a.kind == AdapterKind::WiFi);
        if n.wifi.is_some() || has_wifi_adapter {
            let t = Theme::of(ui);
            let rect = kit::row(ui);
            ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, "Wi‑Fi", kit::regular(11.0), t.secondary);
            match &n.wifi {
                Some(w) => {
                    let mut x = rect.right();
                    if let Some(signal) = w.signal {
                        let r = ui.painter().text(pos2(x, rect.center().y), Align2::RIGHT_CENTER, format!("{signal}%"), kit::regular(11.0), t.secondary);
                        x = r.left() - 6.0;
                        let level = match signal {
                            80.. => 4,
                            60..=79 => 3,
                            40..=59 => 2,
                            _ => 1,
                        };
                        x -= kit::signal_bars(ui, pos2(x, rect.center().y), level) + 6.0;
                    }
                    ui.painter().text(pos2(x, rect.center().y), Align2::RIGHT_CENTER, w.ssid.as_deref().unwrap_or("Connected"), kit::semibold(11.0), t.text);
                }
                None => {
                    ui.painter().text(rect.right_center(), Align2::RIGHT_CENTER, "Not connected", kit::semibold(11.0), t.text);
                }
            }
            if let Some(w) = &n.wifi {
                let channel: Vec<String> = [w.channel.as_ref().map(|c| format!("Ch {c}")), w.band.clone()].into_iter().flatten().collect();
                if !channel.is_empty() {
                    kit::info(ui, "Channel", &channel.join(" · "));
                }
                if let Some(standard) = &w.standard {
                    kit::info(ui, "Standard", standard);
                }
                if let Some(signal) = w.signal {
                    let quality = match signal {
                        80.. => "Excellent",
                        60..=79 => "Good",
                        40..=59 => "Fair",
                        _ => "Poor",
                    };
                    let rate = w.rx_mbps.map(|r| format!(" · {} Mbps", r.round())).unwrap_or_default();
                    kit::info(ui, "Signal quality", &format!("{quality}{rate}"));
                }
                if let Some(security) = &w.security {
                    kit::info(ui, "Security", security);
                }
            }
        }

        for adapter in &n.adapters {
            let t = Theme::of(ui);
            ui.add_space(2.0);
            let rect = kit::row(ui);
            let r = ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, adapter.kind.title(), kit::semibold(11.0), t.text);
            let rates = s.interfaces.iter().find(|i| i.name == adapter.name);
            let mut right_edge = rect.right();
            if let Some(i) = rates {
                let text = format!("↓ {}  ↑ {}", fmt::rate(i.down, false, bytes), fmt::rate(i.up, false, bytes));
                let rr = ui.painter().text(rect.right_center(), Align2::RIGHT_CENTER, text, kit::regular(11.0), t.secondary);
                right_edge = rr.left() - 8.0;
            }
            if adapter.name != adapter.kind.title() {
                let name = kit::elide(ui, &adapter.name, &kit::regular(11.0), (right_edge - r.right() - 4.0).max(10.0));
                ui.painter().text(pos2(r.right() + 4.0, rect.center().y), Align2::LEFT_CENTER, name, kit::regular(11.0), t.tertiary);
            }
            let link = if adapter.kind == AdapterKind::WiFi { n.wifi.as_ref().and_then(|w| w.rx_mbps).map(|m| (m * 1e6) as u64) } else { None }.unwrap_or(adapter.link_speed);
            if link > 0 && adapter.kind != AdapterKind::Virtual {
                kit::info(ui, "Link speed", &fmt::rate(link as f64 / 8.0, false, false));
            }
            for ip in &adapter.ipv4 {
                kit::copy_row(ui, "IPv4", Some(ip));
            }
            if adapter.kind != AdapterKind::Virtual {
                for ip in adapter.ipv6.iter().take(2) {
                    kit::copy_row(ui, "IPv6", Some(ip));
                }
            }
        }
        ui.add_space(2.0);
        kit::copy_row(ui, "Public IPv4", n.public_ipv4.as_deref());
        if let Some(v6) = &n.public_ipv6 {
            kit::copy_row(ui, "Public IPv6", Some(v6));
        }
        kit::info(ui, "Ping 1.1.1.1", &n.ping_ms.map(|m| format!("{m:.0} ms")).unwrap_or_else(|| "—".into()));
    })
}

fn disk_card(ui: &mut Ui, s: &Snapshot, expanded: bool) -> (Rect, bool) {
    let system = s.system_disk().cloned().unwrap_or_default();
    let header = CardHeader::new("Disk", icon::DISK, kit::INDIGO).value(fmt::percent(system.fraction())).expandable(expanded);
    kit::card(ui, header, |ui| {
        if expanded {
            let peak = s.history.disk_read.iter().chain(s.history.disk_write.iter()).cloned().fold(1_000_000.0, f32::max);
            chart(
                ui,
                &[Series { values: &s.history.disk_read, tint: kit::INDIGO, filled: true }, Series { values: &s.history.disk_write, tint: kit::PINK, filled: false }],
                s.history.capacity,
                peak,
                true,
            );
        }
        kit::segmented_bar(ui, &[(system.fraction(), kit::INDIGO)]);
        kit::info(ui, "Used", &format!("{} of {}", fmt::bytes(system.used()), fmt::bytes(system.total)));
        kit::info(ui, "Available", &fmt::bytes(system.free));
        kit::legend_pair(ui, (kit::INDIGO, "Read", &fmt::throughput(s.disk_read)), (kit::PINK, "Write", &fmt::throughput(s.disk_write)));
        let others: Vec<_> = s.disks.iter().filter(|d| d.mount != system.mount).collect();
        if !others.is_empty() {
            kit::divider(ui);
            for d in others {
                let name = if d.label.is_empty() { d.mount.clone() } else { format!("{} {}", d.mount, d.label) };
                kit::info(ui, &name, &format!("{} free of {}", fmt::bytes(d.free), fmt::bytes(d.total)));
            }
        }
    })
}

fn sensors_card(ui: &mut Ui, s: &Snapshot, p: &Prefs) -> (Rect, bool) {
    let value = s.cpu_temperature().map(|t| fmt::temperature(t, p.fahrenheit)).unwrap_or_default();
    kit::card(ui, CardHeader::new("Sensors", icon::SENSORS, kit::RED).value(value), |ui| {
        for (label, celsius) in &s.temperatures {
            kit::info(ui, label, &fmt::temperature(*celsius, p.fahrenheit));
        }
    })
}

// MARK: Processes

/// One app or process in a list, ready to draw.
struct Entry {
    name: String,
    exe: String,
    pids: Vec<u32>,
    count: usize,
    has_window: bool,
}

impl Entry {
    fn from_group(g: &ProcessGroup) -> Self {
        Self { name: g.name.clone(), exe: g.exe.clone(), pids: g.pids.clone(), count: g.pids.len(), has_window: g.has_window }
    }
    fn from_process(p: &Process) -> Self {
        Self { name: p.name.clone(), exe: p.exe.clone(), pids: vec![p.pid], count: 1, has_window: p.has_window }
    }
}

impl App {
    fn processes(&mut self, ui: &mut Ui, s: &Snapshot, p: &Prefs) {
        let groups = s.groups();
        // (entry, cpu, memory, gpu, read, write)
        let rows: Vec<(Entry, f32, u64, f32, f64, f64)> = if self.by_process {
            s.processes.iter().map(|p| (Entry::from_process(p), p.cpu, p.memory, p.gpu, p.disk_read, p.disk_write)).collect()
        } else {
            groups.iter().map(|g| (Entry::from_group(g), g.cpu, g.memory, g.gpu, g.disk_read, g.disk_write)).collect()
        };
        let loading = s.processes.is_empty();

        two_columns(
            ui,
            |ui, column| {
                if column == 0 {
                self.force_quit_button(ui, &groups, p);
                ui.vertical_centered(|ui| {
                    if let Some(i) = kit::segmented(ui, &["By app", "By process"], self.by_process as usize) {
                        self.by_process = i == 1;
                    }
                });
                let mut by_cpu: Vec<_> = rows.iter().collect();
                by_cpu.sort_by(|a, b| b.1.total_cmp(&a.1));
                kit::card(ui, CardHeader::new("Top CPU", icon::CPU, kit::BLUE), |ui| {
                    if loading {
                        kit::caption(ui, "Collecting…");
                    }
                    for (entry, cpu, ..) in by_cpu.iter().take(7) {
                        self.app_row(ui, entry, &format!("{:.1}%", cpu * 100.0));
                    }
                });
                let mut by_memory: Vec<_> = rows.iter().collect();
                by_memory.sort_by(|a, b| b.2.cmp(&a.2));
                kit::card(ui, CardHeader::new("Top memory", icon::MEMORY, kit::PURPLE), |ui| {
                    for (entry, _, memory, ..) in by_memory.iter().take(7) {
                        self.app_row(ui, entry, &fmt::bytes(*memory));
                    }
                });
                let mut by_gpu: Vec<_> = rows.iter().filter(|r| r.3 > 0.001).collect();
                by_gpu.sort_by(|a, b| b.3.total_cmp(&a.3));
                kit::card(ui, CardHeader::new("Top GPU", icon::GPU, kit::MINT), |ui| {
                    if by_gpu.is_empty() {
                        kit::caption(ui, "Nothing is using the GPU right now.");
                    }
                    for (entry, _, _, gpu, ..) in by_gpu.iter().take(5) {
                        self.app_row(ui, entry, &fmt::percent(*gpu));
                    }
                    kit::footnote(ui, "Each app's busiest GPU engine, as in Task Manager.");
                });
            } else {
                self.find_card(ui, s);
                self.ports_card(ui, s, &groups);
                let mut by_disk: Vec<_> = rows.iter().filter(|r| r.4 + r.5 > 0.0).collect();
                by_disk.sort_by(|a, b| (b.4 + b.5).total_cmp(&(a.4 + a.5)));
                kit::card(ui, CardHeader::new("Top disk", icon::DISK, kit::INDIGO), |ui| {
                    if by_disk.is_empty() && !loading {
                        kit::caption(ui, "No disk activity.");
                    }
                    for (entry, _, _, _, read, write) in by_disk.iter().take(5) {
                        self.app_row(ui, entry, &format!("R {}  W {}", fmt::throughput(*read), fmt::throughput(*write)));
                    }
                });
                docker_card(ui, s);
            }
            },
        );
    }

    fn force_quit_button(&mut self, ui: &mut Ui, groups: &[ProcessGroup], p: &Prefs) {
        let targets: Vec<&ProcessGroup> = groups
            .iter()
            .filter(|g| g.has_window)
            .filter(|g| {
                let name = g.name.to_lowercase();
                !NEVER_QUIT.contains(&name.as_str()) && !p.keep_running.contains(&name)
            })
            .collect();
        let id = ui.id().with("force-quit");
        let confirming = ui.data(|d| d.get_temp::<Instant>(id)).is_some_and(|at| at.elapsed() < Duration::from_secs(3));
        let (rect, response) = ui.allocate_exact_size(vec2(COLUMN, 30.0), Sense::click());
        let base = if response.hovered() { Color32::from_rgb(235, 80, 74) } else { Color32::from_rgb(224, 72, 66) };
        kit::gradient_rounded(ui.painter(), rect, 8.0, Color32::from_rgb(240, 100, 92), base);
        let text = if confirming { format!("Click again to quit {} apps", targets.len()) } else { "Force quit all apps".to_string() };
        let tw = kit::text_width(ui, &text, kit::semibold(13.0));
        let x = rect.center().x - (tw + 22.0) / 2.0;
        ui.painter().circle_filled(pos2(x + 8.0, rect.center().y), 8.0, Color32::WHITE);
        ui.painter().text(pos2(x + 8.0, rect.center().y), Align2::CENTER_CENTER, icon::CLOSE, kit::icons(7.0), base);
        ui.painter().text(pos2(x + 22.0, rect.center().y), Align2::LEFT_CENTER, &text, kit::semibold(13.0), Color32::WHITE);
        let response = response.on_hover_text("Ends every app with a window except the ones in Settings › Keep running").on_hover_cursor(egui::CursorIcon::PointingHand);
        if confirming {
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }
        if response.clicked() {
            if confirming {
                ui.data_mut(|d| d.remove::<Instant>(id));
                for g in targets {
                    for pid in &g.pids {
                        winapi::end_process(*pid);
                    }
                }
                self.shared.poke();
            } else {
                ui.data_mut(|d| d.insert_temp(id, Instant::now()));
            }
        }
    }

    /// Icon, name, process count, value and a close button.
    fn app_row(&mut self, ui: &mut Ui, entry: &Entry, value: &str) {
        let t = Theme::of(ui);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
        self.icons.paint(ui, Rect::from_min_size(pos2(rect.left(), rect.center().y - 8.0), vec2(16.0, 16.0)), &entry.exe);
        let close_x = rect.right() - 7.0;
        let value_right = close_x - 14.0;
        let vr = ui.painter().text(pos2(value_right, rect.center().y), Align2::RIGHT_CENTER, value, kit::semibold(11.0), t.text);
        let badge_w = if entry.count > 1 { kit::text_width(ui, &entry.count.to_string(), kit::semibold(10.0)) + 12.0 + 7.0 } else { 0.0 };
        let max_name = (vr.left() - rect.left() - 23.0 - badge_w - 8.0).max(20.0);
        let name = kit::elide(ui, &entry.name, &kit::regular(12.0), max_name);
        let nr = ui.painter().text(pos2(rect.left() + 23.0, rect.center().y), Align2::LEFT_CENTER, name, kit::regular(12.0), t.text);
        if entry.count > 1 {
            kit::count_badge(ui, pos2(nr.right() + 7.0, rect.center().y), entry.count);
        }
        self.close_control(ui, pos2(close_x, rect.center().y), entry);
    }

    /// Apps with a window close politely; anything else needs a second click to end.
    fn close_control(&mut self, ui: &mut Ui, center: egui::Pos2, entry: &Entry) {
        let first = entry.pids.first().copied().unwrap_or(0);
        let id = ui.id().with(("close", first, &entry.name, center.x as i32, center.y as i32));
        let pending = self.pending_end.is_some_and(|(pid, at)| pid == first && at.elapsed() < Duration::from_secs(3));
        if pending {
            let rect = Rect::from_center_size(center, vec2(14.0, 14.0));
            let response = ui.interact(rect, id, Sense::click());
            ui.painter().circle_filled(center, 7.0, kit::RED);
            let d = 2.6;
            let stroke = egui::Stroke::new(1.5_f32, Color32::WHITE);
            ui.painter().line_segment([center + vec2(-d, -d), center + vec2(d, d)], stroke);
            ui.painter().line_segment([center + vec2(-d, d), center + vec2(d, -d)], stroke);
            if response.on_hover_text("Click again to end it").clicked() {
                for pid in &entry.pids {
                    winapi::end_process(*pid);
                }
                self.pending_end = None;
                self.shared.poke();
            }
            ui.ctx().request_repaint_after(Duration::from_millis(500));
            return;
        }
        let tooltip = if entry.has_window { format!("Close {}", entry.name) } else { format!("End {}", entry.name) };
        if kit::close_button(ui, center, id, &tooltip) {
            if entry.has_window {
                system::close_windows(&entry.pids);
            } else {
                self.pending_end = Some((first, Instant::now()));
            }
        }
    }

    fn find_card(&mut self, ui: &mut Ui, s: &Snapshot) {
        let t = Theme::of(ui);
        let search = &mut self.search;
        let mut results = Vec::new();
        kit::card(ui, CardHeader::new("Find a process", icon::SEARCH, kit::GRAY), |ui| {
            egui::Frame::new()
                .fill(if t.dark { Color32::from_black_alpha(70) } else { Color32::WHITE })
                .stroke(egui::Stroke::new(1.0_f32, t.primary(0.08)))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(8, 5))
                .show(ui, |ui| {
                    ui.add(egui::TextEdit::singleline(search).hint_text("Name or PID").frame(false).font(kit::regular(12.0)).desired_width(f32::INFINITY));
                });
            let query = search.trim().to_lowercase();
            if !query.is_empty() {
                let pid: Option<u32> = query.parse().ok();
                results = s
                    .processes
                    .iter()
                    .filter(|p| Some(p.pid) == pid || p.name.to_lowercase().contains(&query))
                    .take(8)
                    .cloned()
                    .collect::<Vec<_>>();
            }
        });
        if !self.search.trim().is_empty() {
            // Results are drawn in their own card so the search box keeps its place.
            kit::card(ui, CardHeader::new("Matches", icon::SEARCH, kit::GRAY).value(results.len().to_string()), |ui| {
                if results.is_empty() {
                    kit::caption(ui, "No process matches.");
                }
                for p in &results {
                    let entry = Entry::from_process(p);
                    self.app_row(ui, &entry, &format!("{} · {}", p.pid, fmt::bytes(p.memory)));
                }
            });
        }
    }

    fn ports_card(&mut self, ui: &mut Ui, s: &Snapshot, groups: &[ProcessGroup]) {
        let t = Theme::of(ui);
        let names: HashMap<u32, (&str, &str, bool)> = s.processes.iter().map(|p| (p.pid, (p.name.as_str(), p.exe.as_str(), p.has_window))).collect();
        let _ = groups;
        let shown = if self.ports_expanded { s.ports.len() } else { 8 };
        let header = CardHeader::new("Listening ports", icon::PORTS, kit::ORANGE).value(s.ports.len().to_string());
        let mut toggle = false;
        kit::card(ui, header, |ui| {
            if s.ports.is_empty() {
                kit::caption(ui, if s.processes.is_empty() { "Collecting…" } else { "Nothing is listening." });
            }
            for port in s.ports.iter().take(shown) {
                let (name, exe, has_window) = names.get(&port.pid).copied().unwrap_or(("Unknown", "", false));
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
                ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, format!(":{}", port.port), kit::semibold(12.0), t.text);
                let icon_rect = Rect::from_min_size(pos2(rect.left() + 60.0, rect.center().y - 8.0), vec2(16.0, 16.0));
                self.icons.paint(ui, icon_rect, exe);
                let close_x = rect.right() - 7.0;
                let (tag, tag_color, tag_fill) = if port.public { ("Network", kit::ORANGE, kit::ORANGE.gamma_multiply(0.15)) } else { ("This PC", t.secondary, t.fill) };
                let tw = kit::text_width(ui, tag, kit::semibold(10.0)) + 12.0;
                let tag_rect = Rect::from_min_size(pos2(close_x - 14.0 - tw, rect.center().y - 8.0), vec2(tw, 16.0));
                ui.painter().rect_filled(tag_rect, CornerRadius::same(5), tag_fill);
                ui.painter().text(tag_rect.center(), Align2::CENTER_CENTER, tag, kit::semibold(10.0), tag_color);
                let name = kit::elide(ui, name, &kit::regular(12.0), tag_rect.left() - icon_rect.right() - 14.0);
                ui.painter().text(pos2(icon_rect.right() + 7.0, rect.center().y), Align2::LEFT_CENTER, name.as_str(), kit::regular(12.0), t.text);
                let entry = Entry { name, exe: exe.to_string(), pids: vec![port.pid], count: 1, has_window };
                self.close_control(ui, pos2(close_x, rect.center().y), &entry);
            }
            if s.ports.len() > 8 {
                let text = if self.ports_expanded { "Show less".to_string() } else { format!("+ {} more", s.ports.len() - 8) };
                let r = kit::row(ui);
                let tr = ui.painter().text(r.left_center(), Align2::LEFT_CENTER, text, kit::regular(11.0), t.tertiary);
                if ui.interact(tr, ui.id().with("ports-more"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    toggle = true;
                }
            }
        });
        if toggle {
            self.ports_expanded = !self.ports_expanded;
        }
    }
}

fn docker_card(ui: &mut Ui, s: &Snapshot) {
    let Some(state) = &s.docker else { return };
    let t = Theme::of(ui);
    let value = match state {
        Some(c) => format!("{} running", c.len()),
        None => "Not running".into(),
    };
    kit::card(ui, CardHeader::new("Docker", icon::DOCKER, kit::BLUE).value(value), |ui| match state {
        None => kit::caption(ui, "Docker isn't running, or isn't installed."),
        Some(c) if c.is_empty() => kit::caption(ui, "No containers"),
        Some(containers) => {
            for c in containers.iter().take(8) {
                let rect = kit::row(ui);
                let r = ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, &c.name, kit::semibold(11.0), t.text);
                let status = ui.painter().text(rect.right_center(), Align2::RIGHT_CENTER, &c.status, kit::regular(10.0), t.secondary);
                let image = kit::elide(ui, &c.image, &kit::regular(10.0), status.left() - r.right() - 14.0);
                ui.painter().text(pos2(r.right() + 6.0, rect.center().y), Align2::LEFT_CENTER, image, kit::regular(10.0), t.tertiary);
            }
        }
    });
}

// MARK: Cleanup

impl App {
    fn cleanup_tab(&mut self, ui: &mut Ui, s: &Snapshot, p: &Prefs) {
        let state = self.cleanup.lock().unwrap().clone();
        let mut actions: Vec<Box<dyn FnOnce(&App)>> = Vec::new();
        two_columns(
            ui,
            |ui, column| {
                if column == 0 {
                let system = s.system_disk().cloned().unwrap_or_default();
                let header = CardHeader::new("Free up space", icon::SPARKLE, kit::PURPLE).value(format!("{} free", fmt::bytes(system.free)));
                kit::card(ui, header, |ui| {
                    let low = system.total > 0 && (system.free as f64) < system.total as f64 * 0.1;
                    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
                    kit::level_bar(ui, bar, system.fraction(), if low { kit::RED } else { kit::BLUE });
                    if state.general.is_empty() {
                        kit::caption(ui, "Measuring…");
                    }
                    for item in &state.general {
                        let symbol = match item.action {
                            cleanup::Action::EmptyRecycleBin => icon::TRASH,
                            cleanup::Action::RecycleContents => icon::DOWNLOAD,
                            _ if item.title == "Logs" => icon::LOGS,
                            _ => icon::BOX,
                        };
                        let button = match item.action {
                            cleanup::Action::EmptyRecycleBin => "Empty",
                            cleanup::Action::RecycleContents => "Move to Recycle Bin",
                            cleanup::Action::DeleteContents => "Clear",
                        };
                        if cleanup_row(ui, symbol, &item.title, &item.subtitle, None, &fmt::bytes(item.size), button, state.busy.contains(&item.title), item.size > 0) {
                            let item = item.clone();
                            actions.push(Box::new(move |app: &App| cleanup::perform(app.cleanup.clone(), item, 0)));
                        }
                    }
                });

                if !state.developer.is_empty() {
                    kit::card(ui, CardHeader::new("Developer caches", icon::HAMMER, kit::ORANGE), |ui| {
                        for item in &state.developer {
                            if cleanup_row(ui, icon::BOX, &item.title, &item.subtitle, None, &fmt::bytes(item.size), "Clear", state.busy.contains(&item.title), item.size > 0) {
                                let item = item.clone();
                                actions.push(Box::new(move |app: &App| cleanup::perform(app.cleanup.clone(), item, 0)));
                            }
                        }
                        kit::footnote(ui, "These download again the next time a project needs them.");
                    });
                }

                self.space_map(ui, &state, &mut actions);
            } else {
                docker_cleanup(ui, &state, &mut actions);
                self.unused_apps(ui, &state, p);
                kit::card(ui, CardHeader::new("Windows storage", icon::STORAGE, kit::GRAY), |ui| {
                    kit::caption(ui, "Windows groups system files, updates, restore points and app data under System & reserved. See what's in yours.");
                    if kit::button(ui, "Open Storage settings", true).clicked() {
                        cleanup::open_storage_settings();
                        winapi::hide_panel(&self.shared);
                    }
                });
            }
            },
        );
        for action in actions {
            action(self);
        }
    }

    fn space_map(&mut self, ui: &mut Ui, state: &cleanup::State, actions: &mut Vec<Box<dyn FnOnce(&App)>>) {
        let t = Theme::of(ui);
        kit::card(ui, CardHeader::new("Space map", icon::MAP, kit::TEAL), |ui| {
            let home = PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default());
            match &state.space_root {
                None => {
                    ui.label(egui::RichText::new("~").font(kit::semibold(12.0)).color(t.text));
                    if kit::button(ui, "Scan home folder", true).clicked() {
                        actions.push(Box::new(move |app: &App| cleanup::scan_space(app.cleanup.clone(), home)));
                    }
                }
                Some(root) => {
                    let shown = root.to_string_lossy().replace(&home.to_string_lossy().to_string(), "~");
                    let rect = kit::row(ui);
                    let shown = kit::elide_middle(ui, &shown, &kit::semibold(11.0), rect.width() - 120.0);
                    ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, shown, kit::semibold(11.0), t.text);
                    ui.horizontal(|ui| {
                        if let Some(parent) = root.parent().map(|p| p.to_path_buf()) {
                            if kit::button(ui, "Up", true).clicked() {
                                actions.push(Box::new(move |app: &App| cleanup::scan_space(app.cleanup.clone(), parent)));
                            }
                        }
                        if kit::button(ui, "Open in Explorer", true).clicked() {
                            cleanup::open_in_explorer(root);
                        }
                        if state.space_scanning {
                            ui.add(egui::Spinner::new().size(12.0));
                        }
                    });
                    let largest = state.space.first().map(|e| e.size).unwrap_or(1).max(1);
                    for entry in state.space.iter().take(12) {
                        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), if entry.is_dir { Sense::click() } else { Sense::hover() });
                        let top = Rect::from_min_size(rect.min, vec2(rect.width(), 15.0));
                        let symbol = if entry.is_dir { icon::FOLDER } else { icon::LOGS };
                        ui.painter().text(pos2(top.left() + 7.0, top.center().y), Align2::CENTER_CENTER, symbol, kit::icons(11.0), t.secondary);
                        let size = ui.painter().text(top.right_center(), Align2::RIGHT_CENTER, fmt::bytes(entry.size), kit::semibold(11.0), t.text);
                        let name = kit::elide(ui, &entry.name, &kit::regular(11.0), size.left() - top.left() - 30.0);
                        let color = if response.hovered() && entry.is_dir { kit::BLUE } else { t.text };
                        ui.painter().text(pos2(top.left() + 20.0, top.center().y), Align2::LEFT_CENTER, name, kit::regular(11.0), color);
                        let bar = Rect::from_min_size(pos2(rect.left() + 20.0, rect.bottom() - 6.0), vec2(rect.width() - 20.0, 4.0));
                        kit::level_bar(ui, bar, entry.size as f32 / largest as f32, kit::TEAL);
                        if entry.is_dir && response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            let path = entry.path.clone();
                            actions.push(Box::new(move |app: &App| cleanup::scan_space(app.cleanup.clone(), path)));
                        }
                    }
                }
            }
        });
    }

    fn unused_apps(&mut self, ui: &mut Ui, state: &cleanup::State, p: &Prefs) {
        let t = Theme::of(ui);
        let total: u64 = state.apps.iter().map(|a| a.size).sum();
        let shown = if self.apps_expanded { state.apps.len() } else { 8 };
        let mut toggle = false;
        kit::card(ui, CardHeader::new("Unused apps", icon::APPS, kit::PINK).value(fmt::bytes(total)), |ui| {
            let period = match p.unused_app_days {
                30 => "1 month",
                365 => "1 year",
                d => {
                    let months = d / 30;
                    if months == 3 { "3 months" } else { "6 months" }
                }
            };
            kit::caption(ui, &format!("Not opened in {period} or more"));
            if state.scanning && state.apps.is_empty() {
                kit::caption(ui, "Looking…");
            }
            for app in state.apps.iter().take(shown) {
                let subtitle = match app.last_used {
                    Some(t) => {
                        let days = t.elapsed().map(|d| d.as_secs() / 86_400).unwrap_or(0);
                        format!("Last used {}", fmt::ago(days))
                    }
                    None => "Never opened from Start".into(),
                };
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
                ui.painter().text(pos2(rect.left() + 8.0, rect.center().y), Align2::CENTER_CENTER, icon::APPS, kit::icons(14.0), t.secondary);
                let button_w = kit::text_width(ui, "Uninstall", kit::regular(11.0)) + 20.0;
                let button_rect = Rect::from_min_size(pos2(rect.right() - button_w, rect.center().y - 11.0), vec2(button_w, 22.0));
                let size = ui.painter().text(pos2(button_rect.left() - 10.0, rect.center().y), Align2::RIGHT_CENTER, fmt::bytes(app.size), kit::semibold(11.0), t.text);
                let max = size.left() - rect.left() - 34.0;
                ui.painter().text(pos2(rect.left() + 24.0, rect.top() + 8.0), Align2::LEFT_CENTER, kit::elide(ui, &app.name, &kit::semibold(11.0), max), kit::semibold(11.0), t.text);
                ui.painter().text(pos2(rect.left() + 24.0, rect.top() + 22.0), Align2::LEFT_CENTER, subtitle, kit::regular(10.0), t.secondary);
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(button_rect));
                if kit::button(&mut child, "Uninstall", true).on_hover_text("Opens the app's uninstaller").clicked() {
                    cleanup::uninstall(app);
                }
            }
            if state.apps.len() > 8 {
                let text = if self.apps_expanded { "Show less".to_string() } else { format!("+ {} more", state.apps.len() - 8) };
                let r = kit::row(ui);
                let tr = ui.painter().text(r.left_center(), Align2::LEFT_CENTER, text, kit::regular(11.0), t.tertiary);
                if ui.interact(tr, ui.id().with("apps-more"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    toggle = true;
                }
            }
        });
        if toggle {
            self.apps_expanded = !self.apps_expanded;
        }
    }
}

/// Icon, title over subtitle, size, and a confirm button. True when confirmed.
#[allow(clippy::too_many_arguments)]
fn cleanup_row(ui: &mut Ui, symbol: &str, title: &str, subtitle: &str, subtitle_color: Option<Color32>, size: &str, button: &str, busy: bool, enabled: bool) -> bool {
    let t = Theme::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
    ui.painter().text(pos2(rect.left() + 9.0, rect.center().y), Align2::CENTER_CENTER, symbol, kit::icons(15.0), t.secondary);
    let button_w = (kit::text_width(ui, button, kit::regular(11.0)) + 20.0).max(60.0);
    let button_rect = Rect::from_min_size(pos2(rect.right() - button_w, rect.center().y - 11.0), vec2(button_w, 22.0));
    let size_rect = ui.painter().text(pos2(button_rect.left() - 10.0, rect.center().y), Align2::RIGHT_CENTER, size, kit::semibold(11.0), t.text);
    let max = size_rect.left() - rect.left() - 36.0;
    ui.painter().text(pos2(rect.left() + 26.0, rect.top() + 8.0), Align2::LEFT_CENTER, kit::elide(ui, title, &kit::semibold(11.0), max), kit::semibold(11.0), t.text);
    ui.painter().text(pos2(rect.left() + 26.0, rect.top() + 22.0), Align2::LEFT_CENTER, kit::elide(ui, subtitle, &kit::regular(10.0), max), kit::regular(10.0), subtitle_color.unwrap_or(t.secondary));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(button_rect).layout(Layout::right_to_left(Align::Center)));
    kit::confirm_button(&mut child, title, button, "Confirm", busy, enabled)
}

fn docker_cleanup(ui: &mut Ui, state: &cleanup::State, actions: &mut Vec<Box<dyn FnOnce(&App)>>) {
    let Some(usage) = &state.docker else {
        if !state.scanning {
            kit::card(ui, CardHeader::new("Docker cleanup", icon::DOCKER, kit::BLUE), |ui| kit::caption(ui, "Docker isn't running, or isn't installed."));
        }
        return;
    };
    let total: u64 = usage.iter().map(|u| u.reclaimable).sum();
    kit::card(ui, CardHeader::new("Docker cleanup", icon::DOCKER, kit::BLUE).value(format!("{} freeable", fmt::bytes(total))), |ui| {
        for u in usage {
            let (title, subtitle, warn) = match u.kind.as_str() {
                "Images" => ("Unused images", "Not used by any container".to_string(), false),
                "Containers" => ("Stopped containers", format!("{} containers, {} total", u.count, u.total), false),
                "Local Volumes" => ("Unused volumes", "Deletes data stored in them".to_string(), true),
                "Build Cache" => ("Build cache", format!("{} items, {} total", u.count, u.total), false),
                _ => continue,
            };
            let color = warn.then_some(kit::ORANGE);
            if cleanup_row(ui, icon::BOX, title, &subtitle, color, &fmt::bytes(u.reclaimable), "Remove", state.busy.contains(&u.kind), u.reclaimable > 0) {
                let kind = u.kind.clone();
                actions.push(Box::new(move |app: &App| cleanup::prune_docker(app.cleanup.clone(), kind)));
            }
        }
        kit::footnote(ui, "Docker Desktop hands freed space back to Windows gradually.");
    });
}

// MARK: Settings

impl App {
    fn settings(&mut self, ui: &mut Ui, p: &Prefs) {
        two_columns(
            ui,
            |ui, column| {
                if column == 0 {
                kit::section_card(ui, "Taskbar", None, |ui| {
                    let mut show = p.show_on_taskbar;
                    setting_row(ui, "Show stats on taskbar", |ui| {
                        if kit::switch(ui, &mut show) {
                            tray::set_show_on_taskbar(show);
                        }
                    });
                    let items: [(&str, bool, fn(&mut Prefs, bool)); 6] = [
                        ("CPU", p.bar_cpu, |p, v| p.bar_cpu = v),
                        ("Memory", p.bar_memory, |p, v| p.bar_memory = v),
                        ("GPU", p.bar_gpu, |p, v| p.bar_gpu = v),
                        ("Disk", p.bar_disk, |p, v| p.bar_disk = v),
                        ("Network", p.bar_network, |p, v| p.bar_network = v),
                        ("Temp", p.bar_temperature, |p, v| p.bar_temperature = v),
                    ];
                    for (row, range) in [(0, 0..4), (1, 4..6)] {
                        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
                        let n = range.len() as f32;
                        let w = (rect.width() - 8.0 * (n - 1.0)) / n;
                        for (i, k) in range.enumerate() {
                            let (title, on, set) = items[k];
                            let r = Rect::from_min_size(pos2(rect.left() + i as f32 * (w + 8.0), rect.top()), vec2(w, rect.height()));
                            if kit::chip(ui, r, ui.id().with(("chip", row, k)), title, on) {
                                self.update_prefs(|p| set(p, !on));
                            }
                        }
                    }
                    let styles = [BarStyle::Classic, BarStyle::Pills, BarStyle::Rings];
                    let current = styles.iter().position(|s| *s == p.bar_style).unwrap_or(0);
                    if let Some(i) = kit::segmented(ui, &["Classic", "Pills", "Rings"], current) {
                        self.update_prefs(|p| p.bar_style = styles[i]);
                    }
                    if p.bar_style == BarStyle::Classic {
                        let mut gauges = p.bar_gauges;
                        setting_row(ui, "Show gauges", |ui| {
                            if kit::switch(ui, &mut gauges) {
                                self.update_prefs(|p| p.bar_gauges = gauges);
                            }
                        });
                    }
                });

                kit::section_card(ui, "Alerts", None, |ui| {
                    let mut alerts = p.alerts;
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
                    let t = Theme::of(ui);
                    let r = ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, "Alert on high usage", kit::regular(11.0), t.text);
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(r.right() + 12.0, rect.top() + 1.0), vec2(30.0, 16.0))));
                    if kit::switch(&mut child, &mut alerts) {
                        self.update_prefs(|p| p.alerts = alerts);
                    }
                    kit::caption(ui, "Turns the taskbar label red and sends a notification when CPU stays above 90% for a minute, memory is almost full, or less than 10 GB of disk is free.");
                });

                kit::section_card(ui, "General", None, |ui| {
                    setting_row(ui, "Update every", |ui| {
                        let current = UPDATE_INTERVALS.iter().position(|s| *s == p.interval_secs).unwrap_or(1);
                        if let Some(i) = kit::segmented(ui, &["1 s", "2 s", "5 s"], current) {
                            self.update_prefs(|p| p.interval_secs = UPDATE_INTERVALS[i]);
                        }
                    });
                    setting_row(ui, "Temperature", |ui| {
                        if let Some(i) = kit::segmented(ui, &["°C", "°F"], p.fahrenheit as usize) {
                            self.update_prefs(|p| p.fahrenheit = i == 1);
                        }
                    });
                    setting_row(ui, "Network speeds", |ui| {
                        if let Some(i) = kit::segmented(ui, &["Bits", "Bytes"], p.network_in_bytes as usize) {
                            self.update_prefs(|p| p.network_in_bytes = i == 1);
                        }
                    });
                    setting_row(ui, "Unused apps after", |ui| {
                        let current = UNUSED_APP_DAYS.iter().position(|d| *d == p.unused_app_days).unwrap_or(1);
                        if let Some(i) = kit::segmented(ui, &["1 mo", "3 mo", "6 mo", "1 yr"], current) {
                            self.update_prefs(|p| p.unused_app_days = UNUSED_APP_DAYS[i]);
                            self.cleanup_scanned = None;
                        }
                    });
                    let mut autostart = winapi::AUTOSTART.load(Ordering::Relaxed);
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
                    let t = Theme::of(ui);
                    let r = ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, "Launch at sign-in", kit::regular(11.0), t.text);
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(r.right() + 12.0, rect.top() + 1.0), vec2(30.0, 16.0))));
                    if kit::switch(&mut child, &mut autostart) {
                        // Shows the new state at once; the task is created in the background.
                        winapi::AUTOSTART.store(autostart, Ordering::Relaxed);
                        std::thread::spawn(move || winapi::set_autostart(autostart));
                    }
                });
            } else {
                self.overview_cards_settings(ui, p);
                self.keep_running_settings(ui, p);
                self.updates_settings(ui, p);
            }
            },
        );
    }

    fn overview_cards_settings(&mut self, ui: &mut Ui, p: &Prefs) {
        let t = Theme::of(ui);
        let order = p.overview_order.clone();
        kit::section_card(ui, "Overview cards", None, |ui| {
            for (i, card) in order.iter().enumerate() {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
                let check = Rect::from_min_size(pos2(rect.left(), rect.center().y - 8.0), vec2(16.0, 16.0));
                let on = !p.overview_hidden.contains(card);
                if kit::checkbox(ui, check, ui.id().with(("card-check", i)), on) {
                    let card = *card;
                    self.update_prefs(|p| {
                        if on {
                            p.overview_hidden.push(card);
                        } else {
                            p.overview_hidden.retain(|c| *c != card);
                        }
                    });
                }
                let symbol = match card {
                    OverviewCard::Cpu => icon::CPU,
                    OverviewCard::Gpu => icon::GPU,
                    OverviewCard::Memory => icon::MEMORY,
                    OverviewCard::Network => icon::NETWORK,
                    OverviewCard::Disk => icon::DISK,
                    OverviewCard::Sensors => icon::SENSORS,
                };
                ui.painter().text(pos2(check.right() + 16.0, rect.center().y), Align2::CENTER_CENTER, symbol, kit::icons(13.0), t.secondary);
                ui.painter().text(pos2(check.right() + 32.0, rect.center().y), Align2::LEFT_CENTER, card.title(), kit::regular(12.0), t.text);
                for (k, (symbol, enabled, delta)) in [(icon::CHEVRON_UP, i > 0, -1i32), (icon::CHEVRON_DOWN, i + 1 < order.len(), 1)].into_iter().enumerate() {
                    let center = pos2(rect.right() - 28.0 + k as f32 * 20.0, rect.center().y);
                    let r = Rect::from_center_size(center, vec2(18.0, 18.0));
                    let response = ui.interact(r, ui.id().with(("move", i, k)), if enabled { Sense::click() } else { Sense::hover() });
                    let color = if !enabled { t.primary(0.15) } else if response.hovered() { t.text } else { t.secondary };
                    ui.painter().text(center, Align2::CENTER_CENTER, symbol, kit::icons(10.0), color);
                    if enabled && response.clicked() {
                        let card = *card;
                        self.update_prefs(|p| {
                            if let Some(pos) = p.overview_order.iter().position(|c| *c == card) {
                                let to = (pos as i32 + delta) as usize;
                                p.overview_order.swap(pos, to);
                            }
                        });
                    }
                }
            }
            kit::footnote(ui, "Cards fill whichever column is shorter. Cards without data on this PC stay hidden.");
        });
    }

    fn keep_running_settings(&mut self, ui: &mut Ui, p: &Prefs) {
        let t = Theme::of(ui);
        let snapshot = self.shared.snapshot.lock().unwrap().clone();
        let popup_id = ui.id().with("keep-running-popup");
        let mut add_rect = None;
        kit::section_card(
            ui,
            "Keep running on force quit",
            Some(&mut |ui: &mut Ui, rect: Rect| {
                let r = Rect::from_min_max(pos2(rect.right() - 50.0, rect.top() - 2.0), pos2(rect.right(), rect.bottom() + 2.0));
                let response = ui.interact(r, ui.id().with("keep-add"), Sense::click());
                let color = if response.hovered() { kit::BLUE } else { t.text };
                ui.painter().text(pos2(r.left(), r.center().y), Align2::LEFT_CENTER, icon::ADD, kit::icons(11.0), color);
                ui.painter().text(pos2(r.left() + 16.0, r.center().y), Align2::LEFT_CENTER, "Add", kit::regular(12.0), color);
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    ui.memory_mut(|m| m.toggle_popup(popup_id));
                }
                add_rect = Some(r);
            }),
            |ui| {
                if p.keep_running.is_empty() {
                    kit::caption(ui, "Apps listed here survive “Force quit all apps”.");
                }
                let exes: HashMap<String, String> = snapshot.processes.iter().map(|p| (p.name.to_lowercase(), p.exe.clone())).collect();
                for name in &p.keep_running {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
                    self.icons.paint(ui, Rect::from_min_size(pos2(rect.left(), rect.center().y - 8.0), vec2(16.0, 16.0)), exes.get(name).map(|s| s.as_str()).unwrap_or(""));
                    ui.painter().text(pos2(rect.left() + 23.0, rect.center().y), Align2::LEFT_CENTER, name, kit::regular(12.0), t.text);
                    let center = pos2(rect.right() - 8.0, rect.center().y);
                    let response = ui.interact(Rect::from_center_size(center, vec2(16.0, 16.0)), ui.id().with(("keep-remove", name)), Sense::click());
                    ui.painter().circle_filled(center, 7.0, if response.hovered() { t.secondary } else { t.tertiary });
                    ui.painter().hline(center.x - 3.0..=center.x + 3.0, center.y, egui::Stroke::new(1.5_f32, t.background));
                    if response.clicked() {
                        let name = name.clone();
                        self.update_prefs(|p| p.keep_running.retain(|n| *n != name));
                    }
                }
            },
        );
        if let Some(anchor) = add_rect {
            let response = ui.interact(anchor, ui.id().with("keep-add-anchor"), Sense::hover());
            let mut candidates: Vec<(String, String)> = snapshot
                .groups()
                .into_iter()
                .filter(|g| g.has_window)
                .map(|g| (g.name.to_lowercase(), g.exe))
                .filter(|(n, _)| !p.keep_running.contains(n) && !NEVER_QUIT.contains(&n.as_str()))
                .collect();
            candidates.sort();
            #[allow(deprecated)]
            egui::popup::popup_below_widget(ui, popup_id, &response, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                ui.set_min_width(200.0);
                if candidates.is_empty() {
                    ui.label(if snapshot.processes.is_empty() { "Open the Processes tab first." } else { "No other apps are open." });
                }
                for (name, _) in candidates {
                    if ui.button(&name).clicked() {
                        self.update_prefs(|p| p.keep_running.push(name.clone()));
                    }
                }
            });
        }
    }
}

/// Label on the left, control on the right.
fn setting_row(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    let t = Theme::of(ui);
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 22.0), Layout::right_to_left(Align::Center), |ui| {
        add(ui);
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.label(egui::RichText::new(label).font(kit::regular(11.0)).color(t.text));
        });
    });
}

// MARK: Updates

impl App {
    /// "Update to 1.0.5" in the header when an update is waiting; returns the width it took.
    fn update_button(&self, ui: &mut Ui, right_center: egui::Pos2) -> f32 {
        let state = self.shared.update.lock().unwrap().clone();
        let (text, release) = match &state {
            updater::State::Available(r) => (format!("Update to {}", r.version), Some(r.clone())),
            updater::State::Updating => ("Updating…".to_string(), None),
            _ => return 0.0,
        };
        let w = kit::text_width(ui, &text, kit::semibold(10.0)) + 30.0;
        let rect = Rect::from_min_size(pos2(right_center.x - w, right_center.y - 9.0), vec2(w, 18.0));
        let response = ui.interact(rect, ui.id().with("update-now"), Sense::click());
        let fill = if response.hovered() && release.is_some() { kit::BLUE.gamma_multiply(0.85) } else { kit::BLUE };
        ui.painter().rect_filled(rect, CornerRadius::same(9), fill);
        ui.painter().text(pos2(rect.left() + 12.0, rect.center().y), Align2::CENTER_CENTER, icon::DOWNLOAD, kit::icons(9.0), Color32::WHITE);
        ui.painter().text(pos2(rect.left() + 21.0, rect.center().y), Align2::LEFT_CENTER, &text, kit::semibold(10.0), Color32::WHITE);
        if let Some(release) = release {
            if response.on_hover_text("Downloads it from GitHub, then MenuStats restarts").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                let shared = self.shared.clone();
                std::thread::spawn(move || updater::install(shared, release));
            }
        }
        w + 6.0
    }

    fn updates_settings(&mut self, ui: &mut Ui, p: &Prefs) {
        let t = Theme::of(ui);
        let state = self.shared.update.lock().unwrap().clone();
        let checked = *self.shared.update_checked.lock().unwrap();
        kit::section_card(ui, "Updates", None, |ui| {
            let mut check = p.check_updates;
            setting_row(ui, "Check for updates automatically", |ui| {
                if kit::switch(ui, &mut check) {
                    self.update_prefs(|p| p.check_updates = check);
                }
            });
            let mut install = p.install_updates;
            setting_row(ui, "Install updates automatically", |ui| {
                if kit::switch(ui, &mut install) {
                    self.update_prefs(|p| p.install_updates = install);
                }
            });

            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
            ui.painter().text(pos2(rect.left(), rect.top() + 8.0), Align2::LEFT_CENTER, format!("Version {}", updater::current_version()), kit::semibold(12.0), t.text);
            let ago = checked.map(|at| {
                let minutes = at.elapsed().as_secs() / 60;
                if minutes == 0 { "just now".to_string() } else { format!("{} ago", fmt::duration(minutes * 60)) }
            });
            let (status, color) = match &state {
                updater::State::Idle => ("Not checked yet".to_string(), t.secondary),
                updater::State::Checking => ("Checking…".to_string(), t.secondary),
                updater::State::UpToDate => (format!("Up to date, checked {}", ago.unwrap_or_default()), t.secondary),
                updater::State::Available(r) => (format!("Version {} is available", r.version), kit::BLUE),
                updater::State::Updating => ("Installing the update…".to_string(), t.secondary),
                updater::State::Failed(e) => (format!("Couldn't update: {e}"), kit::ORANGE),
            };
            let button = if matches!(state, updater::State::Available(_)) { "Update now" } else { "Check now" };
            let button_w = kit::text_width(ui, button, kit::regular(11.0)) + 20.0;
            let button_rect = Rect::from_min_size(pos2(rect.right() - button_w, rect.center().y - 11.0), vec2(button_w, 22.0));
            let status = kit::elide(ui, &status, &kit::regular(11.0), button_rect.left() - rect.left() - 8.0);
            ui.painter().text(pos2(rect.left(), rect.top() + 24.0), Align2::LEFT_CENTER, status, kit::regular(11.0), color);
            let busy = matches!(state, updater::State::Checking | updater::State::Updating);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(button_rect));
            if kit::button(&mut child, button, !busy).clicked() {
                let shared = self.shared.clone();
                match state {
                    updater::State::Available(release) => {
                        std::thread::spawn(move || updater::install(shared, release));
                    }
                    _ => updater::check(shared, false),
                }
            }
            kit::footnote(ui, "Updates download from GitHub releases and MenuStats restarts by itself.");
        });
    }
}
