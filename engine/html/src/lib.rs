//! A bounded HTML reader. It follows the rules for tags that may be left out and never fails on a broken page.

mod entity;
use entity::{attribute_entities, entities};

pub const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_NODES: usize = 300_000;
const MAX_STYLE: usize = 4 * 1024 * 1024;
const MAX_DEPTH: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Element { tag: String, href: Option<String>, id: Option<String>, class: Option<String>,
        style: Option<String>, image: Option<ImageInfo>, control: Option<FormData>,
        /// All attributes that have no field of their own
        attrs: Vec<(String, String)>, children: Vec<Node> },
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub children: Vec<Node>,
    pub styles: Vec<StyleSource>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StyleSource { Inline(String), Link(String) }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageInfo {
    pub src: String, pub alt: String, pub width: Option<u32>, pub height: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormData {
    pub id: usize,
    pub action: String, pub method: String, pub name: String, pub value: String, pub kind: String,
    /// The number that the scripts know it by
    pub node: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Form {
    pub action: String, pub method: String, pub fields: Vec<FormData>,
}

impl Form {
    pub fn get_query(&self, edits: &[(usize, String)], submit: Option<usize>) -> Option<String> {
        if self.method != "get" { return None; }
        fn encode(value: &str) -> String {
            let mut out = String::new();
            for b in value.bytes() {
                match b {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => out.push(b as char),
                    b' ' => out.push('+'),
                    _ => { use std::fmt::Write; let _ = write!(out, "%{b:02X}"); }
                }
            }
            out
        }
        let mut pairs = Vec::new();
        for (i, field) in self.fields.iter().enumerate() {
            if field.name.is_empty() { continue; }
            if field.kind == "submit" && submit != Some(i) { continue; }
            let value = if matches!(field.kind.as_str(), "text" | "search" | "textarea") {
                edits.iter().find(|(index, _)| *index == i).map(|(_, v)| v.as_str()).unwrap_or(&field.value)
            } else { &field.value };
            if value.len() > 4096 || field.name.len() > 1024 { return None; }
            pairs.push(format!("{}={}", encode(&field.name), encode(value)));
        }
        let query = pairs.join("&");
        (query.len() <= 8192).then_some(query)
    }
}

/// The chosen line of a list. It is sent, but cannot be changed yet.
fn chosen(attrs: &[(String, String)], children: &[Node]) -> Option<FormData> {
    fn all_text(nodes: &[Node]) -> String { nodes.iter().map(|n| match n { Node::Text(t) => t.clone(), Node::Element { children, .. } => all_text(children) }).collect() }
    fn options<'a>(nodes: &'a [Node], out: &mut Vec<(&'a [(String, String)], &'a [Node])>) {
        for node in nodes { if let Node::Element { tag, attrs, children, .. } = node { if tag == "option" { out.push((attrs, children)); } else { options(children, out); } } }
    }
    fn get<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> { attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str()) }
    let name = get(attrs, "name").filter(|n| !n.is_empty() && get(attrs, "disabled").is_none())?;
    let mut all = Vec::new();
    options(children, &mut all);
    let (attrs, inside) = all.iter().find(|(a, _)| get(a, "selected").is_some()).or(if get(attrs, "multiple").is_some() { None } else { all.first() })?;
    let value = get(attrs, "value").map_or_else(|| all_text(inside).split_whitespace().collect::<Vec<_>>().join(" "), str::to_owned);
    Some(FormData { id: usize::MAX, action: String::new(), method: String::new(), name: name.to_owned(), value, kind: "hidden".into(), node: None })
}

/// Clicks a box. Of the round ones with the same name only one in a form is on.
fn click_box(nodes: &mut [Node], id: usize) -> bool {
    fn find(nodes: &[Node], id: usize, form: usize) -> Option<(usize, FormData)> {
        nodes.iter().find_map(|node| {
            let Node::Element { tag, control, children, .. } = node else { return None; };
            if let Some(c) = control.as_ref().filter(|c| c.id == id && matches!(c.kind.as_str(), "checkbox" | "radio")) { return Some((form, c.clone())); }
            find(children, id, if tag == "form" { control.as_ref().map_or(form, |c| c.id) } else { form })
        })
    }
    fn change(nodes: &mut [Node], hit: &(usize, FormData), form: usize) {
        for node in nodes {
            let Node::Element { tag, control, attrs, children, .. } = node else { continue; };
            if let Some(c) = control.as_ref() {
                let on = attrs.iter().any(|(n, _)| n == "checked");
                let radio = hit.1.kind == "radio";
                if c.id == hit.1.id { if !on { attrs.push(("checked".into(), String::new())); } else if !radio { attrs.retain(|(n, _)| n != "checked"); } }
                else if radio && c.kind == "radio" && form == hit.0 && !c.name.is_empty() && c.name == hit.1.name { attrs.retain(|(n, _)| n != "checked"); }
            }
            let inner = if tag == "form" { control.as_ref().map_or(form, |c| c.id) } else { form };
            change(children, hit, inner);
        }
    }
    let Some(hit) = find(nodes, id, usize::MAX) else { return false; };
    change(nodes, &hit, usize::MAX);
    true
}

impl Document {
    pub fn set_field_value(&mut self, id: usize, value: &str) -> bool {
        fn update(nodes: &mut [Node], id: usize, value: &str) -> bool {
            for node in nodes {
                if let Node::Element { control, children, .. } = node {
                    if let Some(c) = control {
                        if c.id == id && matches!(c.kind.as_str(), "text" | "search" | "textarea") {
                            c.value = value.chars().take(2048).collect();
                            return true;
                        }
                    }
                    if update(children, id, value) { return true; }
                }
            }
            false
        }
        update(&mut self.children, id, value)
    }

    /// Clicks a check box or a round one. False is for everything else.
    pub fn click_box(&mut self, id: usize) -> bool { click_box(&mut self.children, id) }

    /// Opens or closes a part of the page that can be folded.
    pub fn toggle_details(&mut self, address: &str) -> bool {
        fn update(nodes: &mut [Node], address: &str) -> bool {
            nodes.iter_mut().any(|node| {
                let Node::Element { tag, attrs, children, .. } = node else { return false; };
                if tag == "details" && attrs.iter().any(|(n, v)| n == "marder-details" && v == address) {
                    let before = attrs.len();
                    attrs.retain(|(n, _)| n != "open");
                    if attrs.len() == before { attrs.push(("open".into(), String::new())); }
                    return true;
                }
                update(children, address)
            })
        }
        update(&mut self.children, address)
    }

    /// The forms of the page. Fields outside of them are in a last one without a method.
    pub fn forms(&self) -> Vec<Form> {
        fn fields(nodes: &[Node], out: &mut Vec<FormData>) {
            for node in nodes {
                if out.len() >= 128 { break; }
                if let Node::Element { tag, control, attrs, children, .. } = node {
                    if tag == "form" { continue; }
                    if tag == "select" { out.extend(chosen(attrs, children)); continue; }
                    if let ("textarea", Some(c)) = (tag.as_str(), control) { if c.kind == "textarea" { out.push(c.clone()); } continue; }
                    if matches!(tag.as_str(), "input" | "button") {
                        if let Some(c) = control {
                            if (!c.name.is_empty() || c.kind != "hidden") && matches!(c.kind.as_str(), "text" | "search" | "hidden" | "submit") {
                                out.push(c.clone());
                            }
                            let get = |name: &str| attrs.iter().find(|(n, _)| n == name);
                            if !c.name.is_empty() && matches!(c.kind.as_str(), "checkbox" | "radio") && get("checked").is_some() {
                                out.push(FormData { kind: "hidden".into(), value: if get("value").is_some() { c.value.clone() } else { "on".into() }, ..c.clone() });
                            }
                        }
                    }
                    fields(children, out);
                }
            }
        }
        fn visit(nodes: &[Node], out: &mut Vec<Form>) {
            for node in nodes {
                if out.len() >= 64 { break; }
                if let Node::Element { tag, control, children, .. } = node {
                    if tag == "form" {
                        if let Some(c) = control {
                            let mut values = Vec::new();
                            fields(children, &mut values);
                            out.push(Form { action: c.action.clone(), method: c.method.clone(), fields: values });
                        }
                    } else { visit(children, out); }
                }
            }
        }
        let mut result = Vec::new();
        visit(&self.children, &mut result);
        let mut loose = Vec::new();
        fields(&self.children, &mut loose);
        loose.retain(|f| matches!(f.kind.as_str(), "text" | "search" | "textarea"));
        if !loose.is_empty() { result.push(Form { action: String::new(), method: String::new(), fields: loose }); }
        result
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error { TooLarge, TooDeep, TooManyNodes }

struct Frame { tag: String, href: Option<String>, id: Option<String>, class: Option<String>,
    style: Option<String>, control: Option<FormData>, attrs: Vec<(String, String)>, children: Vec<Node> }

fn close(stack: &mut Vec<Frame>) {
    if stack.len() <= 1 { return; }
    let f = stack.pop().unwrap();
    stack.last_mut().unwrap().children.push(Node::Element {
        tag: f.tag, href: f.href, id: f.id, class: f.class, style: f.style, image: None, control: f.control, attrs: f.attrs, children: f.children,
    });
}

/// The attributes without the ones that are read separately.
fn others(attrs: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    each_attribute(attrs, |name, value| {
        let name = name.to_ascii_lowercase();
        if !matches!(name.as_str(), "id" | "class" | "style" | "srcset" | "data-src" | "data-srcset") && !name.starts_with("on") && !(matches!(name.as_str(), "href" | "src") && value.len() > 300)
            && name.len() <= 64 && !out.iter().any(|(n, _)| *n == name) { out.push((name, attribute_entities(value).chars().take(256).collect())); }
        out.len() >= 32
    });
    out
}

fn attribute(attrs: &str, wanted: &str) -> Option<String> {
    let mut found = None;
    each_attribute(attrs, |name, value| { let hit = name.eq_ignore_ascii_case(wanted); if hit { found = Some(attribute_entities(value)); } hit });
    found
}

/// Calls `stop` with every attribute until it returns true.
fn each_attribute<'a>(mut attrs: &'a str, mut stop: impl FnMut(&'a str, &'a str) -> bool) {
    while !attrs.trim_start().is_empty() {
        attrs = attrs.trim_start();
        let n = attrs.find(|c: char| c.is_whitespace() || c == '=' || c == '/').unwrap_or(attrs.len());
        if n == 0 { attrs = &attrs[1..]; continue; }
        let name = &attrs[..n];
        attrs = attrs[n..].trim_start();
        let mut value = "";
        if let Some(after) = attrs.strip_prefix('=') {
            attrs = after.trim_start();
            if attrs.starts_with(['"', '\'']) {
                let quote = attrs.as_bytes()[0] as char;
                attrs = &attrs[1..];
                let end = attrs.find(quote).unwrap_or(attrs.len());
                value = &attrs[..end];
                attrs = attrs.get(end + 1..).unwrap_or("");
            } else {
                let end = attrs.find(char::is_whitespace).unwrap_or(attrs.len());
                value = &attrs[..end];
                attrs = &attrs[end..];
            }
        }
        if stop(name, value) { return; }
    }
}

/// Ends every open element down to the one with this tag. An element in `limits` stops the search.
fn end_implied(stack: &mut Vec<Frame>, tags: &[&str], limits: &[&str]) {
    for i in (1..stack.len()).rev() {
        let tag = stack[i].tag.as_str();
        if tags.contains(&tag) { while stack.len() > i { close(stack); } return; }
        if limits.contains(&tag) { return; }
    }
}

fn ends_paragraph(tag: &str) -> bool {
    matches!(tag, "address" | "article" | "aside" | "blockquote" | "center" | "details" | "dialog" | "div" | "dl" | "dd" | "dt" | "fieldset" |
        "figcaption" | "figure" | "footer" | "form" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "header" | "hgroup" | "hr" | "li" | "main" |
        "menu" | "nav" | "ol" | "p" | "pre" | "section" | "summary" | "table" | "ul")
}

/// The place where a closing tag is, ignoring its case.
fn find_end(text: &str, tag: &str) -> Option<usize> {
    let end = find_first_end(text, tag)?;
    if tag != "template" { return Some(end); }
    // Templates can be inside of each other
    let (mut at, mut open, mut end) = (0, 0usize, end);
    loop {
        open += text[at..end].to_ascii_lowercase().matches("<template").count();
        if open == 0 { return Some(end); }
        open -= 1;
        at = end + 2;
        end = at + find_first_end(&text[at..], tag)?;
    }
}

fn find_first_end(text: &str, tag: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(i) = text[from..].find("</") {
        let start = from + i;
        let name = bytes.get(start + 2..start + 2 + tag.len());
        let after = bytes.get(start + 2 + tag.len());
        if name.is_some_and(|n| n.eq_ignore_ascii_case(tag.as_bytes())) && after.map_or(true, |c| !c.is_ascii_alphanumeric()) { return Some(start); }
        from = start + 2;
    }
    None
}

/// Old attributes for the look of an element, written as CSS.
fn old_style(tag: &str, attrs: &str) -> String {
    let mut css = String::new();
    let mut add = |name: &str, value: String| if value.len() <= 64 && !value.contains([';', '{', '}', ':', '(']) { css.push_str(&format!("{name}:{value};")); };
    if matches!(tag, "body" | "table" | "tr" | "td" | "th" | "tbody" | "thead" | "font" | "hr") {
        if let Some(v) = attribute(attrs, "bgcolor") { add("background-color", v); }
        if let Some(v) = attribute(attrs, if tag == "body" { "text" } else { "color" }) { if matches!(tag, "body" | "font") { add("color", v); } }
    }
    if tag == "font" {
        if let Some(v) = attribute(attrs, "face") { add("font-family", v); }
        if let Some(v) = attribute(attrs, "size") {
            let size = match v.trim() { "1" => "x-small", "2" | "-1" => "small", "4" | "+1" => "large", "5" | "+2" => "x-large", "6" | "7" | "+3" | "+4" => "xx-large", _ => "medium" };
            add("font-size", size.into());
        }
    }
    if matches!(tag, "div" | "p" | "td" | "th" | "tr" | "h1" | "h2" | "h3" | "h4") {
        if let Some(v) = attribute(attrs, "align") { add("text-align", v); }
    }
    if matches!(tag, "table" | "td" | "th" | "hr") {
        if let Some(v) = attribute(attrs, "width") {
            let v = v.trim().to_owned();
            if v.strip_suffix('%').unwrap_or(&v).parse::<f32>().is_ok() { add("width", if v.ends_with('%') { v } else { format!("{v}px") }); }
        }
    }
    if tag == "table" && attribute(attrs, "align").is_some_and(|v| v.eq_ignore_ascii_case("center")) { css.push_str("margin:0 auto;"); }
    if attribute(attrs, "hidden").is_some_and(|v| !v.eq_ignore_ascii_case("until-found")) { css.push_str("display:none;"); }
    css
}

/// Of several sizes of a picture the smallest one that is large enough.
fn best_of_set(set: &str) -> Option<String> {
    let mut words = set.split_whitespace();
    let mut best: Option<(f32, String)> = None;
    while let Some(word) = words.next() {
        let address = word.trim_end_matches(',');
        // Densities count as if one were 800 pixels wide
        let size = if word.ends_with(',') { 800.0 } else {
            let d = words.next().unwrap_or("").trim_end_matches(',');
            let n = |c| d.strip_suffix(c).and_then(|d| d.parse::<f32>().ok()).filter(|n| n.is_finite());
            n('w').or(n('x').map(|n| n * 800.0)).unwrap_or(800.0)
        };
        let better = match &best { None => true, Some((old, _)) => if *old < 700.0 { size > *old } else { size >= 700.0 && size < *old } };
        if better && !address.is_empty() { best = Some((size, address.to_owned())); }
    }
    best.map(|b| b.1)
}

/// The address of a picture. Pages that load pictures later have it in other attributes.
fn picture(attrs: &str) -> Option<String> {
    let usable = |v: &String| !v.trim().is_empty() && !v.starts_with("data:") && v.len() <= 2048;
    let from_set = |v: String| best_of_set(&v);
    let main = attribute(attrs, "src");
    main.clone().filter(usable)
        .or_else(|| attribute(attrs, "data-src").filter(usable))
        .or_else(|| attribute(attrs, "data-original").filter(usable))
        .or_else(|| attribute(attrs, "srcset").and_then(from_set).filter(usable))
        .or_else(|| attribute(attrs, "data-srcset").and_then(from_set).filter(usable))
        .or(main.filter(|v| v.len() <= if v.starts_with("data:") { 262_144 } else { 2048 }))
}

/// Of a list to choose from only the chosen line is to be seen.
fn only_chosen(children: Vec<Node>, chosen: Option<usize>) -> Vec<Node> {
    fn lines(nodes: Vec<Node>, out: &mut Vec<Vec<Node>>) {
        for node in nodes {
            if matches!(&node, Node::Element { tag, .. } if tag == "option") { out.push(vec![node]); }
            else if let Node::Element { children, .. } = node { lines(children, out); }
        }
    }
    let mut all = Vec::new();
    lines(children, &mut all);
    let i = chosen.filter(|i| *i < all.len()).unwrap_or(0);
    if i < all.len() { all.swap_remove(i) } else { Vec::new() }
}

pub fn parse(input: &str) -> Result<Document, Error> { read(input, false) }

/// Reads a page for scripts. Every attribute stays in `attrs` and nothing is left out,
/// what is no HTML, for example a script or a style, is one text in its element.
/// A comment is an element with the name `#comment`.
pub fn parse_whole(input: &str) -> Result<Document, Error> { read(input, true) }

/// Elements whose content is not read as HTML.
pub fn is_opaque(tag: &str) -> bool {
    matches!(tag, "script" | "style" | "svg" | "iframe" | "template" | "noembed" | "noframes" | "canvas" | "audio" | "video" | "math")
}
pub fn is_void(tag: &str) -> bool {
    matches!(tag, "area" | "base" | "br" | "col" | "embed" | "hr" | "img" | "input" | "link" | "meta" | "param" | "source" | "track" | "wbr")
}

fn all_attributes(attrs: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    each_attribute(attrs, |name, value| {
        let name = name.to_ascii_lowercase();
        if !out.iter().any(|(n, _)| *n == name) { out.push((name, attribute_entities(value))); }
        out.len() >= 256
    });
    out
}

fn read(input: &str, whole: bool) -> Result<Document, Error> {
    if input.len() > MAX_BYTES { return Err(Error::TooLarge); }
    let mut stack = vec![Frame { tag: String::new(), href: None, id: None, class: None, style: None, control: None, attrs: vec![], children: vec![] }];
    let mut styles = Vec::new();
    let mut style_bytes = 0;
    let mut rest = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut count = 0;
    // The number of options and the chosen one of the open list
    let mut options: (usize, Option<usize>) = (0, None);
    let mut endless: Vec<String> = Vec::new();
    // The picture that the element around the next image names, with the depth of that element
    let mut around: Option<(usize, String)> = None;
    while !rest.is_empty() {
        count += 1;
        // The beginning of a huge page is better than nothing
        if count > MAX_NODES { break; }
        if rest.starts_with("<!--") {
            let inside = if rest.starts_with("<!-->") { "" } else { rest[4..].find("-->").map_or(&rest[4..], |n| &rest[4..4 + n]) };
            // Scripts use comments as marks for the places of their parts
            if whole {
                let mut mark = element("#comment");
                if let Node::Element { children, .. } = &mut mark { children.push(Node::Text(inside.to_owned())); }
                stack.last_mut().unwrap().children.push(mark);
            }
            rest = if rest.starts_with("<!-->") { &rest[5..] } else { rest.get(4 + inside.len() + 3..).unwrap_or("") };
            continue;
        }
        let tag_follows = rest.starts_with('<') && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?'));
        if !tag_follows {
            let skip = usize::from(rest.starts_with('<'));
            let n = rest[skip..].find('<').map_or(rest.len(), |n| n + skip);
            let parent = &mut stack.last_mut().unwrap().children;
            let text = entities(&rest[..n]);
            if let (true, Some(Node::Text(before))) = (skip == 1, parent.last_mut()) { before.push_str(&text); } else { parent.push(Node::Text(text)); }
            rest = &rest[n..];
            continue;
        }
        // A quoted > does not end a tag.
        let (mut quote, mut value) = (None, false);
        let end = rest.char_indices().skip(1).find_map(|(i, c)| {
            if let Some(q) = quote { if c == q { quote = None; } return None; }
            match c {
                '"' | '\'' if value => quote = Some(c),
                '>' => return Some(i),
                _ => {}
            }
            if !c.is_whitespace() { value = c == '='; }
            None
        }).or_else(|| rest.find('>'));
        let Some(end) = end else { break; };
        let raw = rest[1..end].trim();
        rest = &rest[end + 1..];
        if raw.starts_with(['!', '?']) || raw.is_empty() { continue; }
        if let Some(closing) = raw.strip_prefix('/') {
            let tag = closing.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("").to_ascii_lowercase();
            if tag == "br" { stack.last_mut().unwrap().children.push(element("br")); continue; }
            // Closing tags inside of a cell do not end the table around it
            let limit = if matches!(tag.as_str(), "table" | "tr" | "td" | "th" | "tbody" | "thead" | "tfoot" | "body" | "html") { 1 } else {
                stack.iter().rposition(|f| matches!(f.tag.as_str(), "td" | "th" | "caption" | "table")).map_or(1, |i| i + 1)
            };
            // The end of the page is the end of the text, not this tag
            if matches!(tag.as_str(), "body" | "html") { continue; }
            if let Some(i) = stack.iter().rposition(|f| f.tag == tag || (tag.len() == 2 && heading(&tag) && heading(&f.tag))).filter(|&i| i >= limit) {
                while stack.len() > i { close(&mut stack); }
                if tag == "select" && !whole { finish_list(&mut stack, options.1); }
            }
            continue;
        }
        let n = raw.find(|c: char| c.is_whitespace() || c == '/').unwrap_or(raw.len());
        let tag = raw[..n].to_ascii_lowercase();
        if !tag.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b':' | b'_')) { continue; }
        let attrs = &raw[n..];
        const CELLS: &[&str] = &["table", "td", "th", "caption", "button"];
        if ends_paragraph(&tag) { end_implied(&mut stack, &["p"], CELLS); }
        match tag.as_str() {
            "li" => end_implied(&mut stack, &["li"], &["ul", "ol", "menu", "table", "td", "th"]),
            "dt" | "dd" => end_implied(&mut stack, &["dt", "dd"], &["dl", "table", "td", "th"]),
            "option" | "optgroup" => {
                end_implied(&mut stack, &["option"], &["select"]);
                if tag == "optgroup" { end_implied(&mut stack, &["optgroup"], &["select"]); }
                else { if attribute(attrs, "selected").is_some() { options.1 = Some(options.0); } options.0 += 1; }
            }
            "select" => options = (0, None),
            "a" => end_implied(&mut stack, &["a"], CELLS),
            "td" | "th" => {
                end_implied(&mut stack, &["td", "th"], &["table", "tr"]);
                // A cell without a row begins one
                if stack.len() < MAX_DEPTH && matches!(stack.last().unwrap().tag.as_str(), "table" | "tbody" | "thead" | "tfoot") {
                    stack.push(Frame { tag: "tr".into(), href: None, id: None, class: None, style: None, control: None, attrs: vec![], children: vec![] });
                }
            }
            "tr" => end_implied(&mut stack, &["tr"], &["table", "tbody", "thead", "tfoot"]),
            "tbody" | "thead" | "tfoot" => end_implied(&mut stack, &["tbody", "thead", "tfoot", "caption", "colgroup"], &["table"]),
            // A second beginning only repeats the first one
            "body" | "html" | "head" if stack.iter().any(|f| f.tag == tag) => continue,
            "body" => end_implied(&mut stack, &["head"], &["html"]),
            _ => {}
        }
        // What the page cannot show without scripts and other formats
        if whole && is_opaque(&tag) {
            let end = if raw.ends_with('/') { Some(0) } else if endless.contains(&tag) { None } else { find_end(rest, &tag) };
            if end.is_none() && !endless.contains(&tag) { endless.push(tag.clone()); }
            let text = &rest[..end.unwrap_or(if matches!(tag.as_str(), "script" | "style") { rest.len() } else { 0 })];
            stack.last_mut().unwrap().children.push(Node::Element { tag: tag.clone(), href: None, id: None, class: None, style: None, image: None, control: None,
                attrs: all_attributes(attrs), children: if text.is_empty() { vec![] } else { vec![Node::Text(text.to_owned())] } });
            if !raw.ends_with('/') { match end {
                Some(i) => rest = rest[i..].find('>').map_or("", |n| &rest[i + n + 1..]),
                None if matches!(tag.as_str(), "script" | "style") => rest = "",
                None => {}
            } }
            continue;
        }
        if is_opaque(&tag) && !raw.ends_with('/') {
            // Without an end there is none for the next one either
            let end = if endless.contains(&tag) { None } else { find_end(rest, &tag) };
            if end.is_none() && !endless.contains(&tag) { endless.push(tag.clone()); }
            if tag == "style" {
                let css = &rest[..end.unwrap_or(rest.len())];
                let fits = attribute(attrs, "media").map_or(true, |m| !m.trim().eq_ignore_ascii_case("print"));
                if fits && style_bytes + css.len() <= MAX_STYLE && styles.len() < 256 {
                    style_bytes += css.len();
                    styles.push(StyleSource::Inline(css.to_owned()));
                }
            }
            // A drawing inside of the page is an image that is already there
            if let (Some(i), "svg") = (end, tag.as_str()) {
                if i <= 65_536 {
                    let space = if raw.contains("xmlns=") { "" } else { " xmlns=\"http://www.w3.org/2000/svg\"" };
                    let size = |name| attribute(attrs, name).and_then(|v: String| v.trim().trim_end_matches("px").parse::<f32>().ok()).filter(|n| (1.0..=8192.0).contains(n)).map(|n| n as u32);
                    let image = ImageInfo { src: drawing(&format!("data:image/svg+xml,<svg{space}{attrs}>{}</svg>", &rest[..i])), alt: String::new(), width: size("width"), height: size("height") };
                    stack.last_mut().unwrap().children.push(Node::Element { tag: tag.clone(), href: None, id: attribute(attrs, "id"), class: attribute(attrs, "class"),
                        style: attribute(attrs, "style"), image: Some(image), control: None, attrs: others(attrs), children: vec![] });
                }
            }
            // Without an end only the tag itself is lost, except for text that is never to be seen
            match end {
                Some(i) => rest = rest[i..].find('>').map_or("", |n| &rest[i + n + 1..]),
                None if matches!(tag.as_str(), "script" | "style") => rest = "",
                None => {}
            }
            continue;
        }
        let href = if tag == "a" || tag == "link" { attribute(attrs, "href").map(|h| h.trim().to_owned()) } else { None };
        if tag == "link" && styles.len() < 256 {
            let rel = attribute(attrs, "rel").unwrap_or_default().to_ascii_lowercase();
            let screen = attribute(attrs, "media").map_or(true, |m| !m.trim().eq_ignore_ascii_case("print") || attribute(attrs, "onload").is_some());
            if screen && rel.split_whitespace().any(|v| v == "stylesheet") && !rel.contains("alternate") {
                if let Some(url) = href.as_ref().filter(|v| !v.is_empty() && v.len() <= 2048) { styles.push(StyleSource::Link(url.clone())); }
            }
        }
        let id = attribute(attrs, "id").or_else(|| if tag == "a" { attribute(attrs, "name") } else { None });
        let class = attribute(attrs, "class");
        let mut old = old_style(&tag, attrs);
        if tag == "table" && old.find("margin").is_none() && stack.last().is_some_and(|f| f.tag == "center") { old.push_str("margin:0 auto;"); }
        let style = match (attribute(attrs, "style"), old.is_empty()) { (own, true) => own, (own, false) => Some(old + &own.unwrap_or_default()) };
        let image = if tag == "img" {
            let size = |name| attribute(attrs, name).and_then(|v: String| v.trim().trim_end_matches("px").parse::<f32>().ok()).filter(|n| (1.0..=8192.0).contains(n)).map(|n| n as u32);
            let other = around.take().filter(|(depth, _)| *depth == stack.len()).map(|(_, src)| src);
            let own = picture(attrs);
            let own = if own.as_ref().is_none_or(|v| v.starts_with("data:")) { other.or(own) } else { own };
            own.map(|src| ImageInfo {
                src, alt: attribute(attrs, "alt").unwrap_or_default().chars().take(256).collect(), width: size("width"), height: size("height"),
            })
        } else { None };
        let control = if matches!(tag.as_str(), "form" | "input" | "button") {
            Some(FormData {
                id: count,
                action: attribute(attrs, "action").unwrap_or_default(),
                method: attribute(attrs, "method").filter(|m| !m.trim().is_empty()).unwrap_or_else(|| "get".into()).to_ascii_lowercase(),
                name: attribute(attrs, "name").unwrap_or_default(),
                value: attribute(attrs, "value").unwrap_or_default(),
                node: attribute(attrs, "marder-node").and_then(|v| v.parse().ok()),
                kind: if attribute(attrs, "disabled").is_some() { "disabled".into() } else {
                    let kind = attribute(attrs, "type").unwrap_or_else(|| if tag == "button" { "submit".into() } else { "text".into() }).to_ascii_lowercase();
                    // Fields for mail addresses, numbers and everything unknown are for text
                    if tag != "input" || matches!(kind.as_str(), "text" | "search" | "password" | "hidden" | "submit" | "button" | "reset" | "checkbox" | "radio" | "file" | "image" | "range" | "color") { kind } else { "text".into() }
                },
            })
        } else { None };
        if matches!(tag.as_str(), "title" | "textarea") {
            let end = find_end(rest, &tag);
            let text = entities(&rest[..end.unwrap_or(rest.len())]);
            // The first line break is only there for the eye
            let text = if tag == "textarea" { text.strip_prefix('\n').map(str::to_owned).unwrap_or(text) } else { text };
            let control = (tag == "textarea").then(|| FormData { id: count, action: String::new(), method: String::new(), name: attribute(attrs, "name").unwrap_or_default(), value: text.clone(),
                kind: if attribute(attrs, "disabled").is_some() { "disabled" } else { "textarea" }.into(), node: attribute(attrs, "marder-node").and_then(|v| v.parse().ok()) });
            rest = end.and_then(|i| rest[i..].find('>').map(|n| &rest[i + n + 1..])).unwrap_or("");
            stack.last_mut().unwrap().children.push(Node::Element { tag, href, id, class, style, image, control, attrs: if whole { all_attributes(attrs) } else { others(attrs) }, children: vec![Node::Text(text)] });
            continue;
        }
        if tag == "source" && around.is_none() && stack.last().is_some_and(|f| f.tag == "picture")
            && attribute(attrs, "type").is_none_or(|t| matches!(t.trim(), "image/webp" | "image/jpeg" | "image/png" | "image/gif" | "image/svg+xml")) {
            around = picture(attrs).filter(|v| !v.starts_with("data:")).map(|v| (stack.len(), v));
        }
        let mut attrs_kept = if whole { all_attributes(attrs) } else { others(attrs) };
        attrs_kept.retain(|(n, _)| n != "marder-details" && n != "marder-field");
        if let ("button", Some(c), false) = (tag.as_str(), &control, whole) { if c.kind == "submit" { attrs_kept.push(("marder-field".into(), format!("marder:field/{}", c.id))); } }
        if tag == "details" && !whole { attrs_kept.push(("marder-details".into(), format!("marder:details/{count}"))); }
        let void = is_void(&tag);
        // At the deepest level the content continues in the element around it
        if void || stack.len() >= MAX_DEPTH {
            stack.last_mut().unwrap().children.push(Node::Element { tag, href, id, class, style, image, control, attrs: attrs_kept, children: vec![] });
        } else {
            let own = if tag.contains('-') { picture(attrs).filter(|v| !v.starts_with("data:")) } else { None };
            stack.push(Frame { tag, href, id, class, style, control, attrs: attrs_kept, children: vec![] });
            if let Some(own) = own { around = Some((stack.len(), own)); }
        }
    }
    while stack.len() > 1 { close(&mut stack); }
    Ok(Document { children: stack.pop().unwrap().children, styles })
}

fn heading(tag: &str) -> bool { matches!(tag, "h1" | "h2" | "h3" | "h4" | "h5" | "h6") }

fn element(tag: &str) -> Node {
    Node::Element { tag: tag.into(), href: None, id: None, class: None, style: None, image: None, control: None, attrs: vec![], children: vec![] }
}

fn finish_list(stack: &mut [Frame], chosen: Option<usize>) {
    if let Some(Node::Element { children, .. }) = stack.last_mut().and_then(|f| f.children.last_mut()) {
        *children = only_chosen(std::mem::take(children), chosen);
    }
}

/// Names in drawings have large letters that a page may leave out.
fn drawing(text: &str) -> String {
    const NAMES: [&str; 22] = ["viewBox", "preserveAspectRatio", "gradientUnits", "gradientTransform", "spreadMethod", "patternUnits", "patternContentUnits", "patternTransform", "clipPathUnits", "maskUnits", "maskContentUnits",
        "markerWidth", "markerHeight", "markerUnits", "refX", "refY", "stdDeviation", "linearGradient", "radialGradient", "clipPath", "textPath", "startOffset"];
    let mut out = text.to_owned();
    for name in NAMES {
        let small = name.to_ascii_lowercase();
        if !out.contains(&small) { continue; }
        for (before, after) in [(" ", "="), ("<", " "), ("</", ">"), ("<", ">")] { out = out.replace(&format!("{before}{small}{after}"), &format!("{before}{name}{after}")); }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test] fn only_scripts_see_comments() {
        assert_eq!(parse("a<!--$-->b").unwrap().children.len(), 2);
        let d = parse_whole("a<!--$?--><!-->b<!--x").unwrap();
        let marks: Vec<&str> = d.children.iter().filter_map(|n| match n { Node::Element { tag, children, .. } if tag == "#comment" => match &children[..] { [Node::Text(t)] => Some(t.as_str()), _ => None }, _ => None }).collect();
        assert_eq!((d.children.len(), marks), (5, vec!["$?", "", "x"]));
    }
    #[test] fn drawings_get_their_names_back() {
        assert_eq!(super::drawing("<svg viewbox='0 0 1 1'><lineargradient id=a></lineargradient><path clip-path='x'/></svg>"), "<svg viewBox='0 0 1 1'><linearGradient id=a></linearGradient><path clip-path='x'/></svg>");
    }
    use super::*;
    #[test] fn get_forms_encode_edits_and_selected_submit() {
        let d = parse("<form><input name='q' value='old'><input type='hidden' name='lang' value='de'><button name='go' value='yes'>Go</button><button name='other' value='no'>Other</button></form>").unwrap();
        let form = &d.forms()[0];
        assert_eq!(form.get_query(&[(0, "Grüße & Wald".into())], Some(2)).as_deref(),
            Some("q=Gr%C3%BC%C3%9Fe+%26+Wald&lang=de&go=yes"));
        let post = Form { method: "post".into(), ..form.clone() };
        assert!(post.get_query(&[], None).is_none());
        assert!(form.get_query(&[(0, "x".repeat(4097))], None).is_none());
    }
    #[test] fn reads_form_controls_without_passwords_or_disabled_fields() {
        let d = parse("<form action='/search' method='GET'><input name='q' value='hello'><input type='hidden' name='lang' value='de'><input type='password' name='secret'><input disabled name='off'><button name='go' value='1'>Go</button></form>").unwrap();
        let forms = d.forms();
        assert_eq!(forms.len(), 1);
        assert_eq!(forms[0].action, "/search");
        assert_eq!(forms[0].method, "get");
        assert_eq!(forms[0].fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["q", "lang", "go"]);
    }
    #[test] fn boxes_can_be_clicked() {
        let mut page = parse("<form><input type=checkbox name=a><input type=radio name=r value=1 checked><input type=radio name=r value=2><textarea name=t>\nold</textarea></form><form><input type=radio name=r value=3 checked></form>").unwrap();
        fn boxes(nodes: &[Node], out: &mut Vec<usize>) { for n in nodes { if let Node::Element { control, children, .. } = n { if let Some(c) = control { if matches!(c.kind.as_str(), "checkbox" | "radio") { out.push(c.id); } } boxes(children, out); } } }
        let mut ids = Vec::new(); boxes(&page.children, &mut ids);
        let query = |page: &Document, n: usize| page.forms()[n].get_query(&[], None).unwrap();
        assert_eq!((query(&page, 0).as_str(), query(&page, 1).as_str()), ("r=1&t=old", "r=3"));
        assert!(page.click_box(ids[0]) && page.click_box(ids[2]) && !page.click_box(9999));
        assert_eq!((query(&page, 0).as_str(), query(&page, 1).as_str()), ("a=on&r=2&t=old", "r=3"));
        assert!(page.click_box(ids[0]) && page.click_box(ids[2]));
        assert_eq!(query(&page, 0), "r=2&t=old");
        let field = page.forms()[0].fields.iter().find(|f| f.kind == "textarea").unwrap().id;
        assert!(page.set_field_value(field, "new"));
        assert_eq!(query(&page, 0), "r=2&t=new");
    }
    #[test] fn fields_outside_of_forms_are_found() {
        let forms = parse("<input id=a marder-node=7><form method=''><input name=q></form><div><input type=email></div><button>x</button>").unwrap().forms();
        assert_eq!(forms.iter().map(|f| (f.method.as_str(), f.fields.len())).collect::<Vec<_>>(), [("get", 1), ("", 2)]);
        assert_eq!(forms[1].fields[0].node, Some(7));
        assert_eq!(forms[1].get_query(&[], None), None);
    }
    #[test] fn forms_send_all_of_their_fields() {
        let form = parse("<form><input type=email name=mail value=a@b><input type=checkbox name=yes checked><input type=checkbox name=no><input type=radio name=r value=2 checked>\
            <select name=s><option value=1>One<option value=2 selected>Two</select><select name=t><option>First one<option>Second</select><textarea name=text>Some words</textarea><textarea name=off disabled>x</textarea><button>Go</button></form>").unwrap().forms().remove(0);
        assert_eq!(form.get_query(&[(0, "c@d".into())], None).as_deref(), Some("mail=c%40d&yes=on&r=2&s=2&t=First+one&text=Some+words"));
    }
    #[test] fn many_drawings_without_an_end_are_fast_for_scripts() {
        let start = std::time::Instant::now();
        assert!(parse_whole(&"<svg>".repeat(100_000)).is_ok());
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
    }
    #[test] fn parses_links_and_entities() {
        let d = parse("<P>A &amp; B <a HREF='https://x/?a=1&amp;b=2'>go</a></P>").unwrap();
        let Node::Element { tag, children, .. } = &d.children[0] else { panic!() };
        assert_eq!(tag, "p");
        assert_eq!(children[0], Node::Text("A & B ".into()));
        assert!(matches!(&children[1], Node::Element { href: Some(h), .. } if h == "https://x/?a=1&b=2"));
    }
    #[test] fn bounds_and_malformed_input() {
        assert_eq!(parse(&"x".repeat(MAX_BYTES + 1)), Err(Error::TooLarge));
        assert!(parse(&"<div>".repeat(130)).is_ok());
        assert!(parse("<p>unfinished <a href='").is_ok());
        assert!(parse("<!-- x --> <script>bad <p></script><p>ok").is_ok());
    }
    #[test] fn collects_styles_in_document_order() {
        let d = parse("<style>p{color:red}</style><link rel='stylesheet' href='a.css'><style>b{color:blue}</style>").unwrap();
        assert_eq!(d.styles, vec![StyleSource::Inline("p{color:red}".into()),
            StyleSource::Link("a.css".into()), StyleSource::Inline("b{color:blue}".into())]);
    }
    /// The page in short: names of elements with their content in brackets, and text.
    fn short(html: &str) -> String {
        fn write(nodes: &[Node], out: &mut String) {
            for node in nodes {
                match node {
                    Node::Text(t) => out.push_str(t),
                    Node::Element { tag, children, .. } => { out.push_str(tag); out.push('('); write(children, out); out.push(')'); }
                }
            }
        }
        let mut out = String::new();
        write(&parse(html).unwrap().children, &mut out);
        out
    }
    #[test] fn tags_that_may_be_left_out() {
        for (html, want) in [
            ("<p>a<p>b<div>c</div>", "p(a)p(b)div(c)"), ("<ul><li>a<li>b<ul><li>c</ul><li>d</ul>", "ul(li(a)li(bul(li(c)))li(d))"),
            ("<dl><dt>a<dd>b<dt>c</dl>", "dl(dt(a)dd(b)dt(c))"), ("<table><tr><td>a<td>b<tr><td>c</table>d", "table(tr(td(a)td(b))tr(td(c)))d"),
            ("<table><thead><tr><th>a<tbody><tr><td>b</table>", "table(thead(tr(th(a)))tbody(tr(td(b))))"),
            ("<table><td>a<td>b<tr><td>c</table>", "table(tr(td(a)td(b))tr(td(c)))"),
            ("<table><tr><td><table><tr><td>a</table>b<td>c</table>", "table(tr(td(table(tr(td(a)))b)td(c)))"),
            ("<div><table><tr><td>a</div>b</table>c</div>d", "div(table(tr(td(ab)))c)d"), ("<h1>a</h2>b", "h1(a)b"), ("<a href=x>a<a href=y>b", "a(a)a(b)"),
            ("<html><head><title>a<b></title><body>b</body></html>c", "html(head(title(a<b>))body(bc))"), ("a</br>b</p>c", "abr()bc"),
            ("<select><option>a<option selected>b<option>c</select>d", "select(option(b))d"), ("<select><optgroup><option>a</select>", "select(option(a))"),
        ] { assert_eq!(short(html), want, "{html}"); }
    }
    #[test] fn text_and_hidden_parts() {
        for (html, want) in [
            ("a < b && c <3", "a < b && c <3"), ("<script>if (a</b/.test(x)) '<p>'</script>x", "x"), ("a<svg><title>t</title><path/></svg>b", "asvg()b"),
            ("<noscript>a</noscript>", "noscript(a)"), ("<textarea><b>x</b></textarea>", "textarea(<b>x</b>)"), ("<div/>a", "div(a)"), ("a<!-->b<!-- c -- > -->d", "abd"),
            ("<iframe>x", "x"), ("<p title=\"a > b\">c", "p(c)"), ("<p class=it's>a</p>b", "p(a)b"), ("&eacute;&nbsp;&hellip;&#8364;&#x41;&nix;&amp", "\u{e9}\u{a0}\u{2026}\u{20ac}A&nix;&"),
        ] { assert_eq!(short(html), want, "{html}"); }
    }
    #[test] fn pictures_and_old_attributes() {
        let d = parse("<img src='data:x' data-src='a.jpg' width='40px'><font color=red size=1>a</font><p hidden style='color:blue'>b</p><img srcset='b.png 2x, c.png'>").unwrap();
        let Node::Element { image: Some(i), .. } = &d.children[0] else { panic!() };
        assert_eq!((i.src.as_str(), i.width), ("a.jpg", Some(40)));
        assert!(matches!(&d.children[1], Node::Element { style: Some(s), .. } if s == "color:red;font-size:x-small;"));
        assert!(matches!(&d.children[2], Node::Element { style: Some(s), .. } if s == "display:none;color:blue"));
        assert!(matches!(&d.children[3], Node::Element { image: Some(i), .. } if i.src == "c.png"));
        // The element around an image can know the real address
        for (html, want) in [("<a-img src='a.png'><img src='data:x'></a-img>", "a.png"), ("<a-img src='a.png'><img src='b.png'></a-img>", "b.png"),
            ("<picture><source type='image/avif' srcset='a.avif'><source srcset='s.webp 300w, m.webp 900w, l.webp 2000w' type='image/webp'><img></picture>", "m.webp"),
            ("<picture><source srcset='a.webp'></picture><img src='data:x'>", "data:x")] {
            let d = parse(html).unwrap();
            fn first(nodes: &[Node]) -> Option<String> { nodes.iter().find_map(|n| match n { Node::Element { image: Some(i), .. } => Some(i.src.clone()), Node::Element { children, .. } => first(children), _ => None }) }
            assert_eq!(first(&d.children).as_deref(), Some(want), "{html}");
        }
    }
    #[test] fn sheets_for_paper_are_left_out() {
        let d = parse("<link rel=stylesheet media=print href=a><link rel='alternate stylesheet' href=b><link rel=stylesheet href=c><style media=print>x</style>").unwrap();
        assert_eq!(d.styles, vec![StyleSource::Link("c".into())]);
    }
    #[test] fn never_panics_on_broken_pages() {
        let page = "<!DOCTYPE html><html><p a='x>ü' b=\"&#xFFFFFFFF;\"><table><td></ul></table><select><option selected></select></ü><img src=ä><!-- </p><style>a{</STYLE ><a name=&amp;>";
        for i in 0..page.len() { for j in i..=page.len() { if let Some(part) = page.get(i..j) { parse(part).unwrap(); } } }
    }
    #[test] fn a_large_page_is_fast() {
        let start = std::time::Instant::now();
        let page = "<div class='a b'><p>Text <a href='/x'>Link</a><ul><li>1<li>2</ul></div>".repeat(20_000);
        assert!(parse(&page).is_ok() && parse(&"</x".repeat(100_000)).is_ok() && parse(&"<svg>".repeat(50_000)).is_ok());
        assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    }
    #[test] fn templates_end_with_the_outer_one() {
        let d = parse("a<template><template><i>x</i></template><b>y</b></template>c<template>").unwrap();
        assert_eq!(d.children.iter().map(|n| match n { Node::Text(t) => t.as_str(), _ => "?" }).collect::<String>(), "ac");
    }
    #[test] fn whole_pages_keep_everything() {
        let d = parse_whole("<p id=a href='x' onclick='go()'>T</p><script src=a.js>if (a < b) {}</script><svg><path d='M0'/></svg><select><option>1<option selected>2</select>").unwrap();
        let Node::Element { attrs, .. } = &d.children[0] else { panic!() };
        assert_eq!(attrs.iter().map(|a| a.0.as_str()).collect::<Vec<_>>(), ["id", "href", "onclick"]);
        assert!(matches!(&d.children[1], Node::Element { children, .. } if children[..] == [Node::Text("if (a < b) {}".into())]));
        assert!(matches!(&d.children[2], Node::Element { children, .. } if children[..] == [Node::Text("<path d='M0'/>".into())]));
        assert!(matches!(&d.children[3], Node::Element { children, .. } if children.len() == 2));
    }
}
