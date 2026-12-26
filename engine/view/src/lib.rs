//! Text layout and a software rasterizer. All coordinates are in pixels.
use font8x8::UnicodeFonts;
use fontdue::{Font, FontSettings};
pub use marder_css::Family;

mod flow;
pub use flow::{layout, layout_with_images, BoxPaint, ImageRun, Layout, Run};

pub struct Typeface(Option<Font>, Vec<(Family, bool, Font)>);
impl Typeface {
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self(Font::from_bytes(bytes, FontSettings::default()).ok(), Vec::new())
    }
    pub fn fallback() -> Self { Self(None, Vec::new()) }
    pub fn add_variant(&mut self, family: Family, bold: bool, bytes: &[u8]) {
        if let Ok(font) = Font::from_bytes(bytes, FontSettings::default()) {
            self.1.push((family, bold, font));
        }
    }
    fn select(&self, family: Family, bold: bool) -> Option<&Font> {
        self.1.iter().find(|(f, b, _)| *f == family && *b == bold).map(|(_, _, f)| f)
            .or(self.0.as_ref())
    }
    fn advance(&self, c: char, size: usize, family: Family, bold: bool) -> f32 {
        self.select(family, bold).map(|f| f.metrics(c, size as f32).advance_width)
            .unwrap_or(size as f32 * 0.75)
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
    pub clip_top: i32, pub clip_bottom: i32,
}
impl Canvas<'_> {
    pub fn pixel(&mut self, x: i32, y: i32, color: u32, alpha: u8) {
        if x < 0 || y < self.clip_top || y >= self.clip_bottom || x >= self.width as i32 || y < 0 || y >= self.height as i32 { return; }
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
        let y_start = 0.max(self.clip_top - y).max(-y);
        let y_end = h.min(self.clip_bottom - y).min(self.height as i32 - y);
        let x_start = 0.max(-x);
        let x_end = w.min(self.width as i32 - x);
        for yy in y_start..y_end {
            for xx in x_start..x_end {
                let dx = if xx < r { r - xx } else if xx >= w - r { xx - (w - r - 1) } else { 0 };
                let dy = if yy < r { r - yy } else if yy >= h - r { yy - (h - r - 1) } else { 0 };
                if dx * dx + dy * dy <= r * r { self.pixel(x + xx, y + yy, color, alpha); }
            }
        }
    }
    pub fn text(&mut self, font: &Typeface, x: f32, y: f32, size: usize, text: &str, color: u32) {
        self.text_with(font, x, y, size, text, color, Family::Sans, false);
    }
    pub fn text_with(&mut self, font: &Typeface, x: f32, y: f32, size: usize, text: &str,
        color: u32, family: Family, bold: bool) {
        let mut pen = x;
        for c in text.chars() {
            if let Some(f) = font.select(family, bold) {
                let (m, bitmap) = f.rasterize(c, size as f32);
                let left = pen.round() as i32 + m.xmin;
                let top = y as i32 + size as i32 - m.ymin - m.height as i32;
                for row in 0..m.height { for col in 0..m.width {
                    self.pixel(left + col as i32, top + row as i32, color, bitmap[row * m.width + col]);
                }}
            } else if let Some(rows) = font8x8::BASIC_FONTS.get(c) {
                let scale = (size / 8).max(1) as i32;
                for (row, bits) in rows.iter().enumerate() { for col in 0..8 {
                    if bits & (1 << col) != 0 {
                        for dy in 0..scale { for dx in 0..scale {
                            self.pixel(pen as i32 + col * scale + dx, y as i32 + row as i32 * scale + dy, color, 255);
                        }}
                    }
                }}
            }
            pen += font.advance(c, size, family, bold);
        }
    }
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
        let mut c = Canvas { pixels: &mut pixels, width: 4, height: 4, clip_top: 1, clip_bottom: 3 };
        c.round_rect(-1, -1, 8, 8, 0, 0xffffff, 255);
        assert_eq!(pixels.iter().filter(|&&p| p == 0xffffff).count(), 8);
    }
}
