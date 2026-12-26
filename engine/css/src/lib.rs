//! A bounded CSS implementation for the Marder engine.
mod select;
mod sheet;
mod value;

use std::{borrow::Cow, cell::{Cell, RefCell}, collections::{hash_map::DefaultHasher, HashMap}, hash::{Hash, Hasher}, rc::Rc};
use sheet::{declarations, Declaration, Rule};
use value::{color, pixels, plain, split, Units};
pub use value::Media;

/// A gradient. Every stop has a place, None for between its neighbours, and a color.
#[derive(Clone, Debug, PartialEq)]
pub struct Shade { pub radial: bool, pub way: Way, pub stops: Vec<(Option<Width>, u32)> }
/// Where a gradient goes: degrees from the top, or to a side or corner of the box
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way { Angle(f32), Side(f32, f32) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Block, Inline, InlineBlock, Flex, Grid, Table, None,
    /// Only the content is there, the box itself is not
    Contents,
}
/// The size of a background picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit { Natural, Cover, Contain, Size(Option<Width>, Option<Width>) }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction { Row, Column }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align { Start, Center, End, SpaceBetween }
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Width { Pixels(f32), Percent(f32) }
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Track { Pixels(f32), Percent(f32), Fraction(f32), Auto }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position { Static, Relative, Absolute }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family { Sans, Serif, Mono }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlign { Left, Center, Right }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Float { None, Left, Right }

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edges { pub top: f32, pub right: f32, pub bottom: f32, pub left: f32 }

/// The largest margin or padding.
const MAX_SPACE: f32 = 512.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub display: Display, pub color: u32, pub background: Option<u32>,
    pub size: f32, pub family: Family, pub bold: bool, pub line_height: f32,
    pub margin: Edges, pub padding: Edges, pub border: f32, pub border_color: u32,
    pub width: Option<Width>, pub gap: f32, pub direction: Direction,
    pub justify: Align, pub align: Align,
    pub columns: [Track; 12], pub column_count: usize,
    pub row_gap: Option<f32>, pub column_gap: Option<f32>,
    pub position: Position, pub offsets: [Option<f32>; 4],
    pub max_width: Option<Width>, pub min_width: Option<Width>, pub height: Option<f32>,
    /// `margin-left: auto` and `margin-right: auto`
    pub auto_margins: [bool; 2],
    pub text_align: TextAlign, pub underline: bool, pub italic: bool, pub uppercase: bool,
    /// Spaces and line breaks stay as they are
    pub preformatted: bool, pub nowrap: bool,
    /// Inside of a list
    pub list: bool,
    pub radius: f32, pub float: Float, pub clear: bool,
    /// Widths of the borders when they are not the same on all sides: top, right, bottom, left
    pub borders: [f32; 4],
    pub flex_grow: f32, pub flex_wrap: bool, pub list_marker: bool,
    /// The width of a flex item begins with 0 and not with its content
    pub flex_from_zero: bool,
    /// Widths contain padding and border
    pub border_box: bool,
    /// The first column and how many of them, 0 for not given. 255 columns are all of them.
    pub grid_column: (u8, u8),
    /// The name of the area this element goes to, as a number
    pub grid_area: u32,
    /// The number for `Stylesheet::areas`
    pub grid_areas: u16,
    /// What does not fit into the box is not to be seen
    pub cut: bool,
    /// Rows and grids that stand in a line of text
    pub inline: bool,
    /// The number of the text for `Stylesheet::text`, 0 when there is no `content`
    pub content: u16,
    /// `z-index`
    pub level: i16,
    pub min_height: Option<f32>,
    /// The number of the background picture for `Stylesheet::picture`, 0 for none
    pub picture: u16,
    /// The number of the picture whose shape the background color has
    pub shape: u16,
    pub fit: Fit, pub tile: [bool; 2], pub spot: [Width; 2],
    /// The place of this element in its row when it differs from the others
    pub own_align: Option<Align>,
    /// Which of `offsets` are percent of the box around: top, right, bottom, left
    pub offset_parts: [bool; 4],
    /// The height in percent of the box around
    pub height_part: Option<f32>,
    pub max_height: Option<f32>,
    /// The width divided by the height
    pub ratio: Option<f32>,
    /// `object-fit`, `Fit::Natural` pulls a picture to the size of its box
    pub object: Fit,
    /// How much of what is behind the element is seen through it because of `opacity`, up to 255
    pub veil: u8,
    /// The number of the gradient for `Stylesheet::shade`, 0 for none
    pub shade: u16,
    /// `line-height` in points, it stays the same for letters of another size
    pub line_points: Option<f32>,
    /// The color of drawings that have none of their own
    pub fill: Option<u32>,
}
impl Default for Style {
    fn default() -> Self {
        Self { display: Display::Inline, color: 0xf2e9e3, background: None, size: 19.0,
            family: Family::Sans, bold: false, line_height: 1.45, margin: Edges::default(),
            padding: Edges::default(), border: 0.0, border_color: 0xf2e9e3,
            width: None, gap: 0.0, direction: Direction::Row, justify: Align::Start, align: Align::Start,
            columns: [Track::Fraction(1.0); 12], column_count: 0, row_gap: None, column_gap: None,
            position: Position::Static, offsets: [None; 4], max_width: None, min_width: None, height: None,
            auto_margins: [false; 2], text_align: TextAlign::Left, underline: false, italic: false, uppercase: false,
            preformatted: false, nowrap: false, list: false, radius: 0.0, float: Float::None, clear: false, borders: [0.0; 4],
            flex_grow: 0.0, flex_wrap: false, list_marker: true, flex_from_zero: false, border_box: false,
            grid_column: (0, 0), grid_area: 0, grid_areas: 0, cut: false, inline: false, content: 0, level: 0, min_height: None, picture: 0, shape: 0, fit: Fit::Natural, tile: [true; 2], spot: [Width::Percent(0.0); 2], own_align: None, offset_parts: [false; 4], height_part: None, max_height: None, ratio: None, object: Fit::Natural, veil: 0, shade: 0, line_points: None, fill: None }
    }
}
impl Style {
    /// A color of this element the way it is painted.
    pub fn ink(&self, color: u32) -> u32 { color & 0xffffff | (255 - (255 - (color >> 24)) * (255 - self.veil as u32) / 255) << 24 }
    /// The beginning for pages of the web. They expect dark letters of 16 pixels on white.
    pub fn page() -> Self { Self { color: 0x1a1a1a, border_color: 0x1a1a1a, size: 16.0, ..Self::default() } }

    /// What a child takes over from its parent.
    pub fn inherited(self) -> Self {
        Self { veil: self.veil, color: self.color, border_color: self.color, size: self.size, family: self.family, bold: self.bold,
            fill: self.fill, line_points: self.line_points, line_height: self.line_height, text_align: self.text_align, underline: self.underline, italic: self.italic,
            uppercase: self.uppercase, preformatted: self.preformatted, nowrap: self.nowrap, list: self.list, list_marker: self.list_marker,
            ..Self::default() }
    }
}

#[derive(Clone, Copy)]
pub struct Element<'a> { pub tag: &'a str, pub id: Option<&'a str>, pub class: Option<&'a str>, pub attrs: &'a [(String, String)] }

/// An element among the elements next to it.
#[derive(Clone, Copy)]
pub struct Place<'a> { pub siblings: &'a [Element<'a>], pub index: usize }
impl<'a> Place<'a> {
    pub fn alone(e: &'a Element<'a>) -> Self { Self { siblings: std::slice::from_ref(e), index: 0 } }
    pub fn element(&self) -> &'a Element<'a> { &self.siblings[self.index] }
}

/// A list of selectors to look for elements.
pub struct Query(Vec<select::Selector>);
impl Query {
    /// None is for a list with a mistake.
    pub fn parse(text: &str) -> Option<Self> {
        let list = split(text, Some(','));
        let all: Vec<_> = list.iter().filter_map(|s| select::Selector::parse(s)).collect();
        (!list.is_empty() && (!all.is_empty() || list.iter().any(|s| s.contains(':')))).then_some(Self(all))
    }
    /// The path leads from the root of the page to the element.
    pub fn matches(&self, path: &[Place<'_>]) -> bool { self.0.iter().any(|s| s.matches(path)) }
}

/// The declarations of a style attribute: name, value and whether it is important.
pub fn style_parts(text: &str) -> Vec<(String, String, bool)> { declarations(text).into_iter().map(|d| (d.name, d.value, d.important)).collect() }
/// Whether a media query fits the window.
pub fn media_fits(query: &str, media: Media) -> bool { sheet::applies(query, media) }

/// The rows of `grid-template-areas`, every name as a number.
pub type Areas = Rc<Vec<Vec<u32>>>;

fn number_of(name: &str) -> u32 {
    let mut hasher = DefaultHasher::new();
    name.hash(&mut hasher);
    (hasher.finish() as u32).max(1)
}

type Variables = Rc<Scope>;
/// The variables that begin at one element, and the ones from above.
#[derive(Default)]
struct Scope { own: HashMap<String, String>, above: Option<Variables> }
impl Scope {
    fn get(&self, name: &str) -> Option<&String> {
        let mut scope = Some(self);
        while let Some(s) = scope {
            if let Some(value) = s.own.get(name) { return Some(value); }
            scope = s.above.as_deref();
        }
        None
    }
}

/// The rules of one page. It remembers the styles of the elements it has seen by
/// their place in memory, so it must not live longer than the document.
#[derive(Default)]
pub struct Stylesheet {
    shades: RefCell<Vec<Rc<Shade>>>,
    rules: Vec<Rule>, media: Media,
    by_id: HashMap<String, Vec<u32>>, by_class: HashMap<String, Vec<u32>>, by_tag: HashMap<String, Vec<u32>>, by_attribute: HashMap<String, Vec<u32>>, others: Vec<u32>,
    root: Cell<Option<f32>>,
    variables: RefCell<Vec<(u64, Variables)>>,
    seen: RefCell<HashMap<u64, (Style, Style)>>,
    areas: RefCell<Vec<Areas>>,
    pictures: RefCell<Vec<Rc<str>>>,
    texts: RefCell<Vec<Rc<str>>>,
}

fn place(p: &Place<'_>, hasher: &mut impl Hasher) {
    let e = p.element();
    let of = |s: Option<&str>| s.map_or((0, 0), |s| (s.as_ptr() as usize, s.len()));
    (of(Some(e.tag)), of(e.id), of(e.class), p.index).hash(hasher);
}

impl Stylesheet {
    pub fn parse(sheets: &[String]) -> Self { Self::parse_for(sheets, Media::default()) }

    /// Reads the rules that apply to a window of this size.
    pub fn parse_for(sheets: &[String], media: Media) -> Self {
        let mut out = Self { rules: sheet::read(sheets, media), media, ..Self::default() };
        for (i, rule) in out.rules.iter().enumerate() {
            let last = rule.selector.last();
            let list = if let Some(id) = &last.id { out.by_id.entry(id.clone()).or_default() }
                else if let Some(class) = last.classes.first() { out.by_class.entry(class.clone()).or_default() }
                else if let Some(tag) = &last.tag { out.by_tag.entry(tag.clone()).or_default() }
                else if let Some(key) = last.attribute() { out.by_attribute.entry(key.to_owned()).or_default() }
                else { &mut out.others };
            list.push(i as u32);
        }
        out
    }

    /// Calls `use_rule` with every rule that fits the element.
    fn fitting<'a>(&'a self, path: &[Place<'_>], mut use_rule: impl FnMut(usize, &'a Rule)) {
        let Some(e) = path.last().map(Place::element) else { return; };
        let mut look = |list: Option<&'a Vec<u32>>| for &i in list.into_iter().flatten() {
            let rule = &self.rules[i as usize];
            if rule.selector.matches(path) { use_rule(i as usize, rule); }
        };
        look(Some(&self.others));
        look(self.by_tag.get(e.tag));
        if !self.by_attribute.is_empty() {
            for (i, (key, _)) in e.attrs.iter().enumerate() { if !e.attrs[..i].iter().any(|(k, _)| k == key) { look(self.by_attribute.get(key)); } }
        }
        if let Some(id) = e.id { look(self.by_id.get(id)); }
        let mut done: Vec<&str> = Vec::new();
        for class in e.class.unwrap_or("").split_ascii_whitespace().take(64) {
            if !done.contains(&class) { done.push(class); look(self.by_class.get(class)); }
        }
    }

    /// The variables of an element and of everything above it.
    fn variables(&self, path: &[Place<'_>], inline: &[Declaration]) -> Variables {
        let mut stack = self.variables.borrow_mut();
        let mut hasher = DefaultHasher::new();
        for depth in 0..path.len() {
            place(&path[depth], &mut hasher);
            let key = hasher.finish();
            let inline = if depth + 1 == path.len() { inline } else { &[] };
            if stack.get(depth).is_some_and(|(k, _)| *k == key) { continue; }
            stack.truncate(depth);
            let mut found = Vec::new();
            self.fitting(&path[..=depth], |order, rule| if rule.variables {
                for d in rule.declarations.iter().filter(|d| d.name.starts_with("--")) {
                    found.push(((d.important, false, rule.selector.weight, order), d));
                }
            });
            for d in inline.iter().filter(|d| d.name.starts_with("--")) { found.push(((d.important, true, (0, 0, 0), 0), d)); }
            let above = stack.last().map(|(_, v)| v.clone()).unwrap_or_default();
            let all = if found.is_empty() { above } else {
                found.sort_by_key(|(key, _)| *key);
                let mut all = Scope { own: HashMap::new(), above: Some(above) };
                for (_, d) in found {
                    // A variable that uses its own name means the one from above
                    let value = if d.value.contains("var(") { substitute(&d.value, &all) } else { None }.unwrap_or_else(|| d.value.clone());
                    if all.own.len() < 8192 { all.own.insert(d.name.clone(), value); }
                }
                Rc::new(all)
            };
            stack.push((key, all));
        }
        stack.last().map(|(_, v)| v.clone()).unwrap_or_default()
    }

    /// The style of an element without looking at the elements next to it.
    pub fn compute(&self, element: &Element<'_>, ancestors: &[Element<'_>], inline: Option<&str>, parent: Style) -> Style {
        let path: Vec<Place<'_>> = ancestors.iter().chain([element]).map(Place::alone).collect();
        self.compute_at(&path, inline, parent)
    }

    /// The box before or after the content of the element at the end of the path, with its text.
    pub fn own_box(&self, tag: &str, path: &[Place<'_>], parent: Style) -> Option<(Style, String)> {
        if !self.by_tag.contains_key(tag) { return None; }
        let attrs = path.last()?.element().attrs;
        let element = Element { tag, id: None, class: None, attrs: &[] };
        let mut path = path.to_vec();
        path.push(Place::alone(&element));
        let style = self.compute_at(&path, None, parent);
        let text = self.texts.borrow().get((style.content as usize).checked_sub(1)?).cloned()?;
        if style.display == Display::None { return None; }
        // A name between two marks stands for an attribute of the element
        let text = text.split('\u{1}').enumerate().map(|(i, part)| if i % 2 == 0 { part } else { attrs.iter().find(|(n, _)| n == part).map_or("", |(_, v)| v) }).collect();
        Some((style, text))
    }

    pub fn shade(&self, number: u16) -> Option<Rc<Shade>> { self.shades.borrow().get((number as usize).checked_sub(1)?).cloned() }
    /// The address of a background picture or a shape.
    pub fn picture(&self, number: u16) -> Option<Rc<str>> { self.pictures.borrow().get((number as usize).checked_sub(1)?).cloned() }
    pub fn areas(&self, style: &Style) -> Option<Areas> { self.areas.borrow().get((style.grid_areas as usize).checked_sub(1)?).cloned() }

    /// The style of the last element of the path that begins at the root of the page.
    pub fn compute_at(&self, path: &[Place<'_>], inline: Option<&str>, parent: Style) -> Style {
        let mut hasher = DefaultHasher::new();
        for p in path { place(p, &mut hasher); }
        inline.map(|s| (s.as_ptr() as usize, s.len())).hash(&mut hasher);
        let key = hasher.finish();
        if let Some((from, style)) = self.seen.borrow().get(&key) { if *from == parent { return *style; } }
        let style = self.fresh(path, inline, parent);
        self.seen.borrow_mut().insert(key, (parent, style));
        style
    }

    fn fresh(&self, path: &[Place<'_>], inline: Option<&str>, parent: Style) -> Style {
        let Some(element) = path.last().map(Place::element) else { return parent; };
        let inline = inline.filter(|s| s.len() <= 16_384).map(declarations).unwrap_or_default();
        let mut matching = Vec::new();
        self.fitting(path, |order, rule| for (index, d) in rule.declarations.iter().enumerate() {
            if !d.name.starts_with("--") && matching.len() < 8192 {
                matching.push(((d.important, false, rule.selector.weight, order, index), d.name.as_str(), Cow::Borrowed(d.value.as_str())));
            }
        });
        let own_variables = inline.iter().any(|d| d.name.starts_with("--"));
        for (index, d) in inline.iter().enumerate().filter(|(_, d)| !d.name.starts_with("--")) {
            matching.push(((d.important, true, (0, 0, 0), 0, index), d.name.as_str(), Cow::Borrowed(d.value.as_str())));
        }
        matching.sort_by_key(|m| m.0);
        if own_variables || matching.iter().any(|m| m.2.contains("var(")) {
            let variables = self.variables(path, &inline);
            matching.retain_mut(|(_, _, value)| {
                if !value.contains("var(") { return true; }
                match substitute(value, &variables) { Some(v) => { *value = Cow::Owned(v); true } None => false }
            });
        }
        let mut style = defaults(element.tag, parent);
        let first = style;
        let mut hidden = Hidden::default();
        let root = self.root.get().unwrap_or(parent.size);
        // Relative box lengths use the final font size regardless of declaration order.
        let mut set = Setter { media: self.media, root, parent, first, hidden: &mut hidden, areas: &self.areas, pictures: &self.pictures, texts: &self.texts, shades: &self.shades };
        for (_, name, value) in matching.iter().filter(|m| matches!(m.1, "font-size" | "font" | "color")) { set.apply(&mut style, name, value); }
        if path.len() == 1 && element.tag == "html" { self.root.set(Some(style.size)); set.root = style.size; }
        for (_, name, value) in matching.iter().filter(|m| !matches!(m.1, "font-size" | "color")) { set.apply(&mut style, name, value); }
        style.cut = hidden.cut;
        if let Some(n) = style.line_points { style.line_height = (n / style.size.max(1.0)).clamp(1.0, 12.0); }
        // A small part again and again is a pattern and not a gradient
        if matches!(style.fit, Fit::Size(Some(Width::Pixels(_)), _) | Fit::Size(_, Some(Width::Pixels(_)))) { style.shade = 0; }
        if hidden.letters {
            // The background is only inside of the letters
            let first = self.shade(style.shade).and_then(|s| s.stops.iter().map(|s| s.1).find(|c| c >> 24 < 128)).or(style.background);
            if let Some(c) = first { style.color = c; }
            (style.background, style.shade) = (None, 0);
        }
        if hidden.blurred { (style.background, style.picture, style.shade) = (None, 0, 0); }
        if hidden.is(&style) { style.display = Display::None; }
        style
    }
}

/// A color whose highest byte says how much is seen through it.
fn clear(color: u32, alpha: f32) -> u32 { color & 0xffffff | (((1.0 - alpha.clamp(0.0, 1.0)) * 255.0).round() as u32) << 24 }

/// Puts the values of variables into a text.
fn substitute(text: &str, variables: &Scope) -> Option<String> { expand(text, variables, 0, &mut 4096) }
/// `steps` ends variables that use each other again and again.
fn expand(text: &str, variables: &Scope, depth: usize, steps: &mut usize) -> Option<String> {
    *steps = steps.checked_sub(1)?;
    if depth > 16 { return None; }
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find("var(") {
        out.push_str(&rest[..i]);
        let inside = &rest[i + 4..];
        let mut open = 1;
        let end = inside.bytes().position(|c| { if c == b'(' { open += 1; } else if c == b')' { open -= 1; } open == 0 })?;
        let (name, other) = match inside[..end].split_once(',') { Some((n, o)) => (n.trim(), Some(o)), None => (inside[..end].trim(), None) };
        let value = match variables.get(name) {
            Some(v) if v != "initial" => expand(v, variables, depth + 1, steps).or_else(|| other.and_then(|o| expand(o, variables, depth + 1, steps))),
            _ => other.and_then(|o| expand(o, variables, depth + 1, steps)),
        }?;
        out.push_str(value.trim());
        if out.len() > 16_384 { return None; }
        rest = &inside[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

/// Signs that something is there but not to be seen, for example text for screen readers.
#[derive(Default)]
struct Hidden { invisible: bool, clear: bool, clipped: bool, cut: bool, small: [bool; 2], flat: bool, indented: bool, fixed: bool, moved: bool, blurred: bool, letters: bool }
impl Hidden {
    fn is(&self, s: &Style) -> bool {
        self.invisible || self.clear || self.clipped || (self.cut && (self.flat || self.indented || (self.small[0] && self.small[1])))
            // Menus wait beside the window until they are opened
            || (self.moved && (self.fixed || s.position == Position::Absolute))
            || s.offsets.iter().flatten().any(|n| *n < if self.fixed { -100.0 } else if s.position == Position::Absolute { -900.0 } else { f32::MIN })
    }
}

fn defaults(tag: &str, parent: Style) -> Style {
    let mut s = parent.inherited();
    let em = s.size;
    if matches!(tag, "html" | "body" | "div" | "p" | "section" | "article" | "header" | "footer" | "main" | "nav" | "aside" |
        "ul" | "ol" | "li" | "dl" | "dt" | "dd" | "menu" | "blockquote" | "pre" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "hgroup" |
        "figure" | "figcaption" | "address" | "form" | "fieldset" | "legend" | "hr" | "center" | "details" | "summary" | "search" |
        "noscript" | "caption" | "thead" | "tbody" | "tfoot" | "tr" | "td" | "th" | "frameset" | "optgroup" | "option") {
        s.display = Display::Block;
    }
    if matches!(tag, "head" | "title" | "script" | "style" | "template" | "meta" | "link" | "dialog" | "datalist" | "colgroup" | "col" |
        "iframe" | "audio" | "video" | "canvas" | "object" | "source" | "track" | "param" | "area" | "map" | "rp" | "base") {
        s.display = Display::None;
    }
    let bright = (s.color >> 16 & 255) + (s.color >> 8 & 255) + (s.color & 255) > 384;
    let space = |top: f32, bottom: f32| Edges { top, bottom, ..Edges::default() };
    match tag {
        "table" => { s.display = Display::Table; s.text_align = TextAlign::Left; }
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let (size, room) = match tag { "h1" => (2.0, 0.67), "h2" => (1.5, 0.83), "h3" => (1.17, 1.0), "h4" => (1.0, 1.33), "h5" => (0.83, 1.67), _ => (0.67, 2.33) };
            s.size = em * size;
            s.bold = true; s.line_height = s.line_height.min(1.3);
            s.margin = space(s.size * room, s.size * room);
        }
        "body" => s.margin = Edges { top: 8.0, right: 8.0, bottom: 8.0, left: 8.0 },
        "p" | "dl" => s.margin = space(em, em),
        // Lists inside of lists have no room around them
        "ul" | "ol" | "menu" => { if !parent.list { s.margin = space(em, em); } s.padding.left = 40.0; s.list = true; }
        "dd" => s.margin.left = 40.0,
        "blockquote" | "figure" => s.margin = Edges { top: em, right: 40.0, bottom: em, left: 40.0 },
        "button" | "input" | "select" | "textarea" => {
            let button = tag == "button";
            s.display = Display::InlineBlock;
            if !bright { s.color = 0x1a1a1a; s.size = 13.33; }
            (s.bold, s.italic, s.underline, s.uppercase, s.nowrap, s.preformatted) = (false, false, false, false, true, tag == "textarea");
            (s.family, s.line_height) = (Family::Sans, 1.3);
            s.background = Some(match (bright, button) { (true, _) => 0x59405a, (_, true) => 0xeceaf0, _ => 0xffffff });
            (s.border, s.border_color, s.radius) = (1.0, if bright { 0xb77c48 } else { 0xa9a4b0 }, 4.0);
            s.padding = Edges { top: 3.0, right: 6.0, bottom: 3.0, left: 6.0 };
            s.text_align = if button { TextAlign::Center } else { TextAlign::Left };
            s.border_box = matches!(tag, "button" | "select");
        }
        "hr" => { s.margin = space(em * 0.5, em * 0.5); s.borders = [1.0, 0.0, 0.0, 0.0]; s.height = Some(0.0); s.border_color = if bright { 0x8a7f80 } else { 0xb8b8b8 }; }
        "a" => { s.color = if bright { 0xffc46b } else { 0x0b57d0 }; s.underline = true; }
        "b" | "strong" => s.bold = true,
        "i" | "em" | "cite" | "var" | "dfn" | "address" => s.italic = true,
        "u" | "ins" => s.underline = true,
        "small" | "sub" | "sup" => s.size = em * 0.8,
        "big" => s.size = em * 1.2,
        "center" => s.text_align = TextAlign::Center,
        "caption" => s.text_align = TextAlign::Center,
        "mark" => { s.background = Some(0xffe066); s.color = 0x1a1a1a; }
        "td" | "th" => {
            s.padding = Edges { top: 4.0, right: 6.0, bottom: 4.0, left: 6.0 };
            if tag == "th" { s.bold = true; }
        }
        "code" | "kbd" | "samp" | "tt" => s.family = Family::Mono,
        "pre" => { s.family = Family::Mono; s.preformatted = true; s.margin = space(em, em); }
        _ => {}
    }
    s
}

/// The text of `content`. The name of an attribute stands between two marks.
fn content(value: &str) -> String {
    let mut out = String::new();
    // What follows a slash is only read aloud
    for part in split(split(value.trim(), Some('/')).first().copied().unwrap_or(""), None) {
        if let Some(inside) = part.strip_prefix(['"', '\'']) {
            let mut chars = inside.strip_suffix(['"', '\'']).unwrap_or(inside).chars().peekable();
            while let Some(c) = chars.next() {
                if c != '\\' { if c != '\u{1}' { out.push(c); } continue; }
                let Some(next) = chars.next() else { break; };
                let Some(mut n) = next.to_digit(16) else { if next != '\n' { out.push(next); } continue; };
                for _ in 0..5 { let Some(d) = chars.peek().and_then(|c| c.to_digit(16)) else { break; }; n = n * 16 + d; chars.next(); }
                if chars.peek().is_some_and(|c| c.is_whitespace()) { chars.next(); }
                // Private letters are symbols of a font that is not there
                if let Some(c) = char::from_u32(n).filter(|c| *c > '\u{1}' && !('\u{e000}'..='\u{f8ff}').contains(c)) { out.push(c); }
            }
        } else if let Some(name) = part.strip_prefix("attr(").and_then(|p| p.strip_suffix(')')) {
            out.push('\u{1}'); out.push_str(&name.split([',', ' ']).next().unwrap_or("").to_ascii_lowercase()); out.push('\u{1}');
        } else { match part { "open-quote" => out.push('\u{201c}'), "close-quote" => out.push('\u{201d}'), _ => {} } }
        if out.len() > 4096 { break; }
    }
    out
}

fn alignment(value: &str) -> Option<Align> {
    Some(match value.strip_prefix("safe ").unwrap_or(value) {
        "start" | "flex-start" | "self-start" | "left" | "normal" | "stretch" | "baseline" | "first baseline" => Align::Start,
        "center" => Align::Center,
        "end" | "flex-end" | "self-end" | "right" => Align::End,
        "space-between" | "space-around" | "space-evenly" => Align::SpaceBetween,
        _ => return None,
    })
}

fn family(value: &str) -> Family {
    for name in value.split(',') {
        let name = name.trim_matches([' ', '\'', '"']);
        if name.contains("mono") || matches!(name, "consolas" | "courier" | "courier new" | "menlo" | "monaco") { return Family::Mono; }
        if matches!(name, "serif" | "ui-serif" | "georgia" | "times" | "times new roman" | "garamond" | "palatino" | "cambria" | "linux libertine") { return Family::Serif; }
        if matches!(name, "sans-serif" | "ui-sans-serif" | "system-ui" | "arial" | "helvetica" | "helvetica neue" | "verdana" | "tahoma" | "roboto" | "segoe ui" | "inter" | "-apple-system") { return Family::Sans; }
    }
    Family::Sans
}

/// The columns of `grid-column: 2 / span 3` and its relatives.
fn lines(from: &str, to: &str) -> (u8, u8) {
    let span = |v: &str| v.strip_prefix("span").and_then(|n| n.trim().parse::<u8>().ok()).map(|n| n.clamp(1, 12));
    let line = |v: &str| v.parse::<i32>().ok();
    let start = line(from).filter(|n| (1..=12).contains(n)).map_or(0, |n| n as u8);
    if let Some(n) = span(from).or_else(|| span(to)) { return (start, n); }
    match line(to) {
        Some(n) if n < 0 => (start, 255),
        Some(n) if start > 0 && n > start as i32 => (start, (n - start as i32).min(12) as u8),
        _ => (start, u8::from(start > 0)),
    }
}

struct Setter<'a> { media: Media, root: f32, parent: Style, first: Style, hidden: &'a mut Hidden, areas: &'a RefCell<Vec<Areas>>, pictures: &'a RefCell<Vec<Rc<str>>>, texts: &'a RefCell<Vec<Rc<str>>>, shades: &'a RefCell<Vec<Rc<Shade>>> }

impl Setter<'_> {
    fn units(&self, em: f32, percent: Option<f32>) -> Units { Units { em, root: self.root, media: self.media, percent } }

    /// Percentages of the box above are not known here, the window is close enough for small distances.
    fn length(&self, v: &str, em: f32) -> Option<f32> { pixels(v, self.units(em, Some(self.media.width.min(1100.0)))) }

    /// Margins can be less than nothing. In percent of the page that would only work for a few old tricks.
    fn margin(&self, v: &str, em: f32) -> Option<f32> {
        if v == "auto" { return Some(0.0); }
        self.length(v, em).map(|n| n.clamp(if v.contains('%') { 0.0 } else { -10_000.0 }, MAX_SPACE))
    }
    fn space(&self, v: &str, em: f32) -> Option<f32> { if v == "auto" { Some(0.0) } else { self.length(v, em).map(|n| n.clamp(0.0, MAX_SPACE)) } }

    fn extent(&self, v: &str, em: f32) -> Option<Option<Width>> {
        if matches!(v, "auto" | "none" | "fit-content" | "max-content" | "min-content" | "-webkit-fill-available" | "stretch") { return Some(None); }
        let n = pixels(v, self.units(em, Some(self.media.width)))?;
        Some(Some(if v.contains('%') { Width::Percent((n / self.media.width * 100.0).clamp(0.0, 100.0)) } else { Width::Pixels(n.clamp(0.0, 8192.0)) }))
    }

    /// A color, None when it cannot be seen. The highest byte says how much of the background is seen through it.
    fn paint(&self, v: &str, s: &Style) -> Option<Option<u32>> {
        let (c, alpha) = color(v, s.color)?;
        Some((alpha > 0.03).then(|| clear(c, alpha)))
    }

    /// Sets one of `offsets`. Something moved out by all of its box is not to be seen.
    fn offset(&self, s: &mut Style, i: usize, v: &str, em: f32) {
        let part = v.strip_suffix('%').and_then(|n| n.parse::<f32>().ok());
        let n = match part { _ if v == "auto" => None, Some(n) if n <= -99.0 => Some(-4096.0), Some(n) => Some(n), None => match self.length(v, em) { Some(n) => Some(n), None => return } };
        s.offsets[i] = n.map(|n| n.clamp(-4096.0, 4096.0));
        s.offset_parts[i] = part.is_some_and(|n| n > -99.0);
    }

    fn size(&self, v: &str) -> Option<f32> {
        let em = self.parent.size;
        Some(match v {
            "xx-small" => self.root * 0.6, "x-small" => self.root * 0.75, "small" => self.root * 0.89, "medium" => self.root,
            "large" => self.root * 1.2, "x-large" => self.root * 1.5, "xx-large" => self.root * 2.0, "xxx-large" => self.root * 3.0,
            "smaller" => em / 1.2, "larger" => em * 1.2,
            _ => pixels(v, self.units(em, Some(em)))?,
        }.clamp(6.0, 120.0))
    }

    fn line_height(&self, v: &str, s: &Style) -> Option<f32> {
        if v == "normal" { return Some(1.3); }
        let units = self.units(s.size, Some(s.size));
        plain(v, units).filter(|n| *n > 0.0).or_else(|| pixels(v, units).map(|n| n / s.size)).map(|n| n.clamp(1.0, 12.0))
    }

    fn tracks(&self, value: &str, s: &Style) -> Option<([Track; 12], usize)> {
        let (mut tracks, mut count) = ([Track::Fraction(1.0); 12], 0);
        for part in split(value, None) {
            if part.starts_with('[') { continue; }
            let (times, inside) = match part.strip_prefix("repeat(").and_then(|p| p.strip_suffix(')')) {
                Some(p) => { let (n, inside) = p.split_once(',')?; (n.trim(), split(inside, None)) }
                None => ("1", vec![part]),
            };
            let list: Vec<Track> = inside.iter().filter(|p| !p.starts_with('[')).map(|p| self.track(p, s)).collect::<Option<_>>()?;
            if list.is_empty() { return None; }
            let times = if times.starts_with("auto-") {
                // As many columns as fit into a usual page
                let least = inside[0].strip_prefix("minmax(").and_then(|p| p.split(',').next()).unwrap_or(inside[0]);
                let least = self.length(least.trim(), s.size).unwrap_or(250.0).max(20.0);
                let gap = s.column_gap.unwrap_or(s.gap);
                (((self.media.width.min(1100.0) + gap) / (least + gap)) as usize).clamp(1, 12)
            } else { times.parse().ok()? };
            if times == 0 { return None; }
            for track in std::iter::repeat(list).take(times).flatten() {
                if count == tracks.len() { return None; }
                tracks[count] = track;
                count += 1;
            }
        }
        (count > 0).then_some((tracks, count))
    }

    fn track(&self, v: &str, s: &Style) -> Option<Track> {
        if let Some(n) = v.strip_suffix("fr") { return n.parse::<f32>().ok().filter(|n| *n > 0.0 && n.is_finite()).map(|n| Track::Fraction(n.min(100.0))); }
        if let Some(inside) = v.strip_prefix("minmax(").and_then(|v| v.strip_suffix(')')) {
            let (least, most) = inside.split_once(',')?;
            return match self.track(most.trim(), s)? { Track::Fraction(n) => Some(Track::Fraction(n)), other => self.track(least.trim(), s).filter(|t| !matches!(t, Track::Fraction(_))).or(Some(other)) };
        }
        if matches!(v, "auto" | "min-content" | "max-content") || v.starts_with("fit-content") { return Some(Track::Auto); }
        Some(match self.extent(v, s.size)?? { Width::Pixels(n) if n > 0.0 => Track::Pixels(n.min(4096.0)), Width::Percent(n) if n > 0.0 => Track::Percent(n), _ => return None })
    }

    fn sides(&self, v: &str, em: f32) -> Option<([f32; 4], [bool; 4])> {
        let parts = split(v, None);
        let n: Vec<f32> = parts.iter().map(|p| self.margin(p, em)).collect::<Option<_>>()?;
        let i = match n.len() { 1 => [0, 0, 0, 0], 2 => [0, 1, 0, 1], 3 => [0, 1, 2, 1], 4 => [0, 1, 2, 3], _ => return None };
        Some((i.map(|i| n[i]), i.map(|i| parts[i] == "auto")))
    }

    fn borders(s: &mut Style, borders: [f32; 4]) {
        let same = borders.iter().all(|b| *b == borders[0]);
        s.border = if same { borders[0] } else { 0.0 };
        s.borders = if same { [0.0; 4] } else { borders };
    }

    /// Takes one property over from another style, for `inherit`, `initial` and their relatives.
    fn copy(s: &mut Style, from: &Style, name: &str) {
        match name {
            "color" => s.color = from.color, "background-image" => { s.picture = from.picture; s.shade = from.shade; } "background" => { s.background = from.background; s.picture = from.picture; s.shade = from.shade; } "background-color" => s.background = from.background,
            "font-size" => s.size = from.size, "font-family" => s.family = from.family, "font-weight" => s.bold = from.bold,
            "font-style" => s.italic = from.italic, "line-height" => { s.line_height = from.line_height; s.line_points = from.line_points; }
            "font" => { s.size = from.size; s.family = from.family; s.bold = from.bold; s.italic = from.italic; s.line_height = from.line_height; }
            "text-align" => s.text_align = from.text_align, "text-decoration" | "text-decoration-line" => s.underline = from.underline,
            "text-transform" => s.uppercase = from.uppercase, "white-space" => { s.preformatted = from.preformatted; s.nowrap = from.nowrap; }
            "display" => s.display = from.display, "position" => s.position = from.position,
            "margin" => { s.margin = from.margin; s.auto_margins = from.auto_margins; } "padding" => s.padding = from.padding,
            "border" => { s.border = from.border; s.borders = from.borders; s.border_color = from.border_color; }
            "border-width" => { s.border = from.border; s.borders = from.borders; } "border-color" => s.border_color = from.border_color,
            "border-radius" => s.radius = from.radius, "width" => s.width = from.width, "max-width" => s.max_width = from.max_width,
            "min-width" => s.min_width = from.min_width, "min-height" => s.min_height = from.min_height, "height" => s.height = from.height, "float" => s.float = from.float,
            "list-style" | "list-style-type" => s.list_marker = from.list_marker,
            _ => {}
        }
    }

    /// Remembers the first address of a value and returns its number, 0 when there is none.
    fn address(&self, value: &str) -> u16 {
        let Some(start) = value.to_ascii_lowercase().find("url(").map(|i| i + 4) else { return 0; };
        let rest = value[start..].trim_start();
        let address = match rest.chars().next() {
            Some(q @ ('"' | '\'')) => rest[1..].split(q).next(),
            _ => rest.split(')').next().map(str::trim),
        }.unwrap_or("");
        if address.is_empty() || address.starts_with('#') || address.len() > if address.starts_with("data:") { 262_144 } else { 2048 } { return 0; }
        let mut all = self.pictures.borrow_mut();
        let i = all.iter().position(|a| **a == *address).unwrap_or_else(|| { all.push(address.into()); all.len() - 1 });
        if i < 60_000 { i as u16 + 1 } else { 0 }
    }
    /// Reads a gradient and returns its number, 0 when it cannot be painted.
    fn gradient(&self, v: &str, current: u32, em: f32) -> u16 {
        let Some((name, inside)) = v.split_once('(').and_then(|(n, r)| Some((n.trim_start_matches("-webkit-"), r.strip_suffix(')')?))) else { return 0; };
        if !matches!(name, "linear-gradient" | "radial-gradient") { return 0; }
        let mut shade = Shade { radial: name == "radial-gradient", way: Way::Angle(180.0), stops: Vec::new() };
        for (i, part) in split(inside, Some(',')).into_iter().enumerate() {
            let words = split(part.trim(), None);
            let Some(first) = words.first() else { continue; };
            if let Some((c, alpha)) = color(first, current) {
                let c = clear(c, alpha);
                let places: Vec<Width> = words[1..].iter().filter_map(|w| if let Some(n) = w.strip_suffix('%') { n.parse().ok().map(Width::Percent) } else { self.length(w, em).map(Width::Pixels) }).collect();
                if places.is_empty() { shade.stops.push((None, c)); }
                shade.stops.extend(places.into_iter().map(|p| (Some(p), c)));
            } else if i == 0 && !shade.radial {
                if *first == "to" {
                    let side = |a, b| words[1..].iter().find_map(|w| if *w == a { Some(-1.0) } else if *w == b { Some(1.0) } else { None }).unwrap_or(0.0);
                    shade.way = Way::Side(side("left", "right"), side("top", "bottom"));
                } else {
                    let turn = |end: &str, full: f32| first.strip_suffix(end).and_then(|n| n.parse::<f32>().ok()).map(|n| n * 360.0 / full);
                    if let Some(n) = turn("deg", 360.0).or(turn("grad", 400.0)).or(turn("rad", std::f32::consts::TAU)).or(turn("turn", 1.0)) { shade.way = Way::Angle(n); }
                }
            }
        }
        if shade.stops.len() < 2 || shade.stops.len() > 64 { return 0; }
        let mut all = self.shades.borrow_mut();
        let i = all.iter().position(|a| **a == shade).unwrap_or_else(|| { all.push(Rc::new(shade)); all.len() - 1 });
        if i < 60_000 { i as u16 + 1 } else { 0 }
    }
    fn fit(&self, v: &str, em: f32) -> Option<Fit> {
        let all = split(v, Some(','));
        let first = all.first()?.trim();
        Some(match first {
            "cover" => Fit::Cover, "contain" => Fit::Contain, "auto" | "auto auto" => Fit::Natural,
            _ => { let p = split(first, None); Fit::Size(self.extent(p.first()?, em)?, p.get(1).and_then(|p| self.extent(p, em)).flatten()) }
        })
    }
    fn spot(&self, v: &str, em: f32) -> Option<Width> {
        Some(match v { "left" | "top" => Width::Percent(0.0), "center" => Width::Percent(50.0), "right" | "bottom" => Width::Percent(100.0), "auto" => return None, _ => self.extent(v, em)?? })
    }
    /// Reads repeat, position and size, which can stand together.
    fn placing(&self, s: &mut Style, v: &str) {
        let Some(layer) = split(v, Some(',')).first().copied() else { return; };
        let parts = split(layer, Some('/'));
        if let Some(fit) = parts.get(1) {
            let size: Vec<&str> = split(fit, None).into_iter().filter(|p| matches!(*p, "cover" | "contain" | "auto") || p.starts_with(|c: char| c.is_ascii_digit() || c == '.')).take(2).collect();
            if let Some(fit) = self.fit(&size.join(" "), s.size) { s.fit = fit; }
            if fit.contains("no-repeat") { s.tile = [false; 2]; }
        }
        let mut spots = Vec::new();
        for word in parts.first().map(|p| split(p, None)).unwrap_or_default() {
            match word {
                "repeat" => s.tile = [true; 2], "no-repeat" => s.tile = [false; 2], "repeat-x" => s.tile = [true, false], "repeat-y" => s.tile = [false, true],
                _ => if let Some(w) = self.spot(word, s.size) { spots.push((word, w)); }
            }
        }
        match spots[..] {
            [("top" | "bottom", y)] => s.spot = [Width::Percent(50.0), y],
            [(_, x)] => s.spot = [x, Width::Percent(50.0)],
            [("top" | "bottom", y), (_, x)] | [(_, x), (_, y)] => s.spot = [x, y],
            [("left", _), (_, x), (_, _), (_, y)] => s.spot = [x, y],
            _ => {}
        }
    }

    fn apply(&mut self, s: &mut Style, name: &str, value: &str) {
        let v = value.trim().to_ascii_lowercase();
        let v = v.as_str();
        let em = s.size;
        match v {
            "inherit" => { Self::copy(s, &self.parent, name); return; }
            "initial" => { let base = Style { size: 16.0, color: if self.parent.color >> 8 & 255 > 128 { 0xf2e9e3 } else { 0 }, ..Style::default() }; Self::copy(s, &base, name); return; }
            "unset" => { Self::copy(s, &self.parent.inherited(), name); return; }
            "revert" | "revert-layer" => { let first = self.first; Self::copy(s, &first, name); return; }
            _ => {}
        }
        match name {
            "color" => if let Some((c, alpha)) = color(v, self.parent.color) { s.color = clear(c, alpha.max(0.2)); s.border_color = s.color; },
            "fill" => s.fill = color(v, s.color).filter(|c| c.1 > 0.03).map(|(c, alpha)| clear(c, alpha)),
            "background-color" => if let Some(c) = self.paint(v, s) { s.background = c; },
            "background" | "background-image" => {
                s.picture = self.address(value);
                if name == "background" { (s.fit, s.tile, s.spot) = (Fit::Natural, [true; 2], [Width::Percent(0.0); 2]); if s.picture > 0 { self.placing(s, v); } }
                let layer = split(v, Some(',')).last().copied().unwrap_or(v);
                let plain = split(layer, None).iter().find_map(|p| self.paint(p, s));
                s.shade = split(v, Some(',')).iter().flat_map(|l| split(l, None)).find(|p| p.contains("gradient(")).map_or(0, |p| self.gradient(p, s.color, em));
                if let Some(c) = plain { s.background = c; } else if name == "background" { s.background = None; }
            }
            "background-clip" | "-webkit-background-clip" => self.hidden.letters = v.contains("text"),
            "display" => { s.inline = matches!(v, "inline-flex" | "inline-grid"); match v {
                "block" | "flow-root" | "list-item" | "table-row" | "table-cell" | "table-caption" | "table-row-group" | "-webkit-box" => s.display = Display::Block,
                "inline" => s.display = Display::Inline,
                "contents" => s.display = Display::Contents,
                "inline-block" | "inline-table" => s.display = Display::InlineBlock,
                "flex" | "-webkit-flex" | "inline-flex" => s.display = Display::Flex,
                "grid" | "inline-grid" => s.display = Display::Grid,
                "table" => s.display = Display::Table,
                "none" => s.display = Display::None, _ => {}
            } }
            "visibility" => self.hidden.invisible = matches!(v, "hidden" | "collapse"),
            "opacity" => if let Ok(n) = v.trim_end_matches('%').parse::<f32>() {
                let n = if v.ends_with('%') { n / 100.0 } else { n };
                self.hidden.clear = n <= 0.01;
                s.veil = 255 - ((255 - self.parent.veil) as f32 * n.clamp(0.0, 1.0)).round() as u8;
            },
            // Nothing is left of the edges, so it would only be a wrong spot of color
            "filter" => self.hidden.blurred = v.split_once("blur(").and_then(|(_, r)| self.length(r.split_once(')')?.0.trim(), em)).is_some_and(|n| n >= 12.0),
            "clip" | "clip-path" => {
                let v: String = v.chars().filter(|c| !c.is_whitespace()).collect();
                self.hidden.clipped = matches!(v.as_str(), "rect(0,0,0,0)" | "rect(0000)" | "rect(1px,1px,1px,1px)" | "rect(1px1px1px1px)" | "rect(0px,0px,0px,0px)" | "inset(50%)" | "inset(100%)" | "circle(0)");
            }
            "overflow" | "overflow-x" | "overflow-y" => self.hidden.cut = matches!(v, "hidden" | "clip" | "hidden hidden"),
            "mask-image" | "-webkit-mask-image" | "mask" | "-webkit-mask" => {
                s.shape = self.address(value);
                if !name.ends_with("image") { self.placing(s, v); }
            }
            "background-size" | "mask-size" | "-webkit-mask-size" => if let Some(fit) = self.fit(v, em) { s.fit = fit; },
            "background-repeat" | "mask-repeat" | "-webkit-mask-repeat" => self.placing(s, v),
            "background-position" | "mask-position" | "-webkit-mask-position" => self.placing(s, v),
            "background-position-x" => if let Some(w) = self.spot(v, em) { s.spot[0] = w; },
            "background-position-y" => if let Some(w) = self.spot(v, em) { s.spot[1] = w; },
            "text-indent" => self.hidden.indented = self.length(v, em).is_some_and(|n| n.abs() > 900.0),
            "width" | "inline-size" => if let Some(n) = self.extent(v, em) { s.width = n; self.hidden.small[0] = matches!(n, Some(Width::Pixels(n)) if n <= 1.0); },
            "max-width" | "max-inline-size" => if let Some(n) = self.extent(v, em) { s.max_width = n; },
            "min-width" => if let Some(n) = self.extent(v, em) { s.min_width = n; },
            "height" | "block-size" => {
                let n = if v == "auto" || v.contains('%') { None } else { self.length(v, em).map(|n| n.clamp(0.0, 8192.0)) };
                s.height = n; s.height_part = v.strip_suffix('%').and_then(|n| n.parse::<f32>().ok()).filter(|n| (0.0..=1000.0).contains(n)); self.hidden.small[1] = n.is_some_and(|n| n <= 1.0); self.hidden.flat = n == Some(0.0);
            }
            "min-height" | "min-block-size" => s.min_height = if v.contains('%') { None } else { self.length(v, em).map(|n| n.clamp(0.0, 4096.0)).filter(|n| *n > 0.0) },
            "align-self" => s.own_align = if v == "auto" { None } else { alignment(v).filter(|a| *a != Align::SpaceBetween) },
            "max-height" => {
                let n = if v == "none" || v.contains('%') { None } else { self.length(v, em) };
                self.hidden.flat = n == Some(0.0);
                s.max_height = n.filter(|n| *n > 0.0);
            }
            // With `auto` in front pictures keep their own shape
            "aspect-ratio" => {
                let mut n = v.split('/').map(|n| n.trim().parse::<f32>().ok());
                s.ratio = match (n.next().flatten(), n.next()) { (Some(a), None) => Some(a), (Some(a), Some(Some(b))) if b > 0.0 => Some(a / b), _ => None }.filter(|n| (0.01..=100.0).contains(n));
            }
            "object-fit" => s.object = match v { "cover" => Fit::Cover, "contain" | "scale-down" => Fit::Contain, _ => Fit::Natural },
            // Fixed elements would cover the page, so they stay at their place in it
            "content" => {
                s.content = 0;
                if !matches!(v, "none" | "normal") {
                    let text = content(value);
                    let mut all = self.texts.borrow_mut();
                    let i = all.iter().position(|a| **a == *text).unwrap_or_else(|| { all.push(text.into()); all.len() - 1 });
                    if i < 60_000 { s.content = i as u16 + 1; }
                }
            }
            "z-index" => s.level = v.parse::<f32>().map_or(0, |n| n.clamp(-30_000.0, 30_000.0) as i16),
            "transform" | "translate" => {
                let inner = if name == "translate" { Some(v) } else { v.split_once("translate").and_then(|(_, r)| r.split_once('(')).and_then(|(_, r)| r.split_once(')')).map(|(r, _)| r) };
                self.hidden.moved = inner.is_some_and(|r| r.split([',', ' ']).any(|n| n.trim().strip_suffix('%').and_then(|n| n.parse::<f32>().ok()).is_some_and(|n| n.abs() >= 100.0)));
            }
            "position" => { self.hidden.fixed = v == "fixed"; match v { "static" | "fixed" | "sticky" | "-webkit-sticky" => s.position = Position::Static, "relative" => s.position = Position::Relative, "absolute" => s.position = Position::Absolute, _ => {} } }
            "top" | "right" | "bottom" | "left" => {
                let i = match name { "top" => 0, "right" => 1, "bottom" => 2, _ => 3 };
                self.offset(s, i, v, em);
            }
            "inset" => for (i, n) in split(v, None).iter().zip([[0, 1, 2, 3], [1, 3, 9, 9], [2, 9, 9, 9], [3, 9, 9, 9]]).flat_map(|(n, to)| to.map(|i| (i, *n))) {
                if i < 4 { self.offset(s, i, n, em); }
            },
            "gap" | "grid-gap" => {
                let n: Vec<f32> = split(v, None).iter().filter_map(|p| self.space(p, em)).collect();
                match n[..] { [a] => { s.gap = a; s.row_gap = None; s.column_gap = None; } [a, b] => { s.gap = b; s.row_gap = Some(a); s.column_gap = Some(b); } _ => {} }
            }
            "column-gap" | "grid-column-gap" => if let Some(n) = self.space(v, em) { s.column_gap = Some(n); },
            "row-gap" | "grid-row-gap" => if let Some(n) = self.space(v, em) { s.row_gap = Some(n); },
            "grid-template-columns" => if v == "none" { s.column_count = 0; } else if let Some((tracks, count)) = self.tracks(v, s) { s.columns = tracks; s.column_count = count; },
            "flex-direction" | "flex-flow" => for part in split(v, None) { match part {
                "row" | "row-reverse" => s.direction = Direction::Row, "column" | "column-reverse" => s.direction = Direction::Column,
                "wrap" | "wrap-reverse" => s.flex_wrap = true, "nowrap" => s.flex_wrap = false, _ => {}
            } },
            "flex-wrap" => s.flex_wrap = v.starts_with("wrap"),
            "flex-grow" => if let Ok(n) = v.parse::<f32>() { if n.is_finite() { s.flex_grow = n.clamp(0.0, 1000.0); } },
            "flex" => {
                let parts = split(v, None);
                s.flex_from_zero = !matches!(v, "none" | "auto" | "initial") && parts.last().is_some_and(|p| p.trim_end_matches(['p', 'x', '%']).parse::<f32>().is_ok_and(|n| n == 0.0 || parts.len() < 3));
                s.flex_grow = match v { "none" => 0.0, "auto" => 1.0, _ => parts[0].parse::<f32>().ok().filter(|n| n.is_finite()).map_or(1.0, |n| n.clamp(0.0, 1000.0)) };
                if parts.len() > 1 { if let Some(Some(Some(w))) = parts.last().map(|p| self.extent(p, em)) { if !matches!(w, Width::Percent(n) | Width::Pixels(n) if n == 0.0) && parts.last().is_some_and(|p| p.parse::<f32>().is_err()) { s.width = Some(w); } } }
            }
            "flex-basis" => if let Some(n) = self.extent(v, em) {
                s.flex_from_zero = matches!(n, Some(Width::Pixels(n) | Width::Percent(n)) if n == 0.0);
                if !s.flex_from_zero && n.is_some() { s.width = n; }
            },
            "justify-content" => if let Some(a) = alignment(v) { s.justify = a; },
            "align-items" => if let Some(a) = alignment(v).filter(|a| *a != Align::SpaceBetween) { s.align = a; },
            "place-items" => if let Some(a) = alignment(split(v, None).first().unwrap_or(&"")) { s.align = a; },
            "box-sizing" => s.border_box = v == "border-box",
            "grid-template-areas" | "grid-template" | "grid" => {
                let whole = value.replace('\'', "\"");
                let rows: Vec<Vec<u32>> = whole.split('"').skip(1).step_by(2).take(64)
                    .map(|row| row.split_whitespace().take(12).map(|n| if n.starts_with('.') { 0 } else { number_of(n) }).collect()).collect();
                if !rows.is_empty() {
                    let mut all = self.areas.borrow_mut();
                    let i = all.iter().position(|a| **a == rows).unwrap_or_else(|| { all.push(Rc::new(rows)); all.len() - 1 });
                    if i < 60_000 { s.grid_areas = i as u16 + 1; }
                } else if v == "none" { s.grid_areas = 0; }
                if name != "grid-template-areas" { if let Some(c) = split(v, Some('/')).get(1) { self.apply(s, "grid-template-columns", c); } }
            }
            "grid-area" if !v.contains('/') => s.grid_area = if v == "auto" || v.parse::<i32>().is_ok() { 0 } else { number_of(value.trim()) },
            "grid-column" | "grid-area" => {
                let parts = split(v, Some('/'));
                let pick = if name == "grid-area" { [parts.get(1), parts.get(3)] } else { [parts.first(), parts.get(1)] };
                s.grid_column = lines(pick[0].copied().unwrap_or("auto"), pick[1].copied().unwrap_or("auto"));
            }
            "grid-column-start" => s.grid_column = lines(v, "auto"),
            "float" => s.float = match v { "left" | "inline-start" => Float::Left, "right" | "inline-end" => Float::Right, _ => Float::None },
            "clear" => s.clear = v != "none",
            "font-size" => if let Some(n) = self.size(v) { s.size = n; },
            "font-family" => s.family = family(v),
            "font-weight" => s.bold = match v { "bold" | "bolder" => true, "normal" | "lighter" => false, _ => v.parse::<f32>().map_or(s.bold, |n| n >= 600.0) },
            "font-style" => s.italic = v.starts_with("italic") || v.starts_with("oblique"),
            "line-height" => if let Some(n) = self.line_height(v, s) { s.line_height = n; s.line_points = if v == "normal" || v.parse::<f32>().is_ok() { None } else { Some(n * s.size) }; },
            "font" => {
                let parts = split(v, None);
                let Some(at) = parts.iter().position(|p| self.size(p.split('/').next().unwrap_or("")).is_some() && p.parse::<f32>().is_err()) else { return; };
                s.size = self.size(parts[at].split('/').next().unwrap_or("")).unwrap_or(s.size);
                s.line_height = parts[at].split_once('/').and_then(|(_, l)| self.line_height(l, s)).unwrap_or(1.3);
                s.line_points = None;
                s.bold = parts[..at].iter().any(|p| matches!(*p, "bold" | "bolder") || p.parse::<f32>().is_ok_and(|n| n >= 600.0));
                s.italic = parts[..at].iter().any(|p| matches!(*p, "italic" | "oblique"));
                s.family = family(&parts[at + 1..].join(" "));
            }
            "text-align" => s.text_align = match v { "center" | "-webkit-center" => TextAlign::Center, "right" | "end" => TextAlign::Right, _ => TextAlign::Left },
            "text-decoration" | "text-decoration-line" => s.underline = v.contains("underline"),
            "text-transform" => s.uppercase = v == "uppercase",
            "white-space" => { s.preformatted = matches!(v, "pre" | "pre-wrap" | "break-spaces" | "pre-line"); s.nowrap = matches!(v, "nowrap" | "pre"); }
            "list-style" | "list-style-type" => s.list_marker = !split(v, None).contains(&"none"),
            "margin" => if let Some((n, auto)) = self.sides(v, em) { s.margin = Edges { top: n[0], right: n[1], bottom: n[2], left: n[3] }; s.auto_margins = [auto[3], auto[1]]; },
            "padding" => if let Some(n) = self.sides(v, em).map(|n| n.0.map(|n| n.max(0.0))) { s.padding = Edges { top: n[0], right: n[1], bottom: n[2], left: n[3] }; },
            "margin-inline" | "margin-block" | "padding-inline" | "padding-block" => {
                let parts = split(v, None);
                let (Some(first), Some(last)) = (parts.first(), parts.last()) else { return; };
                let (kind, across) = (name.split('-').next().unwrap_or(""), name.ends_with("inline"));
                self.apply(s, &format!("{kind}-{}", if across { "left" } else { "top" }), first);
                self.apply(s, &format!("{kind}-{}", if across { "right" } else { "bottom" }), last);
            }
            _ if name.starts_with("margin-") || name.starts_with("padding-") => {
                let margin = name.starts_with("margin");
                let Some(n) = (if margin { self.margin(v, em) } else { self.space(v, em) }) else { return; };
                let e = if margin { &mut s.margin } else { &mut s.padding };
                match name.split_once('-').map_or("", |n| n.1) {
                    "top" | "block-start" => e.top = n, "bottom" | "block-end" => e.bottom = n,
                    "right" | "inline-end" => { e.right = n; if margin { s.auto_margins[1] = v == "auto"; } }
                    "left" | "inline-start" => { e.left = n; if margin { s.auto_margins[0] = v == "auto"; } }
                    _ => {}
                }
            }
            "border-radius" => if let Some(n) = split(v, None).first().and_then(|p| if p.ends_with('%') { Some(999.0) } else { self.length(p, em) }) { s.radius = n.clamp(0.0, 999.0); },
            "border-width" => if let Some((n, _)) = self.sides(v, em) { Self::borders(s, n.map(|n| n.clamp(0.0, 16.0))); },
            "border-color" => if let Some(Some(c)) = split(v, None).iter().find_map(|p| self.paint(p, s)) { s.border_color = c; } else if v == "transparent" { Self::borders(s, [0.0; 4]); },
            "border-style" => if matches!(v, "none" | "hidden") { Self::borders(s, [0.0; 4]); },
            "border" | "border-top" | "border-right" | "border-bottom" | "border-left" => {
                let (mut width, mut line, mut seen, mut paint) = (None, false, true, None);
                for part in split(v, None) {
                    match part {
                        "none" | "hidden" => line = false,
                        "solid" | "dashed" | "dotted" | "double" | "groove" | "ridge" | "inset" | "outset" => line = true,
                        "thin" => width = Some(1.0), "medium" => width = Some(2.0), "thick" => width = Some(4.0),
                        _ => if let Some(n) = self.length(part, em) { width = Some(n.clamp(0.0, 16.0)); }
                            else if let Some(c) = self.paint(part, s) { seen = c.is_some(); paint = c; }
                    }
                }
                let width = if line && seen { width.unwrap_or(1.0) } else { 0.0 };
                if width > 0.0 { s.border_color = paint.unwrap_or(s.color); }
                let mut all = if s.border > 0.0 { [s.border; 4] } else { s.borders };
                match name { "border-top" => all[0] = width, "border-right" => all[1] = width, "border-bottom" => all[2] = width, "border-left" => all[3] = width, _ => all = [width; 4] }
                Self::borders(s, all);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn e<'a>(tag: &'a str, id: Option<&'a str>, class: Option<&'a str>) -> Element<'a> { Element { tag, id, class, attrs: &[] } }
    #[test] fn cascade_and_inheritance() {
        let sheet = Stylesheet::parse(&["p { color: red } .note { color: blue } #a { color: green !important }".into()]);
        let p = sheet.compute(&e("p", Some("a"), Some("note")), &[], Some("color: white"), Style::default());
        assert_eq!(p.color, 0x008000);
        let child = sheet.compute(&e("span", None, None), &[], None, p);
        assert_eq!(child.color, p.color);
        assert_eq!(child.margin, Edges::default());
    }
    #[test] fn descendants_and_boxes() {
        let sheet = Stylesheet::parse(&["section .note { padding: 2px 4px; border: 2px solid #abc; background: rgb(1,2,3) }".into()]);
        let p = sheet.compute(&e("p", None, Some("note")), &[e("section", None, None)], None, Style::default());
        assert_eq!(p.padding.left, 4.0);
        assert_eq!(p.border_color, 0xaabbcc);
        assert_eq!(p.background, Some(0x010203));
        assert_eq!(sheet.compute(&e("p", None, Some("note")), &[], None, Style::default()).border, 0.0);
    }
    #[test] fn invalid_and_bounded_values() {
        let sheet = Stylesheet::parse(&["p { font-size: NaN; padding: 99999px; color: #zzq }".into()]);
        let p = sheet.compute(&e("p", None, None), &[], None, Style::default());
        assert_eq!(p.size, 19.0);
        assert_eq!(p.padding.left, 512.0);
    }
    #[test] fn relative_spacing_uses_computed_font_size() {
        let sheet = Stylesheet::parse(&["p { padding: 1em; font-size: 30px; color: red }".into()]);
        let p = sheet.compute(&e("p", None, None), &[], None, Style::default());
        assert_eq!(p.padding.left, 30.0);
        let child = sheet.compute(&e("span", None, None), &[], Some("color: inherit; font-size: inherit"), p);
        assert_eq!(child.color, 0xff0000);
        assert_eq!(child.size, 30.0);
    }
    fn style(css: &str, tag: &str, class: &str) -> Style { Stylesheet::parse(&[css.into()]).compute(&e(tag, None, Some(class)), &[], None, Style::page()) }
    #[test] fn lines_in_points_keep_their_height() {
        let sheet = Stylesheet::parse(&["div{line-height:64px} p{font-size:32px} b{line-height:2}".to_owned()]);
        let e = |tag| Element { tag, id: None, class: None, attrs: &[] };
        let div = sheet.compute(&e("div"), &[], None, Style::page());
        let p = sheet.compute(&e("p"), &[e("div")], None, div);
        assert_eq!((div.line_height, p.line_height, sheet.compute(&e("b"), &[e("div")], None, div).line_height), (4.0, 2.0, 2.0));
    }
    #[test] fn opacity_reaches_what_is_inside() {
        let sheet = Stylesheet::parse(&["div{opacity:.5;color:#fff} p{opacity:50%;color:rgba(255,0,0,.5)} i{filter:blur(40px);background:red}".to_owned()]);
        let e = |tag| Element { tag, id: None, class: None, attrs: &[] };
        let div = sheet.compute(&e("div"), &[], None, Style::page());
        let p = sheet.compute(&e("p"), &[e("div")], None, div);
        assert_eq!((div.veil, p.veil, div.ink(div.color) >> 24, p.color), (127, 191, 127, 0x80ff0000));
        assert_eq!(sheet.compute(&e("i"), &[], None, Style::page()).background, None);
    }
    #[test] fn variables_inherit_and_fall_back() {
        let sheet = Stylesheet::parse(&[":root{--main:#123456;--pad:4px} .dark{--main:#abcdef} p{color:var(--main);padding:calc(var(--pad)*2) var(--none,3px);width:var(--none)}".into()]);
        let html = || e("html", None, None);
        let p = sheet.compute(&e("p", None, None), &[html()], None, Style::page());
        assert_eq!((p.color, p.padding.top, p.padding.left, p.width), (0x123456, 8.0, 3.0, None));
        assert_eq!(sheet.compute(&e("p", None, None), &[html(), e("div", None, Some("dark"))], None, Style::page()).color, 0xabcdef);
        assert_eq!(sheet.compute(&e("p", None, None), &[html()], Some("--main: red"), Style::page()).color, 0xff0000);
        style("p{--a:var(--b);--b:var(--a);color:var(--a)}", "p", "");
    }
    #[test] fn shorthands() {
        let s = style("p{font:italic bold 20px/1.5 Georgia,serif;margin:1em auto;border-bottom:2px dashed red;flex:1;border-radius:50%}", "p", "");
        assert!(s.italic && s.bold);
        assert_eq!((s.size, s.line_height, s.family), (20.0, 1.5, Family::Serif));
        assert_eq!((s.margin.top, s.margin.left, s.auto_margins), (20.0, 0.0, [true, true]));
        assert_eq!((s.border, s.borders, s.border_color), (0.0, [0.0, 0.0, 2.0, 0.0], 0xff0000));
        assert_eq!((s.flex_grow, s.radius), (1.0, 999.0));
        assert_eq!(style("p{background:url(x.png) no-repeat #eee}", "p", "").background, Some(0xeeeeee));
        let sheet = Stylesheet::parse(&["p{background:linear-gradient(to right, #111 10%, rgba(2,2,2,0) 20px, red),#eee} b{background:linear-gradient(.25turn,#123456,red);-webkit-background-clip:text;color:transparent}".to_owned()]);
        let e = |tag| Element { tag, id: None, class: None, attrs: &[] };
        let p = sheet.compute(&e("p"), &[], None, Style::page());
        assert_eq!((p.background, sheet.shade(p.shade).unwrap().as_ref()), (Some(0xeeeeee), &Shade { radial: false, way: Way::Side(1.0, 0.0), stops: vec![(Some(Width::Percent(10.0)), 0x111111), (Some(Width::Pixels(20.0)), 0xff020202), (None, 0xff0000)] }));
        let b = sheet.compute(&e("b"), &[], None, Style::page());
        assert_eq!((b.color, b.background, b.shade), (0x123456, None, 0));
        assert_eq!(style("p{background:rgba(0,0,0,.5)}", "p", "").background, Some(0x80000000));
        assert_eq!(style("p{max-width:calc(100% - 110px);width:50%}", "p", "").max_width, Some(Width::Percent(90.0)));
    }
    #[test] fn rem_uses_the_size_of_the_page() {
        let sheet = Stylesheet::parse(&["html{font-size:62.5%} p{font-size:1.6rem;padding:1rem}".into()]);
        let html = sheet.compute(&e("html", None, None), &[], None, Style::page());
        let p = sheet.compute(&e("p", None, None), &[e("html", None, None)], None, html);
        assert_eq!((html.size, p.size, p.padding.left), (10.0, 16.0, 10.0));
    }
    #[test] fn grids() {
        let s = style("p{gap:10px 20px;grid-template-columns:[a] 100px minmax(0,2fr) auto}", "p", "");
        assert_eq!((s.column_count, s.row_gap, s.column_gap), (3, Some(10.0), Some(20.0)));
        assert_eq!(s.columns[..3], [Track::Pixels(100.0), Track::Fraction(2.0), Track::Auto]);
        assert_eq!(style("p{grid-template-columns:repeat(auto-fill,minmax(250px,1fr))}", "p", "").column_count, 4);
        assert_eq!(style("p{grid-template-columns:repeat(13,1fr)}", "p", "").column_count, 0);
    }
    #[test] fn grid_places() {
        assert_eq!([lines("1", "3"), lines("span 2", "auto"), lines("1", "-1"), lines("2", "auto"), lines("auto", "auto"), lines("2", "span 3")], [(1, 2), (0, 2), (1, 255), (2, 1), (0, 0), (2, 3)]);
        let sheet = Stylesheet::parse(&["p{grid-template:'top top' auto 'Side main' 1fr / 100px 1fr} b{grid-area:Side}".into()]);
        let p = sheet.compute(&e("p", None, None), &[], None, Style::page());
        let b = sheet.compute(&e("b", None, None), &[e("p", None, None)], None, p);
        let areas = sheet.areas(&p).unwrap();
        assert_eq!((p.column_count, areas.len(), areas[1][0]), (2, 2, b.grid_area));
        assert!(style("p{flex:1}", "p", "").flex_from_zero && !style("p{flex:1 1 auto}", "p", "").flex_from_zero && style("p{flex:1 0 0%}", "p", "").flex_from_zero);
    }
    #[test] fn hostile_styles_come_to_an_end() {
        let start = std::time::Instant::now();
        let mut nested = String::new();
        for _ in 0..6 { nested.push_str(&format!("{}{{", "&".repeat(1000))); }
        let names: Vec<char> = ('a'..='n').collect();
        let mut chain: String = names.windows(2).map(|n| format!("--{}:{};", n[0], format!("var(--{})", n[1]).repeat(10))).collect();
        chain.push_str("--n:;color:var(--a)");
        Stylesheet::parse(&[format!("a{{{nested}top:0{}", "}".repeat(7)), format!("p{{{chain}}}")]);
        let variables = Scope { own: names.windows(2).map(|n| (format!("--{}", n[0]), format!("var(--{})", n[1]).repeat(10))).chain([("--n".to_owned(), String::new())]).collect(), above: None };
        assert_eq!(substitute("var(--a)", &variables), None);
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
    }
    #[test] fn invisible_things_are_left_out() {
        for css in ["position:absolute;width:1px;height:1px;overflow:hidden", "visibility:hidden", "opacity:0", "clip:rect(0 0 0 0)", "position:absolute;left:-9999px", "max-height:0;overflow:hidden", "display:none", "position:fixed;left:-300px", "position:fixed;transform:translateX(-100%)", "position:absolute;transform:translate3d(0,100%,0)", "position:absolute;right:-100%"] {
            assert_eq!(style(&format!("p{{{css}}}"), "p", "").display, Display::None, "{css}");
        }
        for css in ["width:1px;height:1px", "opacity:.5", "max-height:0", "position:fixed;top:0", "transform:translate(100%)", "position:absolute;transform:translate(-50%,-50%)", "position:absolute;transform:translate(100%);transform:none"] { assert_eq!(style(&format!("p{{{css}}}"), "p", "").display, Display::Block, "{css}"); }
    }
    #[test] fn symbols_are_not_boxes() {
        let p = style("p{background:red;mask-image:url(a.svg)}", "p", "");
        assert!(p.background == Some(0xff0000) && p.shape == 1 && p.picture == 0);
        assert_eq!(style("p{background:red;mask-image:none}", "p", "").background, Some(0xff0000));
    }
    #[test] fn wide_keywords() {
        let s = style("p{color:red;margin:9px} p.a{color:inherit;margin:revert} h1{all:unset;font-weight:initial}", "p", "a");
        assert_eq!((s.color, s.margin), (Style::page().color, defaults("p", Style::page()).margin));
        assert!(!style("h1{font-weight:initial}", "h1", "").bold);
    }
    #[test] fn a_large_sheet_is_fast() {
        let css: String = (0..20_000).map(|i| format!(".c{i} .d{i}{{color:#123;padding:{}px}}", i % 9)).collect();
        let start = std::time::Instant::now();
        let sheet = Stylesheet::parse(&[css]);
        for i in 0..20_000 { let class = format!("d{i} x"); sheet.compute(&e("div", None, Some(&class)), &[e("div", None, Some("c5"))], None, Style::page()); }
        assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    }
    #[test] fn background_pictures() {
        let sheet = Stylesheet::parse(&["p{background:#fff url('Img/A.png') no-repeat center/cover}q{background-image:url(B.svg);background-size:20px;background-position:right 5px;background-repeat:repeat-x}i{background:url(A.png) red;background:none}b{background:url()}".into()]);
        let get = |tag| sheet.compute(&e(tag, None, None), &[], None, Style::page());
        let p = get("p");
        assert_eq!((sheet.picture(p.picture).as_deref(), p.background, p.fit, p.tile, p.spot), (Some("Img/A.png"), Some(0xffffff), Fit::Cover, [false; 2], [Width::Percent(50.0); 2]));
        let q = get("q");
        assert_eq!((sheet.picture(q.picture).as_deref(), q.fit, q.tile, q.spot), (Some("B.svg"), Fit::Size(Some(Width::Pixels(20.0)), None), [true, false], [Width::Percent(100.0), Width::Pixels(5.0)]));
        assert_eq!((get("i").picture, get("b").picture), (0, 0));
    }
    #[test] fn boxes_before_and_after_the_content() {
        let sheet = Stylesheet::parse(&["p::before{content:'a\\201C b' attr(data-x);color:red}p:after{content:none}* {margin:9px}.c>i:first-child::after{content:\"\\f101\"}*,::before{padding:3px}q::before{color:red}".into()]);
        let attrs = [("data-x".to_owned(), "!".to_owned())];
        let p = Element { tag: "p", id: None, class: None, attrs: &attrs };
        let (s, text) = sheet.own_box("::before", &[Place::alone(&p)], Style::page()).unwrap();
        assert_eq!((text.as_str(), s.color, s.margin.left, s.padding.left), ("a\u{201c}b!", 0xff0000, 0.0, 3.0));
        assert!(sheet.own_box("::after", &[Place::alone(&p)], Style::page()).is_none());
        let (div, i, q) = (e("div", None, Some("c")), e("i", None, None), e("q", None, None));
        assert_eq!(sheet.own_box("::after", &[Place::alone(&div), Place::alone(&i)], Style::page()).unwrap().1, "");
        assert!(sheet.own_box("::before", &[Place::alone(&q)], Style::page()).is_none());
    }
}
