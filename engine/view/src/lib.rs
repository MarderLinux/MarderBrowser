//! Text layout and a software rasterizer. All coordinates are in pixels.
use font8x8::UnicodeFonts;
use fontdue::{Font, FontSettings};
use marder_html::{Document, Node};

pub struct Typeface(Option<Font>);
impl Typeface {
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self(Font::from_bytes(bytes, FontSettings::default()).ok())
    }
    pub fn fallback() -> Self { Self(None) }
    fn advance(&self, c: char, size: usize) -> f32 {
        self.0.as_ref().map(|f| f.metrics(c, size as f32).advance_width)
            .unwrap_or(size as f32 * 0.75)
    }
    pub fn measure(&self, s: &str, size: usize) -> f32 {
        s.chars().map(|c| self.advance(c, size)).sum()
    }
}

#[derive(Clone, Debug)]
pub struct Run {
    pub x: f32, pub y: f32, pub size: usize, pub text: String,
    pub color: u32, pub href: Option<String>,
}
#[derive(Default)]
pub struct Layout { pub runs: Vec<Run>, pub height: f32 }

struct Flow<'a> {
    font: &'a Typeface, width: f32, x: f32, y: f32, line: f32,
    space: bool, result: Layout,
}
impl Flow<'_> {
    fn newline(&mut self, gap: f32) {
        if self.line > 0.0 { self.y += self.line; }
        self.y += gap;
        self.x = 0.0;
        self.line = 0.0;
        self.space = false;
    }
    fn text(&mut self, text: &str, size: usize, color: u32, href: Option<&str>, bullet: bool) {
        let mut words = text.split_whitespace().peekable();
        if text.starts_with(char::is_whitespace) { self.space = true; }
        while let Some(word) = words.next() {
            let mut word_width = self.font.measure(word, size);
            let space = if self.space && self.x > 0.0 { self.font.measure(" ", size) } else { 0.0 };
            if self.x > 0.0 && self.x + space + word_width > self.width { self.newline(0.0); }
            else { self.x += space; }
            // Split unusually long words so they cannot escape the viewport.
            if word_width > self.width {
                for c in word.chars() {
                    let w = self.font.advance(c, size);
                    if self.x + w > self.width { self.newline(0.0); }
                    self.push(&c.to_string(), size, color, href, w);
                }
            } else {
                if bullet && self.x == 0.0 { self.x += self.font.measure("• ", size); }
                word_width = self.font.measure(word, size);
                self.push(word, size, color, href, word_width);
            }
            self.space = words.peek().is_some();
        }
        if text.ends_with(char::is_whitespace) { self.space = true; }
    }
    fn push(&mut self, text: &str, size: usize, color: u32, href: Option<&str>, width: f32) {
        if self.result.runs.len() >= 100_000 { return; }
        self.result.runs.push(Run { x: self.x, y: self.y, size, text: text.into(),
            color, href: href.map(str::to_owned) });
        self.x += width;
        self.line = self.line.max(size as f32 * 1.45);
    }
    fn visit(&mut self, node: &Node, size: usize, color: u32, link: Option<&str>) {
        match node {
            Node::Text(s) => self.text(s, size, color, link, false),
            Node::Element { tag, href, children } => {
                if matches!(tag.as_str(), "head" | "title" | "script" | "style" | "template" | "noscript") { return; }
                if tag == "br" { self.newline(0.0); return; }
                let heading = match tag.as_str() { "h1" => Some(36), "h2" => Some(28), "h3" => Some(23), "h4" | "h5" | "h6" => Some(20), _ => None };
                let block = heading.is_some() || matches!(tag.as_str(), "p" | "div" | "section" | "article" | "ul" | "ol" | "li" | "blockquote" | "pre" | "header" | "footer");
                if block { self.newline(if self.line > 0.0 { 10.0 } else { 0.0 }); }
                if tag == "li" { self.text("• ", size, color, link, false); }
                let link = if tag == "a" { href.as_deref() } else { link };
                let color = if link.is_some() { 0xffc46b } else { color };
                for child in children { self.visit(child, heading.unwrap_or(size), color, link); }
                if block { self.newline(if tag == "li" { 2.0 } else { 12.0 }); }
            }
        }
    }
}

pub fn layout(doc: &Document, width: f32, font: &Typeface) -> Layout {
    let mut flow = Flow { font, width: width.max(40.0), x: 0.0, y: 0.0, line: 0.0,
        space: false, result: Layout::default() };
    for node in &doc.children { flow.visit(node, 19, 0xf2e9e3, None); }
    flow.result.height = flow.y + flow.line;
    flow.result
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
        let mut pen = x;
        for c in text.chars() {
            if let Some(f) = &font.0 {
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
            pen += font.advance(c, size);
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
