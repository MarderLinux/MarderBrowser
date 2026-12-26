//! From the document to boxes, lines and columns. First every element gets its
//! style, then its content is measured, then it gets its place.
use crate::Typeface;
use marder_css::{Align, Areas, Direction, Display, Element, Family, Fit, Float, Media, Place, Position, Shade, Style, Stylesheet, TextAlign, Track, Width};
use marder_html::{Document, FormData, ImageInfo, Node, StyleSource};
use std::{borrow::Cow, cell::Cell, collections::HashMap};

const MAX_RUNS: usize = 200_000;

#[derive(Clone, Debug)]
pub struct Run {
    pub x: f32, pub y: f32, pub size: usize, pub text: String, pub color: u32,
    pub family: Family, pub bold: bool, pub href: Option<String>,
    pub width: f32, pub italic: bool, pub underline: bool,
    /// Higher layers cover lower ones
    pub layer: i64,
    /// The number of the clip in the layout, counted from 1
    pub clip: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BoxPaint {
    pub x: f32, pub y: f32, pub width: f32, pub height: f32,
    pub background: Option<u32>, pub border: f32, pub border_color: u32,
    /// Widths of the borders when they differ: top, right, bottom, left
    pub borders: [f32; 4], pub radius: f32,
    pub layer: i64, pub clip: u32,
    /// The number of the picture in `Layout::backdrops`, counted from 1
    pub picture: u32,
    /// The number of the gradient in `Layout::shades`, counted from 1
    pub shade: u32,
}

/// A picture behind the content of a box.
#[derive(Clone, Debug)]
pub struct Backdrop {
    pub src: String, pub size: (u32, u32), pub fit: Fit, pub tile: [bool; 2], pub spot: [Width; 2],
    /// The picture is only a shape for this color
    pub veil: u8, pub tint: Option<u32>,
}
impl Backdrop {
    /// Calls `draw` for every repetition that is to be seen in a box of this size.
    pub fn tiles(&self, width: f32, height: f32, seen: [i32; 4], mut draw: impl FnMut(&ImageRun)) {
        let (iw, ih) = (self.size.0.max(1) as f32, self.size.1.max(1) as f32);
        let of = |w: Width, all: f32| match w { Width::Pixels(n) => n, Width::Percent(n) => all * n / 100.0 };
        let (w, h) = match self.fit {
            Fit::Natural => (iw, ih),
            Fit::Cover => { let k = (width / iw).max(height / ih); (iw * k, ih * k) }
            Fit::Contain => { let k = (width / iw).min(height / ih); (iw * k, ih * k) }
            Fit::Size(Some(w), Some(h)) => (of(w, width), of(h, height)),
            Fit::Size(Some(w), None) => { let w = of(w, width); (w, w * ih / iw) }
            Fit::Size(None, Some(h)) => { let h = of(h, height); (h * iw / ih, h) }
            Fit::Size(None, None) => (iw, ih),
        };
        if !(w >= 1.0 && h >= 1.0 && w < 20_000.0 && h < 20_000.0) || seen[0] >= seen[2] || seen[1] >= seen[3] { return; }
        let place = |spot: Width, all: f32, own: f32| match spot { Width::Pixels(n) => n, Width::Percent(n) => (all - own) * n / 100.0 };
        let (x, y) = (place(self.spot[0], width, w), place(self.spot[1], height, h));
        let steps = |tile: bool, at: f32, own: f32, from: i32, to: i32| if tile { (((from as f32 - at) / own).floor() as i32, ((to as f32 - at) / own).ceil() as i32) } else { (0, 1) };
        let (columns, rows) = (steps(self.tile[0], x, w, seen[0], seen[2]), steps(self.tile[1], y, h, seen[1], seen[3]));
        // Thousands of tiny pictures would only be slow
        if (columns.1 - columns.0) as i64 * (rows.1 - rows.0) as i64 > 4000 { return; }
        let mut run = ImageRun { src: self.src.clone(), x, y, width: w, height: h, href: None, layer: 0, clip: 0, tint: self.tint, veil: self.veil };
        for row in rows.0..rows.1 { for column in columns.0..columns.1 {
            (run.x, run.y) = (x + column as f32 * w, y + row as f32 * h);
            draw(&run);
        }}
    }
}

/// A box that hides what does not fit into it.
#[derive(Clone, Copy, Debug)]
pub struct Clip {
    pub x: f32, pub y: f32, pub width: f32, pub height: f32,
    /// The number of the clip around this one, 0 for none
    pub around: u32, pub radius: f32 }

#[derive(Default)]
pub struct Layout {
    pub runs: Vec<Run>, pub boxes: Vec<BoxPaint>, pub images: Vec<ImageRun>, pub height: f32,
    /// Where the elements with an id are, for links inside of the page
    pub anchors: Vec<(String, f32)>,
    /// The background of the page itself
    pub background: Option<u32>,
    pub clips: Vec<Clip>,
    pub backdrops: Vec<Backdrop>,
    /// Gradients and the veil in front of them
    pub shades: Vec<(Shade, u8)>,
    /// Background pictures that were not among the images
    pub wanted: Vec<String>,
    /// All layers from the lowest to the highest
    pub layers: Vec<i64>,
}

#[derive(Clone, Debug)]
pub struct ImageRun {
    pub src: String, pub x: f32, pub y: f32, pub width: f32, pub height: f32, pub href: Option<String>,
    pub layer: i64, pub clip: u32,
    /// The image is only a shape for this color
    pub veil: u8, pub tint: Option<u32>,
}

type Mark = (usize, usize, usize, usize, usize);

enum Kind<'a> { Element, Text(Cow<'a, str>), Break, Image(&'a ImageInfo), Field(String, Option<String>) }

struct Item<'a> {
    kind: Kind<'a>, style: Style, tag: &'a str, id: Option<&'a str>, href: Option<&'a str>,
    span: usize, rows: usize, marker: Option<String>, areas: Option<Areas>, children: Vec<Item<'a>>,
    /// The place in the document
    order: u32,
    sizes: Cell<Option<(f32, f32)>>,
}

impl Item<'_> {
    fn is_inline(&self) -> bool {
        !matches!(self.kind, Kind::Element) || ((self.style.inline || matches!(self.style.display, Display::Inline | Display::InlineBlock)) && self.style.float == Float::None)
    }
    fn is_loose(&self) -> bool { self.style.position == Position::Absolute }
    fn is_blank(&self) -> bool { matches!(&self.kind, Kind::Text(t) if t.chars().all(is_space)) && !self.style.preformatted }
    /// The margins of a box and of its first and last part are one when nothing is between them.
    fn join_margins(&mut self) {
        let s = &self.style;
        if s.display != Display::Block || s.float != Float::None || self.is_loose() || s.cut || matches!(self.tag, "html" | "td" | "th" | "caption" | "button" | "fieldset") { return; }
        let frame = self.frame();
        let fits = |c: &Item<'_>| matches!(c.kind, Kind::Element) && !c.style.inline && matches!(c.style.display, Display::Block | Display::Table | Display::Flex | Display::Grid) && c.style.float == Float::None;
        let first = self.children.iter().position(|c| !c.is_blank() && !c.is_loose());
        if let Some(c) = first.map(|i| &mut self.children[i]).filter(|c| fits(c) && frame[0] == 0.0 && c.style.margin.top > 0.0 && s.margin.top >= 0.0) {
            self.style.margin.top = self.style.margin.top.max(std::mem::take(&mut c.style.margin.top));
        }
        let s = &self.style;
        let last = self.children.iter().rposition(|c| !c.is_blank() && !c.is_loose());
        if let Some(c) = last.map(|i| &mut self.children[i]).filter(|c| fits(c) && frame[2] == 0.0 && s.height.is_none() && s.min_height.is_none() && c.style.margin.bottom > 0.0 && s.margin.bottom >= 0.0) {
            self.style.margin.bottom = self.style.margin.bottom.max(std::mem::take(&mut c.style.margin.bottom));
        }
    }
    /// Padding and border: top, right, bottom, left.
    fn frame(&self) -> [f32; 4] {
        let (s, p) = (&self.style, &self.style.padding);
        let b = if s.border > 0.0 { [s.border; 4] } else { s.borders };
        [p.top + b[0], p.right + b[1], p.bottom + b[2], p.left + b[3]]
    }
}

/// How far the line of the letters is below the top of its line. The room of the line is the same above and below.
fn rise(s: &Style) -> f32 { s.size * (s.line_height / 2.0 + 0.36) }

fn is_space(c: char) -> bool { matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}') }

/// Letters of these scripts can be at the beginning of every line.
fn breaks_anywhere(c: char) -> bool { matches!(c as u32, 0x2e80..=0x9fff | 0xac00..=0xd7af | 0xf900..=0xfaff | 0xff00..=0xff60) }

fn has_blocks(item: &Item<'_>) -> bool {
    item.children.iter().any(|c| matches!(c.kind, Kind::Element) && !c.is_loose() && match c.style.display {
        Display::Inline => c.style.float == Float::None && has_blocks(c), Display::InlineBlock => false, _ => !c.style.inline && c.style.float == Float::None,
    })
}

struct Builder<'s, 'a> {
    sheet: &'s Stylesheet, budget: usize,
    /// The addresses that open and close parts of the page, by the place of their elements in memory
    addresses: HashMap<usize, &'a str>,
}

impl<'a> Builder<'_, 'a> {
    fn nodes(&mut self, nodes: &'a [Node], path: &[Place<'_>], parent: Style, href: Option<&'a str>) -> Vec<Item<'a>> {
        let elements: Vec<Element<'_>> = nodes.iter().filter_map(|n| match n {
            Node::Element { tag, id, class, attrs, .. } => Some(Element { tag, id: id.as_deref(), class: class.as_deref(), attrs }), Node::Text(_) => None,
        }).collect();
        let mut path = path.to_vec();
        let (mut out, mut index, mut number) = (Vec::new(), 0, 1i32);
        for node in nodes {
            if self.budget == 0 { break; }
            self.budget -= 1;
            let order = u32::MAX - self.budget as u32;
            let new = |kind, style, tag, id, href| Item { order, kind, style, tag, id, href, span: 1, rows: 1, marker: None, areas: None, children: Vec::new(), sizes: Cell::new(None) };
            match node {
                Node::Text(text) => out.push(new(Kind::Text(Cow::Borrowed(text)), parent.inherited(), "", None, href)),
                Node::Element { tag, id, style, href: link, image, control, attrs, children, .. } => {
                    path.push(Place { siblings: &elements, index });
                    index += 1;
                    let mut s = self.sheet.compute_at(&path, style.as_deref(), parent);
                    if s.display == Display::Contents {
                        out.extend(self.nodes(children, &path, Style { display: parent.display, ..s }, href));
                    } else if s.display != Display::None {
                        let href = if tag == "a" { link.as_deref().filter(|v| !["marder:field/", "marder:details/", "marder:click/"].iter().any(|own| v.starts_with(own))) } else { href };
                        let get = |name: &str| attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str());
                        // The title of a part that can be folded opens and closes it
                        let folded = path.len().checked_sub(2).map(|i| path[i].element()).filter(|e| tag == "summary" && e.tag == "details");
                        let href = folded.and_then(|e| self.addresses.get(&(e as *const Element<'_> as usize)).copied()).or(get("marder-click")).or(if tag == "button" { get("marder-field") } else { None }).or(href);
                        let kind = match tag.as_str() {
                            "br" => Some(Kind::Break),
                            "img" | "svg" => image.as_ref().map(Kind::Image),
                            "button" => Some(Kind::Element),
                            "input" | "textarea" | "select" => control_label(tag, control.as_ref(), get("placeholder"), get("checked").is_some(), children).map(|label| {
                                let target = get("marder-click").map(str::to_owned).or_else(|| control.as_ref().filter(|c| matches!(c.kind.as_str(), "text" | "search" | "submit")).map(|c| format!("marder:field/{}", c.id)));
                                Kind::Field(label, target)
                            }),
                            "wbr" => None,
                            _ => Some(Kind::Element),
                        };
                        if let Some(kind) = kind {
                            as_box(&mut s, matches!(parent.display, Display::Flex | Display::Grid) && path.len() > 1);
                            let field = matches!(kind, Kind::Field(..));
                            if field { style_field(&mut s, tag, control.as_ref()); }
                            let mut item = new(kind, s, tag.as_str(), id.as_deref(), href);
                            let count = |name| get(name).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1);
                            if matches!(tag.as_str(), "td" | "th") { item.span = count("colspan").clamp(1, 64); item.rows = count("rowspan").clamp(1, 512); }
                            if tag == "li" && s.list_marker && s.display == Display::Block {
                                let numbered = path.len() > 1 && path[path.len() - 2].element().tag == "ol";
                                if number == 1 && numbered {
                                    let list = path[path.len() - 2].element();
                                    number = list.attrs.iter().find(|(n, _)| n == "start").and_then(|(_, v)| v.parse().ok()).unwrap_or(1);
                                }
                                if let Some(n) = get("value").and_then(|v| v.parse().ok()) { number = n; }
                                item.marker = Some(if numbered { format!("{number}.") } else { "•".into() });
                                number = number.saturating_add(1);
                            }
                            if let Some(e) = folded.filter(|_| s.list_marker && matches!(s.display, Display::Block)) {
                                item.style.padding.left += s.size;
                                s.padding.left += s.size;
                                item.marker = Some(if e.attrs.iter().any(|(n, _)| n == "open") { "-".into() } else { "+".into() });
                            }
                            item.areas = self.sheet.areas(&s);
                            if matches!(item.kind, Kind::Element) {
                                let mut children = &children[..];
                                if tag == "details" {
                                    let own = &elements[index - 1] as *const Element<'_> as usize;
                                    if let Some(address) = get("marder-details") { self.addresses.insert(own, address); }
                                    // Closed parts only show their title
                                    if get("open").is_none() {
                                        let title = children.iter().position(|c| matches!(c, Node::Element { tag, .. } if tag == "summary"));
                                        children = title.map_or(&[], |i| &children[i..=i]);
                                    }
                                }
                                item.children = self.nodes(children, &path, s, href);
                                for (tag, last) in [("::before", false), ("::after", true)] {
                                    let Some((mut own, text)) = self.sheet.own_box(tag, &path, s) else { continue; };
                                    as_box(&mut own, matches!(s.display, Display::Flex | Display::Grid));
                                    let mut part = new(Kind::Element, own, tag, None, href);
                                    if !text.is_empty() { part.children.push(new(Kind::Text(Cow::Owned(text)), own.inherited(), "", None, href)); }
                                    if last { item.children.push(part); } else { item.children.insert(0, part); }
                                }
                                if !matches!(parent.display, Display::Flex | Display::Grid) || path.len() == 1 { item.join_margins(); }
                            }
                            out.push(item);
                        }
                    }
                    path.pop();
                }
            }
        }
        out
    }
}

/// Elements out of the flow, in the air or in rows and grids are always boxes.
fn as_box(s: &mut Style, in_row: bool) {
    let free = s.position == Position::Absolute || s.float != Float::None;
    if s.position == Position::Absolute { s.float = Float::None; }
    if !free && !in_row { return; }
    s.inline = false;
    if matches!(s.display, Display::Inline | Display::InlineBlock) { s.display = Display::Block; }
}

/// The text on a control. None is for the ones that are not to be seen.
fn control_label(tag: &str, control: Option<&FormData>, placeholder: Option<&str>, checked: bool, children: &[Node]) -> Option<String> {
    fn text(nodes: &[Node], out: &mut String) {
        for node in nodes { match node { Node::Text(t) => out.push_str(t), Node::Element { children, .. } => text(children, out) } }
    }
    let mut inside = String::new();
    text(children, &mut inside);
    let inside = inside.split_whitespace().collect::<Vec<_>>().join(" ");
    let kind = control.map_or("", |c| c.kind.as_str());
    let value = control.map_or("", |c| c.value.as_str());
    match (tag, kind) {
        ("select", _) => (!inside.is_empty()).then_some(inside),
        ("textarea", _) => Some(if inside.is_empty() { placeholder.unwrap_or("").to_owned() } else { inside }),
        (_, "submit" | "button" | "reset") => Some(if value.is_empty() { "OK".into() } else { value.to_owned() }),
        (_, "checkbox") => Some(if checked { "☑" } else { "☐" }.into()),
        (_, "radio") => Some(if checked { "●" } else { "○" }.into()),
        (_, "hidden" | "image" | "file" | "range" | "color") => None,
        (_, "password") => Some(placeholder.unwrap_or("").to_owned()),
        _ => Some(if value.is_empty() { placeholder.unwrap_or("") } else { value }.to_owned()),
    }
}

fn style_field(s: &mut Style, tag: &str, control: Option<&FormData>) {
    let kind = control.map_or("", |c| c.kind.as_str());
    let button = matches!(kind, "submit" | "button" | "reset");
    s.underline = false;
    if matches!(kind, "checkbox" | "radio") { (s.background, s.border, s.borders, s.padding) = (None, 0.0, [0.0; 4], Default::default()); s.size = s.size.max(16.0); return; }
    if button && s.background == Some(0xffffff) && s.border == 1.0 { s.background = Some(0xeceaf0); }
    if button || tag == "select" { s.text_align = TextAlign::Center; s.width = None; }
    else if s.width.is_none() { s.width = Some(Width::Pixels(if tag == "textarea" { 320.0 } else { 200.0 })); }
}

/// Part of a line.
enum Bit<'i, 'a> {
    /// `glued` belongs to the word before, `space` can disappear at the end of a line
    Word { text: String, item: &'i Item<'a>, width: f32, glued: bool, space: bool },
    Box { item: &'i Item<'a>, width: f32, margin: f32 },
    /// Empty room at the beginning or the end of an inline element
    Room(f32),
    Break(f32),
    Loose(&'i Item<'a>), Air(&'i Item<'a>), Anchor(&'a str),
}
struct Piece<'i, 'a> { bit: Bit<'i, 'a>, decoration: usize }

#[derive(Default)]
struct Floats { left: Vec<(f32, f32, f32)>, right: Vec<(f32, f32, f32)> }
impl Floats {
    /// The room between the floating boxes at this height.
    fn room(&self, y: f32, height: f32, left: f32, right: f32) -> (f32, f32) {
        let at = |f: &&(f32, f32, f32)| f.0 < y + height.max(1.0) && f.1 > y;
        (self.left.iter().filter(at).map(|f| f.2).fold(left, f32::max), self.right.iter().filter(at).map(|f| f.2).fold(right, f32::min))
    }
    fn next(&self, y: f32) -> Option<f32> { self.left.iter().chain(&self.right).map(|f| f.1).filter(|b| *b > y).reduce(f32::min) }
    fn bottom(&self) -> f32 { self.left.iter().chain(&self.right).map(|f| f.1).fold(0.0, f32::max) }
}

/// The color for a drawing that is made for the color of the letters around it.
fn tint(src: &str, s: &Style) -> Option<u32> {
    let inside = src.strip_prefix("data:image/svg+xml,").filter(|d| d.starts_with("<svg") && !d.contains('#') && !d.contains("rgb"))?;
    s.fill.or_else(|| (inside.contains("currentColor") || inside.contains("currentcolor")).then_some(s.color)).map(|c| c & 0xffffff)
}

#[derive(Clone, Copy)]
struct Holder { x: f32, y: f32, width: f32 }
/// The offsets of an element in points: top, right, bottom, left.
fn offsets(s: &Style, width: f32, height: f32) -> [Option<f32>; 4] {
    std::array::from_fn(|i| s.offsets[i].map(|n| if s.offset_parts[i] { n * if i % 2 == 0 { height } else { width } / 100.0 } else { n }))
}

/// `tall` is the height of the box around when it is known, `forced` the height of the next box.
struct Flow<'f> { tall: Option<f32>, forced: Option<f32>, font: &'f Typeface, images: &'f HashMap<String, (u32, u32)>, result: Layout, layer: i64, clip: u32, sheet: &'f Stylesheet }

type Waiting<'i, 'a> = Vec<(&'i Item<'a>, f32, f32)>;

impl Flow<'_> {
    fn measure(&self, text: &str, s: &Style) -> f32 { self.font.measure_with(text, s.size.round() as usize, s.family, s.bold) }

    fn mark(&self) -> Mark { (self.result.runs.len(), self.result.boxes.len(), self.result.images.len(), self.result.anchors.len(), self.result.clips.len()) }

    fn shift(&mut self, start: Mark, dx: f32, dy: f32) {
        self.shift_part(start, self.mark(), dx, dy);
    }

    fn shift_part(&mut self, start: Mark, end: Mark, dx: f32, dy: f32) {
        if dx == 0.0 && dy == 0.0 { return; }
        for r in &mut self.result.runs[start.0..end.0] { r.x += dx; r.y += dy; }
        for b in &mut self.result.boxes[start.1..end.1] { b.x += dx; b.y += dy; }
        for i in &mut self.result.images[start.2..end.2] { i.x += dx; i.y += dy; }
        for a in &mut self.result.anchors[start.3..end.3] { a.1 += dy; }
        for c in &mut self.result.clips[start.4..end.4] { c.x += dx; c.y += dy; }
    }

    /// The number of the gradient behind this element.
    fn shade(&mut self, s: &Style) -> u32 {
        let Some(shade) = self.sheet.shade(s.shade).filter(|_| s.shape == 0) else { return 0; };
        self.result.shades.push((shade.as_ref().clone(), s.veil));
        self.result.shades.len() as u32
    }

    /// The number of the picture behind this element.
    fn backdrop(&mut self, s: &Style) -> u32 {
        let shape = s.shape > 0;
        let Some(src) = self.sheet.picture(if shape { s.shape } else { s.picture }) else { return 0; };
        let Some(&size) = self.images.get(&*src) else {
            if self.result.wanted.len() < 64 && !self.result.wanted.iter().any(|w| **w == *src) { self.result.wanted.push(src.to_string()); }
            return 0;
        };
        if shape && s.background.is_none() { return 0; }
        self.result.backdrops.push(Backdrop { src: src.to_string(), size, fit: s.fit, tile: s.tile, spot: s.spot, tint: s.background.filter(|_| shape).map(|c| c & 0xffffff), veil: s.veil });
        self.result.backdrops.len() as u32
    }

    /// Everything that is added by `work` belongs to this layer and is cut by this clip.
    fn inside<T>(&mut self, layer: i64, clip: u32, work: impl FnOnce(&mut Self) -> T) -> T {
        let before = (self.layer, self.clip);
        (self.layer, self.clip) = (layer, clip);
        let result = work(self);
        (self.layer, self.clip) = before;
        result
    }

    /// The layer of an element with a position. It is above the page or, with a negative level, below it.
    fn layer_of(&self, item: &Item<'_>) -> i64 {
        let level = if self.layer >> 32 != 0 { self.layer >> 32 } else { item.style.level as i64 };
        (level << 32) + item.order as i64 + 1
    }

    /// The height that the style gives, in points.
    fn height(&self, s: &Style) -> Option<f32> { s.height.or_else(|| Some(self.tall? * s.height_part? / 100.0)).filter(|h| *h > 0.0) }

    fn image_size(&self, info: &ImageInfo, s: &Style, room: f32) -> Option<(f32, f32)> {
        let &(iw, ih) = self.images.get(&info.src).filter(|(w, h)| *w > 0 && *h > 0)?;
        let ratio = s.ratio.map_or(ih as f32 / iw as f32, |r| 1.0 / r);
        let height = self.height(s);
        let wide = |w: Width| match w { Width::Pixels(n) => n, Width::Percent(n) => room * n / 100.0 };
        let (mut w, mut h) = (s.width.map(wide).or(info.width.map(|w| w as f32)), height.or(info.height.map(|h| h as f32)));
        // One size from the style replaces both of the element
        if s.width.is_some() && height.is_none() { h = None; }
        if height.is_some() && s.width.is_none() { w = None; }
        let (mut w, mut h) = match (w, h) { (Some(w), Some(h)) => (w, h), (Some(w), None) => (w, w * ratio), (None, Some(h)) => (h / ratio, h), _ => (iw as f32, ih as f32) };
        let most = s.max_width.map_or(room, wide).min(room).max(1.0);
        if w > most { h *= most / w; w = most; }
        if let Some(most) = s.max_height.filter(|m| h > *m) { if s.width.is_none() { w *= most / h; } h = most; }
        if h > 2000.0 { w *= 2000.0 / h; h = 2000.0; }
        Some((w.max(1.0), h.max(1.0)))
    }

    /// The smallest useful width and the one without line breaks, both with margins.
    fn sizes(&self, item: &Item<'_>) -> (f32, f32) {
        if let Some(sizes) = item.sizes.get() { return sizes; }
        let s = &item.style;
        let frame = item.frame();
        let extra = frame[1] + frame[3];
        let (mut least, mut most) = match &item.kind {
            Kind::Text(_) | Kind::Break => (0.0, 0.0),
            Kind::Image(info) => self.image_size(info, s, if matches!(s.width.or(s.max_width), Some(Width::Percent(_))) { 300.0 } else { 100_000.0 })
                .map_or_else(|| (0.0, self.measure(&info.alt, s)), |(w, _)| (if s.max_width.is_some() { w.min(60.0) } else { w }, w)),
            Kind::Field(label, _) => { let w = self.measure(label, s); (w, w) }
            Kind::Element => self.content_sizes(item),
        };
        if let Some(Width::Pixels(n)) = s.width {
            let n = if s.border_box { (n - extra).max(0.0) } else { n };
            if !matches!(item.kind, Kind::Image(_)) && s.display != Display::Table { least = n; most = n; }
        }
        if let Some(Width::Pixels(n)) = s.max_width { let n = if s.border_box { (n - extra).max(0.0) } else { n }; least = least.min(n); most = most.min(n); }
        if let Some(Width::Pixels(n)) = s.min_width { let n = if s.border_box { (n - extra).max(0.0) } else { n }; least = least.max(n); most = most.max(n); }
        let extra = extra + s.margin.left + s.margin.right;
        let sizes = (least + extra, most.max(least) + extra);
        item.sizes.set(Some(sizes));
        sizes
    }

    fn content_sizes(&self, item: &Item<'_>) -> (f32, f32) {
        let s = &item.style;
        let inside = || item.children.iter().filter(|c| !c.is_loose() && !c.is_blank());
        match s.display {
            Display::Flex if s.direction == Direction::Row => {
                let gaps = s.column_gap.unwrap_or(s.gap) * inside().count().saturating_sub(1) as f32;
                let all: Vec<(f32, f32)> = inside().map(|c| self.sizes_of_run(std::slice::from_ref(c))).collect();
                let most = all.iter().map(|a| a.1).sum::<f32>() + gaps;
                (if s.flex_wrap { all.iter().map(|a| a.0).fold(0.0, f32::max) } else { all.iter().map(|a| a.0).sum::<f32>() + gaps }, most)
            }
            Display::Grid if s.column_count > 0 || item.areas.is_some() => {
                let count = s.column_count.max(1);
                let gaps = s.column_gap.unwrap_or(s.gap) * (count - 1) as f32;
                let (mut least, mut most) = (0.0f32, 0.0f32);
                for c in inside() { let (a, b) = self.sizes(c); least = least.max(a); most = most.max(b); }
                let fixed: Vec<Option<f32>> = s.columns[..count].iter().map(|t| if let Track::Pixels(n) = t { Some(*n) } else { None }).collect();
                (fixed.iter().map(|f| f.unwrap_or(least)).sum::<f32>().min(least * count as f32) + gaps, fixed.iter().map(|f| f.unwrap_or(most)).sum::<f32>() + gaps)
            }
            Display::Table => {
                let columns = self.columns(&table_rows(item));
                (columns.iter().map(|c| c.0).sum(), columns.iter().map(|c| c.1).sum())
            }
            _ => self.sizes_of_run(&item.children),
        }
    }

    /// Measures blocks and lines that follow each other.
    fn sizes_of_run(&self, items: &[Item<'_>]) -> (f32, f32) {
        // Floating boxes stand beside each other
        let (mut least, mut most, mut beside) = (0.0f32, 0.0f32, 0.0f32);
        let mut i = 0;
        while i < items.len() {
            let item = &items[i];
            if item.is_loose() { i += 1; continue; }
            if matches!(item.kind, Kind::Element) && !item.is_inline() {
                let (a, b) = self.sizes(item);
                if item.style.clear { beside = 0.0; }
                if item.style.float != Float::None { beside += b; most = most.max(beside); } else { most = most.max(b); }
                least = least.max(a); i += 1; continue;
            }
            let end = items[i..].iter().position(|c| !c.is_inline() && !c.is_loose()).map_or(items.len(), |n| i + n);
            let mut pieces = Vec::new();
            for c in &items[i..end] { self.collect(c, 0, &mut Vec::new(), &mut pieces, 100_000.0); }
            let (mut word, mut line, mut trailing) = (0.0f32, 0.0f32, 0.0f32);
            for p in &pieces {
                match &p.bit {
                    Bit::Word { width, glued, space, item, .. } => {
                        if *space { if !item.style.nowrap { word = 0.0; } else { word += width; } trailing = *width; }
                        else { word = if *glued || item.style.nowrap { word + width } else { *width }; trailing = 0.0; }
                        line += width; least = least.max(word);
                    }
                    Bit::Box { item, .. } => { let (a, b) = self.sizes(item); least = least.max(a); line += b; word = 0.0; trailing = 0.0; }
                    Bit::Room(n) => { word += n; line += n; }
                    Bit::Break(_) => { most = most.max(line - trailing); line = 0.0; word = 0.0; trailing = 0.0; }
                    Bit::Air(item) => { let (a, b) = self.sizes(item); least = least.max(a); line += b; }
                    Bit::Loose(_) | Bit::Anchor(_) => {}
                }
            }
            most = most.max(line - trailing);
            i = end;
        }
        (least, most)
    }

    /// Turns inline content into the parts of lines.
    fn collect<'i, 'a>(&self, item: &'i Item<'a>, decoration: usize, decorations: &mut Vec<Style>, out: &mut Vec<Piece<'i, 'a>>, room: f32) {
        let s = &item.style;
        let mut add = |bit| out.push(Piece { bit, decoration });
        if item.is_loose() { add(Bit::Loose(item)); return; }
        if s.float != Float::None { add(Bit::Air(item)); return; }
        match &item.kind {
            Kind::Break => add(Bit::Break(s.size * s.line_height)),
            Kind::Image(info) => match self.image_size(info, s, room) {
                Some((w, _)) => add(Bit::Box { item, width: w, margin: s.margin.left + s.margin.right }),
                None => if !info.alt.is_empty() { self.words(&format!("[{}]", info.alt), item, decoration, out); }
            },
            Kind::Field(..) => { let w = if let Some(Width::Percent(n)) = s.width { room * n / 100.0 } else { self.sizes(item).1 }; add(Bit::Box { item, width: w.min(room), margin: 0.0 }); }
            Kind::Text(text) => self.words(text, item, decoration, out),
            Kind::Element if s.display == Display::Inline => {
                if let Some(id) = item.id { add(Bit::Anchor(id)); }
                let frame = item.frame();
                let own = if s.background.is_some() || s.shade > 0 || frame != [0.0; 4] { decorations.push(*s); decorations.len() } else { decoration };
                if s.margin.left != 0.0 { add(Bit::Room(s.margin.left)); }
                if frame[3] > 0.0 { out.push(Piece { bit: Bit::Room(frame[3]), decoration: own }); }
                for c in &item.children { self.collect(c, own, decorations, out, room); }
                if frame[1] > 0.0 { out.push(Piece { bit: Bit::Room(frame[1]), decoration: own }); }
                if s.margin.right != 0.0 { out.push(Piece { bit: Bit::Room(s.margin.right), decoration }); }
            }
            Kind::Element => {
                let (least, most) = self.sizes(item);
                let width = if let Some(Width::Percent(n)) = s.width { room * n / 100.0 } else { most.min(room.max(least)) };
                add(Bit::Box { item, width, margin: 0.0 });
            }
        }
    }

    fn words<'i, 'a>(&self, text: &str, item: &'i Item<'a>, decoration: usize, out: &mut Vec<Piece<'i, 'a>>) {
        let s = &item.style;
        let mut add = |text: String, space: bool| {
            let glued = !space && matches!(out.last(), Some(Piece { bit: Bit::Word { space: false, text: before, .. }, .. })
                if !before.ends_with(breaks_anywhere) && !text.starts_with(breaks_anywhere)) || matches!(out.last(), Some(Piece { bit: Bit::Room(_), .. }));
            // Spaces at the beginning and behind each other are one
            if space && !s.preformatted && !matches!(out.iter().rev().find(|p| !matches!(p.bit, Bit::Anchor(_) | Bit::Loose(_) | Bit::Room(_))), Some(Piece { bit: Bit::Word { space: false, .. } | Bit::Box { .. }, .. })) { return; }
            let width = self.measure(&text, s);
            out.push(Piece { bit: Bit::Word { text, item, width, glued, space }, decoration });
        };
        let mut word = String::new();
        let mut before = false;
        for c in text.chars() {
            if s.preformatted && c == '\n' {
                if !word.is_empty() { add(std::mem::take(&mut word), false); }
                add("\n".into(), true); before = false; continue;
            }
            if is_space(c) {
                if !word.is_empty() { add(std::mem::take(&mut word), false); }
                if s.preformatted { add(if c == '\t' { "    ".into() } else { " ".into() }, true); } else if !before { add(" ".into(), true); }
                before = true;
            } else {
                before = false;
                if matches!(c, '\u{ad}' | '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{feff}') { continue; }
                if breaks_anywhere(c) && !word.is_empty() { add(std::mem::take(&mut word), false); }
                if s.uppercase { word.extend(c.to_uppercase()); } else { word.push(c); }
                if breaks_anywhere(c) { add(std::mem::take(&mut word), false); }
            }
        }
        if !word.is_empty() { add(word, false); }
    }

    /// Breaks inline content into lines and returns the height below them.
    #[allow(clippy::too_many_arguments)]
    fn lines<'i, 'a>(&mut self, items: &[&'i Item<'a>], align: TextAlign, x: f32, top: f32, width: f32, floats: &mut Floats, waiting: &mut Waiting<'i, 'a>) -> f32 {
        let (mut decorations, mut pieces) = (Vec::new(), Vec::new());
        for item in items { self.collect(item, 0, &mut decorations, &mut pieces, width); }
        // Words that are wider than the line are cut
        let mut cut = Vec::with_capacity(pieces.len());
        for p in pieces {
            match p.bit {
                Bit::Word { text, item, width: w, glued, space: false } if w > width && text.chars().nth(1).is_some() && !item.style.nowrap => {
                    let (mut part, mut wide, mut first) = (String::new(), 0.0, true);
                    for c in text.chars() {
                        let n = self.measure(c.encode_utf8(&mut [0; 4]), &item.style);
                        if wide + n > width && !part.is_empty() {
                            cut.push(Piece { bit: Bit::Word { text: std::mem::take(&mut part), item, width: wide, glued: glued && first, space: false }, decoration: p.decoration });
                            wide = 0.0; first = false;
                        }
                        part.push(c); wide += n;
                    }
                    cut.push(Piece { bit: Bit::Word { text: part, item, width: wide, glued: glued && first, space: false }, decoration: p.decoration });
                }
                bit => cut.push(Piece { bit, decoration: p.decoration }),
            }
        }
        let pieces = cut;
        let is_break = |p: &Piece<'_, '_>| matches!(&p.bit, Bit::Break(_)) || matches!(&p.bit, Bit::Word { text, .. } if text == "\n");
        let (mut y, mut i) = (top, 0);
        while i < pieces.len() {
            if self.result.runs.len() >= MAX_RUNS { break; }
            // Floating boxes at the beginning of a line are beside it
            let (mut left, mut right) = floats.room(y, 1.0, x, x + width);
            let (start, mut used, mut end, mut fits, mut any) = (i, 0.0f32, i, 0.0f32, false);
            let mut j = i;
            let mut broken = false;
            while j < pieces.len() {
                if is_break(&pieces[j]) { end = j + 1; fits = used; broken = true; break; }
                // Everything that must stay together
                let (mut k, mut wide) = (j, 0.0);
                loop {
                    wide += match &pieces[k].bit { Bit::Word { width, .. } => *width, Bit::Box { width, margin, .. } => width + margin, Bit::Room(n) => *n, _ => 0.0 };
                    let nowrap = matches!(&pieces[k].bit, Bit::Word { item, .. } if item.style.nowrap);
                    let open = matches!(&pieces[k].bit, Bit::Room(_)) && !matches!(pieces.get(k + 1).map(|p| &p.bit), Some(Bit::Word { space: true, .. }));
                    k += 1;
                    if k >= pieces.len() || is_break(&pieces[k]) { break; }
                    let joined = match &pieces[k].bit {
                        Bit::Word { glued, space, item, .. } => *glued || open || (nowrap && item.style.nowrap) || (*space && nowrap && item.style.nowrap),
                        Bit::Room(_) => !matches!(&pieces[k - 1].bit, Bit::Word { space: true, .. }), Bit::Anchor(_) => false, _ => open,
                    };
                    if !joined { break; }
                }
                let space = k == j + 1 && matches!(&pieces[j].bit, Bit::Word { space: true, .. });
                if let Bit::Air(item) = &pieces[j].bit {
                    let taken = self.float(item, if any { fits } else { 0.0 }, x, y, width, floats, waiting);
                    if taken { (left, right) = floats.room(y, 1.0, x, x + width); }
                    j = k; end = k;
                    continue;
                }
                if any && !space && used + wide > right - left + 0.05 { break; }
                if !any && !space && wide > right - left + 0.05 {
                    // Below the floating box there is more room
                    if let Some(next) = floats.next(y).filter(|_| right - left < width - 0.05) { y = next; (left, right) = floats.room(y, 1.0, x, x + width); continue; }
                }
                used += wide;
                if !space { fits = used; }
                if !matches!(pieces[j].bit, Bit::Loose(_) | Bit::Anchor(_)) { any |= !space; }
                j = k; end = k;
            }
            if end == start { end = start + 1; }
            i = end;
            let free = (right - left - fits).max(0.0);
            let pen = left + match align { TextAlign::Center => free / 2.0, TextAlign::Right => free, TextAlign::Left => 0.0 };
            let height = self.line(&pieces[start..end], &decorations, pen, y, fits, waiting);
            y += if height == 0.0 && broken { match &pieces[end - 1].bit { Bit::Break(h) => *h, Bit::Word { item, .. } => item.style.size * item.style.line_height, _ => 0.0 } } else { height };
        }
        y
    }

    /// Puts the parts of one line to their places.
    fn line<'i, 'a>(&mut self, pieces: &[Piece<'i, 'a>], decorations: &[Style], x: f32, y: f32, fits: f32, waiting: &mut Waiting<'i, 'a>) -> f32 {
        let (mut above, mut below) = (0.0f32, 0.0f32);
        let mut boxes = Vec::new();
        for p in pieces {
            match &p.bit {
                Bit::Word { item, space, .. } if !*space || item.style.preformatted => {
                    let s = &item.style;
                    let up = rise(s);
                    above = above.max(up); below = below.max(s.size * s.line_height - up);
                }
                Bit::Box { item, width, .. } => {
                    let start = self.mark();
                    let (height, up) = self.atom(item, *width);
                    above = above.max(up); below = below.max(height - up);
                    boxes.push((start, self.mark(), up));
                }
                _ => {}
            }
        }
        let base = y + above;
        let mut boxes = boxes.into_iter();
        let mut pen = x;
        let mut open: Vec<(usize, f32, f32, f32)> = Vec::new();
        for p in pieces {
            let from = pen;
            let mut size = 0.0;
            match &p.bit {
                Bit::Word { text, item, width, space, .. } => {
                    let s = &item.style;
                    size = s.size;
                    let last = *space && pen + width > x + fits + 0.05;
                    if text != "\n" && !last && (!*space || (s.underline && item.href.is_some())) {
                        self.result.runs.push(Run { x: pen, y: base - s.size, size: s.size.round() as usize, text: text.clone(), color: s.ink(s.color), family: s.family, bold: s.bold,
                            href: item.href.map(str::to_owned), width: *width, italic: s.italic, underline: s.underline, layer: self.layer, clip: self.clip });
                    }
                    if !last && text != "\n" { pen += width; }
                }
                Bit::Room(n) => pen += n,
                Bit::Box { item, width, margin } => {
                    if let Some((start, end, up)) = boxes.next() {
                        let dx = pen + if matches!(item.kind, Kind::Image(_)) { item.style.margin.left } else { 0.0 };
                        self.shift_part(start, end, dx, base - up);
                    }
                    pen += width + margin;
                }
                Bit::Loose(item) => waiting.push((item, pen, y)),
                Bit::Anchor(id) => self.result.anchors.push(((*id).to_owned(), y)),
                Bit::Air(_) | Bit::Break(_) => {}
            }
            if p.decoration > 0 && pen > from {
                match open.iter_mut().find(|o| o.0 == p.decoration) { Some(o) => { o.2 = pen; o.3 = o.3.max(size); } None => open.push((p.decoration, from, pen, size)) }
            }
        }
        for (i, from, to, size) in open {
            let s = &decorations[i - 1];
            let size = if size > 0.0 { size } else { s.size };
            let frame = if s.border > 0.0 { [s.border; 4] } else { s.borders };
            let top = base - size - s.padding.top - frame[0];
            let shade = self.shade(s);
            self.result.boxes.push(BoxPaint { x: from, y: top, width: to - from, height: size * s.line_height.min(1.4) + s.padding.top + s.padding.bottom + frame[0] + frame[2],
                background: if s.shape > 0 { None } else { s.background.map(|c| s.ink(c)) }, border: s.border, border_color: s.ink(s.border_color), borders: s.borders, radius: s.radius, layer: self.layer, clip: self.clip, picture: 0, shade });
        }
        above + below
    }

    /// A box inside of a line, at the zero point. Returns its height and how much of it is above the line of the letters.
    fn atom(&mut self, item: &Item<'_>, width: f32) -> (f32, f32) {
        let s = &item.style;
        match &item.kind {
            Kind::Image(info) => {
                let height = self.image_size(info, &Style { max_width: None, width: Some(Width::Pixels(width)), ..*s }, width).map_or(0.0, |z| z.1);
                let height = if let (Some(h), Some(_)) = (self.height(s), s.width) { h } else { height };
                let (mut place, mut clip) = ((0.0, s.margin.top, width, height), self.clip);
                // A clip of its own is needed when the picture is larger than its box
                if let (Fit::Cover | Fit::Contain, Some(&(iw, ih))) = (s.object, self.images.get(&info.src)) {
                    let (a, b) = (width / iw.max(1) as f32, height / ih.max(1) as f32);
                    let scale = if s.object == Fit::Cover { a.max(b) } else { a.min(b) };
                    let (w, h) = (iw as f32 * scale, ih as f32 * scale);
                    if w > width + 1.0 || h > height + 1.0 { clip = u32::MAX; }
                    place = ((width - w) / 2.0, s.margin.top + (height - h) / 2.0, w, h);
                }
                if clip != self.clip || s.radius > 0.0 {
                    self.result.clips.push(Clip { x: 0.0, y: s.margin.top, width, height, around: self.clip, radius: s.radius });
                    clip = self.result.clips.len() as u32;
                }
                self.result.images.push(ImageRun { src: info.src.clone(), x: place.0, y: place.1, width: place.2, height: place.3, href: item.href.map(str::to_owned), layer: self.layer, clip, tint: tint(&info.src, s), veil: s.veil });
                let all = height + s.margin.top + s.margin.bottom;
                (all, all)
            }
            Kind::Field(label, target) => {
                let frame = item.frame();
                let inner = s.size * s.line_height;
                let least = |h: Option<f32>| h.map_or(0.0, |h| if s.border_box { h } else { h + frame[0] + frame[2] });
                let height = (inner + frame[0] + frame[2]).max(least(s.height)).max(least(s.min_height));
                let down = s.margin.top + (height - inner + frame[0] - frame[2]) / 2.0 + rise(s) - s.size;
                let outer = (width - s.margin.left - s.margin.right).max(1.0);
                let shade = self.shade(s);
                if s.background.is_some() || shade > 0 { self.result.boxes.push(BoxPaint { x: s.margin.left, y: s.margin.top, width: outer, height, background: s.background.map(|c| s.ink(c)), border: s.border, border_color: s.ink(s.border_color), borders: s.borders, radius: s.radius, layer: self.layer, clip: self.clip, picture: 0, shade }); }
                let room = (outer - frame[1] - frame[3]).max(1.0);
                let ends: Vec<usize> = label.char_indices().map(|(i, c)| i + c.len_utf8()).collect();
                let fit = ends.partition_point(|&end| self.measure(&label[..end], s) <= room + 0.5).max(1);
                let text = ends.get(fit - 1).map_or("", |&end| &label[..end]).to_owned();
                let w = self.measure(&text, s);
                let x = s.margin.left + frame[3] + if s.text_align == TextAlign::Center { ((room - w) / 2.0).max(0.0) } else { 0.0 };
                self.result.runs.push(Run { x, y: down, size: s.size.round() as usize, text, color: s.ink(s.color), family: s.family, bold: s.bold, href: target.clone().or_else(|| item.href.map(str::to_owned)), width: w.max(room), italic: false, underline: false, layer: self.layer, clip: self.clip });
                (height + s.margin.top + s.margin.bottom, down + s.size)
            }
            _ => {
                let start = self.mark();
                let mut own = Vec::new();
                let height = self.block(item, 0.0, 0.0, width, true, &mut Floats::default(), &mut own);
                self.loose(own, Holder { x: 0.0, y: 0.0, width }, height);
                let up = self.result.runs[start.0..].iter().map(|r| r.y + r.size as f32).fold(None, |a: Option<f32>, b| Some(a.map_or(b, |a| a.max(b))));
                (height, up.unwrap_or(height).min(height))
            }
        }
    }

    /// Places a floating box, false when there is nothing to see.
    #[allow(clippy::too_many_arguments)]
    fn float<'i, 'a>(&mut self, item: &'i Item<'a>, used: f32, x: f32, y: f32, width: f32, floats: &mut Floats, waiting: &mut Waiting<'i, 'a>) -> bool {
        let (least, most) = self.sizes(item);
        let s = &item.style;
        let wide = match s.width { Some(Width::Percent(n)) => (width * n / 100.0).max(1.0), _ => most.min(width.max(least)) };
        if wide <= 0.0 { return false; }
        let mut at = y;
        let (mut left, mut right) = floats.room(at, 1.0, x, x + width);
        while right - left - if at == y { used } else { 0.0 } < wide - 0.05 {
            let Some(next) = floats.next(at) else { if used > 0.0 && at == y { at = y + s.size * s.line_height; (left, right) = floats.room(at, 1.0, x, x + width); } break; };
            at = next;
            (left, right) = floats.room(at, 1.0, x, x + width);
        }
        let to = if s.float == Float::Right { (right - wide).max(x) } else { left };
        let height = self.block(item, to, at, wide, true, &mut Floats::default(), waiting);
        if s.float == Float::Right { floats.right.push((at, at + height, to)); } else { floats.left.push((at, at + height, to + wide)); }
        true
    }

    /// Places an image or a control that is not part of a line.
    fn single(&mut self, item: &Item<'_>, x: f32, y: f32, width: f32) -> f32 {
        let s = &item.style;
        let sides = s.margin.left + s.margin.right;
        let start = self.mark();
        let (wide, height, left) = match &item.kind {
            Kind::Image(info) => match self.image_size(info, s, (width - sides).max(1.0)) { Some((w, _)) => (w + sides, self.atom(item, w).0, s.margin.left), None => return 0.0 },
            _ => { let w = if let Some(Width::Percent(n)) = s.width { width * n / 100.0 } else { self.sizes(item).1 }.min(width); (w, self.atom(item, w).0, 0.0) }
        };
        let free = (width - wide).max(0.0);
        let dx = match s.auto_margins { [true, true] => free / 2.0, [true, false] => free, _ => 0.0 };
        self.shift(start, x + left + dx, y);
        height
    }

    /// Places a box with its margins and returns its height. `exact` boxes use all of the width.
    #[allow(clippy::too_many_arguments)]
    fn block<'i, 'a>(&mut self, item: &'i Item<'a>, x: f32, y: f32, width: f32, exact: bool, floats: &mut Floats, waiting: &mut Waiting<'i, 'a>) -> f32 {
        if item.style.position == Position::Static { return self.place(item, x, y, width, exact, floats, waiting); }
        let (layer, clip) = (self.layer_of(item), self.clip);
        self.inside(layer, clip, |flow| flow.place(item, x, y, width, exact, floats, waiting))
    }

    #[allow(clippy::too_many_arguments)]
    fn place<'i, 'a>(&mut self, item: &'i Item<'a>, x: f32, y: f32, width: f32, exact: bool, floats: &mut Floats, waiting: &mut Waiting<'i, 'a>) -> f32 {
        if matches!(item.kind, Kind::Image(_) | Kind::Field(..)) { return self.single(item, x, y, width); }
        let s = &item.style;
        let frame = item.frame();
        let sides = frame[1] + frame[3];
        let room = (width - s.margin.left - s.margin.right).max(1.0);
        let wide = |w: Width| { let n = match w { Width::Pixels(n) => n, Width::Percent(n) => width * n / 100.0 }; if s.border_box { n } else { n + sides } };
        let mut outer = room;
        if !exact { if let Some(w) = s.width { outer = wide(w); } else if s.display == Display::Table { let z = self.sizes(item); outer = (z.1 - s.margin.left - s.margin.right).min(room); } }
        if s.display == Display::Table { let z = self.sizes(item); outer = outer.max((z.0 - s.margin.left - s.margin.right).min(room.max(outer))); }
        if !exact { if let Some(w) = s.max_width { outer = outer.min(wide(w)); } if let Some(w) = s.min_width { outer = outer.max(wide(w)); } }
        let outer = outer.max(sides).max(1.0);
        // The height with padding and borders, when it does not depend on what is inside
        let ends = frame[0] + frame[2];
        let given = self.forced.take().or(self.height(s).or(s.height).map(|h| if s.border_box { h } else { h + ends }))
            .or(s.ratio.map(|r| if s.border_box { outer / r } else { (outer - sides) / r + ends }));
        let around = std::mem::replace(&mut self.tall, given.map(|h| (h - ends).max(0.0)));
        let free = (room - outer).max(0.0);
        let bx = x + s.margin.left + match s.auto_margins { _ if exact => 0.0, [true, true] => free / 2.0, [true, false] => free, _ => 0.0 };
        let by = y + s.margin.top;
        let start = self.mark();
        if let Some(id) = item.id { self.result.anchors.push((id.to_owned(), by)); }
        let picture = if s.picture > 0 || s.shape > 0 { self.backdrop(s) } else { 0 };
        let shade = self.shade(s);
        let background = if s.shape > 0 { None } else { s.background.map(|c| s.ink(c)) };
        let paint = background.is_some() || s.border > 0.0 || s.borders != [0.0; 4] || picture > 0 || shade > 0;
        let index = self.result.boxes.len();
        if paint { self.result.boxes.push(BoxPaint { x: bx, y: by, width: outer, height: 0.0, background, border: s.border, border_color: s.ink(s.border_color), borders: s.borders, radius: s.radius, layer: self.layer, clip: self.clip, picture, shade }); }
        let (ix, iy, iw) = (bx + frame[3], by + frame[0], (outer - sides).max(1.0));
        let holder = s.position != Position::Static;
        let mut own = Vec::new();
        let list = if holder { &mut own } else { &mut *waiting };
        if let Some(marker) = &item.marker {
            let w = self.measure(marker, s);
            self.result.runs.push(Run { x: (ix - w - s.size * 0.4).max(0.0), y: iy + rise(s) - s.size, size: s.size.round() as usize, text: marker.clone(), color: s.ink(s.color), family: s.family, bold: s.bold, href: item.href.map(str::to_owned), width: w, italic: false, underline: false, layer: self.layer, clip: self.clip });
        }
        // The page itself is never cut, it can be scrolled
        let cut = s.cut && !matches!(item.tag, "html" | "body");
        let (outside, number) = (self.clip, self.result.clips.len());
        if cut {
            self.result.clips.push(Clip { x: bx, y: by, width: outer, height: 0.0, around: outside, radius: s.radius });
            self.clip = number as u32 + 1;
        }
        let inside = self.mark();
        let bottom = match (&item.kind, s.display) {
            (Kind::Text(_) | Kind::Break, _) => self.lines(&[item], s.text_align, ix, iy, iw, &mut Floats::default(), &mut Vec::new()),
            (_, Display::Flex) => self.flex(item, ix, iy, iw, list),
            (_, Display::Grid) => self.grid(item, ix, iy, iw, list),
            (_, Display::Table) => self.table(item, ix, iy, iw, list),
            _ => self.children(&item.children, s.text_align, ix, iy, iw, floats, list),
        };
        let mut height = bottom - by + frame[2];
        self.tall = around;
        if let Some(h) = given {
            if item.tag == "button" && h > height { self.shift(inside, 0.0, (h - height) / 2.0); }
            height = if cut { h } else { height.max(h) };
        }
        if let Some(h) = s.min_height { height = height.max(if s.border_box { h } else { h + frame[0] + frame[2] }); }
        if let Some(h) = s.max_height.filter(|_| cut) { height = height.min(if s.border_box { h } else { h + ends }); }
        if paint { self.result.boxes[index].height = height; }
        if holder { self.loose(own, Holder { x: bx, y: by, width: outer }, height); }
        if cut { self.result.clips[number].height = height; self.clip = outside; }
        if s.position == Position::Relative {
            let [top, right, bottom, left] = offsets(s, width, around.unwrap_or(0.0));
            self.shift(start, left.or(right.map(|n| -n)).unwrap_or(0.0), top.or(bottom.map(|n| -n)).unwrap_or(0.0));
        }
        height + s.margin.top + s.margin.bottom
    }

    /// Places elements that are out of the flow.
    fn loose(&mut self, waiting: Waiting<'_, '_>, holder: Holder, height: f32) {
        for (item, x, y) in waiting {
            let s = &item.style;
            let [top, right, bottom, left] = offsets(s, holder.width, height);
            let (least, most) = self.sizes(item);
            let room = (holder.width - left.unwrap_or(0.0) - right.unwrap_or(0.0)).max(1.0);
            let sides = { let f = item.frame(); f[1] + f[3] };
            let width = match s.width {
                Some(Width::Percent(n)) => holder.width * n / 100.0,
                Some(Width::Pixels(n)) => (if s.border_box { n } else { n + sides }) + s.margin.left + s.margin.right,
                None if left.is_some() && right.is_some() => room,
                None => most.min(room.max(least)),
            };
            let around = s.margin.left + s.margin.right;
            let limit = |w: Width| match w { Width::Pixels(n) => n + if s.border_box { 0.0 } else { sides }, Width::Percent(n) => holder.width * n / 100.0 } + around;
            let width = s.max_width.map_or(width, |w| width.min(limit(w)));
            let width = s.min_width.map_or(width, |w| width.max(limit(w)));
            let at = match (left, right) { (Some(l), _) => holder.x + l, (None, Some(r)) => holder.x + holder.width - r - width, _ => x };
            let start = self.mark();
            let mut inside = Vec::new();
            let around = self.tall.replace(height);
            // Between two sides there is only one height
            if let (Some(t), Some(b), None, None, Kind::Element) = (top, bottom, s.height, s.height_part, &item.kind) { self.forced = Some((height - t - b - s.margin.top - s.margin.bottom).max(0.0)); }
            let own = self.block(item, at, 0.0, width, true, &mut Floats::default(), &mut inside);
            (self.tall, self.forced) = (around, None);
            let to = match (top, bottom) { (Some(t), _) => holder.y + t, (None, Some(b)) => holder.y + height - b - own, _ => y };
            self.shift(start, 0.0, to);
        }
    }

    /// Places blocks below each other and lines between them, returns where they end.
    #[allow(clippy::too_many_arguments)]
    fn children<'i, 'a>(&mut self, items: &'i [Item<'a>], align: TextAlign, x: f32, top: f32, width: f32, floats: &mut Floats, waiting: &mut Waiting<'i, 'a>) -> f32 {
        // Blocks inside of inline elements end the line around them
        fn open<'i, 'a>(items: &'i [Item<'a>], out: &mut Vec<&'i Item<'a>>) {
            for item in items { if matches!(item.kind, Kind::Element) && item.style.display == Display::Inline && item.is_inline() && has_blocks(item) { open(&item.children, out); } else { out.push(item); } }
        }
        let mut all = Vec::with_capacity(items.len());
        open(items, &mut all);
        let (mut y, mut margin, mut i, mut content) = (top, 0.0f32, 0, false);
        let own = (floats.left.len(), floats.right.len());
        while i < all.len() {
            if self.result.runs.len() >= MAX_RUNS { break; }
            let item = all[i];
            if item.is_inline() || item.is_loose() || (item.style.float != Float::None && all[i..].iter().any(|n| n.is_inline() && !n.is_blank())) {
                let end = all[i..].iter().position(|c| !c.is_inline() && !c.is_loose() && c.style.float == Float::None).map_or(all.len(), |n| i + n);
                let next = self.lines(&all[i..end], align, x, y, width, floats, waiting);
                if next > y { margin = 0.0; content = true; }
                y = next; i = end;
                continue;
            }
            i += 1;
            if item.style.float != Float::None { self.float(item, 0.0, x, y, width, floats, waiting); continue; }
            if item.style.clear { y = y.max(floats.bottom()); margin = 0.0; }
            // Margins between blocks are not added but the larger one counts
            let next = item.style.margin.top;
            let both = if margin >= 0.0 && next >= 0.0 { margin.max(next) } else if margin < 0.0 && next < 0.0 { margin.min(next) } else { margin + next };
            let at = y - margin - next + both;
            // Tables, columns and boxes with a background stand beside floating boxes
            let narrow = matches!(item.style.display, Display::Table | Display::Flex | Display::Grid);
            let (left, right) = if narrow { floats.room(at + item.style.margin.top, 1.0, x, x + width) } else { (x, x + width) };
            let (at, left, right) = if narrow && right - left < (self.sizes(item).0).min(width) { let at = at.max(floats.bottom()); (at, x, x + width) } else { (at, left, right) };
            let height = self.block(item, left, at, right - left, false, floats, waiting);
            let space = item.style.margin.top + item.style.margin.bottom;
            if height > space || item.style.height.is_some() { y = at + height; margin = item.style.margin.bottom; content = true; } else if space < 0.0 { y = at + space; margin = 0.0; } else { y = y.max(at + space); margin = margin.max(space); }
        }
        // A box with nothing but floating parts holds them
        if !content { y = floats.left[own.0..].iter().chain(&floats.right[own.1..]).map(|f| f.1).fold(y, f32::max); }
        y
    }

    fn flex<'i, 'a>(&mut self, item: &'i Item<'a>, x: f32, top: f32, width: f32, waiting: &mut Waiting<'i, 'a>) -> f32 {
        let s = &item.style;
        for c in item.children.iter().filter(|c| c.is_loose()) { waiting.push((c, x, top)); }
        let items: Vec<&Item<'_>> = item.children.iter().filter(|c| !c.is_loose() && !c.is_blank()).take(512).collect();
        let (gap, row_gap) = (s.column_gap.unwrap_or(s.gap), s.row_gap.unwrap_or(s.gap));
        let mut y = top;
        // The height that the box has at least
        let sides = if s.border_box { let f = item.frame(); f[0] + f[2] } else { 0.0 };
        let inner = self.tall.unwrap_or(0.0).max(s.min_height.unwrap_or(0.0) - sides);
        if s.direction == Direction::Column {
            let start = self.mark();
            for (i, c) in items.iter().enumerate() {
                if i > 0 { y += row_gap; }
                let align = c.style.own_align.unwrap_or(s.align);
                let (left, wide, exact) = if align == Align::Start || c.style.auto_margins != [false; 2] { (x, width, false) } else if let Some(w) = c.style.width {
                    let sides = c.style.margin.left + c.style.margin.right + if c.style.border_box { 0.0 } else { let f = c.frame(); f[1] + f[3] };
                    let w = match w { Width::Pixels(n) => n + sides, Width::Percent(n) => width * n / 100.0 };
                    (x + ((width - w) / if align == Align::Center { 2.0 } else { 1.0 }).max(0.0), width, false)
                } else {
                    let w = self.sizes(c).1.min(width);
                    (x + if align == Align::Center { (width - w) / 2.0 } else { width - w }, w, true)
                };
                y += self.block(c, left, y, wide, exact, &mut Floats::default(), waiting);
            }
            let free = (inner - (y - top)).max(0.0);
            self.shift(start, 0.0, match s.justify { Align::Center => free / 2.0, Align::End => free, _ => 0.0 });
            return y;
        }
        let sizes: Vec<(f32, f32)> = items.iter().map(|c| self.sizes_of_run(std::slice::from_ref(*c))).collect();
        let base: Vec<f32> = items.iter().zip(&sizes).map(|(c, z)| {
            let extra = c.style.margin.left + c.style.margin.right + if c.style.border_box { 0.0 } else { let f = c.frame(); f[1] + f[3] };
            let most = c.style.max_width.map_or(f32::INFINITY, |w| match w { Width::Pixels(n) => n, Width::Percent(n) => width * n / 100.0 } + extra);
            if c.style.flex_from_zero { z.0.min(width) } else { match c.style.width { Some(Width::Percent(n)) => width * n / 100.0 + extra, _ => z.1 }.min(most) }
        }).collect();
        // As many items per line as fit
        let mut lines = Vec::new();
        let (mut from, mut used) = (0, 0.0);
        for i in 0..items.len() {
            let more = base[i] + if i > from { gap } else { 0.0 };
            if s.flex_wrap && i > from && used + more > width + 0.5 { lines.push(from..i); from = i; used = base[i]; } else { used += more; }
        }
        if from < items.len() { lines.push(from..items.len()); }
        let single = lines.len() == 1;
        for (n, line) in lines.into_iter().enumerate() {
            if n > 0 { y += row_gap; }
            let room = (width - gap * (line.len() - 1) as f32).max(1.0);
            let mut wide: Vec<f32> = base[line.clone()].to_vec();
            let least: Vec<f32> = sizes[line.clone()].iter().map(|z| z.0).collect();
            // Too wide: every item gives something, but not more than its longest word
            for _ in 0..4 {
                let over = wide.iter().sum::<f32>() - room;
                let can: f32 = wide.iter().zip(&least).filter(|(w, l)| *w > *l).map(|(w, _)| *w).sum();
                if over <= 0.05 || can <= 0.0 { break; }
                for (w, l) in wide.iter_mut().zip(&least) { if *w > *l { *w = (*w - over * *w / can).max(*l); } }
            }
            let mut free = (room - wide.iter().sum::<f32>()).max(0.0);
            let grow: f32 = items[line.clone()].iter().map(|c| c.style.flex_grow).sum();
            if grow > 0.0 {
                if items[line.clone()].iter().all(|c| c.style.flex_from_zero || c.style.flex_grow == 0.0) {
                    // Equal shares of all the room, as long as the content fits
                    let fixed: f32 = items[line.clone()].iter().zip(&wide).filter(|(c, _)| c.style.flex_grow == 0.0).map(|(_, w)| *w).sum();
                    let share = (room - fixed) / grow;
                    if items[line.clone()].iter().zip(&least).all(|(c, l)| c.style.flex_grow == 0.0 || share * c.style.flex_grow >= *l) {
                        for (w, c) in wide.iter_mut().zip(&items[line.clone()]) { if c.style.flex_grow > 0.0 { *w = share * c.style.flex_grow; } }
                        free = 0.0;
                    }
                }
                for (w, c) in wide.iter_mut().zip(&items[line.clone()]) { *w += free * c.style.flex_grow / grow.max(1.0); }
                free = if grow < 1.0 { free * (1.0 - grow) } else { 0.0 };
            }
            let autos = items[line.clone()].iter().flat_map(|c| c.style.auto_margins).filter(|a| *a).count();
            let each = if autos > 0 { free / autos as f32 } else { 0.0 };
            if autos > 0 { free = 0.0; }
            let mut pen = x + match s.justify { Align::Center => free / 2.0, Align::End => free, _ => 0.0 };
            let between = gap + if s.justify == Align::SpaceBetween && line.len() > 1 { free / (line.len() - 1) as f32 } else { 0.0 };
            let mut placed = Vec::new();
            for (c, w) in items[line.clone()].iter().zip(&wide) {
                if c.style.auto_margins[0] { pen += each; }
                let start = self.mark();
                let height = self.block(c, pen, y, *w, true, &mut Floats::default(), waiting);
                placed.push((start, self.mark(), height, *c));
                pen += w + between + if c.style.auto_margins[1] { each } else { 0.0 };
            }
            let tall = placed.iter().map(|p| p.2).fold(if single { inner.max(0.0) } else { 0.0 }, f32::max);
            for (start, end, height, c) in placed { self.settle(start, end, c.style.own_align.unwrap_or(s.align), tall, height, c); }
            y += tall;
        }
        y
    }

    /// Moves a placed box inside of its row, or makes its background as high as the row.
    fn settle(&mut self, start: Mark, end: Mark, align: Align, tall: f32, height: f32, item: &Item<'_>) {
        let (free, s) = (tall - height, &item.style);
        let part = |a: Align| match a { Align::Center => free / 2.0, Align::End => free, _ => 0.0 };
        if free <= 0.0 { return; }
        if align != Align::Start { self.shift_part(start, end, 0.0, part(align)); return; }
        if s.height.is_some() || matches!(item.kind, Kind::Image(_)) { return; }
        // The box gets higher, and what is in it moves to its place there
        let own = s.background.is_some() || s.border > 0.0 || s.borders != [0.0; 4] || s.picture > 0 || s.shade > 0;
        if own { if let Some(b) = self.result.boxes[start.1..end.1].first_mut() { b.height += free; } }
        let down = match s.display {
            _ if item.tag == "button" || matches!(item.kind, Kind::Field(..)) => free / 2.0,
            Display::Flex if s.direction == Direction::Column => part(s.justify),
            Display::Flex | Display::Grid => part(s.align),
            _ => 0.0,
        };
        if down > 0.0 { self.shift_part((start.0, (start.1 + own as usize).min(end.1), start.2, start.3, start.4), end, 0.0, down); }
    }

    fn grid<'i, 'a>(&mut self, item: &'i Item<'a>, x: f32, top: f32, width: f32, waiting: &mut Waiting<'i, 'a>) -> f32 {
        let s = &item.style;
        for c in item.children.iter().filter(|c| c.is_loose()) { waiting.push((c, x, top)); }
        let items: Vec<&Item<'_>> = item.children.iter().filter(|c| !c.is_loose() && !c.is_blank()).take(4096).collect();
        let (gap, row_gap) = (s.column_gap.unwrap_or(s.gap), s.row_gap.unwrap_or(s.gap));
        let named = item.areas.as_ref().and_then(|a| a.iter().map(Vec::len).max()).unwrap_or(0).min(12);
        let count = s.column_count.max(named).max(1);
        // Which cell every item gets: row, column, columns, rows
        let mut taken: Vec<[bool; 12]> = Vec::new();
        let (mut row, mut column) = (0, 0);
        let mut cells = Vec::new();
        for c in &items {
            let area = item.areas.as_ref().filter(|_| c.style.grid_area != 0).and_then(|areas| {
                let hits: Vec<(usize, usize)> = areas.iter().enumerate().flat_map(|(r, names)| names.iter().enumerate().filter(|(_, n)| **n == c.style.grid_area).map(move |(k, _)| (r, k))).collect();
                let (r, k) = *hits.first()?;
                Some((r, k, hits.iter().map(|h| h.1).max()? - k + 1, hits.iter().map(|h| h.0).max()? - r + 1))
            });
            let cell = area.unwrap_or_else(|| {
                let (start, span) = c.style.grid_column;
                let fixed = (start > 0).then(|| (start as usize - 1).min(count - 1));
                let span = if span == 255 { count - fixed.unwrap_or(0) } else { (span as usize).clamp(1, count - fixed.unwrap_or(0)) };
                loop {
                    let k = fixed.unwrap_or(column);
                    while taken.len() <= row { taken.push([false; 12]); }
                    if k + span <= count && !taken[row][k..k + span].iter().any(|t| *t) { column = k + span; break (row, k, span, 1); }
                    column = k + 1;
                    if fixed.is_some() || column + span > count { row += 1; column = 0; }
                }
            });
            while taken.len() < cell.0 + cell.3 { taken.push([false; 12]); }
            for r in &mut taken[cell.0..cell.0 + cell.3] { for t in &mut r[cell.1..(cell.1 + cell.2).min(12)] { *t = true; } }
            cells.push(cell);
        }
        // The widths of the columns
        let room = (width - gap * (count - 1) as f32).max(1.0);
        let (mut wide, mut least) = ([0.0f32; 12], [0.0f32; 12]);
        let track = |i: usize| if i < s.column_count { s.columns[i] } else { Track::Auto };
        for (c, cell) in items.iter().zip(&cells).filter(|(_, cell)| cell.2 == 1) {
            let (a, b) = self.sizes_of_run(std::slice::from_ref(*c));
            least[cell.1] = least[cell.1].max(a);
            if matches!(track(cell.1), Track::Auto) { wide[cell.1] = wide[cell.1].max(b); }
        }
        let mut shares = 0.0;
        for i in 0..count { match track(i) { Track::Pixels(n) => wide[i] = n, Track::Percent(n) => wide[i] = width * n / 100.0, Track::Fraction(n) => shares += n, Track::Auto => {} } }
        let over = wide[..count].iter().sum::<f32>() - room;
        let autos: Vec<usize> = (0..count).filter(|i| matches!(track(*i), Track::Auto)).collect();
        if over > 0.0 {
            let can: f32 = autos.iter().map(|i| (wide[*i] - least[*i]).max(0.0)).sum();
            if can > 0.0 { for i in &autos { wide[*i] -= (over * (wide[*i] - least[*i]).max(0.0) / can).min((wide[*i] - least[*i]).max(0.0)); } }
        }
        let free = (room - wide[..count].iter().sum::<f32>()).max(0.0);
        if shares > 0.0 { for i in 0..count { if let Track::Fraction(n) = track(i) { wide[i] = (free * n / shares).max(1.0); } } }
        else if !autos.is_empty() { for i in &autos { wide[*i] += free / autos.len() as f32; } }
        // Columns with shares do not get smaller than their longest word if there is room elsewhere
        for i in 0..count {
            if !matches!(track(i), Track::Fraction(_)) || least[i] <= wide[i] { continue; }
            let need = least[i].min(room) - wide[i];
            let Some(rich) = (0..count).filter(|k| *k != i && matches!(track(*k), Track::Fraction(_))).max_by(|a, b| (wide[*a] - least[*a]).total_cmp(&(wide[*b] - least[*b]))) else { continue; };
            let give = need.min((wide[rich] - least[rich]).max(0.0));
            wide[i] += give; wide[rich] -= give;
        }
        let left = |k: usize| x + wide[..k].iter().sum::<f32>() + gap * k as f32;
        let mut order: Vec<usize> = (0..items.len()).collect();
        order.sort_by_key(|i| cells[*i].0);
        let (mut y, mut i) = (top, 0);
        let rows = cells.iter().map(|c| c.0 + c.3).max().unwrap_or(0);
        // Items over several rows make the last of them higher
        let mut open: Vec<(usize, f32)> = Vec::new();
        for r in 0..rows {
            if r > 0 && y > top { y += row_gap; }
            let mut placed = Vec::new();
            while i < order.len() && cells[order[i]].0 == r {
                let (c, cell) = (items[order[i]], cells[order[i]]);
                let w = wide[cell.1..cell.1 + cell.2].iter().sum::<f32>() + gap * (cell.2 - 1) as f32;
                let start = self.mark();
                let height = self.block(c, left(cell.1), y, w, c.style.width.is_none() && c.style.max_width.is_none(), &mut Floats::default(), waiting);
                if cell.3 == 1 { placed.push((start, self.mark(), height, c)); } else { open.push((r + cell.3, y + height)); }
                i += 1;
            }
            let ends = open.iter().filter(|o| o.0 == r + 1).map(|o| o.1 - y).fold(0.0, f32::max);
            let tall = placed.iter().map(|p| p.2).fold(ends, f32::max);
            for (start, end, height, c) in placed { self.settle(start, end, c.style.own_align.unwrap_or(s.align), tall, height, c); }
            y += tall;
        }
        y
    }

    /// The smallest and the best width of every column of a table.
    fn columns(&self, rows: &[&Item<'_>]) -> Vec<(f32, f32)> {
        let mut columns: Vec<(f32, f32)> = Vec::new();
        let mut wide = Vec::new();
        for (_, at, cell) in table_cells(rows) {
            while columns.len() < at + cell.span { columns.push((0.0, 0.0)); }
            let z = self.sizes(cell);
            if cell.span == 1 { columns[at].0 = columns[at].0.max(z.0); columns[at].1 = columns[at].1.max(z.1); } else { wide.push((at, cell.span, z)); }
        }
        for (at, span, z) in wide {
            let part = &mut columns[at..at + span];
            let (a, b) = (part.iter().map(|c| c.0).sum::<f32>(), part.iter().map(|c| c.1).sum::<f32>());
            for c in part { c.0 += (z.0 - a).max(0.0) / span as f32; c.1 += (z.1 - b).max(0.0) / span as f32; }
        }
        for c in &mut columns { c.1 = c.1.max(c.0); }
        columns
    }

    fn table<'i, 'a>(&mut self, item: &'i Item<'a>, x: f32, top: f32, width: f32, waiting: &mut Waiting<'i, 'a>) -> f32 {
        let mut y = top;
        for c in item.children.iter().filter(|c| c.tag == "caption") { y += self.block(c, x, y, width, false, &mut Floats::default(), waiting); }
        let rows = table_rows(item);
        let columns = self.columns(&rows);
        if columns.is_empty() { return y; }
        let (least, most) = (columns.iter().map(|c| c.0).sum::<f32>(), columns.iter().map(|c| c.1).sum::<f32>());
        let mut wide: Vec<f32> = if most <= width { columns.iter().map(|c| c.1 + if most > 0.0 { (width - most) * c.1 / most } else { width / columns.len() as f32 }).collect() }
            else if least < width { columns.iter().map(|c| c.0 + (width - least) * (c.1 - c.0) / (most - least)).collect() }
            else { columns.iter().map(|c| c.0).collect() };
        // Columns with a share of the table get it when the others still have enough
        for (_, at, cell) in table_cells(&rows) {
            if let (Some(Width::Percent(n)), 1) = (cell.style.width, cell.span) {
                let want = (width * n / 100.0).max(columns[at].0);
                let rest: f32 = wide.iter().sum::<f32>() - wide[at];
                let need: f32 = columns.iter().map(|c| c.0).sum::<f32>() - columns[at].0;
                let total = wide.iter().sum::<f32>();
                if rest > 0.0 && total - want >= need && n < 100.0 { let k = (total - want) / rest; for (i, w) in wide.iter_mut().enumerate() { *w = if i == at { want } else { (*w * k).max(columns[i].0) }; } }
            }
        }
        let left = |k: usize| x + wide[..k].iter().sum::<f32>();
        let cells = table_cells(&rows);
        let mut open: Vec<(usize, f32, usize)> = Vec::new();
        let mut i = 0;
        for (r, row) in rows.iter().enumerate() {
            let index = self.result.boxes.len();
            let paint = row.style.background.is_some();
            if paint { self.result.boxes.push(BoxPaint { x, y, width: wide.iter().sum(), height: 0.0, background: row.style.background, layer: self.layer, clip: self.clip, ..BoxPaint::default() }); }
            if let Some(id) = row.id { self.result.anchors.push((id.to_owned(), y)); }
            let mut placed = Vec::new();
            while i < cells.len() && cells[i].0 == r {
                let (_, at, cell) = cells[i];
                let start = self.mark();
                let height = self.block(cell, left(at), y, wide[at..at + cell.span].iter().sum(), true, &mut Floats::default(), waiting);
                if cell.rows == 1 { placed.push((start, self.mark(), height, cell)); } else { open.push(((r + cell.rows).min(rows.len()), y + height, start.1)); }
                i += 1;
            }
            let ends = open.iter().filter(|o| o.0 == r + 1).map(|o| o.1 - y).fold(row.style.height.unwrap_or(0.0), f32::max);
            let tall = placed.iter().map(|p| p.2).fold(ends, f32::max);
            for (start, end, height, cell) in placed { self.settle(start, end, if cell.tag == "th" { Align::Center } else { Align::Start }, tall, height, cell); }
            y += tall;
            if paint { self.result.boxes[index].height = tall; }
            for o in open.iter().filter(|o| o.0 == r + 1) { if let Some(b) = self.result.boxes.get_mut(o.2) { if b.background.is_some() || b.border > 0.0 { b.height = b.height.max(y - b.y); } } }
        }
        y
    }
}

fn table_rows<'i, 'a>(item: &'i Item<'a>) -> Vec<&'i Item<'a>> {
    let mut out = Vec::new();
    for c in &item.children {
        if c.tag == "tr" { out.push(c); }
        else if matches!(c.tag, "thead" | "tbody" | "tfoot") { out.extend(c.children.iter().filter(|r| r.tag == "tr")); }
        if out.len() > 10_000 { break; }
    }
    out
}

/// Every cell with its row and its first column.
fn table_cells<'i, 'a>(rows: &[&'i Item<'a>]) -> Vec<(usize, usize, &'i Item<'a>)> {
    let mut out = Vec::new();
    // How many more rows a cell from above takes in every column
    let mut busy: Vec<usize> = Vec::new();
    for (r, row) in rows.iter().enumerate() {
        let mut at = 0;
        let mut next = busy.iter().map(|b| b.saturating_sub(1)).collect::<Vec<_>>();
        for cell in row.children.iter().filter(|c| matches!(c.tag, "td" | "th")) {
            while busy.get(at).is_some_and(|b| *b > 0) { at += 1; }
            if at + cell.span > 200 { break; }
            out.push((r, at, cell));
            if cell.rows > 1 { while next.len() < at + cell.span { next.push(0); } for n in &mut next[at..at + cell.span] { *n = cell.rows - 1; } }
            at += cell.span;
        }
        busy = next;
    }
    out
}

pub fn layout(doc: &Document, width: f32, font: &Typeface) -> Layout { layout_with_images(doc, width, font, &HashMap::new()) }

/// Places the pages of the browser itself, with bright letters.
pub fn layout_with_images(doc: &Document, width: f32, font: &Typeface, images: &HashMap<String, (u32, u32)>) -> Layout {
    arrange(doc, width, font, images, Media { width, ..Media::default() }, Style::default())
}

/// Places a page of the web for a window of this size, with dark letters on white.
pub fn layout_page(doc: &Document, media: Media, font: &Typeface, images: &HashMap<String, (u32, u32)>) -> Layout {
    arrange(doc, media.width, font, images, media, Style::page())
}

fn arrange(doc: &Document, width: f32, font: &Typeface, images: &HashMap<String, (u32, u32)>, media: Media, first: Style) -> Layout {
    let sheets: Vec<String> = doc.styles.iter().filter_map(|s| match s { StyleSource::Inline(css) => Some(css.clone()), StyleSource::Link(_) => None }).collect();
    // Deep pages need more room than the stack of the main thread has
    std::thread::scope(|scope| {
        let work = move || {
            let sheet = Stylesheet::parse_for(&sheets, media);
            let items = Builder { sheet: &sheet, budget: 400_000, addresses: HashMap::new() }.nodes(&doc.children, &[], first, None);
            let mut flow = Flow { tall: None, forced: None, font, images, result: Layout::default(), layer: 0, clip: 0, sheet: &sheet };
            let width = width.max(40.0);
            let (mut floats, mut waiting) = (Floats::default(), Vec::new());
            let bottom = flow.children(&items, TextAlign::Left, 0.0, 0.0, width, &mut floats, &mut waiting).max(floats.bottom());
            flow.loose(waiting, Holder { x: 0.0, y: 0.0, width }, bottom);
            let page = items.iter().find(|i| i.tag == "html");
            let body = page.map_or(&items, |p| &p.children).iter().find(|i| i.tag == "body");
            let mut result = flow.result;
            result.background = page.and_then(|p| p.style.background).or(body.and_then(|b| b.style.background));
            result.runs.sort_by_key(|r| r.layer);
            result.boxes.sort_by_key(|b| b.layer);
            result.images.sort_by_key(|i| i.layer);
            let mut layers: Vec<i64> = result.runs.iter().map(|r| r.layer).chain(result.boxes.iter().map(|b| b.layer)).chain(result.images.iter().map(|i| i.layer)).collect();
            layers.sort_unstable();
            layers.dedup();
            result.layers = layers;
            let low = |a: f32, b: f32| if b.is_finite() { a.max(b) } else { a };
            result.height = result.runs.iter().filter(|r| r.clip == 0).map(|r| r.y + r.size as f32 * 1.3).chain(result.images.iter().filter(|i| i.clip == 0).map(|i| i.y + i.height)).fold(bottom, low);
            result
        };
        std::thread::Builder::new().stack_size(128 * 1024 * 1024).spawn_scoped(scope, work).ok().and_then(|t| t.join().ok()).unwrap_or_default()
    })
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
    #[test] fn columns_have_places_of_their_own() {
        let doc = marder_html::parse("<style>body{margin:0}.c{display:flex;flex-direction:column}i{display:block;height:9px;background:#010101;width:100px;align-self:center}b{display:block;height:9px;background:#020202;width:100px;align-self:flex-end}</style><div class=c><i></i><b></b></div>").unwrap();
        let l = layout_page(&doc, Media { width: 400.0, ..Media::default() }, &Typeface::fallback(), &HashMap::new());
        let a = |color| { let b = l.boxes.iter().find(|b| b.background == Some(color)).unwrap(); (b.x, b.width) };
        assert_eq!((a(0x010101), a(0x020202)), ((150.0, 100.0), (300.0, 100.0)));
    }
    #[test] fn free_boxes_have_limits() {
        let doc = marder_html::parse("<style>.h{position:relative;width:400px;height:90px}.a{position:absolute;right:0;top:0;width:100%;max-width:100px;height:9px;background:#010101}</style><div class=h><div class=a></div></div>").unwrap();
        let l = layout_page(&doc, Media { width: 800.0, ..Media::default() }, &Typeface::fallback(), &HashMap::new());
        let b = l.boxes.iter().find(|b| b.background == Some(0x010101)).unwrap();
        assert_eq!((b.x - b.x.floor(), b.width), (0.0, 100.0));
        assert!(b.x >= 300.0);
    }
    #[test] fn margins_below_nothing() {
        let doc = marder_html::parse("<style>body{margin:0}div{height:40px}.a{background:#010101}.b{margin-top:-10px;background:#020202}.c{margin:0 -5px 0 -20px;background:#030303}</style><div class=a></div><div class=b></div><div class=c></div>").unwrap();
        let l = layout_page(&doc, Media { width: 400.0, ..Media::default() }, &Typeface::fallback(), &HashMap::new());
        let a = |color| { let b = l.boxes.iter().find(|b| b.background == Some(color)).unwrap(); (b.x, b.y, b.width) };
        assert_eq!((a(0x010101), a(0x020202), a(0x030303)), ((0.0, 0.0, 400.0), (0.0, 30.0, 400.0), (-20.0, 70.0, 425.0)));
    }
    #[test] fn drawings_have_the_color_of_the_letters() {
        let page = |css: &str, svg: &str| {
            let doc = marder_html::parse(&format!("<style>{css}</style><p>{svg}")).unwrap();
            let Some(Node::Element { image: Some(i), .. }) = find(&doc.children) else { panic!() };
            layout_page(&doc, Media::default(), &Typeface::fallback(), &HashMap::from([(i.src.clone(), (16, 16))])).images[0].tint
        };
        fn find(nodes: &[Node]) -> Option<&Node> { nodes.iter().find_map(|n| match n { Node::Element { image: Some(_), .. } => Some(n), Node::Element { children, .. } => find(children), _ => None }) }
        assert_eq!(page("p{color:red}", "<svg fill=currentColor><path/></svg>"), Some(0xff0000));
        assert_eq!(page("svg{fill:blue}", "<svg><path/></svg>"), Some(0x0000ff));
        assert_eq!(page("p{color:red}", "<svg fill='#123'><path/></svg>"), None);
    }
    #[test] fn heights_and_places_in_percent() {
        let doc = marder_html::parse("<style>.a{position:relative;height:200px} .b{position:absolute;top:50%;left:25%;width:50%;height:25%;background:#010203} .c{position:absolute;inset:10px;background:#040506} .d{height:50%;background:#070809} .e{aspect-ratio:2/1;width:100px;background:#0a0b0c}</style><div class=a><div class=b></div><div class=c></div><div class=d></div></div><div class=e></div>").unwrap();
        let l = layout_page(&doc, Media { width: 400.0, ..Media::default() }, &Typeface::fallback(), &HashMap::new());
        let a = |color| { let b = l.boxes.iter().find(|b| b.background == Some(color)).unwrap(); (b.x, b.y, b.width, b.height) };
        let (x, y) = (a(0x070809).0, a(0x070809).1);
        let wide = a(0x070809).2;
        assert_eq!(a(0x010203), (x + wide / 4.0, y + 100.0, wide / 2.0, 50.0));
        assert_eq!(a(0x040506), (x + 10.0, y + 10.0, wide - 20.0, 180.0));
        assert_eq!((a(0x070809).3, a(0x0a0b0c).3), (100.0, 50.0));
    }
    #[test] fn pictures_fill_their_box() {
        let doc = marder_html::parse("<style>img{width:100px;height:100px;object-fit:cover}</style><p><img src=a.png>").unwrap();
        let l = layout_page(&doc, Media::default(), &Typeface::fallback(), &HashMap::from([("a.png".to_owned(), (200, 100))]));
        let i = &l.images[0];
        assert_eq!((i.width, i.height, i.clip > 0), (200.0, 100.0, true));
        assert_eq!((l.clips[i.clip as usize - 1].width, l.clips[i.clip as usize - 1].x - i.x), (100.0, 50.0));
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
    #[test] fn boxes_in_rows_keep_their_height_and_center_what_is_in_them() {
        let l = page("<style>body{margin:0}.p{display:flex;height:120px}.b{background:red}</style><div class=p><a class=b style='display:inline-flex;align-items:center;height:40px'>A</a><a class=b style='display:flex;align-items:center'>B</a><button>C</button><a class=b style='display:flex;flex-direction:column;justify-content:flex-end'>D</a><a class=b>E</a></div>", 800.0);
        let middle = |t: &str| at(&l, t).y + at(&l, t).size as f32 / 2.0;
        assert_eq!(l.boxes[0].height, 40.0);
        assert!((middle("A") - 20.0).abs() < 4.0 && (middle("B") - 60.0).abs() < 4.0 && (middle("C") - 60.0).abs() < 4.0 && middle("D") > 100.0 && middle("E") < 20.0, "{:?}", l.runs);
        assert_eq!(l.boxes.iter().filter(|b| b.height == 120.0).count(), 4);
        let l = page("<p>Text <a style='display:inline-flex;align-items:center;height:60px;background:red'><b>In</b></a> end", 800.0);
        assert!((at(&l, "In").y + 9.0 - l.boxes[0].y - 30.0).abs() < 4.0 && at(&l, "end").x > at(&l, "In").x, "{:?}", l.runs);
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
        assert_eq!((run("Overlay").x, run("Overlay").y.floor()), (35.0, 33.0));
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
    fn page(html: &str, width: f32) -> Layout { layout_page(&marder_html::parse(html).unwrap(), Media { width, ..Media::default() }, &Typeface::fallback(), &HashMap::new()) }
    fn at<'a>(l: &'a Layout, t: &str) -> &'a Run { l.runs.iter().find(|r| r.text == t).unwrap_or_else(|| panic!("{t} is missing")) }
    #[test] fn content_is_centered() {
        let l = page("<style>.a{width:200px;margin:0 auto;background:red}.b{text-align:center}</style><div class=a>A</div><p class=b>B</p>", 600.0);
        assert_eq!((l.boxes[0].x, l.boxes[0].width), (200.0, 200.0));
        assert_eq!(at(&l, "A").x, 200.0);
        assert_eq!(at(&l, "B").x, 294.0);
    }
    #[test] fn flex_items_are_as_wide_as_their_content() {
        let l = page("<style>.r{display:flex;gap:8px}.g{flex:1}.e{margin-left:auto}</style><div class=r><a>AB</a><a>C</a></div><div class=r><b class=g>D</b><b class=g>E</b></div><div class=r><i>F</i><i class=e>G</i></div>", 408.0);
        assert_eq!((at(&l, "AB").x, at(&l, "C").x), (0.0, 32.0));
        assert_eq!((at(&l, "D").x, at(&l, "E").x), (0.0, 208.0));
        assert_eq!(at(&l, "G").x, 396.0);
    }
    #[test] fn flex_shrinks_and_wraps() {
        let text = "<style>.r{display:flex}.w{flex-wrap:wrap}.i{width:150px}</style>";
        let l = page(&format!("{text}<div class=r><p>aa aa aa aa aa aa</p><p>B</p></div>"), 120.0);
        assert_eq!(at(&l, "B").x, 108.0);
        let l = page(&format!("{text}<div class='r w'><p class=i>A</p><p class=i>B</p><p class=i>C</p></div>"), 320.0);
        assert!(at(&l, "A").y == at(&l, "B").y && at(&l, "C").y > at(&l, "A").y && at(&l, "C").x == 0.0);
    }
    #[test] fn text_flows_around_floating_boxes() {
        let l = page("<style>.f{float:right;width:100px;height:40px;background:red}.l{float:left}p{margin:0}</style><div class=f>F</div><p>aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii jjjj</p>", 200.0);
        assert_eq!((l.boxes[0].x, at(&l, "F").x), (100.0, 100.0));
        assert!(at(&l, "aaaa").y < 3.0 && at(&l, "aaaa").x == 0.0);
        assert!(l.runs.iter().filter(|r| r.y < 40.0 && r.text != "F").all(|r| r.x + r.width <= 100.0));
        assert!(l.runs.iter().any(|r| r.y > 40.0 && r.x + r.width > 100.0));
        let l = page("<style>li{float:left}</style><ul><li>A</li><li>B</li></ul><p style='clear:both'>C</p>", 200.0);
        assert!(at(&l, "A").y == at(&l, "B").y && at(&l, "B").x > at(&l, "A").x && at(&l, "C").y > at(&l, "A").y);
    }
    #[test] fn floating_menus_are_as_wide_as_their_items() {
        let l = page("<style>.m{float:right}li{float:left;list-style:none}ul{padding:0}</style><ul class=m><li>AB</li><li>CD</li></ul>", 400.0);
        assert_eq!((at(&l, "AB").x, at(&l, "CD").x, at(&l, "AB").y), (352.0, 376.0, at(&l, "CD").y));
    }
    #[test] fn tables_measure_their_columns_and_know_spans() {
        let l = page("<table><tr><td>1<td>A long text in here<tr><td colspan=2>wide<tr><td rowspan=2>r<td>x<tr><td>y</table>", 600.0);
        assert!(at(&l, "A").x < 60.0, "{}", at(&l, "A").x);
        assert_eq!((at(&l, "wide").x, at(&l, "x").x, at(&l, "y").x), (at(&l, "1").x, at(&l, "A").x, at(&l, "A").x));
        assert!(at(&l, "y").y > at(&l, "x").y && at(&l, "r").y == at(&l, "x").y);
    }
    #[test] fn grids_have_areas_and_spans() {
        let l = page("<style>.g{display:grid;grid-template:'a a' 'b c' / 100px 1fr}.a{grid-area:a}.b{grid-area:b}.c{grid-area:c}</style><div class=g><p class=c>C</p><p class=b>B</p><p class=a>A</p></div>", 400.0);
        assert!(at(&l, "A").y < at(&l, "B").y && at(&l, "B").y == at(&l, "C").y);
        assert_eq!((at(&l, "B").x, at(&l, "C").x), (0.0, 100.0));
        let l = page("<style>.g{display:grid;grid-template-columns:repeat(3,1fr)}.f{grid-column:1/-1}.s{grid-column:span 2}</style><div class=g><b class=f>F</b><b class=s>S</b><b>T</b><b>U</b></div>", 300.0);
        assert_eq!((at(&l, "S").x, at(&l, "T").x, at(&l, "U").x), (0.0, 200.0, 0.0));
        assert!(at(&l, "S").y > at(&l, "F").y && at(&l, "U").y > at(&l, "T").y);
    }
    #[test] fn lists_have_their_marks_outside() {
        let l = page("<ol start=3><li>A<li>B</ol><ul style='list-style:none'><li>C</ul>", 300.0);
        assert!(at(&l, "3.").x < at(&l, "A").x && at(&l, "3.").y == at(&l, "A").y && l.runs.iter().any(|r| r.text == "4."));
        assert_eq!(l.runs.len(), 5);
    }
    #[test] fn inline_parts_stay_together() {
        // 5 letters of 12 pixels fit into a line
        let l = page("<p>aaa (<a href=x>bbb</a>)</p>", 62.0);
        assert!(at(&l, "(").y > at(&l, "aaa").y && at(&l, "(").y == at(&l, "bbb").y && at(&l, ")").y == at(&l, "bbb").y);
        let l = page("<p>a\u{a0}b c</p><pre>x  y\nz</pre><p>a<br>b<br><br>c</p>", 300.0);
        assert!(l.runs.iter().any(|r| r.text == "a\u{a0}b"));
        assert_eq!(at(&l, "y").x, 36.0);
        assert!(at(&l, "z").y > at(&l, "x").y);
        let b = l.runs.iter().find(|r| r.text == "b").unwrap(); assert!(at(&l, "c").y >= 0.0 && b.x == 0.0);
    }
    #[test] fn boxes_inside_of_links_and_loose_boxes() {
        let l = page("<a href=x><div>A</div><h3>B</h3></a><style>.o{position:relative;height:100px}.b{position:absolute;bottom:0;right:0}</style><div class=o><p class=b>C</p></div>", 200.0);
        assert!(at(&l, "B").y > at(&l, "A").y && at(&l, "B").href.as_deref() == Some("x"));
        assert_eq!(at(&l, "C").x, 188.0);
        assert!(at(&l, "C").y > at(&l, "B").y + 60.0);
    }
    #[test] fn controls_have_a_box_and_a_text() {
        let l = page("<form><input name=q placeholder=Suche><input type=hidden name=h><input type=password><button><span>Los</span></button></form>", 600.0);
        assert_eq!(l.boxes.len(), 3);
        assert!(at(&l, "Suche").x > 0.0 && at(&l, "Los").x > at(&l, "Suche").x);
        assert!(at(&l, "Suche").href.as_deref().is_some_and(|h| h.starts_with("marder:field/")));
    }
    #[test] fn margins_and_places_of_ids() {
        let l = page("<style>p{margin:20px 0}</style><p>A</p><p id=x>B</p><p><a id=y>C</a></p>", 200.0);
        let line = 16.0 * 1.45;
        assert!((at(&l, "B").y - at(&l, "A").y - line - 20.0).abs() < 0.1);
        assert_eq!(l.anchors.iter().map(|a| a.0.as_str()).collect::<Vec<_>>(), ["x", "y"]);
        assert!((l.anchors[0].1 - at(&l, "B").y).abs() < 2.0);
        assert_eq!(page("<body style='background:#123456'>x", 100.0).background, Some(0x123456));
    }
    #[test] fn broken_and_large_pages_end() {
        for html in ["<table><td><table><td><ul><li><p>", "<div style='display:flex'><div style='display:grid'><div style='float:left'><img alt=x>", "<p style='float:left;width:9999px'>a</p>b",
            "<p style='position:absolute;bottom:-5px;width:1%'>", "<div style='display:grid;grid-template-columns:repeat(12,1fr);gap:500px'>a<p style='grid-column:12/span 12'>b</div>", "<table><td colspan=64>a<td rowspan=512>b<tr><tr><td>c</table>"] {
            for width in [40.0, 300.0, 3000.0] { let l = page(html, width); assert!(l.height.is_finite() && l.runs.iter().all(|r| r.x.is_finite() && r.y.is_finite()), "{html}"); }
        }
        let start = std::time::Instant::now();
        page(&"<div style='display:flex'>".repeat(120), 500.0);
        let l = page(&"<div class=a><p>Some words in a <a href=x>page</a> that is long</p><ul><li>One<li>Two</ul></div>".repeat(4000), 700.0);
        assert!(l.runs.len() > 40_000 && start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
    }
    #[test] fn boxes_cut_what_does_not_fit() {
        let l = page("<style>.a{height:24px;width:100px;overflow:hidden}</style><div class=a><p>One</p><p><a href=/x>Two</a></p></div><p><a href=/y>Next</a></p>", 400.0);
        let (two, next) = (at(&l, "Two"), at(&l, "Next"));
        assert!(two.clip == 1 && next.clip == 0 && next.y < two.y + 20.0, "{two:?} {next:?}");
        assert_eq!((l.clips[0].width, l.clips[0].height), (100.0, 24.0));
        assert_eq!(l.link_at(two.x + 2.0, two.y + 2.0).filter(|h| *h == "/x"), None);
        assert_eq!(l.link_at(next.x + 2.0, next.y + 2.0), Some("/y"));
        let mut pixels = vec![0; 400 * 200];
        let l = page("<div style='width:50px;height:20px;overflow:hidden'><div style='width:300px;height:90px;background:red'></div></div>", 400.0);
        l.paint(&mut crate::Canvas::new(&mut pixels, 400, 200, 0, 200), &Typeface::fallback(), 0, 0, |_, _, _, _| {});
        assert_eq!(pixels.iter().filter(|p| **p == 0xff0000).count(), 50 * 20);
    }
    #[test] fn positioned_boxes_cover_the_page() {
        let color = |html: &str| {
            let mut pixels = vec![0xffffff; 100 * 100];
            page(html, 100.0).paint(&mut crate::Canvas::new(&mut pixels, 100, 100, 0, 100), &Typeface::fallback(), 0, 0, |_, _, _, _| {});
            pixels[5 * 100 + 50]
        };
        let (a, b) = ("<div style='position:absolute;top:0;left:0;width:100px;height:50px;background:#ff0000", "<div style='height:50px;background:#00ff00");
        assert_eq!(color(&format!("{a}'></div>{b}'></div>")), 0xff0000);
        assert_eq!(color(&format!("{a};z-index:-1'></div>{b}'></div>")), 0x00ff00);
        assert_eq!(color(&format!("{a}'></div>{b};position:relative'></div>")), 0x00ff00);
        assert_eq!(color(&format!("{a};z-index:2'></div>{b};position:relative;z-index:1'></div>")), 0xff0000);
    }
    #[test] fn closed_parts_show_their_title() {
        let mut doc = marder_html::parse("<details><summary>Menu</summary><p>Inside</p></details><details open><summary>B</summary>Open</details>").unwrap();
        let show = |doc: &Document| layout_page(doc, Media { width: 400.0, ..Media::default() }, &Typeface::fallback(), &HashMap::new());
        let l = show(&doc);
        assert!(!l.runs.iter().any(|r| r.text == "Inside"));
        at(&l, "Open");
        let link = at(&l, "Menu").href.clone().unwrap();
        assert!(link.starts_with("marder:details/") && doc.toggle_details(&link));
        at(&show(&doc), "Inside");
        assert!(doc.toggle_details(&link) && !show(&doc).runs.iter().any(|r| r.text == "Inside"));
        // A page cannot name such an address itself
        assert_eq!(at(&show(&marder_html::parse("<a href='marder:details/1'>x</a>").unwrap()), "x").href, None);
    }
    #[test] fn buttons_hold_pictures_and_center_their_text() {
        let l = page("<style>body{margin:0}</style><form><button style='height:60px'><b>Go</b></button></form><div style='display:flex;align-items:center;height:100px'><p style='margin:0'>Mid</p><p style='margin:0;align-self:flex-end'>Low</p></div>", 400.0);
        let middle = |t: &str| at(&l, t).y + at(&l, t).size as f32 * 0.6;
        assert!((middle("Go") - 30.0).abs() < 3.0, "{}", middle("Go"));
        assert!(at(&l, "Go").href.as_deref().is_some_and(|h| h.starts_with("marder:field/")));
        let row = l.boxes[0].y + l.boxes[0].height;
        assert!((middle("Mid") - row - 50.0).abs() < 4.0, "{} {row}", middle("Mid"));
        assert!(at(&l, "Low").y > at(&l, "Mid").y + 25.0);
        let l = page("<div style='min-height:90px;display:flex;flex-direction:column;justify-content:center;background:red'><p style='margin:0'>X</p></div>", 400.0);
        assert!(l.boxes[0].height == 90.0 && (at(&l, "X").y - 36.0).abs() < 4.0);
        // Margins of boxes inside of each other are one
        let l = page("<style>p{margin:20px 0}</style><div style='margin:12px 0;background:red'><div><p>X</p></div></div><p>Y</p>", 400.0);
        assert_eq!((l.boxes[0].y, l.boxes[0].height), (20.0, 16.0 * 1.45));
        assert!((at(&l, "Y").y - at(&l, "X").y - 20.0 - 16.0 * 1.45).abs() < 0.1);
    }
    #[test] fn backgrounds_have_pictures() {
        let doc = marder_html::parse("<style>div{width:50px;height:20px;background:url(a.png) no-repeat 10px 5px}i{display:block;width:8px;height:8px;background:red;mask-image:url(a.png)}</style><div></div><i></i><p style='background:url(b.png)'>x</p>").unwrap();
        let images = HashMap::from([("a.png".to_owned(), (4, 4))]);
        let l = layout_page(&doc, Media { width: 100.0, ..Media::default() }, &Typeface::fallback(), &images);
        assert_eq!(l.wanted, ["b.png"]);
        let mut seen = Vec::new();
        let mut pixels = vec![0xffffff; 100 * 60];
        l.paint(&mut crate::Canvas::new(&mut pixels, 100, 60, 0, 60), &Typeface::fallback(), 0, 0, |i, c, x, y| seen.push((x, y, i.width, i.tint, c.clip_right)));
        // The picture is once in the box, the shape twice in both directions
        assert_eq!(seen, [(10, 5, 4.0, None, 50), (0, 20, 4.0, Some(0xff0000), 8), (4, 20, 4.0, Some(0xff0000), 8), (0, 24, 4.0, Some(0xff0000), 8), (4, 24, 4.0, Some(0xff0000), 8)]);
        assert!(!pixels[20 * 100..21 * 100].contains(&0xff0000));
    }
    #[test] fn contents_belong_to_the_element_around() {
        let l = page("<div style='display:flex'><section style='display:contents'><p style='margin:0'>A</p><p style='margin:0'>B</p></section></div>", 300.0);
        assert!(at(&l, "B").x > at(&l, "A").x && at(&l, "A").y == at(&l, "B").y);
    }
    #[test] fn own_boxes_have_text_and_end_floating() {
        let l = page("<style>li::before{content:'> '}.f{float:left;height:50px}.c{background:red}.c::after{content:'';display:table;clear:both}ul{list-style:none}</style><ul><li>One</li></ul><div class=c><p class=f>A</p><p style='margin:0'>B</p></div><p>C</p>", 300.0);
        assert!(at(&l, ">").x < at(&l, "One").x && at(&l, ">").y == at(&l, "One").y);
        assert!(l.boxes[0].height >= 50.0, "{:?}", l.boxes[0]);
        assert!(at(&l, "C").y > at(&l, "B").y + 50.0);
    }
}
