//! A bounded CSS subset for the Marder engine.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display { Block, Inline, Flex, Grid, Table, None }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction { Row, Column }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align { Start, Center, End, SpaceBetween }
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Width { Pixels(f32), Percent(f32) }
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Track { Pixels(f32), Percent(f32), Fraction(f32) }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position { Static, Relative, Absolute }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family { Sans, Serif, Mono }

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edges { pub top: f32, pub right: f32, pub bottom: f32, pub left: f32 }
impl Edges {
    fn from_values(v: &[f32]) -> Option<Self> {
        Some(match *v {
            [a] => Self { top: a, right: a, bottom: a, left: a },
            [a,b] => Self { top: a, right: b, bottom: a, left: b },
            [a,b,c] => Self { top: a, right: b, bottom: c, left: b },
            [a,b,c,d] => Self { top: a, right: b, bottom: c, left: d },
            _ => return None,
        })
    }
}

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
}
impl Default for Style {
    fn default() -> Self {
        Self { display: Display::Inline, color: 0xf2e9e3, background: None, size: 19.0,
            family: Family::Sans, bold: false, line_height: 1.45, margin: Edges::default(),
            padding: Edges::default(), border: 0.0, border_color: 0xf2e9e3,
            width: None, gap: 0.0, direction: Direction::Row, justify: Align::Start, align: Align::Start,
            columns: [Track::Fraction(1.0); 12], column_count: 0, row_gap: None, column_gap: None,
            position: Position::Static, offsets: [None; 4] }
    }
}

pub struct Element<'a> { pub tag: &'a str, pub id: Option<&'a str>, pub class: Option<&'a str> }

#[derive(Clone)]
struct Part { tag: Option<String>, id: Option<String>, classes: Vec<String> }
impl Part {
    fn parse(s: &str) -> Option<Self> {
        if s.is_empty() || s.len() > 256 { return None; }
        let mut out = Self { tag: None, id: None, classes: vec![] };
        let mut rest = s;
        if !rest.starts_with(['.', '#']) {
            let end = rest.find(['.', '#']).unwrap_or(rest.len());
            let tag = &rest[..end];
            if tag != "*" {
                if !tag.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') { return None; }
                out.tag = Some(tag.to_ascii_lowercase());
            }
            rest = &rest[end..];
        }
        while !rest.is_empty() {
            let marker = rest.as_bytes()[0];
            rest = &rest[1..];
            let end = rest.find(['.', '#']).unwrap_or(rest.len());
            let name = &rest[..end];
            if name.is_empty() || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') { return None; }
            if marker == b'#' {
                if out.id.is_some() { return None; }
                out.id = Some(name.into());
            } else { out.classes.push(name.into()); }
            rest = &rest[end..];
        }
        Some(out)
    }
    fn matches(&self, e: &Element<'_>) -> bool {
        self.tag.as_ref().map_or(true, |s| s == e.tag)
            && self.id.as_ref().map_or(true, |s| Some(s.as_str()) == e.id)
            && self.classes.iter().all(|s| e.class.map_or(false, |c| c.split_whitespace().any(|v| v == s)))
    }
}

#[derive(Clone)]
struct Declaration { name: String, value: String, important: bool }
fn declarations(input: &str) -> Vec<Declaration> {
    input.split(';').take(64).filter_map(|d| {
        let (name, value) = d.split_once(':')?;
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim();
        let important = value.to_ascii_lowercase().ends_with("!important");
        let value = if important { value[..value.len() - 10].trim_end() } else { value };
        if name.is_empty() || value.is_empty() { return None; }
        Some(Declaration { name, value: value.to_owned(), important })
    }).collect()
}

struct Rule { parts: Vec<Part>, specificity: (usize, usize, usize), declarations: Vec<Declaration> }
#[derive(Default)]
pub struct Stylesheet { rules: Vec<Rule> }
impl Stylesheet {
    pub fn parse(sheets: &[String]) -> Self {
        let mut result = Self::default();
        let mut bytes = 0;
        for sheet in sheets {
            if bytes + sheet.len() > 65_536 { break; }
            bytes += sheet.len();
            let mut clean = String::new();
            let mut rest = sheet.as_str();
            while let Some(i) = rest.find("/*") {
                clean.push_str(&rest[..i]);
                let Some(end) = rest[i + 2..].find("*/") else { rest = ""; break; };
                rest = &rest[i + 2 + end + 2..];
            }
            clean.push_str(rest);
            for block in clean.split('}').take(1024) {
                let Some((selectors, body)) = block.split_once('{') else { continue; };
                if selectors.trim_start().starts_with('@') { continue; }
                let decls = declarations(body);
                for selector in selectors.split(',').take(32) {
                    if result.rules.len() >= 512 { return result; }
                    let parts: Option<Vec<_>> = selector.split_whitespace().take(17).map(Part::parse).collect();
                    let Some(parts) = parts.filter(|p| !p.is_empty() && p.len() <= 16) else { continue; };
                    let specificity = (parts.iter().filter(|p| p.id.is_some()).count(),
                        parts.iter().map(|p| p.classes.len()).sum(),
                        parts.iter().filter(|p| p.tag.is_some()).count());
                    result.rules.push(Rule { parts, specificity, declarations: decls.clone() });
                }
            }
        }
        result
    }

    pub fn compute(&self, element: &Element<'_>, ancestors: &[Element<'_>], inline: Option<&str>, parent: Style) -> Style {
        let mut style = defaults(element.tag, parent);
        let mut matching = Vec::new();
        for (order, rule) in self.rules.iter().enumerate() {
            if !rule.parts.last().unwrap().matches(element) { continue; }
            let mut previous = ancestors.iter().rev();
            if !rule.parts[..rule.parts.len()-1].iter().rev().all(|part| previous.any(|e| part.matches(e))) { continue; }
            for (index, d) in rule.declarations.iter().enumerate() {
                if matching.len() >= 1024 { break; }
                matching.push(((d.important, false, rule.specificity, order, index), d.clone()));
            }
        }
        if let Some(inline) = inline.filter(|s| s.len() <= 8192) {
            for (index, d) in declarations(inline).into_iter().enumerate() {
                matching.push(((d.important, true, (0,0,0), 0, index), d));
            }
        }
        matching.sort_by_key(|(key, _)| *key);
        // Relative box lengths use the final font size regardless of declaration order.
        for (_, d) in matching.iter().filter(|(_, d)| d.name == "font-size") {
            apply(&mut style, parent, &d.name, &d.value);
        }
        for (_, d) in matching.iter().filter(|(_, d)| d.name != "font-size") {
            apply(&mut style, parent, &d.name, &d.value);
        }
        style
    }
}

fn defaults(tag: &str, parent: Style) -> Style {
    let mut s = Style { color: parent.color, size: parent.size, family: parent.family,
        bold: parent.bold, line_height: parent.line_height, ..Style::default() };
    if matches!(tag, "html" | "body" | "div" | "p" | "section" | "article" | "header" | "footer" |
        "ul" | "ol" | "li" | "blockquote" | "pre" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" |
        "thead" | "tbody" | "tfoot" | "tr" | "td" | "th") {
        s.display = Display::Block;
    }
    if tag == "table" { s.display = Display::Table; }
    if matches!(tag, "head" | "title" | "script" | "style" | "template" | "noscript" | "meta" | "link") {
        s.display = Display::None;
    }
    match tag {
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            s.size = match tag { "h1" => 36.0, "h2" => 28.0, "h3" => 23.0, _ => 20.0 };
            s.bold = true;
            s.margin = Edges { top: 8.0, bottom: 12.0, ..Edges::default() };
        }
        "p" | "blockquote" | "ul" | "ol" => s.margin.bottom = 12.0,
        "a" => s.color = 0xffc46b,
        "b" | "strong" => s.bold = true,
        "td" | "th" => {
            s.padding = Edges { top: 4.0, right: 6.0, bottom: 4.0, left: 6.0 };
            if tag == "th" { s.bold = true; }
        }
        "pre" | "code" => s.family = Family::Mono,
        _ => {}
    }
    s
}

fn color(value: &str) -> Option<u32> {
    let v = value.trim().to_ascii_lowercase();
    if let Some(hex) = v.strip_prefix('#') {
        return match hex.len() {
            3 if hex.bytes().all(|b| b.is_ascii_hexdigit()) => {
                let mut n = 0;
                for c in hex.chars() { let x = c.to_digit(16)?; n = (n << 8) | (x * 17); }
                Some(n)
            }
            6 => u32::from_str_radix(hex, 16).ok(),
            _ => None,
        };
    }
    if let Some(args) = v.strip_prefix("rgb(").and_then(|v| v.strip_suffix(')')) {
        let nums: Option<Vec<u8>> = args.split(',').map(|v| v.trim().parse().ok()).collect();
        let nums = nums?;
        if let [r,g,b] = nums[..] { return Some((r as u32) << 16 | (g as u32) << 8 | b as u32); }
    }
    Some(match v.as_str() {
        "black" => 0x000000, "white" => 0xffffff, "red" => 0xff0000, "green" => 0x008000,
        "blue" => 0x0000ff, "yellow" => 0xffff00, "orange" => 0xffa500, "purple" => 0x800080,
        "gray" | "grey" => 0x808080, "navy" => 0x000080, "teal" => 0x008080,
        _ => return None,
    })
}

fn length(v: &str, em: f32) -> Option<f32> {
    let v = v.trim();
    let (number, factor) = if let Some(n) = v.strip_suffix("rem") { (n, 19.0) }
        else if let Some(n) = v.strip_suffix("em") { (n, em) }
        else if let Some(n) = v.strip_suffix("px") { (n, 1.0) }
        else if v == "0" { (v, 1.0) } else { return None; };
    let n: f32 = number.parse().ok()?;
    let n = n * factor;
    n.is_finite().then_some(n.clamp(0.0, 128.0))
}

fn position_length(value: &str, em: f32) -> Option<f32> {
    let value = value.trim();
    let (number, factor) = if let Some(n) = value.strip_suffix("rem") { (n, 19.0) }
        else if let Some(n) = value.strip_suffix("em") { (n, em) }
        else if let Some(n) = value.strip_suffix("px") { (n, 1.0) }
        else if value == "0" { (value, 1.0) } else { return None; };
    let n = number.parse::<f32>().ok()? * factor;
    n.is_finite().then_some(n.clamp(-4096.0, 4096.0))
}

fn alignment(value: &str) -> Option<Align> {
    Some(match value {
        "start" | "flex-start" | "normal" | "stretch" => Align::Start,
        "center" => Align::Center,
        "end" | "flex-end" => Align::End,
        "space-between" => Align::SpaceBetween,
        _ => return None,
    })
}

fn grid_tracks(value: &str, em: f32) -> Option<([Track; 12], usize)> {
    fn track(value: &str, em: f32) -> Option<Track> {
        let number = |s: &str| s.parse::<f32>().ok().filter(|n| n.is_finite() && *n > 0.0);
        if let Some(n) = value.strip_suffix("fr").and_then(number) {
            return Some(Track::Fraction(n.min(100.0)));
        }
        if let Some(n) = value.strip_suffix('%').and_then(number) {
            return Some(Track::Percent(n.min(100.0)));
        }
        let (n, factor) = if let Some(n) = value.strip_suffix("rem") { (n, 19.0) }
            else if let Some(n) = value.strip_suffix("em") { (n, em) }
            else if let Some(n) = value.strip_suffix("px") { (n, 1.0) } else { return None; };
        Some(Track::Pixels((number(n)? * factor).min(4096.0)))
    }
    let mut tracks = [Track::Fraction(1.0); 12];
    let mut count = 0;
    let mut rest = value.trim();
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("repeat(") {
            let end = after.find(')')?;
            let (n, item) = after[..end].split_once(',')?;
            let n: usize = n.trim().parse().ok()?;
            let item = track(item.trim(), em)?;
            if n == 0 || n > tracks.len() - count { return None; }
            for slot in &mut tracks[count..count+n] { *slot = item; }
            count += n;
            rest = after[end+1..].trim_start();
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            if count == tracks.len() { return None; }
            tracks[count] = track(&rest[..end], em)?;
            count += 1;
            rest = rest[end..].trim_start();
        }
    }
    (count > 0).then_some((tracks, count))
}

fn apply(s: &mut Style, parent: Style, name: &str, value: &str) {
    let v = value.trim().to_ascii_lowercase();
    if v == "inherit" {
        match name {
            "color" => s.color = parent.color, "background" | "background-color" => s.background = parent.background,
            "font-size" => s.size = parent.size, "font-family" => s.family = parent.family,
            "font-weight" => s.bold = parent.bold, "line-height" => s.line_height = parent.line_height,
            "display" => s.display = parent.display, "margin" => s.margin = parent.margin,
            "padding" => s.padding = parent.padding, "border" => { s.border = parent.border; s.border_color = parent.border_color; }
            "border-width" => s.border = parent.border, "border-color" => s.border_color = parent.border_color,
            _ => {}
        }
        return;
    }
    match name {
        "color" => if let Some(c) = color(&v) { s.color = c; },
        "background" | "background-color" => {
            if v == "transparent" { s.background = None; }
            else if let Some(c) = color(&v) { s.background = Some(c); }
        }
        "display" => match v.as_str() {
            "block" => s.display = Display::Block, "inline" => s.display = Display::Inline,
            "flex" => s.display = Display::Flex,
            "grid" => s.display = Display::Grid,
            "table" => s.display = Display::Table,
            "none" => s.display = Display::None, _ => {}
        },
        "width" => {
            if v == "auto" { s.width = None; }
            else if let Some(n) = v.strip_suffix('%').and_then(|n| n.parse::<f32>().ok()).filter(|n| n.is_finite()) {
                s.width = Some(Width::Percent(n.clamp(0.0, 100.0)));
            } else if let Some(n) = position_length(&v, s.size).filter(|n| *n >= 0.0) { s.width = Some(Width::Pixels(n)); }
        }
        "position" => match v.as_str() {
            "static" => s.position = Position::Static, "relative" => s.position = Position::Relative,
            "absolute" => s.position = Position::Absolute, _ => {}
        },
        "top" | "right" | "bottom" | "left" => {
            let i = match name { "top" => 0, "right" => 1, "bottom" => 2, _ => 3 };
            if v == "auto" { s.offsets[i] = None; }
            else if let Some(n) = position_length(&v, s.size) { s.offsets[i] = Some(n); }
        }
        "gap" => if let Some(n) = length(&v, s.size) { s.gap = n; s.row_gap = None; s.column_gap = None; },
        "column-gap" => if let Some(n) = length(&v, s.size) { s.column_gap = Some(n); },
        "row-gap" => if let Some(n) = length(&v, s.size) { s.row_gap = Some(n); },
        "grid-template-columns" => {
            if let Some((tracks, count)) = grid_tracks(&v, s.size) {
                s.columns = tracks; s.column_count = count;
            }
        }
        "flex-direction" => match v.as_str() {
            "row" => s.direction = Direction::Row, "column" => s.direction = Direction::Column, _ => {}
        },
        "justify-content" => if let Some(a) = alignment(&v) { s.justify = a; },
        "align-items" => if let Some(a) = alignment(&v).filter(|a| *a != Align::SpaceBetween) { s.align = a; },
        "font-size" => if let Some(n) = length(&v, parent.size) { s.size = n.clamp(8.0, 72.0); },
        "font-family" => {
            let first = v.split(',').next().unwrap_or("").trim_matches([' ', '\'', '"']);
            s.family = match first { "serif" | "georgia" => Family::Serif,
                "monospace" | "consolas" | "courier" => Family::Mono, _ => Family::Sans };
        }
        "font-weight" => match v.as_str() {
            "bold" | "bolder" | "600" | "700" | "800" | "900" => s.bold = true,
            "normal" | "400" | "300" | "500" => s.bold = false, _ => {}
        },
        "line-height" => if let Ok(n) = v.parse::<f32>() {
            if n.is_finite() { s.line_height = n.clamp(1.0, 3.0); }
        },
        "margin" | "padding" => {
            let vals: Option<Vec<_>> = v.split_whitespace().map(|n| length(n, s.size)).collect();
            if let Some(edges) = vals.as_deref().and_then(Edges::from_values) {
                if name == "margin" { s.margin = edges; } else { s.padding = edges; }
            }
        }
        "margin-top" | "margin-right" | "margin-bottom" | "margin-left" |
        "padding-top" | "padding-right" | "padding-bottom" | "padding-left" => {
            if let Some(n) = length(&v, s.size) {
                let e = if name.starts_with("margin") { &mut s.margin } else { &mut s.padding };
                match name.split('-').nth(1) { Some("top") => e.top = n, Some("right") => e.right = n,
                    Some("bottom") => e.bottom = n, Some("left") => e.left = n, _ => {} }
            }
        }
        "border" => {
            if v == "none" || v == "0" { s.border = 0.0; return; }
            let mut width = None; let mut solid = false; let mut col = None;
            for token in v.split_whitespace() {
                if let Some(n) = length(token, s.size) { width = Some(n.min(16.0)); }
                else if token == "solid" { solid = true; }
                else if let Some(c) = color(token) { col = Some(c); }
            }
            if solid { s.border = width.unwrap_or(1.0); s.border_color = col.unwrap_or(s.color); }
        }
        "border-width" => if let Some(n) = length(&v, s.size) { s.border = n.min(16.0); },
        "border-color" => if let Some(c) = color(&v) { s.border_color = c; },
        "border-style" if v == "none" => s.border = 0.0,
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn e<'a>(tag: &'a str, id: Option<&'a str>, class: Option<&'a str>) -> Element<'a> { Element { tag, id, class } }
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
        assert_eq!(p.padding.left, 128.0);
    }
    #[test] fn relative_spacing_uses_computed_font_size() {
        let sheet = Stylesheet::parse(&["p { padding: 1em; font-size: 30px; color: red }".into()]);
        let p = sheet.compute(&e("p", None, None), &[], None, Style::default());
        assert_eq!(p.padding.left, 30.0);
        let child = sheet.compute(&e("span", None, None), &[], Some("color: inherit; font-size: inherit"), p);
        assert_eq!(child.color, 0xff0000);
        assert_eq!(child.size, 30.0);
    }
}
