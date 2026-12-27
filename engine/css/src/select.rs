//! Selectors. What depends on the mouse or on input never matches.
use crate::Place;

pub(crate) type Weight = (u16, u16, u16);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Join { Inside, Child, Next, After }

enum Test {
    Never, Root, Link, Not(Vec<Compound>), Any(Vec<Compound>),
    /// `an+b`, counted from the end, only the same tag
    Nth(i32, i32, bool, bool),
    Attribute(String, Compare, String),
}

#[derive(Clone, Copy)]
enum Compare { There, Same, Word, Language, Begin, End, Part }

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

/// Reads `2n+1`, `odd`, `-n+3` or a number.
fn steps(text: &str) -> Option<(i32, i32)> {
    let t: String = text.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
    match t.as_str() { "odd" => return Some((2, 1)), "even" => return Some((2, 0)), _ => {} }
    let Some((a, b)) = t.split_once('n') else { return t.parse().ok().map(|b| (0, b)); };
    let a = match a { "" | "+" => 1, "-" => -1, _ => a.parse().ok()? };
    Some((a, if b.is_empty() { 0 } else { b.parse().ok()? }))
}

fn attribute(text: &str) -> Option<Test> {
    let (key, rest) = name(text)?;
    let key = key.to_ascii_lowercase();
    let rest = rest.trim_start();
    if rest.is_empty() { return Some(Test::Attribute(key, Compare::There, String::new())); }
    let (compare, value) = match rest.split_once('=')? {
        ("", v) => (Compare::Same, v), ("~", v) => (Compare::Word, v), ("|", v) => (Compare::Language, v),
        ("^", v) => (Compare::Begin, v), ("$", v) => (Compare::End, v), ("*", v) => (Compare::Part, v), _ => return None,
    };
    let value = value.trim();
    let value = match value.chars().next()? { q @ ('"' | '\'') => value[1..].split(q).next()?, _ => value.split_whitespace().next()? };
    Some(Test::Attribute(key, compare, value.to_owned()))
}

fn compare(kind: Compare, have: &str, want: &str) -> bool {
    match kind {
        Compare::There => true, Compare::Same => have == want,
        Compare::Word => have.split_ascii_whitespace().any(|w| w == want),
        Compare::Language => have == want || have.strip_prefix(want).is_some_and(|r| r.starts_with('-')),
        Compare::Begin => !want.is_empty() && have.starts_with(want), Compare::End => !want.is_empty() && have.ends_with(want),
        Compare::Part => !want.is_empty() && have.contains(want),
    }
}

/// The rest of a selector when it names a box before or after the content.
fn own_box(rest: &str) -> Option<&'static str> {
    match rest.trim_end().to_ascii_lowercase().as_str() { "::before" | ":before" => Some("::before"), "::after" | ":after" => Some("::after"), _ => None }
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
                out.tests.push(attribute(inside.trim())?);
                weight.1 += 1; rest = after;
            } else if rest.starts_with("::") { break; }
            else if let Some(after) = rest.strip_prefix(':') {
                if own_box(rest).is_some() { break; }
                let (pseudo, after) = name(after)?;
                let (args, after) = if after.starts_with('(') { let (a, b) = brackets(after)?; (Some(a), b) } else { (None, after) };
                let pseudo = pseudo.to_ascii_lowercase();
                rest = after;
                match (pseudo.as_str(), args) {
                    ("first-line" | "first-letter", _) => return None,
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
                    ("first-child" | "last-child" | "first-of-type" | "last-of-type" | "only-child" | "only-of-type", None) => {
                        let kind = pseudo.ends_with("type");
                        if !pseudo.starts_with("last") { out.tests.push(Test::Nth(0, 1, false, kind)); }
                        if !pseudo.starts_with("first") { out.tests.push(Test::Nth(0, 1, true, kind)); }
                        weight.1 += 1;
                    }
                    ("nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type", Some(args)) => {
                        let (a, b) = steps(args)?;
                        out.tests.push(Test::Nth(a, b, pseudo.contains("last"), pseudo.ends_with("type"))); weight.1 += 1;
                    }
                    ("enabled" | "read-write" | "defined", None) => weight.1 += 1,
                    _ => { out.tests.push(Test::Never); weight.1 += 1; }
                }
            } else { break; }
        }
        (rest.len() < text.len() || (depth == 0 && own_box(rest).is_some())).then_some((out, weight, rest))
    }

    pub fn matches(&self, place: &Place<'_>) -> bool {
        let e = place.element();
        self.tag.as_ref().map_or(!e.tag.starts_with("::"), |s| s == e.tag)
            && self.id.as_ref().map_or(true, |s| Some(s.as_str()) == e.id)
            && self.classes.iter().all(|s| e.class.is_some_and(|c| c.split_ascii_whitespace().any(|v| v == s)))
            && self.tests.iter().all(|t| match t {
                Test::Never => false,
                Test::Root => e.tag == "html",
                Test::Link => e.tag == "a",
                Test::Not(list) => !list.iter().any(|c| c.matches(place)),
                Test::Any(list) => list.iter().any(|c| c.matches(place)),
                Test::Nth(a, b, last, kind) => {
                    let side = if *last { &place.siblings[place.index + 1..] } else { &place.siblings[..place.index] };
                    let n = 1 + if *kind { side.iter().filter(|s| s.tag == e.tag).count() } else { side.len() } as i32;
                    let far = i64::from(n) - i64::from(*b);
                    if *a == 0 { far == 0 } else { far % i64::from(*a) == 0 && far / i64::from(*a) >= 0 }
                }
                Test::Attribute(key, kind, want) => match key.as_str() {
                    "id" => e.id.is_some_and(|v| compare(*kind, v, want)),
                    "class" => e.class.is_some_and(|v| compare(*kind, v, want)),
                    _ => e.attrs.iter().any(|(k, v)| k == key && compare(*kind, v, want)),
                },
            })
    }

    /// An attribute that an element needs to fit.
    pub fn attribute(&self) -> Option<&str> {
        self.tests.iter().find_map(|t| match t { Test::Attribute(key, ..) if key != "id" && key != "class" => Some(key.as_str()), _ => None })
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
            if let Some(tag) = own_box(after) {
                out.parts.push((Join::Child, Compound { tag: Some(tag.into()), ..Compound::default() }));
                out.weight.2 = out.weight.2.saturating_add(1);
                return Some(out);
            }
            let next = after.trim_start();
            if next.is_empty() { return Some(out); }
            join = match next.as_bytes()[0] {
                b'>' => Join::Child, b'+' => Join::Next, b'~' => Join::After, b'|' | b',' => return None,
                _ if next.len() == after.len() => return None, _ => Join::Inside,
            };
            rest = if join == Join::Inside { next } else { next[1..].trim_start() };
        }
    }

    pub fn last(&self) -> &Compound { &self.parts.last().unwrap().1 }

    /// The path leads from the root of the page to the element.
    pub fn matches(&self, path: &[Place<'_>]) -> bool {
        // Bounds the search of hostile selectors in deep pages
        let mut steps = 4096;
        path.last().is_some_and(|p| self.last().matches(p)) && self.before(self.parts.len() - 1, path, &mut steps)
    }

    fn before(&self, part: usize, path: &[Place<'_>], steps: &mut usize) -> bool {
        if part == 0 { return true; }
        let wanted = &self.parts[part - 1].1;
        let join = self.parts[part].0;
        let Some((here, above)) = path.split_last() else { return false; };
        if matches!(join, Join::Next | Join::After) {
            let mut way = path.to_vec();
            let last = way.len() - 1;
            for index in (0..here.index).rev() {
                if *steps == 0 { return false; }
                *steps -= 1;
                way[last].index = index;
                if wanted.matches(&way[last]) && self.before(part - 1, &way, steps) { return true; }
                if join == Join::Next { return false; }
            }
            return false;
        }
        for (i, place) in above.iter().enumerate().rev() {
            if *steps == 0 { return false; }
            *steps -= 1;
            if wanted.matches(place) && self.before(part - 1, &above[..=i], steps) { return true; }
            if join == Join::Child { return false; }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Element;
    fn e<'a>(tag: &'a str, id: Option<&'a str>, class: Option<&'a str>) -> Element<'a> { Element { tag, id, class, attrs: &[] } }
    fn path<'a>(chain: &'a [Element<'a>], last: &'a Element<'a>) -> Vec<Place<'a>> { chain.iter().chain([last]).map(Place::alone).collect() }
    #[test] fn combinators_and_functions() {
        let chain = [e("html", None, None), e("body", None, None), e("nav", Some("top"), Some("bar wide")), e("ul", None, None)];
        let li = e("li", None, Some("md:flex item"));
        for (text, want) in [("li", true), ("nav li", true), ("nav > li", false), ("nav > ul > li", true), ("body ul>li.item", true), (":root li", true),
            ("#top .item", true), (".bar.narrow li", false), ("li:not(.item)", false), ("li:not(.other, :hover)", true), (":is(ol, ul) li", true),
            (".md\\:flex", true), ("*", true), ("html > li", false)] {
            assert_eq!(Selector::parse(text).unwrap().matches(&path(&chain, &li)), want, "{text}");
        }
        for text in ["", "li:hover", "li:hover::before", "li::before a", "li::marker", "a[target", "li:nth-child(x)", "li + + li", ">", "li >", "a||b", "li:not(", "\\"] {
            assert!(Selector::parse(text).is_none(), "{text}");
        }
    }
    #[test] fn siblings_and_attributes() {
        let attrs = [("type".to_owned(), "text".to_owned()), ("lang".to_owned(), "de-AT".to_owned())];
        let mut row = vec![e("h2", None, None), e("p", None, Some("a")), e("p", None, None), e("input", None, None)];
        row[3].attrs = &attrs;
        let hit = |text: &str, index: usize| Selector::parse(text).unwrap().matches(&[Place { siblings: &row, index }]);
        for (text, index, want) in [("h2 + p", 1, true), ("h2 + p", 2, false), ("h2 ~ p", 2, true), ("p.a + p", 2, true), (":first-child", 0, true), ("p:first-child", 1, false),
            ("p:first-of-type", 1, true), ("p:last-of-type", 2, true), (":last-child", 3, true), (":nth-child(odd)", 2, true), (":nth-child(2n+1)", 1, false), (":nth-child(-n+2)", 1, true),
            (":nth-child(-n+2)", 2, false), (":nth-last-child(2)", 2, true), ("p:not(:last-of-type)", 1, true), ("p:not(:last-of-type)", 2, false), ("[type=text]", 3, true),
            ("input[type='checkbox']", 3, false), ("[lang|=de]", 3, true), ("[lang$=AT]", 3, true), ("[type]", 1, false), ("p[class~=a]", 1, true), ("h2 + p ~ input", 3, true)] {
            assert_eq!(hit(text, index), want, "{text} {index}");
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
        assert!(!Selector::parse(&text).unwrap().matches(&path(&chain, &e("div", None, None))));
        assert!(Selector::parse(&":not(".repeat(300)).is_none());
    }
}
