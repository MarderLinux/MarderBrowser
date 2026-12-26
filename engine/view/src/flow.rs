use crate::Typeface;
use marder_css::{Align, Direction, Display, Element, Family, Position, Style, Stylesheet, Track, Width};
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
    containing: (f32, f32, f32),
}

impl Flow<'_> {
    fn table<'a>(&mut self, children: &'a [Node], ancestors: &mut Vec<Element<'a>>, s: Style,
        href: Option<&'a str>) {
        fn rows<'a>(nodes: &'a [Node], out: &mut Vec<&'a Node>) {
            for node in nodes {
                if out.len() >= 512 { break; }
                if let Node::Element { tag, children, .. } = node {
                    if tag == "tr" { out.push(node); }
                    else if matches!(tag.as_str(), "thead" | "tbody" | "tfoot") { rows(children, out); }
                }
            }
        }
        let mut row_nodes = Vec::new();
        rows(children, &mut row_nodes);
        let cells = |row: &'a Node| -> Vec<&'a Node> {
            match row {
                Node::Element { children, .. } => children.iter().filter(|n|
                    matches!(n, Node::Element { tag, .. } if tag == "td" || tag == "th")
                ).take(12).collect(),
                _ => Vec::new(),
            }
        };
        let count = row_nodes.iter().map(|r| cells(r).len()).max().unwrap_or(0);
        if count == 0 { return; }
        let (left, right) = (self.left, self.right);
        let width = ((right - left) / count as f32).max(1.0);
        for row in row_nodes {
            let Node::Element { tag, id, class, style, .. } = row else { continue; };
            let element = Element { tag, id: id.as_deref(), class: class.as_deref() };
            let rs = self.sheet.compute(&element, ancestors, style.as_deref(), s);
            if rs.display == Display::None { continue; }
            ancestors.push(element);
            let top = self.y;
            let mut bottom = top;
            let mut boxes = Vec::new();
            for (i, cell) in cells(row).iter().enumerate() {
                let x = left + i as f32 * width;
                self.left = x; self.right = x + width; self.x = x; self.y = top;
                self.line = 0.0; self.space = false;
                let start = self.result.boxes.len();
                self.visit_as(cell, ancestors, rs, href, None, true);
                self.newline();
                bottom = bottom.max(self.y);
                if self.result.boxes.len() > start { boxes.push(start); }
            }
            for index in boxes {
                let bx = &mut self.result.boxes[index];
                bx.height = bx.height.max(bottom - bx.y);
            }
            ancestors.pop();
            self.left = left; self.right = right; self.x = left; self.y = bottom;
            self.line = 0.0; self.space = false;
        }
    }

    fn mark(&self) -> (usize, usize, usize) {
        (self.result.runs.len(), self.result.boxes.len(), self.result.images.len())
    }

    fn shift(&mut self, start: (usize, usize, usize), dx: f32, dy: f32) {
        for r in &mut self.result.runs[start.0..] { r.x += dx; r.y += dy; }
        for b in &mut self.result.boxes[start.1..] { b.x += dx; b.y += dy; }
        for i in &mut self.result.images[start.2..] { i.x += dx; i.y += dy; }
    }

    fn absolute<'a>(&mut self, node: &'a Node, ancestors: &mut Vec<Element<'a>>, parent: Style,
        href: Option<&'a str>, s: Style) {
        let saved = (self.left, self.right, self.x, self.y, self.line, self.space, self.containing);
        let (cx, cy, cw) = self.containing;
        let [top, right, _, left] = s.offsets;
        let width = match s.width {
            Some(Width::Pixels(n)) => n,
            Some(Width::Percent(n)) => cw * n / 100.0,
            None => (cw - left.unwrap_or(0.0) - right.unwrap_or(0.0)).max(1.0),
        };
        let x = cx + left.unwrap_or_else(|| right.map_or(0.0, |r| cw - r - width));
        self.left = x; self.right = x + width.max(1.0); self.x = x;
        self.y = cy + top.unwrap_or(0.0); self.line = 0.0; self.space = false;
        self.visit_positioned(node, ancestors, parent, href, None, true, true);
        (self.left, self.right, self.x, self.y, self.line, self.space, self.containing) = saved;
    }

    fn in_flow<'a>(&mut self, children: &'a [Node], ancestors: &mut Vec<Element<'a>>,
        parent: Style, href: Option<&'a str>) -> Vec<&'a Node> {
        let mut items = Vec::new();
        for node in children {
            if items.len() >= 512 { break; }
            match node {
                Node::Text(t) if t.trim().is_empty() => continue,
                Node::Element { tag, id, class, style, .. } => {
                    let element = Element { tag, id: id.as_deref(), class: class.as_deref() };
                    let s = self.sheet.compute(&element, ancestors, style.as_deref(), parent);
                    if s.display == Display::None { continue; }
                    if s.position == Position::Absolute {
                        self.absolute(node, ancestors, parent, href, s);
                        continue;
                    }
                }
                _ => {}
            }
            items.push(node);
        }
        items
    }

    fn grid<'a>(&mut self, children: &'a [Node], ancestors: &mut Vec<Element<'a>>, s: Style,
        href: Option<&'a str>) {
        let items = self.in_flow(children, ancestors, s, href);
        if items.is_empty() { return; }
        let (left, right) = (self.left, self.right);
        let count = s.column_count.max(1);
        let column_gap = s.column_gap.unwrap_or(s.gap);
        let row_gap = s.row_gap.unwrap_or(s.gap);
        let width = right - left;
        let mut widths = [0.0; 12];
        let mut fixed = column_gap * (count - 1) as f32;
        let mut fractions = 0.0;
        for i in 0..count {
            match s.columns[i] {
                Track::Pixels(n) => widths[i] = n,
                Track::Percent(n) => widths[i] = width * n / 100.0,
                Track::Fraction(n) => fractions += n,
            }
            fixed += widths[i];
        }
        let fraction = if fractions > 0.0 { (width - fixed).max(0.0) / fractions } else { 0.0 };
        for i in 0..count {
            if let Track::Fraction(n) = s.columns[i] { widths[i] = fraction * n; }
            widths[i] = widths[i].max(1.0);
        }
        let mut top = self.y;
        for row in items.chunks(count) {
            let mut x = left;
            let mut bottom = top;
            let mut spans = Vec::new();
            for (i, node) in row.iter().enumerate() {
                self.left = x; self.right = x + widths[i]; self.x = x; self.y = top;
                self.line = 0.0; self.space = false;
                let start = (self.result.runs.len(), self.result.boxes.len(), self.result.images.len());
                self.visit_as(node, ancestors, s, href, None, true);
                self.newline();
                bottom = bottom.max(self.y);
                spans.push((start, self.y));
                x += widths[i] + column_gap;
            }
            for i in 0..spans.len() {
                let ((r,b,m), end) = spans[i];
                let delta = match s.align { Align::Center => (bottom - end) / 2.0, Align::End => bottom - end, _ => 0.0 };
                let (re,be,me) = if i + 1 < spans.len() { spans[i+1].0 }
                    else { (self.result.runs.len(), self.result.boxes.len(), self.result.images.len()) };
                for run in &mut self.result.runs[r..re] { run.y += delta; }
                for bx in &mut self.result.boxes[b..be] { bx.y += delta; }
                for image in &mut self.result.images[m..me] { image.y += delta; }
            }
            top = bottom + row_gap;
        }
        self.left = left; self.right = right; self.x = left; self.y = top - row_gap;
        self.line = 0.0; self.space = false;
    }

    fn flex<'a>(&mut self, children: &'a [Node], ancestors: &mut Vec<Element<'a>>, s: Style,
        href: Option<&'a str>) {
        let mut items = self.in_flow(children, ancestors, s, href);
        items.truncate(128);
        if items.is_empty() { return; }
        let (left, right) = (self.left, self.right);
        if s.direction == Direction::Column {
            for (i, node) in items.iter().enumerate() {
                if i > 0 { self.y += s.gap; }
                self.visit_as(node, ancestors, s, href, None, true);
                self.newline();
            }
            return;
        }
        let available = (right - left - s.gap * (items.len() - 1) as f32).max(0.0);
        let widths: Vec<Option<f32>> = items.iter().map(|node| {
            let Node::Element { tag, id, class, style, .. } = node else { return None; };
            let element = Element { tag, id: id.as_deref(), class: class.as_deref() };
            let item = self.sheet.compute(&element, ancestors, style.as_deref(), s);
            item.width.map(|w| match w {
                Width::Pixels(n) => n, Width::Percent(n) => (right - left) * n / 100.0,
            }.max(1.0))
        }).collect();
        let fixed: f32 = widths.iter().flatten().sum();
        let auto = widths.iter().filter(|w| w.is_none()).count();
        let share = if auto > 0 { ((available - fixed) / auto as f32).max(1.0) } else { 0.0 };
        let total = fixed + share * auto as f32 + s.gap * (items.len() - 1) as f32;
        let free = (right - left - total).max(0.0);
        let mut x = left + match s.justify { Align::Center => free / 2.0, Align::End => free, _ => 0.0 };
        let gap = s.gap + if s.justify == Align::SpaceBetween && items.len() > 1 {
            free / (items.len() - 1) as f32
        } else { 0.0 };
        let top = self.y;
        let mut bottom = top;
        let mut spans = Vec::new();
        for (node, width) in items.iter().zip(widths) {
            let width = width.unwrap_or(share).max(1.0);
            self.left = x; self.right = x + width; self.x = x; self.y = top;
            self.line = 0.0; self.space = false;
            let start = (self.result.runs.len(), self.result.boxes.len(), self.result.images.len());
            self.visit_as(node, ancestors, s, href, None, true);
            self.newline();
            bottom = bottom.max(self.y);
            spans.push((start, self.y));
            x += width + gap;
        }
        for i in 0..spans.len() {
            let ((r,b,m), end) = spans[i];
            let delta = match s.align { Align::Center => (bottom - end) / 2.0, Align::End => bottom - end, _ => 0.0 };
            let (re,be,me) = if i + 1 < spans.len() { spans[i+1].0 }
                else { (self.result.runs.len(), self.result.boxes.len(), self.result.images.len()) };
            for run in &mut self.result.runs[r..re] { run.y += delta; }
            for bx in &mut self.result.boxes[b..be] { bx.y += delta; }
            for image in &mut self.result.images[m..me] { image.y += delta; }
        }
        self.left = left; self.right = right; self.x = left; self.y = bottom;
        self.line = 0.0; self.space = false;
    }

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
        self.visit_as(node, ancestors, parent, href, decoration, false);
    }

    fn visit_as<'a>(&mut self, node: &'a Node, ancestors: &mut Vec<Element<'a>>, parent: Style,
        href: Option<&'a str>, decoration: Option<Style>, flex_item: bool) {
        self.visit_positioned(node, ancestors, parent, href, decoration, flex_item, false);
    }

    fn visit_positioned<'a>(&mut self, node: &'a Node, ancestors: &mut Vec<Element<'a>>, parent: Style,
        href: Option<&'a str>, decoration: Option<Style>, flex_item: bool, placed: bool) {
        match node {
            Node::Text(text) => self.text(text, parent, href, decoration),
            Node::Element { tag, id, class, style, href: link, image, control, children } => {
                let element = Element { tag, id: id.as_deref(), class: class.as_deref() };
                let mut s = self.sheet.compute(&element, ancestors, style.as_deref(), parent);
                if s.display == Display::None { return; }
                if matches!(tag.as_str(), "input" | "button") {
                    if let Some(c) = control {
                        if matches!(c.kind.as_str(), "text" | "search" | "submit") {
                            let label = if tag == "button" {
                                children.iter().filter_map(|n| if let Node::Text(t) = n { Some(t.as_str()) } else { None }).collect::<String>()
                            } else if c.kind == "submit" { if c.value.is_empty() { "Submit".into() } else { c.value.clone() } }
                            else if c.value.is_empty() { "Edit field".into() } else { c.value.clone() };
                            let target = format!("marder:field/{}", c.id);
                            s.background = Some(0x59405a); s.border = 1.0; s.border_color = 0xb77c48;
                            s.padding = marder_css::Edges { left: 6.0, right: 6.0, top: 3.0, bottom: 3.0 };
                            self.text(&format!(" {label} "), s, Some(&target), Some(s));
                        }
                    }
                    return;
                }
                if s.position == Position::Absolute && !placed {
                    self.absolute(node, ancestors, parent, href, s);
                    return;
                }
                if tag == "br" { self.newline(); return; }
                if tag == "img" {
                    let start = self.mark();
                    self.image(image.as_ref(), s, href);
                    if s.position == Position::Relative {
                        let [top, right, bottom, left] = s.offsets;
                        self.shift(start, left.unwrap_or_else(|| -right.unwrap_or(0.0)),
                            top.unwrap_or_else(|| -bottom.unwrap_or(0.0)));
                    }
                    return;
                }
                let start = self.mark();
                let containing = self.containing;
                if s.position == Position::Relative || s.position == Position::Absolute {
                    self.containing = (self.x, self.y, (self.right - self.x).max(1.0));
                }
                if flex_item && s.display == Display::Inline { s.display = Display::Block; }
                let href = if tag == "a" {
                    link.as_deref().filter(|v| !v.starts_with("marder:field/"))
                } else { href };
                ancestors.push(element);
                if matches!(s.display, Display::Block | Display::Flex | Display::Grid | Display::Table) {
                    self.newline();
                    let (left, right) = (self.left, self.right);
                    self.y += s.margin.top;
                    let bx = left + s.margin.left;
                    let by = self.y;
                    let available = (right - s.margin.right - bx).max(0.0);
                    let bw = if flex_item { available } else {
                        match s.width {
                            Some(Width::Pixels(n)) => n.min(available),
                            Some(Width::Percent(n)) => available * n / 100.0,
                            None => available,
                        }
                    };
                    if s.position == Position::Relative || s.position == Position::Absolute {
                        self.containing = (bx, by, bw);
                    }
                    let box_index = self.result.boxes.len();
                    self.result.boxes.push(BoxPaint { x: bx, y: by, width: bw, height: 0.0,
                        background: s.background, border: s.border, border_color: s.border_color });
                    self.left = (bx + s.border + s.padding.left).min(bx + bw);
                    self.right = (bx + bw - s.border - s.padding.right).max(self.left + 1.0);
                    self.x = self.left;
                    self.y += s.border + s.padding.top;
                    if tag == "li" { self.text("• ", s, href, None); }
                    if s.display == Display::Flex { self.flex(children, ancestors, s, href); }
                    else if s.display == Display::Grid { self.grid(children, ancestors, s, href); }
                    else if s.display == Display::Table { self.table(children, ancestors, s, href); }
                    else { for child in children { self.visit(child, ancestors, s, href, None); } }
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
                self.containing = containing;
                if s.position == Position::Relative {
                    let [top, right, bottom, left] = s.offsets;
                    let dx = left.unwrap_or_else(|| -right.unwrap_or(0.0));
                    let dy = top.unwrap_or_else(|| -bottom.unwrap_or(0.0));
                    self.shift(start, dx, dy);
                }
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
        x: 0.0, y: 0.0, line: 0.0, space: false, result: Layout::default(),
        containing: (0.0, 0.0, width.max(40.0)) };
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
    #[test] fn flex_rows_distribute_space_and_align_items() {
        let doc = marder_html::parse("<style>.row {display:flex; gap:10px; align-items:center} .item {width:80px} .hidden {display:none}</style><div class='row'><div class='item'>One</div><div class='hidden'>Hidden</div><div class='item'><p>Two</p><p>More</p></div></div><p>After</p>").unwrap();
        let l = layout(&doc, 300.0, &Typeface::fallback());
        let run = |t| l.runs.iter().find(|r| r.text == t).unwrap();
        assert_eq!(run("Two").x - run("One").x, 90.0);
        assert!(run("One").y > run("Two").y);
        assert!(run("After").y > run("More").y);
        assert!(!l.runs.iter().any(|r| r.text == "Hidden"));
    }
    #[test] fn flex_column_and_justification() {
        let doc = marder_html::parse("<style>.row {display:flex; justify-content:space-between} .col {display:flex; flex-direction:column;gap:12px} .w {width:40px}</style><div class='row'><span class='w'>A</span><span class='w'>B</span></div><div class='col'><div>C</div><div>D</div></div>").unwrap();
        let l = layout(&doc, 200.0, &Typeface::fallback());
        let run = |t| l.runs.iter().find(|r| r.text == t).unwrap();
        assert_eq!(run("B").x - run("A").x, 160.0);
        assert!(run("D").y - run("C").y >= 30.0);
    }
    #[test] fn grid_resolves_tracks_gaps_and_rows() {
        let doc = marder_html::parse("<style>.grid {display:grid;grid-template-columns:repeat(2, 1fr) 40px;column-gap:10px;row-gap:12px}.hide {display:none}</style><div class='grid'><div>A</div><div class='hide'>Hidden</div><div>B</div><div>C</div><div>D</div></div><p>E</p>").unwrap();
        let l = layout(&doc, 200.0, &Typeface::fallback());
        let run = |t| l.runs.iter().find(|r| r.text == t).unwrap();
        assert_eq!(run("B").x - run("A").x, 80.0);
        assert_eq!(run("C").x - run("A").x, 160.0);
        assert_eq!(run("D").x, run("A").x);
        assert!(run("D").y - run("A").y >= 39.0);
        assert!(run("E").y > run("D").y);
        assert!(!l.runs.iter().any(|r| r.text == "Hidden"));
    }
    #[test] fn positioned_elements_use_the_nearest_container() {
        let doc = marder_html::parse("<style>.outer {position:relative; margin:20px; padding:10px} .abs {position:absolute; left:15px; top:12px; width:120px} .shift {position:relative; left:7px; top:-5px}</style><div class='outer'><div class='abs'>Overlay</div><p>Normal</p><p class='shift'>Shift</p><p>After</p></div>").unwrap();
        let l = layout(&doc, 300.0, &Typeface::fallback());
        let run = |t| l.runs.iter().find(|r| r.text == t).unwrap();
        assert_eq!((run("Overlay").x, run("Overlay").y), (35.0, 32.0));
        assert_eq!(run("Normal").x, 30.0);
        assert_eq!(run("Shift").x, 37.0);
        assert!(run("After").y > run("Shift").y + 5.0);
    }
    #[test] fn absolute_items_do_not_take_grid_cells() {
        let doc = marder_html::parse("<style>.grid {position:relative; display:grid;grid-template-columns:repeat(2,1fr)} .abs {position:absolute;right:0;top:0;width:100px}</style><div class='grid'><div>A</div><div class='abs'>Overlay</div><div>B</div></div>").unwrap();
        let l = layout(&doc, 200.0, &Typeface::fallback());
        let run = |t| l.runs.iter().find(|r| r.text == t).unwrap();
        assert_eq!(run("Overlay").x, 100.0);
        assert_eq!(run("B").x, 100.0);
        assert_eq!(run("A").y, run("B").y);
    }
    #[test] fn tables_align_columns_and_advance_rows() {
        let doc = marder_html::parse("<table><thead><tr><th>A<th>B</tr></thead><tbody><tr><td>C<td>D</tr><tr><td>E<td>F</tr></tbody></table><p>After</p>").unwrap();
        let l = layout(&doc, 300.0, &Typeface::fallback());
        let run = |t| l.runs.iter().find(|r| r.text == t).unwrap();
        assert_eq!(run("A").x, run("C").x);
        assert_eq!(run("B").x, run("D").x);
        assert_eq!(run("A").y, run("B").y);
        assert!(run("C").y > run("A").y);
        assert!(run("After").y > run("E").y);
        assert!(run("A").bold);
    }
}
