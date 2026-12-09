//! Building blocks that mirror the Mac app's SwiftUI components (Card, InfoRow, LegendRow,
//! Pill, SegmentedBar, CoreGrid, Sparkline, TabBar, Chip...) at the same sizes, in points.

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, FontFamily, FontId, Mesh, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui,
};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

// macOS dark-mode system colours.
pub const BLUE: Color32 = Color32::from_rgb(10, 132, 255);
pub const MINT: Color32 = Color32::from_rgb(99, 230, 226);
pub const TEAL: Color32 = Color32::from_rgb(64, 200, 224);
pub const PURPLE: Color32 = Color32::from_rgb(191, 90, 242);
pub const PINK: Color32 = Color32::from_rgb(255, 55, 95);
pub const ORANGE: Color32 = Color32::from_rgb(255, 159, 10);
pub const INDIGO: Color32 = Color32::from_rgb(94, 92, 230);
pub const RED: Color32 = Color32::from_rgb(255, 69, 58);
pub const GREEN: Color32 = Color32::from_rgb(48, 209, 88);
pub const YELLOW: Color32 = Color32::from_rgb(255, 214, 10);
pub const GRAY: Color32 = Color32::from_rgb(142, 142, 147);

// Segoe Fluent Icons code points standing in for the SF Symbols the Mac app uses.
pub mod icon {
    pub const CPU: &str = "\u{E950}";
    pub const MEMORY: &str = "\u{E964}";
    pub const GPU: &str = "\u{E81E}";
    pub const DISK: &str = "\u{EDA2}";
    pub const NETWORK: &str = "\u{E774}";
    pub const SENSORS: &str = "\u{E9CA}";
    pub const SEARCH: &str = "\u{E721}";
    pub const PORTS: &str = "\u{E968}";
    pub const DOCKER: &str = "\u{E7B8}";
    pub const TRASH: &str = "\u{E74D}";
    pub const BOX: &str = "\u{E7B8}";
    pub const LOGS: &str = "\u{E8A5}";
    pub const DOWNLOAD: &str = "\u{E896}";
    pub const SPARKLE: &str = "\u{E9F5}";
    pub const HAMMER: &str = "\u{EC7A}";
    pub const APPS: &str = "\u{E7C4}";
    pub const STORAGE: &str = "\u{E7F8}";
    pub const MAP: &str = "\u{E9D2}";
    pub const PULSE: &str = "\u{E9D9}";
    pub const COPY: &str = "\u{E8C8}";
    pub const CHECK: &str = "\u{E73E}";
    pub const CLOSE: &str = "\u{E711}";
    pub const CHEVRON_RIGHT: &str = "\u{E76C}";
    pub const CHEVRON_UP: &str = "\u{E70E}";
    pub const CHEVRON_DOWN: &str = "\u{E70D}";
    pub const ADD: &str = "\u{E710}";
    pub const FOLDER: &str = "\u{E8B7}";
    pub const GEAR: &str = "\u{E713}";
}

pub fn load_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut add = |name: &str, file: &str| -> bool {
        match std::fs::read(format!(r"C:\Windows\Fonts\{file}")) {
            Ok(bytes) => {
                fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_owned(bytes)));
                true
            }
            Err(_) => false,
        }
    };
    let regular = add("segoe", "segoeui.ttf");
    let semibold = add("segoe-semibold", "seguisb.ttf");
    let bold = add("segoe-bold", "segoeuib.ttf");
    let icons = add("icons", "SegoeIcons.ttf") || add("icons", "segmdl2.ttf");
    let symbols = add("symbols", "seguisym.ttf");
    let fallback: Vec<String> = if symbols { vec!["symbols".into()] } else { vec![] };
    if regular {
        let family = fonts.families.entry(FontFamily::Proportional).or_default();
        family.insert(0, "segoe".into());
        family.extend(fallback.clone());
    }
    let named = |main: &str, ok: bool| -> Vec<String> {
        let mut v = vec![if ok { main.to_string() } else { "segoe".into() }];
        v.extend(fallback.clone());
        v
    };
    fonts.families.insert(FontFamily::Name("semibold".into()), named("segoe-semibold", semibold));
    fonts.families.insert(FontFamily::Name("bold".into()), named("segoe-bold", bold));
    fonts.families.insert(FontFamily::Name("icons".into()), vec![if icons { "icons".into() } else { "segoe".into() }]);
    ctx.set_fonts(fonts);
}

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
pub fn icons(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

/// Colours that follow light/dark mode, like SwiftUI's primary/secondary/tertiary styles.
#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub background: Color32,
    pub card: Color32,
    pub card_stroke: Color32,
    pub text: Color32,
    pub secondary: Color32,
    pub tertiary: Color32,
    /// `.primary.opacity(0.07)`, used for tracks and capsules.
    pub fill: Color32,
    pub selected_tab: Color32,
}

impl Theme {
    pub fn of(ui: &Ui) -> Self {
        Self::new(ui.visuals().dark_mode)
    }

    pub fn new(dark: bool) -> Self {
        let primary = |a: f32| {
            if dark {
                { let v = (a * 255.0) as u8; Color32::from_rgba_premultiplied(v, v, v, v) }
            } else {
                Color32::from_black_alpha((a * 255.0) as u8)
            }
        };
        if dark {
            Self {
                dark,
                background: Color32::from_rgb(30, 30, 31),
                card: primary(0.055),
                card_stroke: primary(0.06),
                text: Color32::from_rgb(235, 235, 240),
                secondary: Color32::from_rgb(152, 152, 159),
                tertiary: Color32::from_rgb(99, 99, 104),
                fill: primary(0.07),
                selected_tab: Color32::from_rgb(28, 28, 30),
            }
        } else {
            Self {
                dark,
                background: Color32::from_rgb(242, 242, 244),
                card: primary(0.035),
                card_stroke: primary(0.06),
                text: Color32::from_rgb(28, 28, 30),
                secondary: Color32::from_rgb(110, 110, 115),
                tertiary: Color32::from_rgb(170, 170, 175),
                fill: primary(0.07),
                selected_tab: Color32::from_rgb(255, 255, 255),
            }
        }
    }

    pub fn primary(&self, alpha: f32) -> Color32 {
        if self.dark {
            { let v = (alpha * 255.0) as u8; Color32::from_rgba_premultiplied(v, v, v, v) }
        } else {
            Color32::from_black_alpha((alpha * 255.0) as u8)
        }
    }
}

pub fn text_width(ui: &Ui, text: &str, font: FontId) -> f32 {
    ui.painter().layout_no_wrap(text.to_string(), font, Color32::WHITE).size().x
}

/// Shortens text with "…" to fit `max` points.
pub fn elide(ui: &Ui, text: &str, font: &FontId, max: f32) -> String {
    if text_width(ui, text, font.clone()) <= max {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let candidate: String = chars[..mid].iter().collect::<String>() + "…";
        if text_width(ui, &candidate, font.clone()) <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    chars[..lo].iter().collect::<String>() + "…"
}

/// Middle truncation for addresses: "2a02:a03f:8d26:e…9ee:5a41:de6a:fc4".
pub fn elide_middle(ui: &Ui, text: &str, font: &FontId, max: f32) -> String {
    if text_width(ui, text, font.clone()) <= max {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut keep = chars.len() / 2;
    while keep > 2 {
        let head: String = chars[..keep.div_ceil(2)].iter().collect();
        let tail: String = chars[chars.len() - keep / 2..].iter().collect();
        let candidate = format!("{head}…{tail}");
        if text_width(ui, &candidate, font.clone()) <= max {
            return candidate;
        }
        keep -= 1;
    }
    "…".into()
}

fn galley_text(ui: &Ui, pos: Pos2, anchor: Align2, text: &str, font: FontId, color: Color32) -> Rect {
    ui.painter().text(pos, anchor, text, font, color)
}

/// The 20 pt rounded tile with a white symbol that starts every card.
pub fn tile(ui: &Ui, rect: Rect, symbol: &str, tint: Color32) {
    let painter = ui.painter();
    gradient_rounded(painter, rect, 5.0, lighten(tint, 0.18), tint);
    painter.text(rect.center(), Align2::CENTER_CENTER, symbol, icons(rect.height() * 0.55), Color32::WHITE);
}

fn lighten(c: Color32, amount: f32) -> Color32 {
    let l = |v: u8| (v as f32 + (255.0 - v as f32) * amount) as u8;
    Color32::from_rgb(l(c.r()), l(c.g()), l(c.b()))
}

/// A rounded rect filled with a top-to-bottom gradient, like SwiftUI's `.gradient`.
pub fn gradient_rounded(painter: &egui::Painter, rect: Rect, radius: f32, top: Color32, bottom: Color32) {
    let r = radius.min(rect.height() / 2.0).min(rect.width() / 2.0);
    let mut outline = Vec::new();
    let corners = [
        (pos2(rect.right() - r, rect.top() + r), -90.0f32),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0),
        (pos2(rect.left() + r, rect.bottom() - r), 90.0),
        (pos2(rect.left() + r, rect.top() + r), 180.0),
    ];
    for (center, start) in corners {
        for i in 0..=6 {
            let a = (start + 90.0 * i as f32 / 6.0).to_radians();
            outline.push(center + vec2(a.cos(), a.sin()) * r);
        }
    }
    let mut mesh = Mesh::default();
    let color_at = |y: f32| {
        let t = ((y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        lerp_color(top, bottom, t)
    };
    let center = rect.center();
    mesh.colored_vertex(center, color_at(center.y));
    for p in &outline {
        mesh.colored_vertex(*p, color_at(p.y));
    }
    let n = outline.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    painter.add(Shape::mesh(mesh));
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

pub struct CardHeader<'a> {
    pub title: &'a str,
    pub symbol: &'a str,
    pub tint: Color32,
    pub value: Option<String>,
    pub badge: Option<(String, Color32)>,
    /// Some(expanded) shows a chevron and makes the header clickable.
    pub expanded: Option<bool>,
    pub count: Option<usize>,
}

impl<'a> CardHeader<'a> {
    pub fn new(title: &'a str, symbol: &'a str, tint: Color32) -> Self {
        Self { title, symbol, tint, value: None, badge: None, expanded: None, count: None }
    }
    pub fn value(mut self, v: impl Into<String>) -> Self {
        self.value = Some(v.into());
        self
    }
    pub fn badge(mut self, text: impl Into<String>, color: Color32) -> Self {
        self.badge = Some((text.into(), color));
        self
    }
    pub fn expandable(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }
}

/// A card: rounded background, header row, then content with 7 pt spacing.
/// Returns the card's rect and whether the header was clicked.
pub fn card(ui: &mut Ui, header: CardHeader, body: impl FnOnce(&mut Ui)) -> (Rect, bool) {
    let t = Theme::of(ui);
    let mut clicked = false;
    let response = egui::Frame::new()
        .fill(t.card)
        .stroke(Stroke::new(1.0_f32, t.card_stroke))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(12.0, 7.0);
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::click());
            if header.expanded.is_some() && response.clicked() {
                clicked = true;
            }
            if header.expanded.is_some() {
                response.on_hover_text("Click to show a bigger chart").on_hover_cursor(egui::CursorIcon::PointingHand);
            }
            let tile_rect = Rect::from_min_size(rect.min, vec2(20.0, 20.0));
            tile(ui, tile_rect, header.symbol, header.tint);
            let mut x = tile_rect.right() + 7.0;
            let r = galley_text(ui, pos2(x, rect.center().y), Align2::LEFT_CENTER, header.title, semibold(12.0), t.text);
            x = r.right() + 7.0;
            if let Some(n) = header.count {
                x += count_badge(ui, pos2(x, rect.center().y), n) + 7.0;
            }
            if let Some((text, color)) = &header.badge {
                x += pill(ui, pos2(x, rect.center().y), text, *color) + 7.0;
            }
            if let Some(expanded) = header.expanded {
                let p = pos2(x + 4.0, rect.center().y);
                let symbol = if expanded { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT };
                ui.painter().text(p, Align2::CENTER_CENTER, symbol, icons(8.0), t.tertiary);
            }
            if let Some(value) = &header.value {
                galley_text(ui, pos2(rect.right(), rect.center().y), Align2::RIGHT_CENTER, value, semibold(15.0), t.text);
            }
            body(ui);
        });
    (response.response.rect, clicked)
}

/// A card without the tile header: a grey section title instead (Settings).
pub fn section_card(ui: &mut Ui, title: &str, trailing: Option<&mut dyn FnMut(&mut Ui, Rect)>, body: impl FnOnce(&mut Ui)) -> Rect {
    let t = Theme::of(ui);
    egui::Frame::new()
        .fill(t.card)
        .stroke(Stroke::new(1.0_f32, t.card_stroke))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(12.0, 7.0);
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
            galley_text(ui, rect.left_center(), Align2::LEFT_CENTER, title, semibold(11.0), t.secondary);
            if let Some(trailing) = trailing {
                trailing(ui, rect);
            }
            body(ui);
        })
        .response
        .rect
}

/// Capsule with a coloured dot: "● Normal".
pub fn pill(ui: &Ui, left_center: Pos2, text: &str, color: Color32) -> f32 {
    let t = Theme::of(ui);
    let w = text_width(ui, text, semibold(10.0)) + 8.0 * 2.0 + 6.0 + 4.0;
    let rect = Rect::from_min_size(pos2(left_center.x, left_center.y - 9.0), vec2(w, 18.0));
    ui.painter().rect_filled(rect, CornerRadius::same(9), t.fill);
    ui.painter().circle_filled(pos2(rect.left() + 11.0, rect.center().y), 3.0, color);
    galley_text(ui, pos2(rect.left() + 18.0, rect.center().y), Align2::LEFT_CENTER, text, semibold(10.0), t.text);
    w
}

/// The small grey capsule with a process count after an app's name.
pub fn count_badge(ui: &Ui, left_center: Pos2, n: usize) -> f32 {
    let t = Theme::of(ui);
    let text = n.to_string();
    let w = text_width(ui, &text, semibold(10.0)) + 12.0;
    let rect = Rect::from_min_size(pos2(left_center.x, left_center.y - 7.5), vec2(w.max(16.0), 15.0));
    ui.painter().rect_filled(rect, CornerRadius::same(8), t.fill);
    galley_text(ui, rect.center(), Align2::CENTER_CENTER, &text, semibold(10.0), t.secondary);
    rect.width()
}

pub fn footnote(ui: &mut Ui, text: &str) {
    let t = Theme::of(ui);
    ui.add(egui::Label::new(egui::RichText::new(text).font(regular(10.0)).color(t.tertiary)).wrap());
}

pub fn caption(ui: &mut Ui, text: &str) {
    let t = Theme::of(ui);
    ui.add(egui::Label::new(egui::RichText::new(text).font(regular(10.0)).color(t.secondary)).wrap());
}

pub fn divider(ui: &mut Ui) {
    let t = Theme::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0_f32, t.primary(0.06)));
}

/// "Label ............ value", 11 pt.
pub fn paint_info(ui: &Ui, rect: Rect, label: &str, value: &str) {
    let t = Theme::of(ui);
    let r = galley_text(ui, rect.left_center(), Align2::LEFT_CENTER, label, regular(11.0), t.secondary);
    let value = elide(ui, value, &semibold(11.0), (rect.right() - r.right() - 8.0).max(10.0));
    galley_text(ui, rect.right_center(), Align2::RIGHT_CENTER, &value, semibold(11.0), t.text);
}

/// "● Label ........ value".
pub fn paint_legend(ui: &Ui, rect: Rect, color: Color32, label: &str, value: &str) {
    let t = Theme::of(ui);
    ui.painter().circle_filled(pos2(rect.left() + 3.0, rect.center().y), 3.0, color);
    galley_text(ui, pos2(rect.left() + 11.0, rect.center().y), Align2::LEFT_CENTER, label, regular(11.0), t.secondary);
    galley_text(ui, rect.right_center(), Align2::RIGHT_CENTER, value, semibold(11.0), t.text);
}

pub fn row(ui: &mut Ui) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), 15.0), Sense::hover()).0
}

/// Two side-by-side halves with a 12 pt gap, like `HStack(spacing: 12)`.
pub fn row_pair(ui: &mut Ui) -> (Rect, Rect) {
    let rect = row(ui);
    let w = (rect.width() - 12.0) / 2.0;
    (
        Rect::from_min_size(rect.min, vec2(w, rect.height())),
        Rect::from_min_size(pos2(rect.left() + w + 12.0, rect.top()), vec2(w, rect.height())),
    )
}

pub fn info(ui: &mut Ui, label: &str, value: &str) {
    let rect = row(ui);
    paint_info(ui, rect, label, value);
}

pub fn info_pair(ui: &mut Ui, a: (&str, &str), b: (&str, &str)) {
    let (l, r) = row_pair(ui);
    paint_info(ui, l, a.0, a.1);
    paint_info(ui, r, b.0, b.1);
}

pub fn legend_pair(ui: &mut Ui, a: (Color32, &str, &str), b: (Color32, &str, &str)) {
    let (l, r) = row_pair(ui);
    paint_legend(ui, l, a.0, a.1, a.2);
    paint_legend(ui, r, b.0, b.1, b.2);
}

/// A value you can click to copy, with the copy symbol after it.
pub fn copy_row(ui: &mut Ui, label: &str, value: Option<&str>) {
    let t = Theme::of(ui);
    let rect = row(ui);
    let r = galley_text(ui, rect.left_center(), Align2::LEFT_CENTER, label, regular(11.0), t.secondary);
    let Some(value) = value else {
        galley_text(ui, rect.right_center(), Align2::RIGHT_CENTER, "—", semibold(11.0), t.text);
        return;
    };
    let id = ui.id().with(("copy", label, value));
    let copied = ui.data(|d| d.get_temp::<Instant>(id)).is_some_and(|at| at.elapsed() < Duration::from_millis(1200));
    let shown = if copied { "Copied".to_string() } else { elide_middle(ui, value, &semibold(11.0), rect.right() - r.right() - 26.0) };
    ui.painter().text(rect.right_center(), Align2::RIGHT_CENTER, icon::COPY, icons(10.0), t.secondary);
    let vr = galley_text(ui, pos2(rect.right() - 16.0, rect.center().y), Align2::RIGHT_CENTER, &shown, semibold(11.0), t.text);
    let hit = Rect::from_min_max(pos2(vr.left(), rect.top()), rect.max);
    let response = ui.interact(hit, id, Sense::click()).on_hover_text(format!("Copy {label}")).on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        ui.ctx().copy_text(value.to_string());
        ui.data_mut(|d| d.insert_temp(id, Instant::now()));
    }
    if copied {
        ui.ctx().request_repaint_after(Duration::from_millis(300));
    }
}

/// A 6 pt capsule split into coloured parts, 1 pt apart.
pub fn segmented_bar(ui: &mut Ui, segments: &[(f32, Color32)]) {
    let t = Theme::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(3), t.primary(0.08));
    let parts: Vec<(f32, Color32)> = segments.iter().filter(|(f, _)| rect.width() * f.clamp(0.0, 1.0) >= 0.5).cloned().collect();
    let mut x = rect.left();
    for (i, (fraction, color)) in parts.iter().enumerate() {
        let w = (rect.width() * fraction.clamp(0.0, 1.0)).min(rect.right() - x);
        if w <= 0.0 {
            break;
        }
        let r = Rect::from_min_size(pos2(x, rect.top()), vec2(w, rect.height()));
        let reaches_end = r.right() >= rect.right() - 0.5;
        let radius = CornerRadius {
            nw: if i == 0 { 3 } else { 0 },
            sw: if i == 0 { 3 } else { 0 },
            ne: if reaches_end { 3 } else { 0 },
            se: if reaches_end { 3 } else { 0 },
        };
        ui.painter().rect_filled(r, radius, *color);
        x += w + 1.0;
    }
}

/// Horizontal level bar with rounded ends: track plus fill.
pub fn level_bar(ui: &Ui, rect: Rect, fraction: f32, color: Color32) {
    let t = Theme::of(ui);
    let radius = CornerRadius::same((rect.height() / 2.0) as u8);
    ui.painter().rect_filled(rect, radius, t.primary(0.08));
    let w = (rect.width() * fraction.clamp(0.0, 1.0)).max(rect.height().min(3.0));
    let fill = Rect::from_min_size(rect.min, vec2(w, rect.height()));
    gradient_rounded(ui.painter(), fill, rect.height() / 2.0, lighten(color, 0.15), color);
}

/// Per-core load as labelled horizontal bars, two per row.
pub fn core_grid(ui: &mut Ui, cores: &[(String, f32, Color32)]) {
    let t = Theme::of(ui);
    let rows = cores.len().div_ceil(2);
    let row_h = 12.0;
    let height = rows as f32 * row_h + rows.saturating_sub(1) as f32 * 4.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let col_w = (rect.width() - 14.0) / 2.0;
    for (i, (label, value, tint)) in cores.iter().enumerate() {
        let col = i % 2;
        let r = i / 2;
        let x = rect.left() + col as f32 * (col_w + 14.0);
        let y = rect.top() + r as f32 * (row_h + 4.0);
        let cell = Rect::from_min_size(pos2(x, y), vec2(col_w, row_h));
        galley_text(ui, cell.left_center(), Align2::LEFT_CENTER, label, bold(9.0), t.secondary);
        galley_text(ui, cell.right_center(), Align2::RIGHT_CENTER, &crate::fmt::percent(*value), semibold(10.0), t.text);
        let bar = Rect::from_min_max(pos2(cell.left() + 21.0, cell.center().y - 2.5), pos2(cell.right() - 35.0, cell.center().y + 2.5));
        level_bar(ui, bar, *value, *tint);
    }
}

pub struct Series<'a> {
    pub values: &'a VecDeque<f32>,
    pub tint: Color32,
    pub filled: bool,
}

/// Line chart with a soft gradient area, newest sample on the right.
pub fn sparkline(ui: &mut Ui, series: &[Series], capacity: usize, max: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let capacity = capacity.max(2);
    let step = rect.width() / (capacity - 1) as f32;
    for s in series {
        let values: Vec<f32> = s.values.iter().rev().take(capacity).rev().cloned().collect();
        if values.len() < 2 {
            continue;
        }
        let offset = capacity - values.len();
        let points: Vec<Pos2> = values
            .iter()
            .enumerate()
            .map(|(i, v)| pos2(rect.left() + (offset + i) as f32 * step, rect.bottom() - rect.height() * (v / max.max(1e-6)).clamp(0.0, 1.0)))
            .collect();
        let points = smooth(&points);
        if s.filled {
            let mut mesh = Mesh::default();
            let top = s.tint.gamma_multiply(0.32);
            let bottom = s.tint.gamma_multiply(0.06);
            for p in &points {
                let t = ((p.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
                mesh.colored_vertex(*p, lerp_color(top, bottom, t));
                mesh.colored_vertex(pos2(p.x, rect.bottom()), bottom);
            }
            for i in 0..points.len() as u32 - 1 {
                let a = i * 2;
                mesh.add_triangle(a, a + 1, a + 2);
                mesh.add_triangle(a + 1, a + 3, a + 2);
            }
            ui.painter().add(Shape::mesh(mesh));
        }
        ui.painter().add(Shape::line(points, Stroke::new(1.5_f32, s.tint)));
    }
}

/// Monotone-ish smoothing: a few Catmull-Rom points between samples, clamped to the
/// neighbouring values so peaks don't overshoot.
fn smooth(points: &[Pos2]) -> Vec<Pos2> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity(points.len() * 4);
    for i in 0..points.len() - 1 {
        let p0 = points[i.saturating_sub(1)];
        let p1 = points[i];
        let p2 = points[i + 1];
        let p3 = points[(i + 2).min(points.len() - 1)];
        let (lo, hi) = (p1.y.min(p2.y), p1.y.max(p2.y));
        for k in 0..4 {
            let t = k as f32 / 4.0;
            let t2 = t * t;
            let t3 = t2 * t;
            let y = 0.5 * ((2.0 * p1.y) + (-p0.y + p2.y) * t + (2.0 * p0.y - 5.0 * p1.y + 4.0 * p2.y - p3.y) * t2 + (-p0.y + 3.0 * p1.y - 3.0 * p2.y + p3.y) * t3);
            out.push(pos2(p1.x + (p2.x - p1.x) * t, y.clamp(lo, hi)));
        }
    }
    out.push(*points.last().unwrap());
    out
}

pub fn chart_caption(ui: &mut Ui, left: &str) {
    let t = Theme::of(ui);
    let rect = ui.allocate_exact_size(vec2(ui.available_width(), 11.0), Sense::hover()).0;
    galley_text(ui, rect.left_center(), Align2::LEFT_CENTER, left, regular(9.0), t.tertiary);
    galley_text(ui, rect.right_center(), Align2::RIGHT_CENTER, "now", regular(9.0), t.tertiary);
}

/// The capsule tab bar under the header.
pub fn tab_bar(ui: &mut Ui, titles: &[&str], selected: &mut usize) -> bool {
    let t = Theme::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(13), t.fill);
    let inner = rect.shrink(2.0);
    let w = (inner.width() - 2.0 * (titles.len() as f32 - 1.0)) / titles.len() as f32;
    let mut changed = false;
    for (i, title) in titles.iter().enumerate() {
        let r = Rect::from_min_size(pos2(inner.left() + i as f32 * (w + 2.0), inner.top()), vec2(w, inner.height()));
        let response = ui.interact(r, ui.id().with(("tab", i)), Sense::click());
        if response.clicked() && *selected != i {
            *selected = i;
            changed = true;
        }
        let on = *selected == i;
        if on {
            ui.painter().rect_filled(r.translate(vec2(0.0, 0.5)), CornerRadius::same(11), Color32::from_black_alpha(30));
            ui.painter().rect_filled(r, CornerRadius::same(11), t.selected_tab);
        }
        let color = if on { t.text } else { t.secondary };
        galley_text(ui, r.center(), Align2::CENTER_CENTER, title, semibold(11.0), color);
    }
    changed
}

/// Bordered small button, like `.buttonStyle(.bordered).controlSize(.small)`.
pub fn button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    button_tinted(ui, text, enabled, None)
}

pub fn button_tinted(ui: &mut Ui, text: &str, enabled: bool, tint: Option<Color32>) -> Response {
    let t = Theme::of(ui);
    let w = text_width(ui, text, regular(11.0)) + 20.0;
    let (rect, response) = ui.allocate_exact_size(vec2(w, 22.0), if enabled { Sense::click() } else { Sense::hover() });
    let fill = match tint {
        Some(c) => c.gamma_multiply(0.22),
        None if response.hovered() && enabled => t.primary(0.16),
        None => t.primary(0.1),
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
    let color = match (enabled, tint) {
        (false, _) => t.tertiary,
        (true, Some(c)) => c,
        (true, None) => t.text,
    };
    galley_text(ui, rect.center(), Align2::CENTER_CENTER, text, regular(11.0), color);
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// A button that asks once more before acting; it resets after 3 seconds.
pub fn confirm_button(ui: &mut Ui, id: impl std::hash::Hash, title: &str, confirm: &str, busy: bool, enabled: bool) -> bool {
    let id = ui.id().with(("confirm", id));
    if busy {
        let (rect, _) = ui.allocate_exact_size(vec2(60.0, 22.0), Sense::hover());
        ui.put(rect, egui::Spinner::new().size(12.0));
        return false;
    }
    let confirming = ui.data(|d| d.get_temp::<Instant>(id)).is_some_and(|at| at.elapsed() < Duration::from_secs(3));
    let response = if confirming { button_tinted(ui, confirm, enabled, Some(RED)) } else { button(ui, title, enabled) };
    if confirming {
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }
    if response.clicked() {
        if confirming {
            ui.data_mut(|d| d.remove::<Instant>(id));
            return true;
        }
        ui.data_mut(|d| d.insert_temp(id, Instant::now()));
    }
    false
}

/// Blue capsule toggle chip (Settings › Taskbar).
pub fn chip(ui: &Ui, rect: Rect, id: egui::Id, title: &str, on: bool) -> bool {
    let t = Theme::of(ui);
    let response = ui.interact(rect, id, Sense::click());
    let fill = if on { BLUE } else { t.primary(0.08) };
    ui.painter().rect_filled(rect, CornerRadius::same((rect.height() / 2.0) as u8), fill);
    galley_text(ui, rect.center(), Align2::CENTER_CENTER, title, semibold(11.0), if on { Color32::WHITE } else { t.text });
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Segmented control with the selected segment in blue.
pub fn segmented(ui: &mut Ui, options: &[&str], selected: usize) -> Option<usize> {
    let t = Theme::of(ui);
    let widths: Vec<f32> = options.iter().map(|o| text_width(ui, o, regular(11.0)) + 22.0).collect();
    let total: f32 = widths.iter().sum();
    let (rect, _) = ui.allocate_exact_size(vec2(total, 22.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(6), t.primary(0.08));
    let mut x = rect.left();
    let mut picked = None;
    for (i, (option, w)) in options.iter().zip(&widths).enumerate() {
        let r = Rect::from_min_size(pos2(x, rect.top()), vec2(*w, rect.height()));
        let response = ui.interact(r, ui.id().with(("segment", options.join("|"), i)), Sense::click());
        if response.clicked() && i != selected {
            picked = Some(i);
        }
        if i == selected {
            ui.painter().rect_filled(r.shrink(1.0), CornerRadius::same(5), BLUE);
        } else if i > 0 && i - 1 != selected {
            ui.painter().vline(r.left(), r.y_range().shrink(5.0), Stroke::new(1.0_f32, t.primary(0.15)));
        }
        let color = if i == selected { Color32::WHITE } else { t.text };
        galley_text(ui, r.center(), Align2::CENTER_CENTER, option, regular(11.0), color);
        x += w;
    }
    picked
}

/// Mini switch, blue when on.
pub fn switch(ui: &mut Ui, on: &mut bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(28.0, 16.0), Sense::click());
    paint_switch(ui, rect, *on);
    if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        *on = !*on;
        return true;
    }
    false
}

pub fn paint_switch(ui: &Ui, rect: Rect, on: bool) {
    let t = Theme::of(ui);
    let how_on = ui.ctx().animate_bool(ui.id().with(("switch", rect.min.x as i32, rect.min.y as i32)), on);
    let fill = lerp_color(t.primary(0.15), BLUE, how_on);
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    let x = egui::lerp(rect.left() + 8.0..=rect.right() - 8.0, how_on);
    ui.painter().circle_filled(pos2(x, rect.center().y), 6.5, Color32::from_rgb(236, 236, 240));
}

pub fn checkbox(ui: &mut Ui, rect: Rect, id: egui::Id, on: bool) -> bool {
    let t = Theme::of(ui);
    let response = ui.interact(rect, id, Sense::click());
    if on {
        ui.painter().rect_filled(rect, CornerRadius::same(4), BLUE);
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon::CHECK, icons(rect.height() * 0.7), Color32::WHITE);
    } else {
        ui.painter().rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0_f32, t.primary(0.3)), StrokeKind::Inside);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Filled grey circle with an × cut out, like `xmark.circle.fill`.
pub fn close_button(ui: &Ui, center: Pos2, id: egui::Id, tooltip: &str) -> bool {
    let t = Theme::of(ui);
    let rect = Rect::from_center_size(center, vec2(14.0, 14.0));
    let response = ui.interact(rect, id, Sense::click());
    let fill = if response.hovered() { t.secondary } else { t.tertiary.gamma_multiply(0.8) };
    ui.painter().circle_filled(center, 7.0, fill);
    let d = 2.6;
    let stroke = Stroke::new(1.5_f32, t.background);
    ui.painter().line_segment([center + vec2(-d, -d), center + vec2(d, d)], stroke);
    ui.painter().line_segment([center + vec2(-d, d), center + vec2(d, -d)], stroke);
    response.on_hover_text(tooltip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Wi‑Fi style signal bars.
pub fn signal_bars(ui: &Ui, right_center: Pos2, level: u32) -> f32 {
    let t = Theme::of(ui);
    let w = 4.0 * 2.5 + 3.0;
    for i in 1..=4u32 {
        let h = i as f32 * 2.5;
        let x = right_center.x - w + (i - 1) as f32 * 3.5;
        let r = Rect::from_min_max(pos2(x, right_center.y + 5.0 - h), pos2(x + 2.5, right_center.y + 5.0));
        let color = if i <= level { t.text } else { t.primary(0.2) };
        ui.painter().rect_filled(r, CornerRadius::same(0), color);
    }
    w
}

/// App icons from executables, loaded lazily and cached as textures.
#[derive(Default)]
pub struct Icons {
    cache: HashMap<String, Option<egui::TextureHandle>>,
    loaded_this_frame: usize,
}

impl Icons {
    pub fn begin_frame(&mut self) {
        self.loaded_this_frame = 0;
    }

    pub fn paint(&mut self, ui: &Ui, rect: Rect, exe: &str) {
        let key = exe.to_lowercase();
        if !self.cache.contains_key(&key) && !exe.is_empty() && self.loaded_this_frame < 6 {
            self.loaded_this_frame += 1;
            let size = (32.0 * ui.ctx().pixels_per_point() / 1.5).round().clamp(16.0, 48.0) as i32;
            let texture = crate::system::exe_icon(exe, size).map(|rgba| {
                let image = egui::ColorImage::from_rgba_unmultiplied([size as usize, size as usize], &rgba);
                ui.ctx().load_texture(format!("icon:{key}"), image, egui::TextureOptions::LINEAR)
            });
            self.cache.insert(key.clone(), texture);
        }
        match self.cache.get(&key) {
            Some(Some(texture)) => {
                ui.painter().image(texture.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            Some(None) | None => {
                if !self.cache.contains_key(&key) && !exe.is_empty() {
                    ui.ctx().request_repaint_after(Duration::from_millis(50));
                }
                let t = Theme::of(ui);
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon::GEAR, icons(rect.height() * 0.85), t.secondary);
            }
        }
    }
}
