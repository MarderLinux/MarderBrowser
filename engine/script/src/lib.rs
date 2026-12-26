//! Runs the scripts of a page. The scripts change a tree of their own, and what is in it
//! at the end is written as HTML again. Scripts reach nothing but this tree and the loader.
use boa_engine::{native_function::NativeFunction, object::builtins::JsArray, object::JsObject, property::PropertyKey, Context, JsArgs, JsError, JsNativeError, JsResult, JsString, JsValue, Source};
use marder_css::{style_parts, Element, Media, Place, Query};
use marder_html::{is_opaque, is_void, parse_whole, Node};
use std::{cell::{Cell, RefCell}, collections::{HashMap, HashSet, VecDeque}, sync::{mpsc, Arc}, time::{Duration, Instant}};
use url::Url;

const NONE: usize = usize::MAX;
/// What a script may still finish when the time is over
const SPARE_TIME: Duration = Duration::from_millis(300);
const MAX_NODES: usize = 400_000;
const MAX_TEXT: usize = 16 * 1024 * 1024;

pub struct Loader {
    /// Scripts, in the order of their addresses
    pub scripts: Arc<dyn Fn(&[Url]) -> Vec<Option<String>> + Send + Sync>,
    /// Data: the status, the type and the text
    pub data: Arc<dyn Fn(&Url) -> Option<(u16, String, String)> + Send + Sync>,
}

pub struct Outcome {
    pub html: String, pub address: Url,
    /// The page wants to go there
    pub go: Option<Url>,
    /// What a form sends there, None is for a normal visit
    pub post: Option<String>,
    pub log: Vec<String>,
}

#[derive(Clone, Default)]
struct Item { tag: String, text: String, attrs: Vec<(String, String)>, parent: Option<usize>, kids: Vec<usize>, ran: bool }

struct Tree {
    items: Vec<Item>, address: Url, agent: String, media: Media, loader: Loader,
    waiting: VecDeque<usize>, current: Option<usize>, go: Option<Url>, post: Option<String>, log: Vec<String>, loads: usize, text: usize,
    /// Elements with a function for clicks, and forms with one for sending
    clicks: HashSet<usize>, sends: HashSet<usize>,
}
thread_local! { static TREE: RefCell<Option<Tree>> = const { RefCell::new(None) }; static END: Cell<Option<Instant>> = const { Cell::new(None) }; }
fn tree<T>(work: impl FnOnce(&mut Tree) -> T) -> T { TREE.with_borrow_mut(|t| work(t.as_mut().expect("scripts only run inside of a page"))) }

pub static LOUD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl Tree {
    fn say(&mut self, line: String) {
        if LOUD.load(std::sync::atomic::Ordering::Relaxed) { eprintln!("{line}"); }
        if self.log.len() < 200 { self.log.push(line); }
    }
    fn add(&mut self, tag: &str, text: &str) -> usize {
        self.text += text.len();
        self.items.push(Item { tag: tag.into(), text: text.into(), ..Item::default() });
        self.items.len() - 1
    }
    fn take_in(&mut self, nodes: &[Node], parent: usize) {
        for node in nodes {
            let id = match node {
                Node::Text(text) => self.add("#text", text),
                Node::Element { tag, children, .. } if tag == "#comment" => self.add(tag, match children.first() { Some(Node::Text(text)) => text, _ => "" }),
                Node::Element { tag, attrs, children, .. } => {
                    let id = self.add(tag, "");
                    self.items[id].attrs = attrs.clone();
                    self.take_in(children, id);
                    id
                }
            };
            self.items[id].parent = Some(parent);
            self.items[parent].kids.push(id);
        }
    }
    fn is_element(&self, id: usize) -> bool { !self.items[id].tag.starts_with('#') }
    fn attr(&self, id: usize, name: &str) -> Option<&str> { self.items[id].attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str()) }
    fn detach(&mut self, id: usize) { if let Some(p) = self.items[id].parent.take() { self.items[p].kids.retain(|k| *k != id); } }
    fn content(&self, id: usize, out: &mut String) {
        let item = &self.items[id];
        if item.tag == "#text" { out.push_str(&item.text); }
        for &k in &item.kids { self.content(k, out); }
    }
    fn top(&self, mut id: usize) -> usize { while let Some(p) = self.items[id].parent { id = p; } id }
    /// Whether a click on the element has to go through the scripts.
    fn clickable(&self, id: usize) -> bool {
        let tag = self.items[id].tag.as_str();
        if self.attr(id, "disabled").is_some() || matches!(tag, "html" | "body" | "main" | "form") { return false; }
        if self.clicks.contains(&id) || self.attr(id, "onclick").is_some() {
            // Large areas that listen for everything are no buttons
            let mut text = String::new();
            self.content(id, &mut text);
            if text.trim().chars().count() <= 300 { return true; }
        }
        let form = || { let mut at = self.items[id].parent; while let Some(p) = at { if self.items[p].tag == "form" { return Some(p); } at = self.items[p].parent; } None };
        // Forms without scripts are sent by the browser
        let sends = || form().is_none_or(|f| self.sends.contains(&f));
        let kind = self.attr(id, "type").unwrap_or("").to_ascii_lowercase();
        match tag {
            "button" => kind == "button" || sends(),
            "input" => matches!(kind.as_str(), "checkbox" | "radio" | "button") || matches!(kind.as_str(), "submit" | "image") && sends(),
            "label" => { let mut found = Vec::new(); self.sweep(id, &|t, k| t.items[k].tag == "input", false, &mut found); !found.is_empty() || self.attr(id, "for").is_some() }
            "a" => self.attr(id, "href").is_none_or(|h| h.trim() == "#" || h.trim().starts_with("javascript:")) && self.attr(id, "role") == Some("button"),
            _ => matches!(self.attr(id, "role"), Some("button" | "tab" | "menuitem" | "switch" | "checkbox" | "option")),
        }
    }
    /// `clean` leaves out what only matters to scripts.
    fn write(&self, id: usize, out: &mut String, clean: bool) {
        let item = &self.items[id];
        match item.tag.as_str() {
            "#text" => {
                if item.parent.is_some_and(|p| is_opaque(&self.items[p].tag)) { out.push_str(&item.text); return; }
                for c in item.text.chars() { match c { '&' => out.push_str("&amp;"), '<' => out.push_str("&lt;"), '>' => out.push_str("&gt;"), _ => out.push(c) } }
            }
            "#comment" => if !clean { out.push_str("<!--"); out.push_str(&item.text); out.push_str("-->"); }
            "script" | "noscript" | "template" if clean => {}
            tag => {
                let element = !tag.starts_with('#');
                if element {
                    out.push('<'); out.push_str(tag);
                    if clean && self.clickable(id) { out.push_str(&format!(" marder-click=\"marder:click/{id}\"")); }
                    if clean && matches!(tag, "input" | "textarea") { out.push_str(&format!(" marder-node=\"{id}\"")); }
                    for (name, value) in &item.attrs {
                        if clean && name.starts_with("marder-") { continue; }
                        if name.is_empty() || name.contains(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '>' | '/' | '=' | '<')) { continue; }
                        out.push(' '); out.push_str(name); out.push_str("=\"");
                        for c in value.chars() { match c { '&' => out.push_str("&amp;"), '"' => out.push_str("&quot;"), _ => out.push(c) } }
                        out.push('"');
                    }
                    out.push('>');
                }
                for &k in &item.kids { self.write(k, out, clean); }
                if element && !is_void(tag) { out.push_str("</"); out.push_str(tag); out.push('>'); }
            }
        }
    }
    fn element(&self, id: usize) -> Element<'_> { Element { tag: &self.items[id].tag, id: self.attr(id, "id"), class: self.attr(id, "class"), attrs: &self.items[id].attrs } }
    /// Calls `work` with the path from the root of the page to the end of the chain.
    fn with_path(&self, chain: &[usize], path: &[Place<'_>], work: &mut dyn FnMut(&[Place<'_>])) {
        let Some((&id, rest)) = chain.split_first() else { return work(path); };
        let around: Vec<usize> = match self.items[id].parent { Some(p) => self.items[p].kids.iter().copied().filter(|k| self.is_element(*k)).collect(), None => vec![id] };
        let elements: Vec<Element<'_>> = around.iter().map(|k| self.element(*k)).collect();
        let mut path = path.to_vec();
        path.push(Place { siblings: &elements, index: around.iter().position(|k| *k == id).unwrap_or(0) });
        self.with_path(rest, &path, work);
    }
    fn chain(&self, id: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut at = Some(id);
        while let Some(i) = at { if self.is_element(i) { out.push(i); } at = self.items[i].parent; }
        out.reverse();
        out
    }
    fn look(&self, id: usize, path: &[Place<'_>], query: &Query, all: bool, out: &mut Vec<usize>) {
        let kids: Vec<usize> = self.items[id].kids.iter().copied().filter(|k| self.is_element(*k)).collect();
        if kids.is_empty() { return; }
        let elements: Vec<Element<'_>> = kids.iter().map(|k| self.element(*k)).collect();
        let mut path = path.to_vec();
        for (index, &k) in kids.iter().enumerate() {
            path.push(Place { siblings: &elements, index });
            if query.matches(&path) { out.push(k); }
            if all || out.is_empty() { self.look(k, &path, query, all, out); }
            path.pop();
            if !all && !out.is_empty() { return; }
        }
    }
    /// Elements that fit a simple test, without the way of the selectors.
    fn sweep(&self, id: usize, test: &dyn Fn(&Self, usize) -> bool, all: bool, out: &mut Vec<usize>) {
        for &k in &self.items[id].kids {
            if self.is_element(k) && test(self, k) { out.push(k); }
            if !all && !out.is_empty() { return; }
            self.sweep(k, test, all, out);
            if !all && !out.is_empty() { return; }
        }
    }
    fn find(&self, id: usize, text: &str, all: bool) -> Option<Vec<usize>> {
        let text = text.trim();
        let plain = |t: &str| !t.is_empty() && !t.starts_with(|c: char| c.is_ascii_digit() || c == '-') && t.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
        let mut out = Vec::new();
        if text == "*" { self.sweep(id, &|_, _| true, all, &mut out); }
        else if plain(text) { let tag = text.to_ascii_lowercase(); self.sweep(id, &|t, k| t.items[k].tag == tag, all, &mut out); }
        else if let Some(name) = text.strip_prefix('#').filter(|t| plain(t)) { self.sweep(id, &|t, k| t.attr(k, "id") == Some(name), all, &mut out); }
        else if let Some(name) = text.strip_prefix('.').filter(|t| plain(t)) { self.sweep(id, &|t, k| t.attr(k, "class").is_some_and(|c| c.split_ascii_whitespace().any(|c| c == name)), all, &mut out); }
        else {
            // The element itself is only named inside of its own search
            let text = if text.starts_with('>') { format!(":scope {text}") } else { text.to_owned() };
            let query = Query::parse(&text.replace(":scope", if self.is_element(id) { "[marder-scope]" } else { ":root" }))?;
            self.with_path(&self.chain(id), &[], &mut |path| self.look(id, path, &query, all, &mut out));
        }
        Some(out)
    }
}

type Args<'a> = &'a [JsValue];
type Answer = JsResult<JsValue>;
fn error(text: &'static str) -> JsError { JsNativeError::typ().with_message(text).into() }
fn text(args: Args<'_>, i: usize, c: &mut Context) -> JsResult<String> { Ok(args.get_or_undefined(i).to_string(c)?.to_std_string_lossy()) }
fn number(args: Args<'_>, i: usize) -> Option<f64> { args.get_or_undefined(i).as_number() }
fn node(args: Args<'_>, i: usize) -> JsResult<usize> {
    let id = number(args, i).filter(|n| *n >= 0.0).map(|n| n as usize).ok_or_else(|| error("not a node"))?;
    if tree(|t| id < t.items.len()) { Ok(id) } else { Err(error("not a node")) }
}
fn string(s: &str) -> JsValue { JsString::from(s).into() }
fn id_of(id: Option<usize>) -> JsValue { JsValue::from(id.map_or(-1.0, |i| i as f64)) }
fn array(all: impl IntoIterator<Item = JsValue>, c: &mut Context) -> JsValue { JsArray::from_iter(all, c).into() }
fn room() -> JsResult<()> { if tree(|t| t.items.len() < MAX_NODES && t.text < MAX_TEXT) { Ok(()) } else { Err(error("the page is too large")) } }

fn log(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer {
    let line = format!("{}: {}", text(a, 0, c)?, text(a, 1, c)?.chars().take(400).collect::<String>());
    tree(|t| { t.say(line); });
    Ok(JsValue::undefined())
}
fn tag(_: &JsValue, a: Args<'_>, _: &mut Context) -> Answer { let id = node(a, 0)?; Ok(tree(|t| string(&t.items[id].tag))) }
fn content(_: &JsValue, a: Args<'_>, _: &mut Context) -> Answer {
    let id = node(a, 0)?;
    Ok(tree(|t| { if t.items[id].tag == "#comment" { return string(&t.items[id].text); } let mut out = String::new(); t.content(id, &mut out); string(&out) }))
}
fn set_data(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer {
    room()?;
    let (id, new) = (node(a, 0)?, text(a, 1, c)?);
    tree(|t| if t.is_element(id) {
        for k in std::mem::take(&mut t.items[id].kids) { t.items[k].parent = None; }
        let k = t.add("#text", &new);
        t.items[k].parent = Some(id); t.items[id].kids.push(k);
    } else { t.text += new.len(); t.items[id].text = new; });
    Ok(JsValue::undefined())
}
fn clear(_: &JsValue, a: Args<'_>, _: &mut Context) -> Answer { let id = node(a, 0)?; tree(|t| for k in std::mem::take(&mut t.items[id].kids) { t.items[k].parent = None; }); Ok(JsValue::undefined()) }
fn new_text(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer { room()?; let s = text(a, 0, c)?; Ok(id_of(Some(tree(|t| t.add("#text", &s))))) }
fn create(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer {
    room()?;
    let tag = text(a, 0, c)?;
    if tag.is_empty() || tag.len() > 128 || tag.contains(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '/' | '"' | '\'' | '=')) { return Err(error("not a name for an element")); }
    Ok(id_of(Some(tree(|t| t.add(&tag, "")))))
}
fn insert(_: &JsValue, a: Args<'_>, _: &mut Context) -> Answer {
    let (parent, id) = (node(a, 0)?, node(a, 1)?);
    let before = number(a, 2).filter(|n| *n >= 0.0).map(|n| n as usize);
    let fits = tree(|t| {
        // No circles, and no trees that are too deep to be written
        let (mut at, mut depth) = (Some(parent), 0);
        while let Some(i) = at { if i == id { return false; } depth += 1; at = t.items[i].parent; }
        if before == Some(id) { return depth <= 400; }
        let (mut height, mut todo) = (0, vec![(id, 1)]);
        while let Some((i, level)) = todo.pop() { height = height.max(level); todo.extend(t.items[i].kids.iter().map(|k| (*k, level + 1))); }
        if depth + height > 401 { return false; }
        t.detach(id);
        let place = match before { Some(b) => match t.items[parent].kids.iter().position(|k| *k == b) { Some(p) => p, None => return false }, None => t.items[parent].kids.len() };
        t.items[parent].kids.insert(place, id);
        t.items[id].parent = Some(parent);
        true
    });
    if fits { Ok(JsValue::undefined()) } else { Err(error("the node cannot be put there")) }
}
fn remove(_: &JsValue, a: Args<'_>, _: &mut Context) -> Answer { let id = node(a, 0)?; tree(|t| t.detach(id)); Ok(JsValue::undefined()) }
fn clone(_: &JsValue, a: Args<'_>, _: &mut Context) -> Answer {
    room()?;
    fn copy(t: &mut Tree, id: usize, deep: bool) -> usize {
        let mut item = t.items[id].clone();
        t.text += item.text.len() + item.attrs.iter().map(|(n, v)| n.len() + v.len()).sum::<usize>();
        let kids = std::mem::take(&mut item.kids);
        item.parent = None;
        t.items.push(item);
        let new = t.items.len() - 1;
        // Scripts and templates are nothing without their text
        if deep || is_opaque(&t.items[new].tag) { for k in kids { if t.items.len() >= MAX_NODES { break; } let k = copy(t, k, deep); t.items[k].parent = Some(new); t.items[new].kids.push(k); } }
        new
    }
    let (id, deep) = (node(a, 0)?, a.get_or_undefined(1).to_boolean());
    Ok(id_of(Some(tree(|t| copy(t, id, deep)))))
}
fn parent(_: &JsValue, a: Args<'_>, _: &mut Context) -> Answer { let id = node(a, 0)?; Ok(id_of(tree(|t| t.items[id].parent))) }
fn kids(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer { let id = node(a, 0)?; let all = tree(|t| t.items[id].kids.clone()); Ok(array(all.into_iter().map(|k| id_of(Some(k))), c)) }
fn beside(_: &JsValue, a: Args<'_>, _: &mut Context) -> Answer {
    let (id, step) = (node(a, 0)?, number(a, 1).unwrap_or(1.0) as isize);
    Ok(id_of(tree(|t| { let kids = &t.items[t.items[id].parent?].kids; let i = kids.iter().position(|k| *k == id)?; kids.get(i.checked_add_signed(step)?).copied() })))
}
fn connected(_: &JsValue, a: Args<'_>, _: &mut Context) -> Answer { let id = node(a, 0)?; Ok(tree(|t| t.top(id) == 0).into()) }
fn order(_: &JsValue, a: Args<'_>, _: &mut Context) -> Answer {
    let (one, two) = (node(a, 0)?, node(a, 1)?);
    fn first(t: &Tree, at: usize, one: usize, two: usize) -> Option<bool> { if at == one { return Some(true); } if at == two { return Some(false); } t.items[at].kids.iter().find_map(|k| first(t, *k, one, two)) }
    Ok(tree(|t| first(t, t.top(one), one, two).unwrap_or(true)).into())
}
fn outer(_: &JsValue, a: Args<'_>, _: &mut Context) -> Answer { let id = node(a, 0)?; Ok(tree(|t| { let mut out = String::new(); t.write(id, &mut out, false); string(&out) })) }
fn inner(_: &JsValue, a: Args<'_>, _: &mut Context) -> Answer { let id = node(a, 0)?; Ok(tree(|t| { let mut out = String::new(); for &k in &t.items[id].kids { t.write(k, &mut out, false); } string(&out) })) }
fn set_inner(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer {
    room()?;
    let (id, html) = (node(a, 0)?, text(a, 1, c)?);
    let opaque = tree(|t| is_opaque(&t.items[id].tag));
    let nodes = if opaque { vec![Node::Text(html)] } else { parse_whole(&html).map_err(|_| error("the text is too large"))?.children };
    tree(|t| { for k in std::mem::take(&mut t.items[id].kids) { t.items[k].parent = None; } t.take_in(&nodes, id); });
    Ok(JsValue::undefined())
}
fn attr(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer { let (id, name) = (node(a, 0)?, text(a, 1, c)?); Ok(tree(|t| t.attr(id, &name).map_or(JsValue::null(), string))) }
fn set_attr(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer {
    room()?;
    let (id, name, value) = (node(a, 0)?, text(a, 1, c)?, text(a, 2, c)?);
    tree(|t| { t.text += value.len(); let all = &mut t.items[id].attrs; match all.iter_mut().find(|(n, _)| *n == name) { Some(old) => old.1 = value, None => if all.len() < 256 { all.push((name, value)); } } });
    Ok(JsValue::undefined())
}
fn del_attr(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer { let (id, name) = (node(a, 0)?, text(a, 1, c)?); tree(|t| t.items[id].attrs.retain(|(n, _)| *n != name)); Ok(JsValue::undefined()) }
fn attrs(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer { let id = node(a, 0)?; let all: Vec<JsValue> = tree(|t| t.items[id].attrs.iter().map(|(n, _)| string(n)).collect()); Ok(array(all, c)) }
fn find(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer {
    let (id, query, all) = (node(a, 0)?, text(a, 1, c)?, a.get_or_undefined(2).to_boolean());
    let found = tree(|t| {
        t.items[id].attrs.push(("marder-scope".into(), String::new()));
        let found = t.find(id, &query, all);
        t.items[id].attrs.pop();
        found
    });
    Ok(match found { Some(found) => array(found.into_iter().map(|k| id_of(Some(k))), c), None => JsValue::null() })
}
fn matches(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer {
    let (id, query) = (node(a, 0)?, text(a, 1, c)?);
    let Some(query) = Query::parse(&query) else { return Ok(JsValue::null()); };
    Ok(tree(|t| { let mut hit = false; t.with_path(&t.chain(id), &[], &mut |path| hit = query.matches(path)); hit }).into())
}
fn by_id(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer { let name = text(a, 0, c)?; Ok(id_of(tree(|t| { let mut out = Vec::new(); t.sweep(0, &|t, k| t.attr(k, "id") == Some(&name), false, &mut out); out.first().copied() }))) }
fn parts(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer {
    let all: Vec<JsValue> = style_parts(&text(a, 0, c)?).into_iter().map(|(n, v, i)| array([string(&n), string(&v), i.into()], c)).collect();
    Ok(array(all, c))
}
fn pieces(u: &Url, c: &mut Context) -> JsValue {
    let port = u.port().map(|p| p.to_string()).unwrap_or_default();
    let mark = |m: char, v: Option<&str>| v.filter(|v| !v.is_empty()).map(|v| format!("{m}{v}")).unwrap_or_default();
    let all = [u.as_str().to_owned(), format!("{}:", u.scheme()), u.host_str().unwrap_or("").to_owned(), port, u.path().to_owned(), mark('?', u.query()), mark('#', u.fragment()), u.origin().ascii_serialization(), u.username().to_owned(), u.password().unwrap_or("").to_owned()];
    array(all.iter().map(|s| string(s)), c)
}
fn address_parts(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer {
    let (value, base) = (text(a, 0, c)?, text(a, 1, c)?);
    let found = if base.is_empty() { Url::parse(&value) } else { Url::parse(&base).and_then(|b| b.join(&value)) };
    Ok(match found { Ok(u) => pieces(&u, c), Err(_) => array([], c) })
}
fn change_address(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer {
    let (value, part, new) = (text(a, 0, c)?, text(a, 1, c)?, text(a, 2, c)?);
    let Ok(mut u) = Url::parse(&value) else { return Ok(array([], c)); };
    let bare = |m: char| Some(new.strip_prefix(m).unwrap_or(&new)).filter(|v| !v.is_empty()).map(str::to_owned);
    match part.as_str() {
        "href" => match Url::parse(&new) { Ok(n) => u = n, Err(_) => return Ok(array([], c)) },
        "search" => u.set_query(bare('?').as_deref()), "hash" => u.set_fragment(bare('#').as_deref()), "pathname" => u.set_path(&new),
        "protocol" => { let _ = u.set_scheme(new.trim_end_matches(':')); }
        "host" | "hostname" => { let (h, p) = new.split_once(':').map_or((new.as_str(), None), |(h, p)| (h, p.parse().ok())); let _ = u.set_host(Some(h)); if part == "host" { let _ = u.set_port(p); } }
        "port" => { let _ = u.set_port(new.parse().ok()); }
        _ => {}
    }
    Ok(pieces(&u, c))
}
fn address(_: &JsValue, _: Args<'_>, _: &mut Context) -> Answer { Ok(tree(|t| string(t.address.as_str()))) }
fn set_address(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer {
    let new = text(a, 0, c)?;
    // A page can only pretend to be another page of the same server
    tree(|t| if let Some(u) = t.address.join(&new).ok().filter(|u| u.origin() == t.address.origin()) { t.address = u; });
    Ok(JsValue::undefined())
}
fn go(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer {
    let to = text(a, 0, c)?;
    tree(|t| if let Some(to) = t.address.join(&to).ok().filter(|u| u.scheme() == "https") {
        // Another place on the same page is no other page
        let (mut one, mut two) = (to.clone(), t.address.clone());
        one.set_fragment(None); two.set_fragment(None);
        if one == two && to.fragment().is_some() { t.address = to; } else { t.go = Some(to); t.post = None; }
    });
    Ok(JsValue::undefined())
}
fn post(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer {
    let (to, body) = (text(a, 0, c)?, text(a, 1, c)?);
    tree(|t| match Url::parse(&to).ok().filter(|u| u.scheme() == "https" && u.origin() == t.address.origin()) {
        Some(to) => { t.go = Some(to); t.post = Some(body); }
        None => t.say("a form for another server is not sent".into()),
    });
    Ok(JsValue::undefined())
}
fn listens(_: &JsValue, a: Args<'_>, _: &mut Context) -> Answer { let (id, send) = (node(a, 0)?, number(a, 1) == Some(1.0)); tree(|t| if send { t.sends.insert(id) } else { t.clicks.insert(id) }); Ok(JsValue::undefined()) }
fn current(_: &JsValue, _: Args<'_>, _: &mut Context) -> Answer { Ok(id_of(tree(|t| t.current))) }
fn script(_: &JsValue, a: Args<'_>, _: &mut Context) -> Answer { let id = node(a, 0)?; tree(|t| if !t.items[id].ran && t.waiting.len() < 200 { t.waiting.push_back(id); }); Ok(JsValue::undefined()) }
fn fetch(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer {
    let to = text(a, 0, c)?;
    let Some((url, load)) = tree(|t| { t.loads += 1; (t.loads <= 32).then(|| Url::parse(&to).ok()).flatten().map(|u| (u, t.loader.data.clone())) }) else { return Ok(JsValue::null()); };
    Ok(match load(&url) { Some((status, kind, body)) => array([JsValue::from(status as f64), string(&kind), string(&body)], c), None => JsValue::null() })
}
fn media(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer { let q = text(a, 0, c)?; Ok(tree(|t| marder_css::media_fits(&q, t.media)).into()) }
fn size(_: &JsValue, a: Args<'_>, _: &mut Context) -> Answer { let i = number(a, 0).unwrap_or(0.0); Ok(tree(|t| (if i == 0.0 { t.media.width } else { t.media.height }).round() as f64).into()) }
fn agent(_: &JsValue, _: Args<'_>, _: &mut Context) -> Answer { Ok(tree(|t| string(&t.agent))) }
fn computed(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer {
    let (id, name) = (node(a, 0)?, text(a, 1, c)?);
    Ok(tree(|t| {
        if let Some((_, v, _)) = t.attr(id, "style").and_then(|s| style_parts(s).into_iter().find(|d| d.0 == name)) { return string(&v); }
        string(match name.as_str() {
            "display" => if t.attr(id, "hidden").is_some() { "none" } else if matches!(t.items[id].tag.as_str(), "a" | "span" | "b" | "i" | "em" | "strong" | "img" | "label" | "code" | "small") { "inline" } else { "block" },
            "visibility" => "visible", "opacity" => "1", "position" => "static", "overflow" | "overflow-x" | "overflow-y" => "visible", "font-size" => "16px", "direction" => "ltr", "float" => "none", _ => "",
        })
    }))
}

/// Numbers that nobody can guess, from the system.
fn random(_: &JsValue, a: Args<'_>, c: &mut Context) -> Answer {
    let mut bytes = vec![0u8; number(a, 0).unwrap_or(0.0).clamp(0.0, 65536.0) as usize];
    getrandom::getrandom(&mut bytes).map_err(|_| error("the system has no random numbers"))?;
    Ok(array(bytes.into_iter().map(|b| JsValue::from(i32::from(b))), c))
}

type Call = fn(&JsValue, &[JsValue], &mut Context) -> JsResult<JsValue>;
const CALLS: &[(&str, Call)] = &[
    ("$log", log), ("$tag", tag), ("$data", content), ("$content", content), ("$setData", set_data), ("$clear", clear), ("$text", new_text), ("$create", create), ("$insert", insert), ("$remove", remove), ("$clone", clone),
    ("$parent", parent), ("$kids", kids), ("$beside", beside), ("$connected", connected), ("$order", order), ("$outer", outer), ("$inner", inner), ("$setInner", set_inner), ("$attr", attr), ("$setAttr", set_attr), ("$delAttr", del_attr),
    ("$attrs", attrs), ("$find", find), ("$matches", matches), ("$id", by_id), ("$declarations", parts), ("$url", address_parts), ("$setUrl", change_address), ("$address", address), ("$setAddress", set_address), ("$go", go), ("$post", post),
    ("$current", current), ("$script", script), ("$fetch", fetch), ("$media", media), ("$size", size), ("$agent", agent), ("$computed", computed), ("$listens", listens), ("$random", random),
];

struct Machine { context: Context, tick: JsObject, ready: JsObject, click: JsObject, marks: JsObject, end: Instant, body: usize, before: usize, last: String }
impl Machine {
    fn new(end: Instant, body: usize, before: usize) -> JsResult<Self> {
        let mut context = Context::default();
        let limits = context.runtime_limits_mut();
        limits.set_loop_iteration_limit(1_000_000);
        limits.set_recursion_limit(400);
        for (name, call) in CALLS { context.register_global_callable(JsString::from(*name), 0, NativeFunction::from_copy_closure({ let (call, free) = (*call, *name == "$log"); move |this, args, context| {
            // Work that never ends has to stop, whatever the script does
            if !free && END.get().is_some_and(|end| Instant::now() > end + SPARE_TIME) { return Err(error("the time is over")); }
            call(this, args, context)
        } }))?; }
        END.set(Some(end));
        // Only the library knows these names, pages use some of them for other things
        let own = CALLS.iter().map(|(n, _)| format!("{n} = globalThis.{n}")).collect::<Vec<_>>().join(", ");
        let library = include_str!("page.js").replacen("'use strict';", &format!("'use strict'; const {own};"), 1);
        context.eval(Source::from_bytes(library.as_bytes()))?;
        let global = context.global_object();
        let mut take = |name: &str| -> JsResult<JsObject> { global.get(JsString::from(name), &mut context)?.as_object().ok_or_else(|| error("the library is not complete")) };
        let (tick, ready, click, marks) = (take("$tick")?, take("$ready")?, take("$click")?, take("$marks")?);
        for name in CALLS.iter().map(|c| c.0).chain(["$tick", "$ready", "$click", "$marks"]) { global.delete_property_or_throw(PropertyKey::from(JsString::from(name)), &mut context)?; }
        Ok(Self { context, tick, ready, click, marks, end, body, before, last: String::new() })
    }
    fn over(&self) -> bool { Instant::now() >= self.end }
    fn note(&mut self, place: &str, e: JsError) { let line = format!("error in {place}: {e}").chars().take(500).collect(); tree(|t| { t.say(line); }); }
    fn jobs(&mut self) { if let Err(e) = self.context.run_jobs() { self.note("a promise", e); } }
    fn run(&mut self, id: usize, code: &str, place: &str) {
        tree(|t| t.current = Some(id));
        let name = place.rsplit('/').next().unwrap_or(place).split('?').next().unwrap_or(place).to_owned();
        // A mistake in the engine itself only costs this one script
        let start = Instant::now();
        let context = &mut self.context;
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| context.eval(Source::from_bytes(code.as_bytes()).with_path(std::path::Path::new(&name))))) {
            Ok(Err(e)) => self.note(place, e),
            Ok(Ok(_)) => {}
            Err(_) => self.note(place, error("the engine cannot run this script")),
        }
        tree(|t| t.current = None);
        self.jobs();
        if start.elapsed() > Duration::from_millis(40) { let line = format!("{:.0?} for {place}", start.elapsed()); tree(|t| { t.say(line); }); }
    }
    /// Runs the scripts that other scripts have put into the page.
    fn added(&mut self) {
        for _ in 0..200 {
            if self.over() { return; }
            let Some(id) = tree(|t| t.waiting.pop_front()) else { return; };
            if let Some((code, place)) = code_of(id, &HashMap::new()) {
                self.run(id, &code, &place);
                let event = format!("{{ const s = document.querySelectorAll('script')[{}]; if (s) s.dispatchEvent(new Event('load')); }}", tree(|t| { let mut all = Vec::new(); t.sweep(0, &|t, k| t.items[k].tag == "script", true, &mut all); all.iter().position(|k| *k == id).unwrap_or(NONE) }));
                if place != "the page" { if let Err(e) = self.context.eval(Source::from_bytes(event.as_bytes())) { self.note("load", e); } self.jobs(); }
            }
        }
    }
    /// Lets the timers run until the page is quiet.
    fn settle(&mut self) {
        for _ in 0..1500 {
            if self.over() { break; }
            let tick = self.tick.clone();
            match tick.call(&JsValue::undefined(), &[], &mut self.context) { Ok(v) if v.as_number() == Some(-1.0) => break, Ok(_) => {} Err(e) => self.note("a timer", e) }
            self.jobs();
            self.added();
        }
    }
    fn press(&mut self, click: &Click) {
        if click.node >= tree(|t| { t.loads = 0; t.go = None; t.post = None; t.items.len() }) { return; }
        let fields: Vec<JsValue> = click.fields.iter().filter(|(n, _)| tree(|t| *n < t.items.len())).map(|(n, v)| array([id_of(Some(*n)), string(v)], &mut self.context)).collect();
        let fields = array(fields, &mut self.context);
        let call = self.click.clone();
        if let Err(e) = call.call(&JsValue::undefined(), &[id_of(Some(click.node)), fields, click.enter.into()], &mut self.context) { self.note("a click", e); }
        self.jobs();
        self.added();
        self.settle();
    }
    /// The page as it is now. The HTML is empty when nothing has changed.
    fn outcome(&mut self) -> Outcome {
        END.set(None);
        let marks = self.marks.clone();
        if let Err(e) = marks.call(&JsValue::undefined(), &[], &mut self.context) { self.note("the marks", e); }
        let (body, before) = (self.body, self.before);
        let (mut html, address, go, post, log) = tree(|t| {
            // A script that only removed the page has not done its work
            let html = if before > 200 && words(t, body) < before / 4 { t.say("the scripts removed the content, the page stays as it came".into()); String::new() } else { let mut out = String::new(); t.write(0, &mut out, true); out };
            (html, t.address.clone(), t.go.take(), t.post.take(), std::mem::take(&mut t.log))
        });
        if html == self.last { html.clear(); } else { self.last.clone_from(&html); }
        Outcome { html, address, go, post, log }
    }
    fn state(&mut self, name: &str) {
        let ready = self.ready.clone();
        if let Err(e) = ready.call(&JsValue::undefined(), &[string(name)], &mut self.context) { self.note(name, e); }
        self.jobs();
        self.added();
    }
}

/// Whether this machine can run a script, and its code.
fn code_of(id: usize, loaded: &HashMap<Url, String>) -> Option<(String, String)> {
    let (source, load) = tree(|t| {
        if t.items[id].ran || t.items[id].tag != "script" || t.top(id) != 0 { return None; }
        t.items[id].ran = true;
        let kind = t.attr(id, "type").unwrap_or("").trim().to_ascii_lowercase();
        if !matches!(kind.as_str(), "" | "text/javascript" | "application/javascript" | "application/x-javascript" | "text/ecmascript") { return None; }
        match t.attr(id, "src") {
            Some(src) => Some((Err(t.address.join(src.trim()).ok().filter(|u| u.scheme() == "https")?), t.loader.scripts.clone())),
            None => { let mut code = String::new(); t.content(id, &mut code); Some((Ok(code), t.loader.scripts.clone())) }
        }
    })?;
    match source {
        Ok(code) => (!code.trim().is_empty()).then(|| (code, "the page".into())),
        Err(url) => {
            let code = match loaded.get(&url) { Some(code) => code.clone(), None => { if tree(|t| { t.loads += 1; t.loads > 80 }) { return None; } load(&[url.clone()]).pop()?? } };
            Some((code, url.to_string()))
        }
    }
}

/// How many letters the page shows.
fn words(t: &Tree, body: usize) -> usize { let mut out = String::new(); t.write(body, &mut out, true); parse_whole(&out).map_or(0, |d| count(&d.children)) }

fn work(html: &str, address: Url, agent: String, size: Media, loader: Loader, end: Instant) -> Option<(Option<Machine>, Outcome)> {
    let page = parse_whole(html).ok()?;
    let mut t = Tree { items: Vec::new(), address: address.clone(), agent, media: size, loader, waiting: VecDeque::new(), current: None, go: None, post: None, log: Vec::new(), loads: 0, text: 0, clicks: HashSet::new(), sends: HashSet::new() };
    t.add("#document", "");
    t.take_in(&page.children, 0);
    // Scripts rely on a root, a head and a body
    let named = |t: &Tree, parent: usize, tag: &str| t.items[parent].kids.iter().copied().find(|k| t.items[*k].tag == tag);
    let root = named(&t, 0, "html").unwrap_or_else(|| { let r = t.add("html", ""); r });
    let loose: Vec<usize> = t.items[0].kids.iter().copied().filter(|k| *k != root).collect();
    t.items[0].kids = vec![root]; t.items[root].parent = Some(0);
    for k in loose { t.items[k].parent = Some(root); t.items[root].kids.push(k); }
    let head = named(&t, root, "head").unwrap_or_else(|| t.add("head", ""));
    let body = named(&t, root, "body").unwrap_or_else(|| t.add("body", ""));
    let mut began = false;
    for k in std::mem::take(&mut t.items[root].kids) {
        if k == head || k == body { began |= k == body; continue; }
        began |= t.items[k].tag != "#text" && !matches!(t.items[k].tag.as_str(), "script" | "style" | "link" | "meta" | "title" | "base" | "noscript") || !t.items[k].text.trim().is_empty();
        let to = if began { body } else { head };
        t.items[k].parent = Some(to); t.items[to].kids.push(k);
    }
    for k in [head, body] { t.items[k].parent = Some(root); t.items[root].kids.push(k); }
    let mut all = Vec::new();
    t.sweep(0, &|t, k| t.items[k].tag == "script", true, &mut all);
    if all.is_empty() { return None; }
    let far = |t: &Tree, k: usize| t.attr(k, "src").and_then(|s| t.address.join(s.trim()).ok()).filter(|u| u.scheme() == "https");
    let mut addresses: Vec<Url> = Vec::new();
    for &k in &all { if let Some(u) = far(&t, k) { if !addresses.contains(&u) && addresses.len() < 60 && !matches!(t.attr(k, "type"), Some("module" | "application/json" | "application/ld+json" | "importmap" | "speculationrules")) { addresses.push(u); } } }
    // First what stops the page, then what may wait
    let later = |t: &Tree, k: usize| t.attr(k, "src").is_some() && (t.attr(k, "defer").is_some() || t.attr(k, "async").is_some());
    let (last, first): (Vec<usize>, Vec<usize>) = all.into_iter().partition(|k| later(&t, *k));
    let before = words(&t, body);
    let load = t.loader.scripts.clone();
    TREE.set(Some(t));
    let loaded: HashMap<Url, String> = addresses.iter().cloned().zip(load(&addresses)).filter_map(|(u, c)| Some((u, c?))).collect();
    let mut machine = match Machine::new(end, body, before) { Ok(m) => m, Err(e) => { return Some((None, Outcome { html: String::new(), address, go: None, post: None, log: vec![format!("error in the library: {e}")] })); } };
    for id in first.into_iter().chain(last) {
        if machine.over() { break; }
        if let Some((code, place)) = code_of(id, &loaded) { machine.run(id, &code, &place); machine.added(); }
    }
    machine.state("interactive");
    machine.state("complete");
    machine.settle();
    let outcome = machine.outcome();
    // Pages that nobody can click need no scripts any longer
    let machine = (outcome.html.contains(" marder-click=") || outcome.html.contains(" marder-node=")).then_some(machine);
    Some((machine, outcome))
}

struct Click { node: usize, fields: Vec<(usize, String)>, enter: bool }
/// The scripts of a page that is shown. They end when this is dropped.
pub struct Session { ask: mpsc::Sender<Click>, answers: mpsc::Receiver<Outcome> }
impl Session {
    /// Clicks the element behind an address like `marder:click/7`, or presses Enter in it. `fields` are the
    /// numbers and values of the fields that were edited. None is for scripts that never end, the session
    /// is of no use then.
    pub fn click(&self, node: usize, fields: Vec<(usize, String)>, enter: bool) -> Option<Outcome> {
        self.ask.send(Click { node, fields, enter }).ok()?;
        self.answers.recv_timeout(CLICK_TIME + Duration::from_secs(2)).ok()
    }
}
/// How long the scripts may take after a click
const CLICK_TIME: Duration = Duration::from_secs(3);

fn count(nodes: &[Node]) -> usize {
    nodes.iter().map(|n| match n { Node::Text(t) => t.split_whitespace().map(str::len).sum(), Node::Element { tag, .. } if is_opaque(tag) || tag == "#comment" => 0, Node::Element { children, .. } => count(children) }).sum()
}

/// Runs the scripts of a page and returns the changed page. The HTML is empty when the page should stay
/// as it was. None is for pages without scripts and for scripts that never end.
pub fn run(html: &str, address: &Url, agent: &str, size: Media, loader: Loader, time: Duration) -> Option<(Outcome, Session)> {
    if !html.contains("<script") && !html.contains("<SCRIPT") { return None; }
    let (html, address, agent) = (html.to_owned(), address.clone(), agent.to_owned());
    let end = Instant::now() + time;
    let ((tell, answers), (ask, asked)) = (mpsc::channel(), mpsc::channel::<Click>());
    std::thread::Builder::new().name("scripts".into()).stack_size(256 * 1024 * 1024).spawn(move || {
        let Some((machine, first)) = work(&html, address, agent, size, loader, end) else { return; };
        if tell.send(first).is_err() { return; }
        let Some(mut machine) = machine else { return; };
        for click in asked {
            machine.end = Instant::now() + CLICK_TIME;
            END.set(Some(machine.end));
            machine.press(&click);
            if tell.send(machine.outcome()).is_err() { return; }
        }
    }).ok()?;
    let first = answers.recv_timeout(time + Duration::from_secs(8)).ok()?;
    Some((first, Session { ask, answers }))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn page(html: &str) -> Outcome { open(html).0 }
    #[test] fn searches_know_their_own_element_and_random_numbers_differ() {
        let html = page("<body><ul id=a><li>1<ul><li>2</ul><li>3</ul><p id=out></p><script>const a = document.getElementById('a'), b = new BigUint64Array(2), u = crypto.randomUUID();\
            crypto.getRandomValues(b); let n = document.createElement('i'); try { for (let i = 0; i < 2000; i++) { const p = document.createElement('i'); p.append(n); n = p; } } catch (e) { n = 'deep'; }\
            document.getElementById('out').textContent = [a.querySelectorAll(':scope > li').length, a.querySelectorAll('li').length, a.querySelectorAll(':scope>li>ul>li').length, a.hasAttribute('marder-scope'),\
            b[0] !== b[1], /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(u), u !== crypto.randomUUID(), n].join(' ');</script>").html;
        assert!(html.contains("2 3 1 false true true true deep"), "{html}");
    }
    fn open(html: &str) -> (Outcome, Session) { open_for(html, 20) }
    fn open_for(html: &str, seconds: u64) -> (Outcome, Session) {
        let loader = Loader {
            scripts: Arc::new(|all| all.iter().map(|u| match u.path() { "/a.js" => Some("window.a = 'loaded';".into()), "/late.js" => Some("document.body.append(' late');".into()), _ => None }).collect()),
            data: Arc::new(|u| (u.path() == "/data.json").then(|| (200, "application/json".into(), "{\"name\":\"Marder\"}".into()))),
        };
        run(html, &Url::parse("https://example.org/dir/page.html?x=1").unwrap(), "Test", Media { width: 1000.0, height: 700.0, dark: false }, loader, Duration::from_secs(seconds)).expect("the scripts have to end")
    }
    /// What `code` leaves in the element with the id `out`.
    fn shows(code: &str, want: &str) {
        let o = page(&format!("<body><ul id=list class='a b'><li>1<li class=two>2</ul><p id=out></p><script>const out = document.getElementById('out'); const say = v => {{ out.textContent += (out.textContent ? '|' : '') + v; }};\n{code}</script>"));
        let start = o.html.find("<p id=\"out\">").map(|i| i + 12).unwrap_or(0);
        let got = &o.html[start..o.html[start..].find("</p>").map_or(o.html.len(), |i| start + i)];
        assert_eq!(got, want, "{code}\n{:#?}", o.log);
    }
    #[test] fn changes_the_page() {
        shows("say(document.querySelectorAll('#list > li').length); say(document.querySelector('li.two').textContent); say(document.querySelector('ul li:first-child').nextElementSibling.className)", "2|2|two");
        shows("const li = document.createElement('li'); li.textContent = '<3>'; li.className = 'new'; list.append(li); say(document.getElementById('list').innerHTML.length > 20); say(document.querySelector('.new').innerHTML)", "true|&amp;lt;3&amp;gt;");
        shows("const l = document.getElementById('list'); l.innerHTML = '<!--$?--><template id=\"B:0\"></template><i>wait</i><!--/$-->'; const c = document.getElementById('B:0').previousSibling; say(c.nodeType + c.data); c.data = '$~'; say(l.innerHTML.slice(0, 9)); say(l.textContent); say(l.children.length)", "8$?|&lt;!--$~--&gt;|wait|2");
        shows("const l = document.getElementById('list'); l.innerHTML = '<li><b>x</b>'; say(l.children.length); say(l.firstChild.outerHTML); l.classList.toggle('a'); say(l.className); say(l.closest('body').tagName)", "1|&lt;li&gt;&lt;b&gt;x&lt;/b&gt;&lt;/li&gt;|b|BODY");
        shows("out.style.backgroundColor = 'red'; out.dataset.fooBar = 7; say(out.getAttribute('style')); say(out.dataset.fooBar); say(out.matches('[data-foo-bar=\"7\"]')); out.removeAttribute('style'); out.removeAttribute('data-foo-bar')", "background-color: red;|7|true");
        shows("try { document.querySelector('[') } catch (e) { say(e.name) } try { document.body.appendChild(document.documentElement) } catch (e) { say(e.name) }", "SyntaxError|HierarchyRequestError");
    }
    #[test] fn other_documents() {
        shows("const d = document.implementation.createHTMLDocument('T'); d.body.innerHTML = '<form></form><form id=f></form>'; say(d.body.childNodes.length); say(d.title); say(d.getElementById('f').tagName); say(document.getElementById('f')); say(document.querySelectorAll('li').length)", "2|T|FORM|null|2");
        shows("const d = new DOMParser().parseFromString('<html><body class=x><p>A</p></body></html>', 'text/html'); say(d.body.className); say(d.querySelector('p').textContent); say(document.doctype instanceof DocumentType)", "x|A|true");
    }
    /// The number of the element that `text` stands in
    fn mark(html: &str, text: &str) -> usize {
        let before = &html[..html.find(text).unwrap_or_else(|| panic!("{text} is missing in {html}"))];
        let at = before.rfind("marder:click/").unwrap_or_else(|| panic!("nothing to click before {text} in {html}")) + 13;
        before[at..].split('"').next().unwrap().parse().unwrap()
    }
    #[test] fn clicks() {
        let (o, s) = open("<button type=button id=b>More</button><div id=m class=closed>Menu</div><p>Text</p><button onclick='this.textContent = 1 + 1'>Two</button><a id=l href=/there>Link</a><script>b.addEventListener('click', () => { m.classList.toggle('closed'); setTimeout(() => m.append('!'), 100); }); l.onclick = e => { if (m.className) e.preventDefault(); };</script>");
        assert_eq!(o.html.matches("marder-click").count(), 3, "{}", o.html);
        let p = s.click(mark(&o.html, "Link"), vec![], false).unwrap();
        assert!(p.html.is_empty() && p.go.is_none());
        let p = s.click(mark(&o.html, "More"), vec![], false).unwrap();
        assert!(p.html.contains("class=\"\">Menu!</div>"), "{} {:#?}", p.html, p.log);
        assert_eq!(s.click(mark(&o.html, "Link"), vec![], false).unwrap().go.unwrap().path(), "/there");
        assert!(s.click(mark(&o.html, "Two"), vec![], false).unwrap().html.contains(">2</button>"));
    }
    /// The number of the first field after a text
    fn field(html: &str, after: &str) -> usize {
        let rest = &html[html.find(after).expect(after)..];
        let rest = &rest[rest.find("marder-node=\"").expect("a field") + 13..];
        rest[..rest.find('"').unwrap()].parse().unwrap()
    }
    #[test] fn typed_text_reaches_scripts() {
        // Some libraries put a property of their own over the value and only believe the real one
        let (o, s) = open("<p id=one></p><input id=a><p id=out></p><script>let own = a.value; Object.defineProperty(a, 'value', { configurable: true, get() { return own; }, set(v) { own = v; } });\
            const real = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value'); a.addEventListener('input', () => { out.append(real.get.call(a) === own ? 'same ' : 'new ' + real.get.call(a) + ' '); });\
            a.addEventListener('keydown', e => out.append(e.key + e.keyCode));</script>");
        let p = s.click(field(&o.html, "id=\"one\""), vec![(field(&o.html, "id=\"one\""), "marten".into())], true).unwrap();
        assert!(p.html.contains(">new marten Enter13</p>"), "{} {:#?}", p.html, p.log);
    }
    #[test] fn forms_with_scripts_can_post() {
        let html = |to: &str| format!("<form id=f method=post action={to}><input name=u><input type=password name=p><button name=go value=1>Send</button></form><script>f.addEventListener('submit', () => {{ f.elements.u.value += '!'; }});</script>");
        let (o, s) = open(&html("/login"));
        let first = field(&o.html, "action=");
        let p = s.click(first, vec![(first, "me".into()), (first + 1, "a b".into())], true).unwrap();
        assert_eq!((p.go.unwrap().as_str(), p.post.as_deref()), ("https://example.org/login", Some("u=me%21&p=a+b&go=1")));
        let (o, s) = open(&html("https://other.example/login"));
        let p = s.click(mark(&o.html, "Send"), vec![], false).unwrap();
        assert!(p.go.is_none() && p.post.is_none() && p.log.iter().any(|l| l.contains("another server")));
    }
    #[test] fn forms() {
        let (o, s) = open("<form action=/plain><input name=q><button>Plain</button></form><form id=f action=/find><input name=q><input type=checkbox name=c id=c><label for=c>Label</label><button name=go value=1>Send</button></form><p id=out></p><script>f.addEventListener('submit', e => { if (!c.checked) { e.preventDefault(); out.textContent = f.elements.q.value; } }); c.onchange = () => { out.textContent = 'changed'; }</script>");
        assert!(!o.html[..o.html.find("Plain").unwrap()].contains("marder-click"));
        let p = s.click(mark(&o.html, "Send"), vec![(field(&o.html, "action=\"/find\""), "marten".into())], false).unwrap();
        assert!(p.go.is_none() && p.html.contains(">marten</p>"), "{} {:#?}", p.html, p.log);
        let p = s.click(mark(&o.html, "Label"), vec![], false).unwrap();
        assert!(p.html.contains(">changed</p>") && p.html.contains("checked"), "{} {:#?}", p.html, p.log);
        assert_eq!(s.click(mark(&o.html, "Send"), vec![], false).unwrap().go.unwrap().as_str(), "https://example.org/find?q=marten&c=on&go=1");
    }
    #[test] fn events_and_time() {
        shows("document.addEventListener('DOMContentLoaded', () => say('dom')); window.addEventListener('load', () => say('load')); setTimeout(() => say('later'), 50); setTimeout(say, 10, 'soon'); Promise.resolve().then(() => say('job')); say('now')", "now|job|dom|load|soon|later");
        shows("const b = document.createElement('button'); out.before(b); document.body.addEventListener('click', e => say('body ' + (e.target === b)), { once: true }); b.onclick = () => say('own'); b.click(); b.click()", "own|body true|own");
        shows("let n = 0; const i = setInterval(() => { if (++n === 3) { clearInterval(i); say(n); } }, 100)", "3");
        shows("requestAnimationFrame(t => say(typeof t)); new IntersectionObserver(e => say(e[0].isIntersecting)).observe(out)", "true|number");
    }
    #[test] fn own_elements() {
        shows("class A extends HTMLElement { static observedAttributes = ['x']; constructor() { super(); this.n = 1; } connectedCallback() { this.innerHTML = '<i>in</i>'; say('on ' + this.n); } attributeChangedCallback(k, o, v) { say(k + v); } } const a = document.createElement('my-a'); a.setAttribute('x', '1'); out.after(a); customElements.define('my-a', A); document.querySelector('my-a').setAttribute('x', '2'); say(document.querySelector('my-a i').textContent); say(new A().localName)", "x1|on 1|x2|in|my-a");
    }
    #[test] fn addresses_and_data() {
        shows("say(location.pathname + location.search); say(new URL('../b?c=1#d', location).href); say(new URLSearchParams('a=1&b=x+y').get('b')); history.pushState({}, '', '/new'); say(location.href)", "/dir/page.html?x=1|https://example.org/b?c=1#d|x y|https://example.org/new");
        shows("fetch('/data.json').then(r => r.json()).then(d => say(d.name)); fetch('/none').catch(e => say(e.name)); const x = new XMLHttpRequest(); x.onload = () => say(x.status); x.open('GET', '/data.json'); x.send()", "Marder|TypeError|200");
        shows("say(document.querySelector('li').offsetParent.tagName); say(document.body.offsetParent)", "BODY|null");
        shows("const a = document.createElement('a'); a.href = '#x'; out.after(a); say(document.querySelectorAll('a[href^=\"#\"]').length); say(document.querySelector('a[href]:not([href^=http])') === a); a.remove()", "1|true");
        shows("say('abcd'.substr(1, 2)); say(escape('a b')); say(({}).__proto__ === Object.prototype)", "bc|a%20b|true");
        shows("say(btoa('Marder')); say(atob('TWFyZGVy')); localStorage.setItem('k', 1); say(localStorage.k); say(localStorage.getItem('none')); say(matchMedia('(min-width: 600px)').matches)", "TWFyZGVy|Marder|1|null|true");
        assert_eq!(page("<script>location.href = '/other'</script>").go.unwrap().as_str(), "https://example.org/other");
    }
    #[test] fn scripts_of_the_page_and_of_scripts() {
        let o = page("<head><script src=/a.js></script><script defer src=/late.js></script><script type=module>nothing(</script></head><p id=p></p><noscript>no</noscript><script>p.textContent = a; const s = document.createElement('script'); s.src = '/late.js'; s.onload = () => { document.title = 'T'; }; document.head.append(s);</script>");
        assert!(o.html.contains("<p id=\"p\">loaded</p>") && o.html.contains(" late late") && o.html.contains("<title>T</title>") && !o.html.contains("noscript"), "{} {:#?}", o.html, o.log);
    }
    #[test] fn work_without_an_end_stops() {
        let start = Instant::now();
        let o = open_for("<p>A</p><script>document.querySelector('p').textContent = 'B'; const go = () => { while (true) { try { document.querySelector('p').className; } catch { } } }; for (let i = 0; i < 5; i++) setTimeout(go, i);</script>", 3).0;
        assert!(o.html.contains("B</p>") && start.elapsed() < Duration::from_secs(40), "{:?} {:#?}", start.elapsed(), o.log);
    }
    #[test] fn mistakes_do_not_stop_the_page() {
        let o = page("<p>A</p><script>nothing.here()</script><script>while (true) {}</script><script>(function f() { f() })()</script><script>document.querySelector('p').textContent = 'B'</script>");
        assert!(o.html.contains("<p>B</p>") && o.log.len() >= 3, "{} {:#?}", o.html, o.log);
        let text = "Many words that people want to read. ".repeat(20);
        assert_eq!(page(&format!("<p>{text}</p><script>document.body.innerHTML = ''</script>")).html, "");
        assert!(run("<p>no scripts", &Url::parse("https://example.org").unwrap(), "", Media::default(), Loader { scripts: Arc::new(|_| vec![]), data: Arc::new(|_| None) }, Duration::from_secs(1)).is_none());
    }
}
