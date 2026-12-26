//! A bounded, deliberately small HTML reader for the first Marder pages.

pub const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_NODES: usize = 50_000;
const MAX_DEPTH: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Element { tag: String, href: Option<String>, id: Option<String>, class: Option<String>,
        style: Option<String>, image: Option<ImageInfo>, control: Option<FormData>, children: Vec<Node> },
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
            let value = if matches!(field.kind.as_str(), "text" | "search") {
                edits.iter().find(|(index, _)| *index == i).map(|(_, v)| v.as_str()).unwrap_or(&field.value)
            } else { &field.value };
            if value.len() > 4096 || field.name.len() > 1024 { return None; }
            pairs.push(format!("{}={}", encode(&field.name), encode(value)));
        }
        let query = pairs.join("&");
        (query.len() <= 8192).then_some(query)
    }
}

impl Document {
    pub fn set_field_value(&mut self, id: usize, value: &str) -> bool {
        fn update(nodes: &mut [Node], id: usize, value: &str) -> bool {
            for node in nodes {
                if let Node::Element { control, children, .. } = node {
                    if let Some(c) = control {
                        if c.id == id && matches!(c.kind.as_str(), "text" | "search") {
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

    pub fn forms(&self) -> Vec<Form> {
        fn fields(nodes: &[Node], out: &mut Vec<FormData>) {
            for node in nodes {
                if out.len() >= 128 { break; }
                if let Node::Element { tag, control, children, .. } = node {
                    if tag == "form" { continue; }
                    if matches!(tag.as_str(), "input" | "button") {
                        if let Some(c) = control {
                            if (!c.name.is_empty() || c.kind == "submit") && matches!(c.kind.as_str(), "text" | "search" | "hidden" | "submit") {
                                out.push(c.clone());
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
        result
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error { TooLarge, TooDeep, TooManyNodes }

struct Frame { tag: String, href: Option<String>, id: Option<String>, class: Option<String>,
    style: Option<String>, control: Option<FormData>, children: Vec<Node> }

fn close(stack: &mut Vec<Frame>) {
    if stack.len() <= 1 { return; }
    let f = stack.pop().unwrap();
    stack.last_mut().unwrap().children.push(Node::Element {
        tag: f.tag, href: f.href, id: f.id, class: f.class, style: f.style, image: None, control: f.control, children: f.children,
    });
}

fn entities(text: &str) -> String {
    let mut result = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('&') {
        result.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let decoded = rest.char_indices().take(13).find(|(_, c)| *c == ';').map(|(n, _)| n).and_then(|n| {
            let key = &rest[..n];
            let c = match key {
                "amp" => '&', "lt" => '<', "gt" => '>', "quot" => '"',
                "apos" => '\'', "nbsp" => '\u{a0}',
                _ => {
                    let value = if let Some(hex) = key.strip_prefix("#x").or_else(|| key.strip_prefix("#X")) {
                        u32::from_str_radix(hex, 16).ok()
                    } else { key.strip_prefix('#').and_then(|v| v.parse().ok()) };
                    char::from_u32(value?).filter(|c| *c != '\0').unwrap_or('\u{fffd}')
                }
            };
            Some((n, c))
        });
        if let Some((n, c)) = decoded { result.push(c); rest = &rest[n + 1..]; }
        else { result.push('&'); }
    }
    result.push_str(rest);
    result
}

fn attribute(mut attrs: &str, wanted: &str) -> Option<String> {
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
        if name.eq_ignore_ascii_case(wanted) { return Some(entities(value)); }
    }
    None
}

pub fn parse(input: &str) -> Result<Document, Error> {
    if input.len() > MAX_BYTES { return Err(Error::TooLarge); }
    let mut stack = vec![Frame { tag: String::new(), href: None, id: None, class: None, style: None, control: None, children: vec![] }];
    let mut styles = Vec::new();
    let mut style_bytes = 0;
    let mut rest = input;
    let mut count = 0;
    while !rest.is_empty() {
        count += 1;
        if count > MAX_NODES { return Err(Error::TooManyNodes); }
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map(|n| &rest[n + 3..]).unwrap_or("");
            continue;
        }
        if !rest.starts_with('<') {
            let n = rest.find('<').unwrap_or(rest.len());
            stack.last_mut().unwrap().children.push(Node::Text(entities(&rest[..n])));
            rest = &rest[n..];
            continue;
        }
        // A quoted > does not end a tag.
        let mut quote = None;
        let end = rest.char_indices().skip(1).find_map(|(i, c)| {
            if let Some(q) = quote { if c == q { quote = None; } }
            else if c == '"' || c == '\'' { quote = Some(c); }
            else if c == '>' { return Some(i); }
            None
        });
        let Some(end) = end else {
            stack.last_mut().unwrap().children.push(Node::Text(rest.to_owned()));
            break;
        };
        let raw = rest[1..end].trim();
        rest = &rest[end + 1..];
        if raw.starts_with(['!', '?']) || raw.is_empty() { continue; }
        if let Some(closing) = raw.strip_prefix('/') {
            let tag = closing.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
            if let Some(i) = stack.iter().rposition(|f| f.tag == tag).filter(|&i| i > 0) {
                while stack.len() > i { close(&mut stack); }
            }
            continue;
        }
        let n = raw.find(|c: char| c.is_whitespace() || c == '/').unwrap_or(raw.len());
        let tag = raw[..n].to_ascii_lowercase();
        if !tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') { continue; }
        if tag == "p" || tag == "li" {
            if stack.last().unwrap().tag == tag { close(&mut stack); }
        }
        if matches!(tag.as_str(), "td" | "th" | "tr") {
            if let Some(table) = stack.iter().rposition(|f| f.tag == "table") {
                let target = if tag == "tr" {
                    stack.iter().enumerate().skip(table + 1).find(|(_, f)| f.tag == "tr").map(|(i, _)| i)
                } else {
                    stack.iter().enumerate().skip(table + 1).find(|(_, f)| matches!(f.tag.as_str(), "td" | "th")).map(|(i, _)| i)
                };
                if let Some(i) = target { while stack.len() > i { close(&mut stack); } }
            }
        }
        // Raw text cannot introduce visible elements.
        if tag == "script" || tag == "style" {
            let closing = format!("</{tag}");
            let end = rest.as_bytes().windows(closing.len()).position(|w| w.eq_ignore_ascii_case(closing.as_bytes()));
            if tag == "style" {
                let css = &rest[..end.unwrap_or(rest.len())];
                if style_bytes + css.len() <= 65_536 && styles.len() < 64 {
                    style_bytes += css.len();
                    styles.push(StyleSource::Inline(css.to_owned()));
                }
            }
            rest = end.map(|i| &rest[i..]).unwrap_or("");
            continue;
        }
        let attrs = &raw[n..];
        let href = if tag == "a" || tag == "link" { attribute(attrs, "href") } else { None };
        if tag == "link" && attribute(attrs, "rel").is_some_and(|r|
            r.split_whitespace().any(|v| v.eq_ignore_ascii_case("stylesheet"))) && styles.len() < 64 {
            if let Some(url) = href.as_ref().filter(|v| v.len() <= 2048) {
                styles.push(StyleSource::Link(url.clone()));
            }
        }
        let id = attribute(attrs, "id");
        let class = attribute(attrs, "class");
        let style = attribute(attrs, "style");
        let image = if tag == "img" {
            attribute(attrs, "src").filter(|src| src.len() <= 2048).map(|src| ImageInfo {
                src, alt: attribute(attrs, "alt").unwrap_or_default().chars().take(256).collect(),
                width: attribute(attrs, "width").and_then(|v| v.parse::<u32>().ok()).filter(|&n| n > 0),
                height: attribute(attrs, "height").and_then(|v| v.parse::<u32>().ok()).filter(|&n| n > 0),
            })
        } else { None };
        let control = if matches!(tag.as_str(), "form" | "input" | "button") {
            Some(FormData {
                id: count,
                action: attribute(attrs, "action").unwrap_or_default(),
                method: attribute(attrs, "method").unwrap_or_else(|| "get".into()).to_ascii_lowercase(),
                name: attribute(attrs, "name").unwrap_or_default(),
                value: attribute(attrs, "value").unwrap_or_default(),
                kind: if attribute(attrs, "disabled").is_some() { "disabled".into() } else {
                    attribute(attrs, "type").unwrap_or_else(|| if tag == "button" { "submit".into() } else { "text".into() }).to_ascii_lowercase()
                },
            })
        } else { None };
        let void = matches!(tag.as_str(), "br" | "hr" | "img" | "input" | "meta" | "link" | "source" | "wbr");
        if void || raw.ends_with('/') {
            stack.last_mut().unwrap().children.push(Node::Element { tag, href, id, class, style, image, control, children: vec![] });
        } else {
            if stack.len() >= MAX_DEPTH { return Err(Error::TooDeep); }
            stack.push(Frame { tag, href, id, class, style, control, children: vec![] });
        }
    }
    while stack.len() > 1 { close(&mut stack); }
    Ok(Document { children: stack.pop().unwrap().children, styles })
}

#[cfg(test)]
mod tests {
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
    #[test] fn parses_links_and_entities() {
        let d = parse("<P>A &amp; B <a HREF='https://x/?a=1&amp;b=2'>go</a></P>").unwrap();
        let Node::Element { tag, children, .. } = &d.children[0] else { panic!() };
        assert_eq!(tag, "p");
        assert_eq!(children[0], Node::Text("A & B ".into()));
        assert!(matches!(&children[1], Node::Element { href: Some(h), .. } if h == "https://x/?a=1&b=2"));
    }
    #[test] fn bounds_and_malformed_input() {
        assert_eq!(parse(&"x".repeat(MAX_BYTES + 1)), Err(Error::TooLarge));
        assert_eq!(parse(&"<div>".repeat(130)), Err(Error::TooDeep));
        assert!(parse("<p>unfinished <a href='").is_ok());
        assert!(parse("<!-- x --> <script>bad <p></script><p>ok").is_ok());
    }
    #[test] fn collects_styles_in_document_order() {
        let d = parse("<style>p{color:red}</style><link rel='stylesheet' href='a.css'><style>b{color:blue}</style>").unwrap();
        assert_eq!(d.styles, vec![StyleSource::Inline("p{color:red}".into()),
            StyleSource::Link("a.css".into()), StyleSource::Inline("b{color:blue}".into())]);
    }
}
