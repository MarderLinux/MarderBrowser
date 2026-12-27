//! Reads stylesheets. A mistake only costs the rule or the declaration it is in.
use crate::{select::Selector, value::{pixels, split, Media, Units}};
use std::rc::Rc;

const MAX_BYTES: usize = 12 * 1024 * 1024;
const MAX_RULES: usize = 150_000;

#[derive(Clone, Debug)]
pub(crate) struct Declaration { pub name: String, pub value: String, pub important: bool }

pub(crate) struct Rule { pub selector: Selector, pub declarations: Rc<[Declaration]>, pub variables: bool }

/// Finds the first of the wanted bytes outside of quotes, round brackets and escapes.
fn find(text: &str, wanted: &[u8]) -> Option<usize> {
    let (mut quote, mut depth, mut skip) = (0u8, 0usize, false);
    for (i, c) in text.bytes().enumerate() {
        if skip { skip = false; continue; }
        if c == b'\\' { skip = true; continue; }
        if quote != 0 {
            // A line break ends a string that was not closed
            if c == quote || c == b'\n' { quote = 0; }
            continue;
        }
        if wanted.contains(&c) && (depth == 0 || matches!(c, b'{' | b'}')) { return Some(i); }
        match c {
            b'"' | b'\'' => quote = c,
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    None
}

/// The end of a block whose opening bracket is already read.
fn block_end(text: &str) -> usize {
    let (mut i, mut depth) = (0, 1);
    while let Some(n) = find(&text[i..], b"{}") {
        depth = if text.as_bytes()[i + n] == b'{' { depth + 1 } else { depth - 1 };
        if depth == 0 { return i + n; }
        i += n + 1;
    }
    text.len()
}

fn without_comments(sheet: &str) -> String {
    let mut out = String::with_capacity(sheet.len());
    let mut rest = sheet;
    while let Some(i) = rest.find("/*") {
        out.push_str(&rest[..i]);
        out.push(' ');
        rest = rest[i + 2..].find("*/").map_or("", |end| &rest[i + 2 + end + 2..]);
    }
    out.push_str(rest);
    out
}

pub(crate) fn declarations(input: &str) -> Vec<Declaration> {
    let mut out = Vec::new();
    let mut rest = input;
    while !rest.trim_start().is_empty() && out.len() < 512 {
        let end = find(rest, b";{").unwrap_or(rest.len());
        let part = &rest[..end];
        if rest.as_bytes().get(end) == Some(&b'{') && !part.trim_start().starts_with("--") {
            // A rule inside of a rule
            let after = &rest[end + 1..];
            rest = after.get(block_end(after) + 1..).unwrap_or("");
            continue;
        }
        let end = if rest.as_bytes().get(end) == Some(&b'{') { rest.find(';').unwrap_or(rest.len()) } else { end };
        let part = &rest[..end];
        rest = rest.get(end + 1..).unwrap_or("");
        let Some((name, value)) = part.split_once(':') else { continue; };
        let (name, mut value) = (name.trim(), value.trim());
        let mut important = false;
        if let Some((before, last)) = value.rsplit_once('!') {
            if last.trim().eq_ignore_ascii_case("important") { important = true; value = before.trim_end(); }
        }
        if name.is_empty() || value.len() > 8192 || (value.is_empty() && !name.starts_with("--")) { continue; }
        // The names of variables keep their case
        let name = if name.starts_with("--") { name.to_owned() } else { name.to_ascii_lowercase() };
        out.push(Declaration { name, value: value.to_owned(), important });
    }
    out
}

pub(crate) fn read(sheets: &[String], media: Media) -> Vec<Rule> {
    let mut rules = Vec::new();
    let mut bytes = 0;
    for sheet in sheets {
        bytes += sheet.len();
        if bytes > MAX_BYTES { break; }
        rules_of(&without_comments(sheet), media, 0, None, &mut rules);
    }
    rules
}

/// The selectors of a rule inside of another rule, written without the nesting.
fn inside_of(parent: &str, head: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for own in split(head, Some(',')) {
        for outer in split(parent, Some(',')) {
            // Longer ones are not read anyway, and every level could make them a thousand times longer
            if out.len() >= 256 || own.len() + outer.len() > 1024 { continue; }
            let one = if own.contains('&') { own.replace('&', outer) } else { format!("{outer} {own}") };
            if one.len() <= 1024 { out.push(one); }
        }
    }
    out.join(",")
}

/// The rules inside of a rule.
fn nested(body: &str) -> String {
    let (mut out, mut rest) = (String::new(), body);
    while let Some(end) = find(rest, b";{") {
        if rest.as_bytes()[end] == b';' || rest.trim_start().starts_with("--") { rest = &rest[rest[end..].find(';').map_or(rest.len(), |i| end + i + 1)..]; continue; }
        let close = end + 1 + block_end(&rest[end + 1..]);
        out.push_str(&rest[..close]);
        out.push('}');
        rest = rest.get(close + 1..).unwrap_or("");
    }
    out
}

fn style_rule(head: &str, body: &str, media: Media, depth: usize, out: &mut Vec<Rule>) {
    let list: Rc<[Declaration]> = declarations(body).into();
    if !list.is_empty() {
        let variables = list.iter().any(|d| d.name.starts_with("--"));
        for selector in split(head, Some(',')) {
            if out.len() >= MAX_RULES { return; }
            if let Some(selector) = Selector::parse(selector) { out.push(Rule { selector, declarations: list.clone(), variables }); }
        }
    }
    if depth < 8 && body.contains('{') { rules_of(&nested(body), media, depth + 1, Some(head), out); }
}

/// `parent` are the selectors of the rule around the text.
fn rules_of(text: &str, media: Media, depth: usize, parent: Option<&str>, out: &mut Vec<Rule>) {
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '}' || c == ';');
        rest = rest.strip_prefix("<!--").or_else(|| rest.strip_prefix("-->")).unwrap_or(rest);
        if rest.trim_start().is_empty() || out.len() >= MAX_RULES { return; }
        let at = rest.trim_start().starts_with('@');
        let Some(end) = find(rest, if at { b"{;" } else { b"{}" }) else { return; };
        let head = rest[..end].trim();
        let kind = rest.as_bytes()[end];
        rest = &rest[end + 1..];
        if kind != b'{' { continue; }
        let end = block_end(rest);
        let body = &rest[..end];
        rest = rest.get(end + 1..).unwrap_or("");
        if let Some(head) = head.strip_prefix('@') {
            let word = head.find(|c: char| !c.is_ascii_alphabetic() && c != '-').unwrap_or(head.len());
            let (name, condition) = (head[..word].to_ascii_lowercase(), head[word..].trim());
            let used = match name.as_str() {
                "media" => applies(condition, media),
                "supports" => !condition.to_ascii_lowercase().starts_with("not"),
                "layer" | "scope" | "starting-style" => name == "layer",
                "container" => {
                    let inside = condition.find('(').map_or("", |i| &condition[i..]);
                    applies(inside, media)
                }
                _ => false,
            };
            if used && depth < 16 { match parent { Some(parent) => style_rule(parent, body, media, depth + 1, out), None => rules_of(body, media, depth + 1, None, out) } }
            continue;
        }
        match parent { Some(parent) => style_rule(&inside_of(parent, head), body, media, depth, out), None => style_rule(head, body, media, depth, out) }
    }
}

/// Whether a media query fits the window.
pub(crate) fn applies(query: &str, media: Media) -> bool {
    let query = query.to_ascii_lowercase();
    query.trim().is_empty() || split(&query, Some(',')).into_iter().any(|q| {
        let (not, q) = match q.strip_prefix("not ") { Some(q) => (true, q.trim()), None => (false, q.strip_prefix("only ").unwrap_or(q).trim()) };
        condition(q, media, 0).is_some_and(|hit| hit != not)
    })
}

/// None is for conditions that are not known, they do not fit even with `not`.
fn condition(text: &str, media: Media, depth: usize) -> Option<bool> {
    if depth > 8 { return None; }
    let words = split(text, None);
    if words.is_empty() { return None; }
    let (mut result, mut or, mut not) = (None, false, false);
    for word in words {
        match word {
            "and" => { or = false; continue; }
            "or" => { or = true; continue; }
            "not" => { not = true; continue; }
            _ => {}
        }
        let value = if let Some(inside) = word.strip_prefix('(').and_then(|w| w.strip_suffix(')')) {
            let inside = inside.trim();
            if inside.starts_with('(') || inside.starts_with("not ") { condition(inside, media, depth + 1) } else { feature(inside, media) }
        } else { Some(matches!(word, "all" | "screen")) };
        let value = value? != not;
        not = false;
        result = Some(match result { None => value, Some(old) if or => old || value, Some(old) => old && value });
    }
    result
}

fn feature(text: &str, media: Media) -> Option<bool> {
    // 16 pixels are the size of letters in conditions
    let units = Units { em: 16.0, root: 16.0, media, percent: None };
    let size = |v: &str| pixels(v.trim(), units);
    if let Some((name, value)) = text.split_once(':') {
        let (name, value) = (name.trim(), value.trim());
        return Some(match name {
            "min-width" | "min-device-width" => media.width >= size(value)?,
            "max-width" | "max-device-width" => media.width <= size(value)?,
            "min-height" => media.height >= size(value)?,
            "max-height" => media.height <= size(value)?,
            "orientation" => (value == "landscape") == (media.width >= media.height),
            "prefers-color-scheme" => (value == "dark") == media.dark,
            "prefers-reduced-motion" => value == "reduce",
            "hover" | "any-hover" => value == "hover",
            "pointer" | "any-pointer" => value == "fine",
            "min-resolution" | "-webkit-min-device-pixel-ratio" | "min-device-pixel-ratio" => value.trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse::<f32>().is_ok_and(|n| n <= 1.0),
            "scripting" => value == "enabled",
            _ => return None,
        });
    }
    let parts: Vec<&str> = text.split(['<', '>', '=']).map(str::trim).filter(|p| !p.is_empty()).collect();
    if parts.len() == 1 { return Some(matches!(text, "color" | "hover" | "pointer" | "width" | "height")); }
    let value = |p: &str| match p { "width" => Some(media.width), "height" => Some(media.height), _ => size(p) };
    let signs: Vec<&str> = text.split(|c| !matches!(c, '<' | '>' | '=')).filter(|s| !s.is_empty()).collect();
    if signs.len() + 1 != parts.len() || parts.len() > 3 { return None; }
    let mut all = true;
    for (i, sign) in signs.iter().enumerate() {
        let (a, b) = (value(parts[i])?, value(parts[i + 1])?);
        all &= match *sign { "<" => a < b, "<=" => a <= b, ">" => a > b, ">=" => a >= b, "=" => a == b, _ => return None };
    }
    Some(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn media_queries() {
        let media = Media { width: 1000.0, height: 700.0, dark: false };
        for (text, want) in [("", true), ("screen", true), ("print", false), ("not print", true), ("only screen and (min-width: 600px)", true), ("(max-width: 40em)", false),
            ("print, (min-width: 1px)", true), ("(600px <= width < 1200px)", true), ("(width > 1000px)", false), ("(prefers-color-scheme: dark)", false),
            ("(min-width: 1px) and (max-width: 2px)", false), ("(max-width: 2px) or (hover: hover)", true), ("not all and (min-width: 1px)", false),
            ("(unknown: 1)", false), ("not (unknown: 1)", false), ("(", false), ("((min-width: 1px))", true)] {
            assert_eq!(applies(text, media), want, "{text}");
        }
    }
    fn names(css: &str) -> Vec<String> {
        read(&[css.into()], Media::default()).iter().map(|r| format!("{}={}", r.selector.last().tag.clone().unwrap_or_default(), r.declarations.iter().map(|d| d.name.as_str()).collect::<Vec<_>>().join("+"))).collect()
    }
    #[test] fn mistakes_stay_where_they_are() {
        assert_eq!(names("a{color:red;;broken;:x;width:1px}b{height:2px}"), ["a=color+width", "b=height"]);
        assert_eq!(names("} a{color:red} ) { b{x:y} c{color:red"), ["a=color"]);
        assert_eq!(names("a{content:'}';color:red}b{background:url(data:x;y)}"), ["a=content+color", "b=background"]);
        assert_eq!(names("@import 'x.css';@font-face{src:x}@keyframes k{from{top:0}to{top:1px}}a{top:0}"), ["a=top"]);
        assert_eq!(names("@media print{a{top:0}}@media screen{b{top:0}@media (min-width:1px){i{top:0}}}@layer x{u{top:0}}"), ["b=top", "i=top", "u=top"]);
        assert_eq!(names("a{color:red;&:hover{color:blue}top:0}/* b{top:0} */p,q::before,h1{left:0}"), ["a=color+top", "p=left", "::before=left", "h1=left"]);
        assert_eq!(names("@charset \"utf-8\";@layer a,b;a{--X:{a:b};--y:;top:0}"), ["a=--X+--y+top"]);
    }
    #[test] fn rules_inside_of_rules() {
        assert_eq!(names("ul{top:0;& li{left:0;b{color:red}}@media screen{width:1px;i{height:1px}}@media print{u{top:0}}--x:{a:b};}p{top:0}"), ["ul=top+--x", "li=left", "b=color", "ul=width", "i=height", "p=top"]);
        assert_eq!(inside_of("a, .b", "&:hover, > c, .d &, &.e"), "a:hover,.b:hover,a > c,.b > c,.d a,.d .b,a.e,.b.e");
        assert_eq!(names(&"a{".repeat(500)).len(), 0);
    }
    #[test] fn never_panics_on_broken_text() {
        let text = "@media (min-width:1px){a.b\\:c>d:not([x='}']),ü{color:rgb(1 2 3/50%)!important;--ä:url(\"x\\\"y\")}}/**/@x y;";
        for i in 0..=text.len() { for j in i..=text.len() { if let Some(part) = text.get(i..j) { read(&[part.into()], Media::default()); } } }
    }
}
