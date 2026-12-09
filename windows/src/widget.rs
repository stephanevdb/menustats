//! Draws the taskbar label: the Mac app's Classic, Pills and Rings layouts plus the
//! network column, laid out in the same points and scaled to the taskbar.

use crate::fmt;
use crate::monitor::Snapshot;
use crate::prefs::{BarStyle, Prefs};
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use tiny_skia::{FillRule, LineCap, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

pub struct Fonts {
    semibold: FontArc,
    bold: FontArc,
    heavy: FontArc,
    symbols: FontArc,
}

impl Fonts {
    pub fn load() -> Option<Self> {
        let load = |name: &str| -> Option<FontArc> {
            let data = std::fs::read(format!(r"C:\Windows\Fonts\{name}")).ok()?;
            FontArc::try_from_vec(data).ok()
        };
        let semibold = load("seguisb.ttf").or_else(|| load("segoeui.ttf"))?;
        Some(Self {
            bold: load("segoeuib.ttf").unwrap_or_else(|| semibold.clone()),
            heavy: load("seguibl.ttf").or_else(|| load("segoeuib.ttf")).unwrap_or_else(|| semibold.clone()),
            symbols: load("seguisym.ttf").unwrap_or_else(|| semibold.clone()),
            semibold,
        })
    }
}

#[derive(Clone, Copy)]
enum Weight {
    Semibold,
    Bold,
    Heavy,
}

struct Canvas<'a> {
    pm: Pixmap,
    /// Pixels per point.
    s: f32,
    fonts: &'a Fonts,
    color: [u8; 3],
}

impl Canvas<'_> {
    fn font(&self, weight: Weight) -> &FontArc {
        match weight {
            Weight::Semibold => &self.fonts.semibold,
            Weight::Bold => &self.fonts.bold,
            Weight::Heavy => &self.fonts.heavy,
        }
    }

    fn text_width(&self, weight: Weight, size: f32, text: &str) -> f32 {
        let primary = self.font(weight);
        let em = size * self.s;
        // Measure with the same fallback font `text` draws with, or arrows get clipped.
        text.chars()
            .map(|c| {
                let font = if primary.glyph_id(c).0 == 0 { &self.fonts.symbols } else { primary };
                let sf = font.as_scaled(em_scale(font, em));
                sf.h_advance(sf.glyph_id(c))
            })
            .sum::<f32>()
            / self.s
    }

    /// Draws text with its top at `y` (points); `erase` cuts it out of what's already drawn.
    fn text(&mut self, weight: Weight, size: f32, x: f32, y: f32, text: &str, opacity: f32, erase: bool) {
        let px = size * self.s;
        let primary = self.font(weight).clone();
        let scaled = primary.as_scaled(em_scale(&primary, px));
        // Centre the cap height in a line box of 1.2 × size, like SF's metrics.
        let _ = scaled;
        // Segoe UI's cap height is 0.7 em.
        let baseline = y * self.s + (size * 1.2 * self.s + px * 0.7) / 2.0;
        let mut cx = x * self.s;
        for c in text.chars() {
            // Arrows aren't in every weight of Segoe UI; fall back to Segoe UI Symbol.
            let font = if primary.glyph_id(c).0 == 0 { self.fonts.symbols.clone() } else { primary.clone() };
            let sf = font.as_scaled(em_scale(&font, px));
            let mut glyph = sf.scaled_glyph(c);
            glyph.position = ab_glyph::point(cx, baseline);
            cx += sf.h_advance(glyph.id);
            let Some(outline) = font.outline_glyph(glyph) else { continue };
            let bounds = outline.px_bounds();
            let (w, h) = (self.pm.width() as i32, self.pm.height() as i32);
            let color = self.color;
            let data = self.pm.data_mut();
            outline.draw(|gx, gy, coverage| {
                let x = bounds.min.x as i32 + gx as i32;
                let y = bounds.min.y as i32 + gy as i32;
                if x < 0 || y < 0 || x >= w || y >= h {
                    return;
                }
                let i = ((y * w + x) * 4) as usize;
                let a = (coverage * opacity).clamp(0.0, 1.0);
                if erase {
                    for k in 0..4 {
                        data[i + k] = (data[i + k] as f32 * (1.0 - a)) as u8;
                    }
                } else {
                    for k in 0..3 {
                        data[i + k] = (color[k] as f32 * a + data[i + k] as f32 * (1.0 - a)) as u8;
                    }
                    data[i + 3] = (255.0 * a + data[i + 3] as f32 * (1.0 - a)) as u8;
                }
            });
        }
    }

    fn paint(&self, opacity: f32) -> Paint<'static> {
        let mut paint = Paint::default();
        paint.set_color_rgba8(self.color[0], self.color[1], self.color[2], (opacity * 255.0) as u8);
        paint.anti_alias = true;
        paint
    }

    fn rounded_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, opacity: f32) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        if let Some(path) = self.rounded_path(x, y, w, h, r) {
            let paint = self.paint(opacity);
            self.pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }

    /// Fills the left `fill` points of a capsule, clipped to the capsule's shape.
    fn capsule_level(&mut self, x: f32, y: f32, w: f32, h: f32, fill: f32) {
        let Some(path) = self.rounded_path(x, y, w, h, h / 2.0) else { return };
        let Some(mut mask) = tiny_skia::Mask::new(self.pm.width(), self.pm.height()) else { return };
        mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
        if let Some(rect) = Rect::from_xywh(x * self.s, y * self.s, fill * self.s, h * self.s) {
            let paint = self.paint(1.0);
            self.pm.fill_rect(rect, &paint, Transform::identity(), Some(&mask));
        }
    }

    fn rounded_path(&self, x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
        let s = self.s;
        let (x, y, w, h) = (x * s, y * s, w * s, h * s);
        let r = (r * s).min(w / 2.0).min(h / 2.0);
        let mut pb = PathBuilder::new();
        pb.move_to(x + r, y);
        pb.line_to(x + w - r, y);
        pb.quad_to(x + w, y, x + w, y + r);
        pb.line_to(x + w, y + h - r);
        pb.quad_to(x + w, y + h, x + w - r, y + h);
        pb.line_to(x + r, y + h);
        pb.quad_to(x, y + h, x, y + h - r);
        pb.line_to(x, y + r);
        pb.quad_to(x, y, x + r, y);
        pb.close();
        pb.finish()
    }


    /// A vertical arrow: shaft plus chevron head, rounded strokes. Points throughout.
    fn arrow(&mut self, cx: f32, top: f32, height: f32, width: f32, up: bool, stroke: f32) {
        let s = self.s;
        let (tip, tail) = if up { (top, top + height) } else { (top + height, top) };
        let head = width / 2.0;
        let dir = if up { 1.0 } else { -1.0 };
        let mut pb = PathBuilder::new();
        pb.move_to(cx * s, tail * s);
        pb.line_to(cx * s, tip * s);
        pb.move_to((cx - head) * s, (tip + head * dir) * s);
        pb.line_to(cx * s, tip * s);
        pb.line_to((cx + head) * s, (tip + head * dir) * s);
        if let Some(path) = pb.finish() {
            let stroke = Stroke {
                width: stroke * s,
                line_cap: LineCap::Round,
                line_join: tiny_skia::LineJoin::Round,
                ..Default::default()
            };
            let paint = self.paint(1.0);
            self.pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }

    /// An arc starting at 12 o'clock, clockwise over `fraction` of the circle.
    fn arc(&mut self, cx: f32, cy: f32, radius: f32, fraction: f32, width: f32, opacity: f32, round: bool) {
        let s = self.s;
        let steps = 96;
        let mut pb = PathBuilder::new();
        let n = ((steps as f32 * fraction).ceil() as usize).max(1);
        for i in 0..=n {
            let t = fraction * i as f32 / n as f32;
            let angle = -std::f32::consts::FRAC_PI_2 + t * std::f32::consts::TAU;
            let (x, y) = ((cx + radius * angle.cos()) * s, (cy + radius * angle.sin()) * s);
            if i == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        if fraction >= 1.0 {
            pb.close();
        }
        if let Some(path) = pb.finish() {
            let stroke = Stroke { width: width * s, line_cap: if round { LineCap::Round } else { LineCap::Butt }, ..Default::default() };
            let paint = self.paint(opacity);
            self.pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }
}

struct Metric {
    letter: &'static str,
    label: &'static str,
    fraction: f32,
    text: String,
    short: String,
    is_percent: bool,
}

fn metrics(s: &Snapshot, p: &Prefs) -> Vec<Metric> {
    let percent = |letter, label, fraction: f32| Metric {
        letter,
        label,
        fraction,
        text: fmt::percent(fraction),
        short: format!("{}", (fraction * 100.0).round() as i32),
        is_percent: true,
    };
    let mut m = Vec::new();
    if p.bar_cpu {
        m.push(percent("C", "CPU", s.cpu));
    }
    if p.bar_memory {
        m.push(percent("M", "MEM", s.mem_fraction()));
    }
    if p.bar_gpu {
        m.push(percent("G", "GPU", s.gpu.unwrap_or(0.0)));
    }
    if p.bar_disk {
        m.push(percent("D", "SSD", s.system_disk().map(|d| d.fraction()).unwrap_or(0.0)));
    }
    if p.bar_temperature {
        if let Some(celsius) = s.cpu_temperature() {
            let text = fmt::temperature(celsius, p.fahrenheit).replace(['C', 'F'], "");
            m.push(Metric {
                letter: "T",
                label: "TEMP",
                fraction: (celsius / 100.0).clamp(0.0, 1.0),
                short: text.replace('°', ""),
                text,
                is_percent: false,
            });
        }
    }
    m
}

const HEIGHT: f32 = 22.0;

/// Renders the label at `scale` pixels per point. `alert` paints it red.
pub fn render(s: &Snapshot, p: &Prefs, fonts: &Fonts, scale: f32, light_taskbar: bool, alert: bool) -> Option<Pixmap> {
    let color = if alert {
        [255, 69, 58]
    } else if light_taskbar {
        [0, 0, 0]
    } else {
        [255, 255, 255]
    };
    let metrics = metrics(s, p);
    let style = p.bar_style;

    // First pass measures, second draws.
    let mut width: f32 = 0.0;
    for pass in 0..2 {
        let pm = Pixmap::new(((width.max(1.0) + 2.0) * scale).ceil() as u32, (HEIGHT * scale).ceil() as u32)?;
        let mut c = Canvas { pm, s: scale, fonts, color };
        if pass == 1 {
            // Nearly transparent background so clicks between the glyphs still land on us.
            c.pm.fill(tiny_skia::Color::from_rgba8(0, 0, 0, 1));
        }
        let mut x = 1.0;
        let spacing = if style == BarStyle::Classic { 7.0 } else { 5.0 };
        let mut items = 0;
        let mut gap = |x: &mut f32| {
            if items > 0 {
                *x += spacing;
            }
            items += 1;
        };

        if metrics.is_empty() && !p.bar_network {
            gap(&mut x);
            x += gauge_symbol(&mut c, x, pass == 1);
        }
        match style {
            BarStyle::Classic => {
                for m in &metrics {
                    gap(&mut x);
                    x += classic_item(&mut c, x, m, p.bar_gauges, pass == 1);
                }
            }
            BarStyle::Pills => {
                for column in metrics.chunks(2) {
                    gap(&mut x);
                    let top = (HEIGHT - (column.len() as f32 * 9.0 + (column.len() as f32 - 1.0) * 1.5)) / 2.0;
                    let mut w: f32 = 0.0;
                    for (i, m) in column.iter().enumerate() {
                        w = w.max(pill(&mut c, x, top + i as f32 * 10.5, m, pass == 1));
                    }
                    x += w;
                }
            }
            BarStyle::Rings => {
                let rings: Vec<&Metric> = metrics.iter().filter(|m| m.is_percent).take(3).collect();
                if !rings.is_empty() {
                    gap(&mut x);
                    x += rings_item(&mut c, x, &rings, pass == 1);
                }
                let values: Vec<&Metric> = metrics.iter().filter(|m| !m.is_percent).collect();
                if !values.is_empty() {
                    gap(&mut x);
                    let w = values.iter().map(|m| c.text_width(Weight::Semibold, 8.0, &m.text)).fold(0.0, f32::max);
                    let line = 8.0 * 1.2 - 1.5;
                    let top = (HEIGHT - line * values.len() as f32) / 2.0;
                    for (i, m) in values.iter().enumerate() {
                        if pass == 1 {
                            let tw = c.text_width(Weight::Semibold, 8.0, &m.text);
                            c.text(Weight::Semibold, 8.0, x + w - tw, top + i as f32 * line, &m.text, 1.0, false);
                        }
                    }
                    x += w;
                }
            }
        }
        if p.bar_network {
            gap(&mut x);
            x += network_item(&mut c, x, s, p, style != BarStyle::Classic, pass == 1);
        }
        if pass == 0 {
            width = x;
        } else {
            return Some(c.pm);
        }
    }
    None
}

/// Shown when every item is turned off, so there's still something to click.
fn gauge_symbol(c: &mut Canvas, x: f32, draw: bool) -> f32 {
    if draw {
        c.arc(x + 8.0, 11.0, 7.0, 1.0, 1.6, 0.35, false);
        c.arc(x + 8.0, 11.0, 7.0, 0.33, 1.6, 1.0, true);
    }
    16.0
}

fn classic_item(c: &mut Canvas, x: f32, m: &Metric, gauge: bool, draw: bool) -> f32 {
    let mut cx = x;
    if gauge {
        if draw {
            let top = (HEIGHT - 15.0) / 2.0;
            c.rounded_rect(cx, top, 4.0, 15.0, 1.5, 0.25);
            let h = (15.0 * m.fraction.min(1.0)).max(1.5);
            c.rounded_rect(cx, top + 15.0 - h, 4.0, h, 1.5, 1.0);
        }
        cx += 4.0 + 3.0;
    }
    if draw {
        // Label 7 pt over value 10 pt, with the Mac's -2 pt line spacing.
        let block = 7.0 * 1.2 + 10.0 * 1.2 - 2.0;
        let top = (HEIGHT - block) / 2.0;
        c.text(Weight::Bold, 7.0, cx, top, m.label, 0.65, false);
        c.text(Weight::Semibold, 10.0, cx, top + 7.0 * 1.2 - 2.0, &m.text, 1.0, false);
    }
    cx - x + 26.0
}

/// A battery-style capsule: the fill shows the level and the number is cut out of it.
fn pill(c: &mut Canvas, x: f32, y: f32, m: &Metric, draw: bool) -> f32 {
    if draw {
        let lw = c.text_width(Weight::Heavy, 6.5, m.letter);
        c.text(Weight::Heavy, 6.5, x + (5.0 - lw) / 2.0, y + (9.0 - 6.5 * 1.2) / 2.0, m.letter, 1.0, false);
        let px = x + 6.5;
        c.rounded_rect(px, y, 21.0, 9.0, 4.5, 0.35);
        let fill = 21.0 * m.fraction.clamp(0.0, 1.0);
        if fill > 0.0 {
            c.capsule_level(px, y, 21.0, 9.0, fill);
        }
        let tw = c.text_width(Weight::Heavy, 8.0, &m.short);
        c.text(Weight::Heavy, 8.0, px + (21.0 - tw) / 2.0, y + (9.0 - 8.0 * 1.2) / 2.0, &m.short, 1.0, true);
    }
    5.0 + 1.5 + 21.0
}

/// Concentric activity-style rings, outermost first. A single ring shows its value inside.
fn rings_item(c: &mut Canvas, x: f32, rings: &[&Metric], draw: bool) -> f32 {
    if draw {
        let three = rings.len() >= 3;
        let lw = if three { 1.7 } else { 2.4 };
        let step = lw + if three { 0.9 } else { 1.2 };
        let (cx, cy) = (x + 9.5, HEIGHT / 2.0);
        for (i, m) in rings.iter().enumerate() {
            let radius = 9.5 - lw / 2.0 - i as f32 * step;
            c.arc(cx, cy, radius, 1.0, lw, 0.25, false);
            c.arc(cx, cy, radius, m.fraction.clamp(0.001, 1.0), lw, 1.0, true);
        }
        if rings.len() == 1 {
            let tw = c.text_width(Weight::Heavy, 7.0, &rings[0].short);
            c.text(Weight::Heavy, 7.0, cx - tw / 2.0, cy - 7.0 * 0.6, &rings[0].short, 1.0, false);
        }
    }
    19.0
}

fn network_item(c: &mut Canvas, x: f32, s: &Snapshot, p: &Prefs, small: bool, draw: bool) -> f32 {
    let size = if small { 8.0 } else { 9.0 };
    let rows = [
        (fmt::rate(s.net_up, true, p.network_in_bytes), true),
        (fmt::rate(s.net_down, true, p.network_in_bytes), false),
    ];
    // Arrows are drawn as heavy strokes, like SF Symbols' arrow.up with .heavy weight.
    let arrow_w = size * 0.6;
    let gap = size * 0.15;
    let width = rows.iter().map(|(t, _)| c.text_width(Weight::Semibold, size, t)).fold(0.0, f32::max) + gap + arrow_w;
    if draw {
        let line = size * 1.2 - if small { 1.5 } else { 1.0 };
        let top = (HEIGHT - line * 2.0) / 2.0;
        for (i, (text, up)) in rows.iter().enumerate() {
            let y = top + i as f32 * line;
            let tw = c.text_width(Weight::Semibold, size, text);
            c.text(Weight::Semibold, size, x + width - arrow_w - gap - tw, y, text, 1.0, false);
            // Match the digits' cap height (0.7 em), centred in the line box.
            let cap = size * 0.7;
            let cap_top = y + (size * 1.2 - cap) / 2.0;
            c.arrow(x + width - arrow_w / 2.0, cap_top, cap, arrow_w, *up, size * 0.16);
        }
    }
    width
}

/// Converts to the premultiplied BGRA rows UpdateLayeredWindow wants.
pub fn to_bgra(pm: &Pixmap) -> Vec<u8> {
    let mut out = pm.data().to_vec();
    for px in out.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    out
}

/// ab_glyph sizes fonts by line height (ascent − descent); the Mac and Windows size them by
/// the em square. This converts an em size in pixels to ab_glyph's scale.
fn em_scale(font: &FontArc, em_px: f32) -> PxScale {
    let units = font.units_per_em().unwrap_or(1000.0);
    PxScale::from(em_px * font.height_unscaled() / units)
}
