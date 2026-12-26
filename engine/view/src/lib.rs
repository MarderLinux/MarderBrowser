//! Text layout and a software rasterizer. All coordinates are in pixels.
use marder_css::{Shade, Way, Width};
use font8x8::UnicodeFonts;
use fontdue::{Font, FontSettings, Metrics};
pub use marder_css::{Family, Media};
use std::{collections::HashMap, path::PathBuf, sync::{Arc, Mutex, OnceLock}};

mod flow;
mod spare;
pub use flow::{layout, layout_page, layout_with_images, Backdrop, BoxPaint, Clip, ImageRun, Layout, Run};

type Letter = (char, usize, Family, bool);
#[derive(Default)]
struct Memory { widths: HashMap<Letter, f32>, letters: HashMap<Letter, (Metrics, Arc<[u8]>)> }

/// The fonts, and the letters that were already drawn.
pub struct Typeface(Option<Font>, Vec<(Family, bool, Font)>, Mutex<Memory>, Vec<spare::Spare>);
impl Typeface {
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self(Font::from_bytes(bytes, FontSettings::default()).ok(), Vec::new(), Mutex::default(), Vec::new())
    }
    pub fn fallback() -> Self { Self(None, Vec::new(), Mutex::default(), Vec::new()) }
    pub fn add_variant(&mut self, family: Family, bold: bool, bytes: &[u8]) {
        if let Ok(font) = Font::from_bytes(bytes, FontSettings::default()) {
            self.1.push((family, bold, font));
        }
    }
    /// Another font for the letters that the others do not have. It is only read when it is needed.
    pub fn add_spare(&mut self, path: impl Into<PathBuf>) { self.3.push(spare::Spare { path: path.into(), bytes: OnceLock::new() }); }
    fn spare(&self, font: &Font, c: char) -> Option<&spare::Spare> {
        if c < '\u{a0}' || font.lookup_glyph_index(c) != 0 { return None; }
        self.3.iter().find(|s| s.has(c))
    }
    fn select(&self, family: Family, bold: bool) -> Option<&Font> {
        self.1.iter().find(|(f, b, _)| *f == family && *b == bold).map(|(_, _, f)| f)
            .or(self.0.as_ref())
    }
    fn advance(&self, c: char, size: usize, family: Family, bold: bool) -> f32 {
        let Some(font) = self.select(family, bold) else { return size as f32 * 0.75; };
        let mut memory = self.2.lock().unwrap_or_else(|e| e.into_inner());
        if memory.widths.len() > 50_000 { memory.widths.clear(); }
        *memory.widths.entry((c, size, family, bold)).or_insert_with(|| self.spare(font, c).and_then(|s| s.draw(c, size as f32)).map_or_else(|| font.metrics(c, size as f32).advance_width, |l| l.0.advance_width))
    }
    fn letter(&self, c: char, size: usize, family: Family, bold: bool) -> Option<(Metrics, Arc<[u8]>)> {
        let font = self.select(family, bold)?;
        let mut memory = self.2.lock().unwrap_or_else(|e| e.into_inner());
        if memory.letters.len() > 8_000 { memory.letters.clear(); }
        Some(memory.letters.entry((c, size, family, bold)).or_insert_with(|| { let (m, b) = self.spare(font, c).and_then(|s| s.draw(c, size as f32)).unwrap_or_else(|| font.rasterize(c, size as f32)); (m, b.into()) }).clone())
    }
    pub fn measure(&self, s: &str, size: usize) -> f32 {
        self.measure_with(s, size, Family::Sans, false)
    }
    pub fn measure_with(&self, s: &str, size: usize, family: Family, bold: bool) -> f32 {
        s.chars().map(|c| self.advance(c, size, family, bold)).sum()
    }
}

pub struct Canvas<'a> {
    pub pixels: &'a mut [u32], pub width: usize, pub height: usize,
    pub clip_top: i32, pub clip_bottom: i32, pub clip_left: i32, pub clip_right: i32,
    /// The box with round corners that everything stays in: left, top, right, bottom, radius
    round: [i32; 5],
}
/// Whether a point is in one of the corners that a round box does not have: left, top, right, bottom, radius.
fn outside(x: i32, y: i32, [l, t, r, b, q]: [i32; 5]) -> bool {
    let far = |n: i32, from: i32, to: i32| if n < from + q { from + q - n } else if n >= to - q { n - (to - q - 1) } else { 0 };
    far(x, l, r).pow(2) + far(y, t, b).pow(2) > q * q
}

/// How strong a color is when its highest byte lets some of the background through.
fn through(color: u32, alpha: u8) -> u8 { (alpha as u32 * (255 - (color >> 24)) / 255) as u8 }

impl<'a> Canvas<'a> {
    /// Only the rows from `top` to `bottom` can be changed.
    pub fn new(pixels: &'a mut [u32], width: usize, height: usize, top: i32, bottom: i32) -> Self {
        Self { pixels, width, height, clip_top: top, clip_bottom: bottom, clip_left: 0, clip_right: width as i32, round: [0; 5] }
    }
}
impl Canvas<'_> {
    pub fn pixel(&mut self, x: i32, y: i32, color: u32, alpha: u8) {
        if x < self.clip_left.max(0) || x >= self.clip_right || y < self.clip_top || y >= self.clip_bottom || x >= self.width as i32 || y < 0 || y >= self.height as i32 { return; }
        if self.round[4] > 0 && outside(x, y, self.round) { return; }
        let p = &mut self.pixels[y as usize * self.width + x as usize];
        let a = alpha as u32;
        let mut out = 0;
        for shift in [0, 8, 16] {
            let c = (color >> shift) & 255;
            let b = (*p >> shift) & 255;
            out |= ((c * a + b * (255 - a)) / 255) << shift;
        }
        *p = out;
    }
    pub fn round_rect(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, color: u32, alpha: u8) {
        let r = radius.min(w / 2).min(h / 2).max(0);
        let alpha = through(color, alpha);
        let y_start = 0.max(self.clip_top - y).max(-y);
        let y_end = h.min(self.clip_bottom - y).min(self.height as i32 - y);
        let x_start = 0.max(-x).max(self.clip_left - x);
        let x_end = w.min(self.width as i32 - x).min(self.clip_right - x);
        for yy in y_start..y_end {
            // Most rows are filled from one side to the other
            let corner = self.round[4] > 0 && (y + yy < self.round[1] + self.round[4] || y + yy >= self.round[3] - self.round[4]);
            if alpha == 255 && x_start < x_end && yy >= r && yy < h - r && !corner {
                let row = (y + yy) as usize * self.width;
                self.pixels[row + (x + x_start) as usize..row + (x + x_end) as usize].fill(color & 0xffffff);
                continue;
            }
            for xx in x_start..x_end {
                let dx = if xx < r { r - xx } else if xx >= w - r { xx - (w - r - 1) } else { 0 };
                let dy = if yy < r { r - yy } else if yy >= h - r { yy - (h - r - 1) } else { 0 };
                if dx * dx + dy * dy <= r * r { self.pixel(x + xx, y + yy, color, alpha); }
            }
        }
    }
    /// Only the edge of a box with round corners.
    #[allow(clippy::too_many_arguments)]
    pub fn round_frame(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, border: i32, color: u32) {
        let inside = |xx: i32, yy: i32, w: i32, h: i32, r: i32| {
            if xx < 0 || yy < 0 || xx >= w || yy >= h { return false; }
            let far = |n: i32, all: i32| if n < r { r - n } else if n >= all - r { n - (all - r - 1) } else { 0 };
            far(xx, w).pow(2) + far(yy, h).pow(2) <= r * r
        };
        let r = radius.min(w / 2).min(h / 2).max(0);
        for yy in 0.max(self.clip_top - y)..h.min(self.clip_bottom - y) {
            for xx in 0.max(self.clip_left - x)..w.min(self.clip_right - x) {
                if inside(xx, yy, w, h, r) && !inside(xx - border, yy - border, w - 2 * border, h - 2 * border, (r - border).max(0)) { self.pixel(x + xx, y + yy, color, through(color, 255)); }
            }
        }
    }
    pub fn text(&mut self, font: &Typeface, x: f32, y: f32, size: usize, text: &str, color: u32) {
        self.text_with(font, x, y, size, text, color, Family::Sans, false);
    }
    pub fn text_with(&mut self, font: &Typeface, x: f32, y: f32, size: usize, text: &str,
        color: u32, family: Family, bold: bool) {
        self.text_styled(font, x, y, size, text, color, family, bold, false);
    }
    #[allow(clippy::too_many_arguments)]
    pub fn text_styled(&mut self, font: &Typeface, x: f32, y: f32, size: usize, text: &str,
        color: u32, family: Family, bold: bool, italic: bool) {
        let mut pen = x;
        let clear = 255 - (color >> 24);
        for c in text.chars() {
            if let Some((m, bitmap)) = font.letter(c, size, family, bold) {
                let left = pen.round() as i32 + m.xmin;
                let top = y as i32 + size as i32 - m.ymin - m.height as i32;
                for row in 0..m.height {
                    // Italic letters lean to the right
                    let lean = if italic { ((m.height as i32 - row as i32 + m.ymin) as f32 * 0.2) as i32 } else { 0 };
                    for col in 0..m.width {
                    self.pixel(left + lean + col as i32, top + row as i32, color, (bitmap[row * m.width + col] as u32 * clear / 255) as u8);
                    }
                }
            } else if let Some(rows) = font8x8::BASIC_FONTS.get(c) {
                let scale = (size / 8).max(1) as i32;
                for (row, bits) in rows.iter().enumerate() { for col in 0..8 {
                    if bits & (1 << col) != 0 {
                        for dy in 0..scale { for dx in 0..scale {
                            self.pixel(pen as i32 + col * scale + dx, y as i32 + row as i32 * scale + dy, color, clear as u8);
                        }}
                    }
                }}
            }
            pen += font.advance(c, size, family, bold);
        }
    }
}

/// The colors of a gradient from its beginning to its end, `length` is in points.
fn colors(shade: &Shade, length: f32) -> Vec<u32> {
    let mut places: Vec<Option<f32>> = shade.stops.iter().map(|s| s.0.map(|w| match w { Width::Percent(n) => n / 100.0, Width::Pixels(n) => n / length.max(1.0) })).collect();
    let last = places.len() - 1;
    places[0].get_or_insert(0.0);
    places[last].get_or_insert(1.0);
    let mut at = Vec::with_capacity(places.len());
    for i in 0..places.len() {
        let n = places[i].unwrap_or_else(|| {
            let next = (i..places.len()).find(|n| places[*n].is_some()).unwrap_or(last);
            let before: f32 = at[i - 1];
            before + (places[next].unwrap_or(1.0) - before) / (next - i + 1) as f32
        });
        at.push(at.last().map_or(n, |b: &f32| n.max(*b)));
    }
    (0..256).map(|n| {
        let t = n as f32 / 255.0;
        let i = at.iter().position(|a| *a > t).unwrap_or(at.len());
        if i == 0 { return shade.stops[0].1; }
        if i == at.len() { return shade.stops[last].1; }
        let part = (t - at[i - 1]) / (at[i] - at[i - 1]).max(1e-6);
        let (a, b) = (shade.stops[i - 1].1, shade.stops[i].1);
        // Colors that are hardly there count less
        let (x, y) = ((255 - (a >> 24)) as f32 * (1.0 - part), (255 - (b >> 24)) as f32 * part);
        let all = x + y;
        if all < 0.5 { return 0xff000000; }
        let mix = |shift: u32| ((((a >> shift & 255) as f32 * x + (b >> shift & 255) as f32 * y) / all).round() as u32) << shift;
        (255 - all.round().min(255.0) as u32) << 24 | mix(16) | mix(8) | mix(0)
    }).collect()
}

impl Canvas<'_> {
    /// Fills a box with round corners with a gradient.
    #[allow(clippy::too_many_arguments)]
    fn shade(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, shade: &Shade, veil: u8) {
        if w <= 0 || h <= 0 { return; }
        let (wide, high) = (w as f32, h as f32);
        let (dx, dy) = match shade.way {
            Way::Angle(n) => { let n = n.to_radians(); (n.sin(), -n.cos()) }
            // The middle color goes from one corner to the other
            Way::Side(a, b) if a != 0.0 && b != 0.0 => { let l = wide.hypot(high); (a * high / l, b * wide / l) }
            Way::Side(a, b) => (a, b),
        };
        let length = if shade.radial { wide.hypot(high) / 2.0 } else { (wide * dx).abs() + (high * dy).abs() }.max(1.0);
        let colors = colors(shade, length);
        let r = radius.min(w / 2).min(h / 2).max(0);
        for yy in 0.max(self.clip_top - y).max(-y)..h.min(self.clip_bottom - y).min(self.height as i32 - y) {
            for xx in 0.max(self.clip_left - x).max(-x)..w.min(self.clip_right - x).min(self.width as i32 - x) {
                if r > 0 && outside(xx, yy, [0, 0, w, h, r]) { continue; }
                let (px, py) = (xx as f32 + 0.5 - wide / 2.0, yy as f32 + 0.5 - high / 2.0);
                let t = if shade.radial { px.hypot(py) / length } else { (px * dx + py * dy) / length + 0.5 };
                let color = colors[(t * 255.0).clamp(0.0, 255.0) as usize];
                let alpha = through(color, 255 - veil);
                if alpha > 0 { self.pixel(x + xx, y + yy, color, alpha); }
            }
        }
    }
}

impl Layout {
    /// Draws the part of the page that is to be seen. The zero point of the page is at x and y.
    /// `picture` draws an image with its place on the canvas.
    pub fn paint(&self, c: &mut Canvas<'_>, font: &Typeface, x: i32, y: i32, mut picture: impl FnMut(&ImageRun, &mut Canvas<'_>, i32, i32)) {
        let whole = [c.clip_left, c.clip_top, c.clip_right, c.clip_bottom];
        let seen = |top: f32, height: f32, _: &Canvas<'_>| { let top = y as f32 + top; top < whole[3] as f32 && top + height > whole[1] as f32 };
        // Lets only the part of the canvas change that belongs to the box around
        let mut last = u32::MAX;
        let mut cut = |c: &mut Canvas<'_>, clip: u32| {
            if clip != last {
                last = clip;
                let [l, t, r, b] = self.clip(clip);
                let place = |n: f32, zero: i32| (n.clamp(-1e8, 1e8)).round() as i32 + zero;
                (c.clip_left, c.clip_top) = (whole[0].max(place(l, x)), whole[1].max(place(t, y)));
                (c.clip_right, c.clip_bottom) = (whole[2].min(place(r, x)), whole[3].min(place(b, y)));
                c.round = self.round(clip).map_or([0; 5], |[l, t, r, b, q]| { let (l, t, r, b) = (place(l, x), place(t, y), place(r, x), place(b, y)); [l, t, r, b, (q.round() as i32).min((r - l) / 2).min((b - t) / 2)] });
            }
            c.clip_left < c.clip_right && c.clip_top < c.clip_bottom
        };
        for &layer in &self.layers {
            for b in part(&self.boxes, layer, |b| b.layer) {
                if !seen(b.y, b.height, c) || !cut(c, b.clip) { continue; }
                let (left, top) = (x + b.x.round() as i32, y + b.y.round() as i32);
                let (w, h) = ((b.x + b.width).round() as i32 - b.x.round() as i32, (b.y + b.height).round() as i32 - b.y.round() as i32);
                let radius = b.radius.min(b.width / 2.0).min(b.height / 2.0).round() as i32;
                let border = b.border.ceil() as i32;
                let shade = (b.shade as usize).checked_sub(1).and_then(|i| self.shades.get(i));
                let edge = border > 0 && radius > 0 && (b.background.is_some() || shade.is_some());
                if edge {
                    c.round_frame(left, top, w, h, radius, border, b.border_color);
                    c.round_rect(left + border, top + border, w - 2 * border, h - 2 * border, (radius - border).max(0), b.background.unwrap_or(0xff000000), 255);
                } else if let Some(color) = b.background { c.round_rect(left, top, w, h, radius, color, 255); }
                if let Some(d) = (b.picture as usize).checked_sub(1).and_then(|i| self.backdrops.get(i)) {
                    let before = [c.clip_left, c.clip_top, c.clip_right, c.clip_bottom];
                    (c.clip_left, c.clip_top) = (before[0].max(left), before[1].max(top));
                    (c.clip_right, c.clip_bottom) = (before[2].min(left + w), before[3].min(top + h));
                    d.tiles(b.width, b.height, [c.clip_left - left, c.clip_top - top, c.clip_right - left, c.clip_bottom - top], |i| picture(i, c, left + i.x.round() as i32, top + i.y.round() as i32));
                    [c.clip_left, c.clip_top, c.clip_right, c.clip_bottom] = before;
                }
                if let Some((shade, veil)) = shade {
                    let n = if edge { border } else { 0 };
                    c.shade(left + n, top + n, w - 2 * n, h - 2 * n, (radius - n).max(0), shade, *veil);
                }
                if edge { continue; }
                let sides = if border > 0 { [border; 4] } else { b.borders.map(|n| n.ceil() as i32) };
                for (n, (dx, dy, w, h)) in sides.into_iter().zip([(0, 0, w, sides[0]), (w - sides[1], 0, sides[1], h), (0, h - sides[2], w, sides[2]), (0, 0, sides[3], h)]) {
                    if n > 0 && w > 0 && h > 0 { c.round_rect(left + dx, top + dy, w, h, 0, b.border_color, 255); }
                }
            }
            for i in part(&self.images, layer, |i| i.layer) {
                if seen(i.y, i.height, c) && cut(c, i.clip) { picture(i, c, x + i.x.round() as i32, y + i.y.round() as i32); }
            }
            for r in part(&self.runs, layer, |r| r.layer) {
                if !seen(r.y - r.size as f32 * 0.5, r.size as f32 * 2.0, c) || !cut(c, r.clip) { continue; }
                c.text_styled(font, x as f32 + r.x, y as f32 + r.y, r.size, &r.text, r.color, r.family, r.bold, r.italic);
                if r.underline { c.round_rect((x as f32 + r.x).round() as i32, (y as f32 + r.y).round() as i32 + r.size as i32 + 2, (r.width.ceil() as i32).max(1), (r.size as i32 / 16).max(1), 0, r.color, 255); }
            }
        }
        [c.clip_left, c.clip_top, c.clip_right, c.clip_bottom] = whole;
        c.round = [0; 5];
    }

    /// The next box around with round corners that cuts what is inside: left, top, right, bottom, radius.
    fn round(&self, mut clip: u32) -> Option<[f32; 5]> {
        while let Some(c) = clip.checked_sub(1).and_then(|i| self.clips.get(i as usize)) {
            if c.radius > 0.0 { return Some([c.x, c.y, c.x + c.width, c.y + c.height, c.radius]); }
            clip = c.around;
        }
        None
    }

    /// The edges of what is to be seen inside of a box: left, top, right, bottom.
    fn clip(&self, mut clip: u32) -> [f32; 4] {
        let mut out = [f32::MIN, f32::MIN, f32::MAX, f32::MAX];
        while let Some(c) = clip.checked_sub(1).and_then(|i| self.clips.get(i as usize)) {
            out = [out[0].max(c.x), out[1].max(c.y), out[2].min(c.x + c.width), out[3].min(c.y + c.height)];
            clip = c.around;
        }
        out
    }

    /// The link at this place of the page.
    pub fn link_at(&self, x: f32, y: f32) -> Option<&str> {
        let inside = |clip| { let c = self.clip(clip); x >= c[0] && x < c[2] && y >= c[1] && y < c[3] };
        let run = self.runs.iter().rev().find(|r| r.href.is_some() && x >= r.x && x <= r.x + r.width && y >= r.y - 2.0 && y < r.y + r.size as f32 * 1.45 && inside(r.clip));
        let image = self.images.iter().rev().find(|r| r.href.is_some() && x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height && inside(r.clip));
        match (run, image) {
            (Some(r), Some(i)) if i.layer > r.layer => i.href.as_deref(),
            (Some(r), _) => r.href.as_deref(),
            (None, i) => i.and_then(|i| i.href.as_deref()),
        }
    }
}

/// The parts of one layer. The lists are in the order of their layers.
fn part<T>(all: &[T], layer: i64, of: impl Fn(&T) -> i64) -> &[T] {
    &all[all.partition_point(|a| of(a) < layer)..all.partition_point(|a| of(a) <= layer)]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn wraps_and_preserves_links() {
        let doc = marder_html::parse("<h1>Title</h1><p>Hello <a href='https://example.org'>world</a></p>").unwrap();
        let l = layout(&doc, 90.0, &Typeface::fallback());
        assert!(l.height > 60.0);
        assert!(l.runs.iter().any(|r| r.href.as_deref() == Some("https://example.org")));
        assert!(l.runs.iter().all(|r| r.x >= 0.0 && r.y >= 0.0));
    }
    #[test] fn clips_pixels() {
        let mut pixels = [0; 16];
        let mut c = Canvas::new(&mut pixels, 4, 4, 1, 3);
        c.round_rect(-1, -1, 8, 8, 0, 0xffffff, 255);
        assert_eq!(pixels.iter().filter(|&&p| p == 0xffffff).count(), 8);
    }
}
