use crate::Typeface;
use marder_css::{Display, Element, Family, Style, Stylesheet};
use marder_html::{Document, ImageInfo, Node, StyleSource};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct Run {
    pub x: f32, pub y: f32, pub size: usize, pub text: String, pub color: u32,
    pub family: Family, pub bold: bool, pub href: Option<String>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BoxPaint {
    pub x: f32, pub y: f32, pub width: f32, pub height: f32,
    pub background: Option<u32>, pub border: f32, pub border_color: u32,
}

#[derive(Default)]
pub struct Layout { pub runs: Vec<Run>, pub boxes: Vec<BoxPaint>, pub images: Vec<ImageRun>, pub height: f32 }

#[derive(Clone, Debug)]
pub struct ImageRun {
    pub src: String, pub x: f32, pub y: f32, pub width: f32, pub height: f32, pub href: Option<String>,
}

struct Flow<'a> {
    font: &'a Typeface, sheet: Stylesheet, left: f32, right: f32,
    images: &'a HashMap<String, (u32, u32)>,
    x: f32, y: f32, line: f32, space: bool, result: Layout,
}

impl Flow<'_> {
    fn newline(&mut self) {
        self.y += self.line;
        self.x = self.left;
        self.line = 0.0;
        self.space = false;
    }

    fn measure(&self, text: &str, s: Style) -> f32 {
        self.font.measure_with(text, s.size.round() as usize, s.family, s.bold)
    }

    fn fragment(&mut self, text: &str, s: Style, href: Option<&str>, decoration: Option<Style>, width: f32) {
        if self.result.runs.len() >= 100_000 { return; }
        let height = s.size * s.line_height;
        self.result.runs.push(Run { x: self.x, y: self.y, size: s.size.round() as usize,
            text: text.into(), color: s.color, family: s.family, bold: s.bold, href: href.map(str::to_owned) });
        if let Some(d) = decoration {
            let top = self.y - d.padding.top - d.border;
            let h = height + d.padding.top + d.padding.bottom + 2.0 * d.border;
            let paint = BoxPaint { x: self.x, y: top, width, height: h,
                background: d.background, border: d.border, border_color: d.border_color };
            if let Some(last) = self.result.boxes.last_mut().filter(|b|
                b.y == paint.y && b.height == paint.height && b.background == paint.background &&
                b.border == paint.border && b.border_color == paint.border_color &&
                (b.x + b.width - paint.x).abs() < 0.1) {
                last.width += width;
            } else { self.result.boxes.push(paint); }
        }
        self.x += width;
        self.line = self.line.max(height);
    }

    fn text(&mut self, text: &str, s: Style, href: Option<&str>, decoration: Option<Style>) {
        if text.starts_with(char::is_whitespace) { self.space = true; }
        let mut words = text.split_whitespace().peekable();
        while let Some(word) = words.next() {
            if self.result.runs.len() >= 100_000 { break; }
            let width = self.measure(word, s);
            let space = if self.space && self.x > self.left { self.measure(" ", s) } else { 0.0 };
            if self.x > self.left && self.x + space + width > self.right { self.newline(); }
            else {
                if space > 0.0 && decoration.is_some() {
                    self.fragment(" ", s, href, decoration, space);
                } else { self.x += space; }
            }
            if width > self.right - self.left {
                for c in word.chars() {
                    let ch = c.to_string();
                    let w = self.measure(&ch, s);
                    if self.x + w > self.right && self.x > self.left { self.newline(); }
                    self.fragment(&ch, s, href, decoration, w);
                    if self.result.runs.len() >= 100_000 { break; }
                }
            } else { self.fragment(word, s, href, decoration, width); }
            self.space = words.peek().is_some();
        }
        if text.ends_with(char::is_whitespace) { self.space = true; }
    }

    fn image(&mut self, image: Option<&ImageInfo>, s: Style, href: Option<&str>) {
        let Some(info) = image else { return; };
        let Some(&(iw, ih)) = self.images.get(&info.src).filter(|(w,h)| *w > 0 && *h > 0) else {
            if !info.alt.is_empty() { self.text(&format!("[{}]", info.alt), s, href, None); }
            return;
        };
        let mut w = info.width.unwrap_or(iw) as f32;
        let mut h = info.height.unwrap_or(ih) as f32;
        if info.width.is_some() && info.height.is_none() { h = w * ih as f32 / iw as f32; }
        if info.height.is_some() && info.width.is_none() { w = h * iw as f32 / ih as f32; }
        let scale = (self.right - self.left).max(1.0) / w;
        let scale = scale.min(1000.0 / h).min(1.0);
        w *= scale; h *= scale;
        let gap = if self.space && self.x > self.left { self.measure(" ", s) } else { 0.0 };
        if self.x > self.left && self.x + gap + w > self.right { self.newline(); }
        else { self.x += gap; }
        self.result.images.push(ImageRun { src: info.src.clone(), x: self.x, y: self.y,
            width: w, height: h, href: href.map(str::to_owned) });
        self.x += w;
        self.line = self.line.max(h);
        self.space = false;
    }

    fn visit<'a>(&mut self, node: &'a Node, ancestors: &mut Vec<Element<'a>>, parent: Style,
        href: Option<&'a str>, decoration: Option<Style>) {
        match node {
            Node::Text(text) => self.text(text, parent, href, decoration),
            Node::Element { tag, id, class, style, href: link, image, children } => {
                let element = Element { tag, id: id.as_deref(), class: class.as_deref() };
                let s = self.sheet.compute(&element, ancestors, style.as_deref(), parent);
                if s.display == Display::None { return; }
                if tag == "br" { self.newline(); return; }
                if tag == "img" { self.image(image.as_ref(), s, href); return; }
                let href = if tag == "a" { link.as_deref() } else { href };
                ancestors.push(element);
                if s.display == Display::Block {
                    self.newline();
                    let (left, right) = (self.left, self.right);
                    self.y += s.margin.top;
                    let bx = left + s.margin.left;
                    let by = self.y;
                    let bw = (right - s.margin.right - bx).max(0.0);
                    let box_index = self.result.boxes.len();
                    self.result.boxes.push(BoxPaint { x: bx, y: by, width: bw, height: 0.0,
                        background: s.background, border: s.border, border_color: s.border_color });
                    self.left = (bx + s.border + s.padding.left).min(bx + bw);
                    self.right = (bx + bw - s.border - s.padding.right).max(self.left + 1.0);
                    self.x = self.left;
                    self.y += s.border + s.padding.top;
                    if tag == "li" { self.text("• ", s, href, None); }
                    for child in children { self.visit(child, ancestors, s, href, None); }
                    self.newline();
                    self.y += s.padding.bottom + s.border;
                    self.result.boxes[box_index].height = (self.y - by).max(0.0);
                    self.y += s.margin.bottom;
                    self.left = left;
                    self.right = right;
                    self.x = left;
                } else {
                    let decor = if s.background.is_some() || s.border > 0.0 { Some(s) } else { decoration };
                    self.x += s.margin.left;
                    let start = s.border + s.padding.left;
                    if start > 0.0 && decor.is_some() { self.fragment("", s, href, decor, start); }
                    else { self.x += start; }
                    for child in children { self.visit(child, ancestors, s, href, decor); }
                    let end = s.padding.right + s.border;
                    if end > 0.0 && decor.is_some() { self.fragment("", s, href, decor, end); }
                    else { self.x += end; }
                    self.x += s.margin.right;
                }
                ancestors.pop();
            }
        }
    }
}

pub fn layout(doc: &Document, width: f32, font: &Typeface) -> Layout {
    layout_with_images(doc, width, font, &HashMap::new())
}

pub fn layout_with_images(doc: &Document, width: f32, font: &Typeface, images: &HashMap<String, (u32, u32)>) -> Layout {
    let sheets: Vec<String> = doc.styles.iter().filter_map(|s| match s {
        StyleSource::Inline(css) => Some(css.clone()), StyleSource::Link(_) => None,
    }).collect();
    let mut flow = Flow { font, images, sheet: Stylesheet::parse(&sheets), left: 0.0, right: width.max(40.0),
        x: 0.0, y: 0.0, line: 0.0, space: false, result: Layout::default() };
    for node in &doc.children { flow.visit(node, &mut Vec::new(), Style::default(), None, None); }
    flow.result.height = flow.y + flow.line;
    flow.result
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
    #[test] fn css_changes_boxes_text_and_visibility() {
        let doc = marder_html::parse("<style>.card { padding: 10px; border: 2px solid red; background: blue; color: white; font-family: serif } .hide { display:none }</style><div class='card'>Hello <b>world</b></div><p class='hide'>secret</p>").unwrap();
        let l = layout(&doc, 300.0, &Typeface::fallback());
        let card = l.boxes.iter().find(|b| b.background == Some(0x0000ff)).unwrap();
        assert_eq!(card.border, 2.0);
        assert_eq!(card.border_color, 0xff0000);
        let hello = l.runs.iter().find(|r| r.text == "Hello").unwrap();
        assert_eq!(hello.x, 12.0);
        assert_eq!(hello.color, 0xffffff);
        assert_eq!(hello.family, Family::Serif);
        assert!(l.runs.iter().any(|r| r.text == "world" && r.bold));
        assert!(!l.runs.iter().any(|r| r.text == "secret"));
    }
    #[test] fn images_keep_aspect_ratio_and_link_target() {
        let doc = marder_html::parse("<a href='https://example.org/'><img src='logo' width='40'></a>").unwrap();
        let dims = HashMap::from([("logo".to_owned(), (80, 40))]);
        let result = layout_with_images(&doc, 200.0, &Typeface::fallback(), &dims);
        assert_eq!(result.images.len(), 1);
        assert_eq!((result.images[0].width, result.images[0].height), (40.0, 20.0));
        assert_eq!(result.images[0].href.as_deref(), Some("https://example.org/"));
    }
}
