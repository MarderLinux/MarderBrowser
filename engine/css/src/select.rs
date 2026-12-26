//! Selectors. What depends on the mouse, on siblings or on attributes never matches.
use crate::Element;

pub(crate) type Weight = (u16, u16, u16);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Join { Inside, Child }

enum Test { Never, Root, Link, Not(Vec<Compound>), Any(Vec<Compound>) }

#[derive(Default)]
pub(crate) struct Compound { pub tag: Option<String>, pub id: Option<String>, pub classes: Vec<String>, tests: Vec<Test> }

pub(crate) struct Selector { parts: Vec<(Join, Compound)>, pub weight: Weight }

fn add(a: Weight, b: Weight) -> Weight { (a.0.saturating_add(b.0), a.1.saturating_add(b.1), a.2.saturating_add(b.2)) }

/// Reads a name and resolves its escapes, for example the class `md\:flex`.
fn name(text: &str) -> Option<(String, &str)> {
    let mut out = String::new();
    let mut chars = text.char_indices().peekable();
    let mut end = text.len();
    while let Some((i, c)) = chars.next() {
        if c == '\\' {
            let (_, next) = chars.next()?;
            let Some(mut n) = next.to_digit(16) else { out.push(next); continue; };
            for _ in 0..5 { let Some(d) = chars.peek().and_then(|(_, c)| c.to_digit(16)) else { break; }; n = n * 16 + d; chars.next(); }
            if chars.peek().is_some_and(|(_, c)| c.is_whitespace()) { chars.next(); }
            out.push(char::from_u32(n).filter(|c| *c != '\0').unwrap_or('\u{fffd}'));
        } else if c.is_ascii_alphanumeric() || c == '-' || c == '_' || !c.is_ascii() { out.push(c); }
        else { end = i; break; }
    }
    (!out.is_empty()).then(|| (out, &text[end..]))
}

/// The content of the brackets at the beginning and what follows them.
fn brackets(text: &str) -> Option<(&str, &str)> {
    let (mut depth, mut quote) = (0, None);
    for (i, c) in text.char_indices() {
        if let Some(q) = quote { if c == q { quote = None; } continue; }
        match c {
            '"' | '\'' => quote = Some(c),
            '(' | '[' => depth += 1,
            ')' | ']' => { depth -= 1; if depth == 0 { return Some((&text[1..i], &text[i + 1..])); } }
            _ => {}
        }
    }
    None
}

impl Compound {
    /// Reads one compound selector and its weight, returns the rest of the text.
    fn parse(text: &str, depth: usize) -> Option<(Self, Weight, &str)> {
        let mut out = Self::default();
        let mut weight = (0, 0, 0);
        let mut rest = text;
        if let Some(after) = rest.strip_prefix('*') { rest = after; }
        else if !rest.starts_with(['.', '#', '[', ':']) {
            let (tag, after) = name(rest)?;
            out.tag = Some(tag.to_ascii_lowercase()); weight.2 = 1; rest = after;
        }
        loop {
            if let Some(after) = rest.strip_prefix('.') {
                let (class, after) = name(after)?;
                out.classes.push(class); weight.1 += 1; rest = after;
            } else if let Some(after) = rest.strip_prefix('#') {
                let (id, after) = name(after)?;
                if out.id.as_ref().is_some_and(|old| *old != id) { out.tests.push(Test::Never); }
                out.id = Some(id); weight.0 += 1; rest = after;
            } else if rest.starts_with('[') {
                let (inside, after) = brackets(rest)?;
                // Links nearly always have an address
                out.tests.push(if inside.trim() == "href" { Test::Link } else { Test::Never });
                weight.1 += 1; rest = after;
            } else if rest.starts_with("::") { return None; }
            else if let Some(after) = rest.strip_prefix(':') {
                let (pseudo, after) = name(after)?;
                let (args, after) = if after.starts_with('(') { let (a, b) = brackets(after)?; (Some(a), b) } else { (None, after) };
                let pseudo = pseudo.to_ascii_lowercase();
                rest = after;
                match (pseudo.as_str(), args) {
                    ("before" | "after" | "first-line" | "first-letter", _) => return None,
                    ("root" | "scope", None) => { out.tests.push(Test::Root); weight.1 += 1; }
                    ("link" | "any-link", None) => { out.tests.push(Test::Link); weight.1 += 1; }
                    ("not" | "is" | "where" | "matches" | "-webkit-any" | "-moz-any", Some(args)) => {
                        if depth >= 4 { return None; }
                        let (mut list, mut most) = (Vec::new(), (0, 0, 0));
                        for item in crate::value::split(args, Some(',')) {
                            // An unknown part inside of :not() excludes nothing
                            let Some((c, w, "")) = Self::parse(item, depth + 1) else { continue; };
                            most = most.max(w); list.push(c);
                        }
                        if pseudo != "where" { weight = add(weight, most); }
                        out.tests.push(if pseudo == "not" { Test::Not(list) } else { Test::Any(list) });
                    }
                    ("enabled" | "read-write" | "defined", None) => weight.1 += 1,
                    _ => { out.tests.push(Test::Never); weight.1 += 1; }
                }
            } else { break; }
        }
        (rest.len() < text.len()).then_some((out, weight, rest))
    }

    pub fn matches(&self, e: &Element<'_>) -> bool {
        self.tag.as_ref().map_or(true, |s| s == e.tag)
            && self.id.as_ref().map_or(true, |s| Some(s.as_str()) == e.id)
            && self.classes.iter().all(|s| e.class.is_some_and(|c| c.split_ascii_whitespace().any(|v| v == s)))
            && self.tests.iter().all(|t| match t {
                Test::Never => false,
                Test::Root => e.tag == "html",
                Test::Link => e.tag == "a",
                Test::Not(list) => !list.iter().any(|c| c.matches(e)),
                Test::Any(list) => list.iter().any(|c| c.matches(e)),
            })
    }

    fn possible(&self) -> bool { !self.tests.iter().any(|t| matches!(t, Test::Never)) }
}

impl Selector {
    pub fn parse(text: &str) -> Option<Self> {
        let mut rest = text.trim();
        if rest.is_empty() || rest.len() > 1024 { return None; }
        let mut out = Self { parts: Vec::new(), weight: (0, 0, 0) };
        let mut join = Join::Inside;
        loop {
            let (compound, weight, after) = Compound::parse(rest, 0)?;
            if !compound.possible() || out.parts.len() >= 24 { return None; }
            out.parts.push((join, compound));
            out.weight = add(out.weight, weight);
            let next = after.trim_start();
            if next.is_empty() { return Some(out); }
            join = if next.starts_with('>') { Join::Child }
                else if next.starts_with(['+', '~', '|', ',']) || next.len() == after.len() { return None; } else { Join::Inside };
            rest = next.strip_prefix('>').unwrap_or(next).trim_start();
        }
    }

    pub fn last(&self) -> &Compound { &self.parts.last().unwrap().1 }

    pub fn matches(&self, e: &Element<'_>, ancestors: &[Element<'_>]) -> bool {
        // Bounds the search of hostile selectors in deep pages
        let mut steps = 4096;
        self.last().matches(e) && self.above(self.parts.len() - 1, ancestors, &mut steps)
    }

    fn above(&self, part: usize, ancestors: &[Element<'_>], steps: &mut usize) -> bool {
        if part == 0 { return true; }
        let wanted = &self.parts[part - 1].1;
        let child = self.parts[part].0 == Join::Child;
        for (i, e) in ancestors.iter().enumerate().rev() {
            if *steps == 0 { return false; }
            *steps -= 1;
            if wanted.matches(e) && self.above(part - 1, &ancestors[..i], steps) { return true; }
            if child { return false; }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn e<'a>(tag: &'a str, id: Option<&'a str>, class: Option<&'a str>) -> Element<'a> { Element { tag, id, class } }
    #[test] fn combinators_and_functions() {
        let chain = [e("html", None, None), e("body", None, None), e("nav", Some("top"), Some("bar wide")), e("ul", None, None)];
        let li = e("li", None, Some("md:flex item"));
        for (text, want) in [("li", true), ("nav li", true), ("nav > li", false), ("nav > ul > li", true), ("body ul>li.item", true), (":root li", true),
            ("#top .item", true), (".bar.narrow li", false), ("li:not(.item)", false), ("li:not(.other, :first-child)", true), (":is(ol, ul) li", true),
            (".md\\:flex", true), ("*", true), ("html > li", false)] {
            assert_eq!(Selector::parse(text).unwrap().matches(&li, &chain), want, "{text}");
        }
        for text in ["", "li:hover", "li + li", "li::before", "li:before", "a[target]", "li:nth-child(2)", ">", "li >", "a||b", "li:not(", "\\"] {
            assert!(Selector::parse(text).is_none(), "{text}");
        }
    }
    #[test] fn weights() {
        for (text, want) in [("li", (0, 0, 1)), ("ul li.a", (0, 1, 2)), ("#a:not(.b)", (1, 1, 0)), (":where(#a) p", (0, 0, 1)), (":is(#a, p)", (1, 0, 0))] {
            assert_eq!(Selector::parse(text).unwrap().weight, want, "{text}");
        }
    }
    #[test] fn hostile_selectors_end() {
        let chain: Vec<_> = (0..128).map(|_| e("div", None, None)).collect();
        let text = format!("p {}div", "div ".repeat(20));
        assert!(!Selector::parse(&text).unwrap().matches(&e("div", None, None), &chain));
        assert!(Selector::parse(&":not(".repeat(300)).is_none());
    }
}
