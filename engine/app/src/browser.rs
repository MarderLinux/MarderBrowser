use crate::{https, read_file, Page, LOAD_TIMEOUT};
use std::sync::{mpsc, Arc};
use std::time::Instant;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use url::Url;

const MAX_TABS: usize = 8;
const MAX_HISTORY: usize = 16;

fn search_address(input: &str) -> Option<Url> {
    let input = input.trim();
    if input.is_empty() || input.len() > 2048 || input.contains("://") ||
        (!input.chars().any(char::is_whitespace) && (input.contains(['.', ':']) || input == "localhost")) {
        return None;
    }
    search_url(input)
}
fn search_url(input: &str) -> Option<Url> {
    let input = input.trim();
    if input.is_empty() || input.len() > 2048 { return None; }
    let mut url = Url::parse("https://duckduckgo.com/html/").unwrap();
    url.query_pairs_mut().append_pair("q", input);
    Some(url)
}

/// The address behind a link. Results of the search lead to their page without a detour,
/// and old links without encryption are tried with it.
fn direct(link: &Url) -> String {
    let search = link.host_str().is_some_and(|h| h == "duckduckgo.com" || h.ends_with(".duckduckgo.com")) && link.path() == "/l/";
    let target = search.then(|| link.query_pairs().find(|(k, _)| k == "uddg").and_then(|(_, v)| Url::parse(&v).ok())).flatten().unwrap_or_else(|| link.clone());
    match target.as_str().strip_prefix("http://") { Some(rest) => format!("https://{rest}"), None => target.into() }
}

fn form_target(base: &str, action: &str, method: &str, query: String) -> Option<(Url, Option<String>)> {
    if !matches!(method, "get" | "post") || query.len() > 8192 { return None; }
    let base = https(base).ok()?;
    let mut target = base.join(action).ok()?;
    if target.origin() != base.origin() || https(target.as_str()).is_err() { return None; }
    if method == "get" { target.set_query(Some(&query)); }
    Some((target, (method == "post").then_some(query)))
}

pub struct Entry { pub page: Arc<Page>, pub scroll: f32 }
impl Entry {
    fn new(page: Page) -> Self { Self { page: Arc::new(page), scroll: 0.0 } }
    pub fn address(&self) -> &str { &self.page.address }
}

type Values = std::collections::HashMap<usize, String>;
fn form_lines(value: &str) -> String {
    value.replace("\r\n", "\n").replace('\r', "\n").replace('\n', "\r\n")
}
/// Gives what was typed to the same fields of the changed page. They are known by their form and their name,
/// because the numbers are new.
fn carry(old: &Page, new: &mut Page, values: &mut Values, passwords: &mut Values, edit: &mut Option<usize>) {
    let (was, now) = (old.doc.forms(), new.doc.forms());
    let place = |id: usize| -> Option<usize> {
        let (n, i) = was.iter().enumerate().find_map(|(n, f)| Some((n, f.fields.iter().position(|c| c.id == id)?)))?;
        let one = &was[n];
        let two = if one.method.is_empty() { now.iter().find(|f| f.method.is_empty())? } else { now.get(n)? };
        if one.action != two.action || one.method != two.method { return None; }
        let field = &one.fields[i];
        let before = one.fields[..i].iter().filter(|c| c.name == field.name).count();
        let same = two.fields.iter().filter(|c| c.name == field.name).nth(before)?;
        (same.kind == field.kind && old.password_fields.contains(&id) == new.password_fields.contains(&same.id)).then_some(same.id)
    };
    let selections: Vec<_> = old.selects.iter().filter_map(|(id, s)| {
        let values = s.options.iter().zip(&s.selected).filter(|(_, on)| **on).map(|((_, v), _)| v.clone()).collect::<Vec<_>>();
        Some((place(*id)?, s.multiple, values))
    }).collect();
    for map in [&mut *values, &mut *passwords] { *map = map.drain().filter_map(|(id, v)| Some((place(id)?, v))).collect(); }
    *edit = edit.and_then(place);
    for (id, value) in values.iter() { new.doc.set_field_value(*id, value); }
    for (id, value) in passwords.iter() { new.doc.set_field_value(*id, &"•".repeat(value.chars().count())); }
    for (id, multiple, values) in selections {
        if let Some(s) = new.selects.get_mut(&id) {
            if s.multiple != multiple { continue; }
            let mut selected = vec![false; s.options.len()];
            for value in values {
                if let Some(i) = s.options.iter().enumerate().position(|(i, (_, v))| !selected[i] && *v == value) { selected[i] = true; }
            }
            if multiple || selected.iter().any(|on| *on) {
                s.selected = selected;
                s.chosen = s.selected.iter().rposition(|on| *on).unwrap_or(0);
                let label = if multiple { crate::multiple_label(s) } else { crate::choice_label(&s.options[s.chosen].0) };
                new.doc.set_field_value(id, &label);
            }
        }
    }
}
pub struct Tab { pub id: u64, entries: Vec<Entry>, index: usize, pub pending: Option<u64> }
impl Tab {
    fn new(id: u64, page: Page) -> Self {
        Self { id, entries: vec![Entry::new(page)], index: 0, pending: None }
    }
    pub fn entry(&self) -> &Entry { &self.entries[self.index] }
    pub fn entry_mut(&mut self) -> &mut Entry { &mut self.entries[self.index] }
    pub fn can_back(&self) -> bool { self.index > 0 }
    pub fn can_forward(&self) -> bool { self.index + 1 < self.entries.len() }
    pub fn push(&mut self, page: Page) {
        // Only the page that is shown keeps its scripts
        if let Ok(mut session) = self.entry().page.session.lock() { *session = None; }
        self.entries.truncate(self.index + 1);
        self.entries.push(Entry::new(page));
        if self.entries.len() > MAX_HISTORY { self.entries.remove(0); }
        self.index = self.entries.len() - 1;
    }
    fn push_fragment(&mut self, fragment: &str, scroll: f32) -> bool {
        let Ok(mut address) = Url::parse(self.entry().address()) else { return false; };
        if address.scheme() != "https" { return false; }
        address.set_fragment((!fragment.is_empty()).then_some(fragment));
        if address.as_str() == self.entry().address() {
            self.entry_mut().scroll = scroll;
            return true;
        }
        let page = self.entry().page.fragment(address.into());
        self.entries.truncate(self.index + 1);
        self.entries.push(Entry { page: Arc::new(page), scroll });
        if self.entries.len() > MAX_HISTORY { self.entries.remove(0); }
        self.index = self.entries.len() - 1;
        true
    }
}

#[derive(Clone, Copy)]
enum Mode { Push, Replace, Keep }
/// Without a page nothing has changed
struct ResultMessage { tab: u64, token: u64, mode: Mode, page: Option<Page>, go: Option<(String, Option<String>)> }
/// The page with the number `of` once more, now with all of its pictures
struct Late { of: u64, page: Page }
struct Inflight { tab: u64, token: u64, address: String, mode: Mode, deadline: Instant }

static WORKERS: AtomicUsize = AtomicUsize::new(0);
struct WorkerSlot;
impl WorkerSlot {
    fn acquire() -> Option<Self> {
        let mut n = WORKERS.load(Ordering::Acquire);
        loop {
            if n >= 2 { return None; }
            match WORKERS.compare_exchange_weak(n, n + 1, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return Some(Self),
                Err(current) => n = current,
            }
        }
    }
}
impl Drop for WorkerSlot {
    fn drop(&mut self) { WORKERS.fetch_sub(1, Ordering::AcqRel); }
}

#[derive(Default)]
pub struct Editor { pub focused: bool, chars: Vec<char>, caret: usize, anchor: usize }
impl Editor {
    pub fn focus(&mut self, value: &str) {
        self.clear();
        self.focused = true;
        self.chars = value.chars().take(2048).collect();
        self.caret = self.chars.len();
        self.anchor = 0;
    }
    pub fn clear(&mut self) { self.chars.fill('\0'); self.chars.clear(); self.caret = 0; self.anchor = 0; self.focused = false; }
    pub fn value(&self) -> String { self.chars.iter().collect() }
    pub fn before_caret(&self) -> String { self.chars[..self.caret].iter().collect() }
    pub fn selection(&self) -> String { self.chars[self.caret.min(self.anchor)..self.caret.max(self.anchor)].iter().collect() }
    pub fn selected(&self) -> bool { self.caret != self.anchor }
    pub fn select_all(&mut self) { self.anchor = 0; self.caret = self.chars.len(); }
    fn erase_selection(&mut self) -> bool {
        if !self.selected() { return false; }
        let start = self.caret.min(self.anchor);
        self.chars.drain(start..self.caret.max(self.anchor));
        self.caret = start; self.anchor = start;
        true
    }
    pub fn insert(&mut self, text: &str) {
        self.insert_text(text, false);
    }
    pub fn insert_text(&mut self, text: &str, multiline: bool) {
        self.erase_selection();
        let text = if multiline { text.replace("\r\n", "\n").replace('\r', "\n") } else { text.to_owned() };
        for c in text.chars().filter(|c| !c.is_control() || (multiline && *c == '\n')).take(2048 - self.chars.len()) {
            self.chars.insert(self.caret, c); self.caret += 1;
        }
        self.anchor = self.caret;
    }
    pub fn caret_position(&self) -> usize { self.caret }
    pub fn selection_range(&self) -> std::ops::Range<usize> { self.caret.min(self.anchor)..self.caret.max(self.anchor) }
    pub fn set_caret(&mut self, position: usize) {
        self.caret = position.min(self.chars.len()); self.anchor = self.caret;
    }
    pub fn line_move(&mut self, direction: i32) {
        let start = self.chars[..self.caret].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
        let end = self.chars[self.caret..].iter().position(|c| *c == '\n').map_or(self.chars.len(), |i| self.caret + i);
        let column = self.caret - start;
        self.caret = match direction {
            -2 => start,
            2 => end,
            -1 if start > 0 => {
                let prev = self.chars[..start - 1].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
                (prev + column).min(start - 1)
            }
            1 if end < self.chars.len() => {
                let next_end = self.chars[end + 1..].iter().position(|c| *c == '\n').map_or(self.chars.len(), |i| end + 1 + i);
                (end + 1 + column).min(next_end)
            }
            _ => self.caret,
        };
        self.anchor = self.caret;
    }
    pub fn backspace(&mut self) {
        if !self.erase_selection() && self.caret > 0 {
            self.caret -= 1; self.chars.remove(self.caret); self.anchor = self.caret;
        }
    }
    pub fn delete(&mut self) {
        if !self.erase_selection() && self.caret < self.chars.len() { self.chars.remove(self.caret); }
        self.anchor = self.caret;
    }
    pub fn move_to(&mut self, position: i32) {
        self.caret = match position { -2 => 0, 2 => self.chars.len(),
            -1 if self.selected() => self.caret.min(self.anchor),
            1 if self.selected() => self.caret.max(self.anchor),
            -1 => self.caret.saturating_sub(1), _ => (self.caret + 1).min(self.chars.len()) };
        self.anchor = self.caret;
    }
}

pub struct Browser {
    pub tabs: Vec<Tab>, pub active: usize, pub editor: Editor, pub notice: String,
    pub find_edit: bool,
    pub form_edit: Option<usize>, form_values: Values, passwords: Values,
    pub download_prompt: Option<(String, String)>,
    pub select_prompt: Option<(usize, usize)>,
    select_draft: Vec<bool>,
    download: Option<(mpsc::Receiver<Result<String, String>>, Arc<crate::downloads::Transfer>)>,
    /// How often a part of a page was opened or closed
    folds: u64,
    next_id: u64, next_token: u64, inflight: Option<Inflight>,
    load_cancel: Option<Arc<AtomicBool>>,
    sender: mpsc::Sender<ResultMessage>, receiver: mpsc::Receiver<ResultMessage>,
    late: (mpsc::Sender<Late>, mpsc::Receiver<Late>),
}
impl Browser {
    pub fn multiline_edit(&self) -> bool {
        self.form_edit.is_some_and(|id| self.tab().entry().page.doc.forms().iter()
            .flat_map(|f| &f.fields).any(|f| f.id == id && f.kind == "textarea"))
    }
    pub fn multiple_prompt(&self) -> bool {
        self.select_prompt.and_then(|(id, _)| self.tab().entry().page.selects.get(&id)).is_some_and(|s| s.multiple)
    }
    pub fn choice_checked(&self, index: usize) -> bool { self.select_draft.get(index).copied().unwrap_or(false) }
    pub fn toggle_choice(&mut self) {
        if self.multiple_prompt() {
            if let Some((_, index)) = self.select_prompt {
                if let Some(on) = self.select_draft.get_mut(index) { *on = !*on; }
            }
        }
    }
    pub fn move_choice(&mut self, delta: i32) {
        if let Some((id, index)) = self.select_prompt {
            if let Some(s) = self.tab().entry().page.selects.get(&id) {
                let next = (index as i32 + delta).clamp(0, s.options.len() as i32 - 1) as usize;
                self.select_prompt = Some((id, next));
            } else { self.select_prompt = None; }
        }
    }
    pub fn answer_select(&mut self, accept: bool) {
        let Some((id, index)) = self.select_prompt.take() else { return; };
        if !accept { return; }
        let draft = std::mem::take(&mut self.select_draft);
        if let Some(page) = Arc::get_mut(&mut self.tab_mut().entry_mut().page) {
            if let Some(s) = page.selects.get_mut(&id) {
                if let Some((label, _)) = s.options.get(index) {
                    s.chosen = index;
                    if s.multiple { s.selected = draft; }
                    else { s.selected.fill(false); s.selected[index] = true; }
                    let label = if s.multiple { crate::multiple_label(s) } else { crate::choice_label(label) };
                    page.doc.set_field_value(id, &label);
                    self.folds = self.folds.wrapping_add(1 << 32);
                }
            }
        }
    }
    fn form_edits(&self, form: &marder_html::Form) -> Vec<(usize, String)> {
        let page = &self.tab().entry().page;
        form.fields.iter().enumerate().filter_map(|(i, f)|
            page.selects.get(&f.id).and_then(|s| s.options.get(s.chosen)).map(|(_, v)| v)
                .or_else(|| self.passwords.get(&f.id)).or_else(|| self.form_values.get(&f.id))
                .map(|v| (i, if f.kind == "textarea" { form_lines(v) } else { v.clone() }))).collect()
    }
    fn form_query(&self, form: &marder_html::Form, submit: usize) -> Option<String> {
        let submit_id = form.fields.get(submit)?.id;
        let page = &self.tab().entry().page;
        let mut encoded = form.clone();
        encoded.method = "get".into();
        encoded.fields.clear();
        for field in &form.fields {
            if let Some(s) = page.selects.get(&field.id) {
                for ((_, value), selected) in s.options.iter().zip(&s.selected) {
                    if *selected {
                        let mut item = field.clone();
                        item.kind = "hidden".into(); item.value = value.clone();
                        encoded.fields.push(item);
                    }
                }
            } else {
                let mut field = field.clone();
                if field.kind == "textarea" { field.value = form_lines(&field.value); }
                encoded.fields.push(field);
            }
        }
        let submit = encoded.fields.iter().position(|f| f.id == submit_id);
        encoded.get_query(&self.form_edits(&encoded), submit)
    }
    fn home_search(&self, form: &marder_html::Form) -> Option<Url> {
        if !self.tab().entry().page.home || form.action != "marder:search" { return None; }
        let field = form.fields.iter().find(|f| f.name == "q")?;
        search_url(self.form_values.get(&field.id).unwrap_or(&field.value))
    }
    pub fn password_edit(&self) -> bool {
        self.form_edit.is_some_and(|id| self.tab().entry().page.password_fields.contains(&id))
    }
    pub fn shield(&self) -> Option<(bool, usize)> {
        let url = https(&self.tab().entry().page.address).ok()?;
        Some(crate::blocked::status(&url))
    }
    pub fn toggle_shield(&mut self) {
        if self.inflight.is_some() { self.notice = "Bitte warten, bis die Seite geladen ist".into(); return; }
        let Ok(url) = https(&self.tab().entry().page.address) else { return; };
        crate::blocked::toggle(&url);
        self.reload();
    }
    pub fn request_download(&mut self, href: &str) {
        if self.download.is_some() { self.notice = "Es läuft schon ein Download".into(); return; }
        let target = Url::parse(&self.tab().entry().page.base).ok().and_then(|u| u.join(href).ok());
        let Some(target) = target.filter(|u| https(u.as_str()).is_ok()) else {
            self.notice = "Nur Downloads mit HTTPS gehen".into(); return;
        };
        self.download_prompt = Some((target.to_string(), crate::downloads::filename(&target)));
    }
    pub fn answer_download(&mut self, accept: bool) {
        self.answer_download_with(accept, crate::downloads::save);
    }
    pub fn download_status(&self) -> Option<String> {
        let (_, transfer) = self.download.as_ref()?;
        Some(if transfer.cancelled() { "Download wird abgebrochen …".into() }
            else if transfer.paused() { format!("Download pausiert: {} KiB", transfer.bytes() / 1024) }
            else { format!("Download: {} KiB", transfer.bytes() / 1024) })
    }
    pub fn download_paused(&self) -> bool {
        self.download.as_ref().is_some_and(|(_, transfer)| transfer.paused())
    }
    pub fn pause_download(&self) {
        if let Some((_, transfer)) = &self.download { transfer.toggle_pause(); }
    }
    pub fn cancel_download(&self) {
        if let Some((_, transfer)) = &self.download { transfer.cancel(); }
    }
    fn answer_download_with<F>(&mut self, accept: bool, save: F)
    where F: FnOnce(&str, &str, &crate::downloads::Transfer) -> Result<String, String> + Send + 'static {
        let Some((address, name)) = self.download_prompt.take() else { return; };
        if !accept { self.notice = "Download abgebrochen".into(); return; }
        let (sender, receiver) = mpsc::channel();
        let transfer = Arc::new(crate::downloads::Transfer::default());
        self.download = Some((receiver, transfer.clone()));
        self.notice = "Download läuft".into();
        std::thread::spawn(move || { let _ = sender.send(save(&address, &name, &transfer)); });
    }
    pub fn bookmark(&mut self) {
        let address = self.tab().entry().address().to_owned();
        self.notice = match crate::bookmarks::toggle(&address) {
            Ok(true) => "Lesezeichen gespeichert".into(),
            Ok(false) => "Lesezeichen entfernt".into(),
            Err(error) => error,
        };
    }
    pub fn new(page: Page) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self { tabs: vec![Tab::new(0, page)], active: 0, editor: Editor::default(), notice: String::new(),
            form_edit: None, find_edit: false, form_values: Values::new(), passwords: Values::new(), folds: 0,
            next_id: 1, next_token: 1, inflight: None, load_cancel: None, sender, receiver, late: mpsc::channel(),
            download_prompt: None, select_prompt: None, select_draft: Vec::new(), download: None }
    }
    /// Forgets what was typed into the page.
    fn leave_fields(&mut self) {
        self.editor.clear(); self.form_edit = None; self.find_edit = false;
        self.form_values.clear(); self.passwords.clear();
    }
    pub fn tab(&self) -> &Tab { &self.tabs[self.active] }
    pub fn tab_mut(&mut self) -> &mut Tab { &mut self.tabs[self.active] }
    pub fn address_suggestions(&self) -> Vec<String> {
        if !self.editor.focused || self.form_edit.is_some() || self.find_edit { return Vec::new(); }
        let query = self.editor.value().trim().to_lowercase();
        if query.is_empty() { return Vec::new(); }
        let mut found: Vec<String> = Vec::new();
        for tab in std::iter::once(self.tab()).chain(self.tabs.iter().filter(|t| t.id != self.tab().id)) {
            for entry in tab.entries.iter().rev() {
                let address = entry.address();
                let lower = address.to_lowercase();
                if https(address).is_err() || lower == query || found.iter().any(|a| a == address) { continue; }
                if lower.contains(&query) || entry.page.title().to_lowercase().contains(&query) {
                    found.push(address.to_owned());
                    if found.len() == 5 { return found; }
                }
            }
        }
        found
    }
    pub fn select(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.active = index; self.leave_fields(); self.notice.clear();
            if self.download.is_none() {
                if let Some(page) = Arc::get_mut(&mut self.tab_mut().entry_mut().page) {
                    if let Some(offer) = page.download_offer.take() { self.download_prompt = Some(offer); }
                }
            }
        }
    }
    pub fn new_tab(&mut self) {
        if self.tabs.len() >= MAX_TABS { self.notice = "Mehr als acht Tabs gehen nicht".into(); return; }
        self.tabs.push(Tab::new(self.next_id, Page::home())); self.next_id += 1;
        self.select(self.tabs.len() - 1);
        self.focus();
    }
    pub fn close(&mut self, index: usize) {
        if self.tabs.len() <= 1 || index >= self.tabs.len() { return; }
        if self.inflight.as_ref().is_some_and(|job| job.tab == self.tabs[index].id) { self.cancel_request(); }
        if index == self.active { self.leave_fields(); }
        self.tabs.remove(index);
        if self.active > index { self.active -= 1; }
        self.active = self.active.min(self.tabs.len() - 1);
    }
    pub fn focus(&mut self) {
        self.find_edit = false;
        self.form_edit = None;
        self.passwords.clear();
        let address = self.tab().entry().address().to_owned();
        self.editor.focus(&address);
    }
    pub fn jump_fragment(&mut self, fragment: &str, scroll: f32) {
        if self.inflight.is_some() { return; }
        self.save_form_edit();
        if self.tab_mut().push_fragment(fragment, scroll) { self.notice.clear(); }
    }
    /// Resolve against the document base before deciding whether a link stays on this page.
    pub fn fragment_link(&self, href: &str) -> Option<String> {
        let page = &self.tab().entry().page;
        let target = Url::parse(&page.base).ok()?.join(href).ok()?;
        let fragment = target.fragment()?.to_owned();
        let mut target_document = target;
        let mut current_document = https(&page.address).ok()?;
        target_document.set_fragment(None);
        current_document.set_fragment(None);
        (target_document == current_document).then_some(fragment)
    }
    pub fn history(&mut self, forward: bool) {
        self.stop_loading();
        self.leave_fields();
        let tab = self.tab_mut();
        if forward && tab.can_forward() { tab.index += 1; tab.pending = None; }
        else if !forward && tab.can_back() { tab.index -= 1; tab.pending = None; }
        self.notice.clear();
    }
    pub fn loading(&self) -> bool {
        self.inflight.as_ref().is_some_and(|job| job.tab == self.tab().id && self.tab().pending == Some(job.token))
    }
    /// Discard the result of an outstanding request. Its worker still has a bounded timeout.
    pub fn stop_loading(&mut self) -> bool {
        if !self.loading() { return false; }
        self.cancel_request();
        self.tab_mut().pending = None;
        self.notice = "Laden gestoppt".into();
        true
    }
    fn cancel_request(&mut self) {
        if let Some(cancel) = self.load_cancel.take() { cancel.store(true, Ordering::Release); }
        self.inflight = None;
    }
    pub fn navigate(&mut self, input: &str, reload: bool) {
        self.navigate_request(input, reload, None);
    }
    fn navigate_request(&mut self, input: &str, reload: bool, body: Option<String>) {
        self.find_edit = false;
        let input = input.trim();
        if let Some(search) = search_address(input) {
            self.navigate(search.as_str(), reload);
            return;
        }
        if input == "marder:home" {
            self.stop_loading();
            self.leave_fields();
            let tab = self.tab_mut();
            if reload { tab.entries[tab.index] = Entry::new(Page::home()); }
            else { tab.push(Page::home()); }
            tab.pending = None; self.notice.clear(); return;
        }
        let port = input.split_once(':').is_some_and(|(host, port)| (host.contains('.') || host == "localhost") && port.starts_with(|c: char| c.is_ascii_digit()));
        if input.contains(':') && !input.contains("://") && !port { self.notice = "Bitte eine Adresse mit HTTPS eingeben".into(); return; }
        let candidate = if input.contains("://") { input.to_owned() } else { format!("https://{input}") };
        let Ok(url) = https(&candidate) else { self.notice = "Bitte eine Adresse mit HTTPS eingeben".into(); return; };
        if input.is_empty() || input.chars().any(char::is_whitespace) {
            self.notice = "Bitte eine Adresse mit HTTPS eingeben".into(); return;
        }
        if self.inflight.is_some() { self.notice = "Die letzte Anfrage läuft noch, bitte kurz warten".into(); return; }
        let Some(slot) = WorkerSlot::acquire() else { self.notice = "Es laufen noch zu viele Anfragen, bitte kurz warten".into(); return; };
        let id = self.tab().id;
        let token = self.next_token; self.next_token += 1;
        self.tab_mut().pending = Some(token);
        let mode = if reload { Mode::Replace } else { Mode::Push };
        let address = url.to_string();
        self.inflight = Some(Inflight { tab: id, token, address: address.clone(), mode,
            deadline: Instant::now() + LOAD_TIMEOUT });
        let cancel = Arc::new(AtomicBool::new(false));
        self.load_cancel = Some(cancel.clone());
        self.leave_fields(); self.notice.clear();
        let (sender, late) = (self.sender.clone(), self.late.0.clone());
        std::thread::spawn(move || {
            let _slot = slot;
            let result = match body {
                Some(body) => crate::post_page(&address, &body, Some(cancel.clone())),
                None => crate::load_after(0, &address, crate::PICTURE_WAIT, crate::SCRIPT_PATIENCE, Some(cancel)),
            };
            let (page, mut later) = result.unwrap_or_else(|_| (Page::error(&address), None));
            let (mut of, mut had) = (page.id, page.images.clone());
            let _ = sender.send(ResultMessage { tab: id, token, mode, page: Some(page), go: None });
            while let Some((page, next)) = later.take().and_then(|work| work.0(std::mem::take(&mut had))) {
                let old = std::mem::replace(&mut of, page.id);
                had = page.images.clone();
                if late.send(Late { of: old, page }).is_err() { break; }
                later = next;
            }
        });
    }
    fn click(&mut self, node: usize, enter: bool) {
        if self.inflight.is_some() { return; }
        if self.save_form_edit() { self.notice.clear(); }
        let Some(slot) = WorkerSlot::acquire() else { self.notice = "Es laufen noch zu viele Anfragen, bitte kurz warten".into(); return; };
        let page = self.tab().entry().page.clone();
        // A page from the history has to be loaded again before it can do something
        let Some(session) = page.session.lock().ok().and_then(|mut s| s.take()) else { self.reload(); return; };
        let fields = page.doc.forms().iter().flat_map(|f| &f.fields).filter_map(|f| Some((f.node?, self.passwords.get(&f.id).or_else(|| self.form_values.get(&f.id))?.clone()))).collect();
        let (tab, token) = (self.tab().id, self.next_token);
        self.next_token += 1;
        self.tab_mut().pending = Some(token);
        self.inflight = Some(Inflight { tab, token, address: page.address.clone(), mode: Mode::Keep, deadline: Instant::now() + LOAD_TIMEOUT });
        self.editor.focused = false; self.form_edit = None;
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let _slot = slot;
            let (page, go) = match crate::click_page(&page, session, node, fields, enter) { crate::Clicked::Same => (None, None), crate::Clicked::Changed(page) => (Some(page), None), crate::Clicked::Go(to, body) => (None, Some((to, body))) };
            let _ = sender.send(ResultMessage { tab, token, mode: Mode::Keep, page, go });
        });
    }
    pub fn reload(&mut self) {
        crate::forget_parts();
        let address = self.tab().entry().address().to_owned();
        if address == "marder:home" || https(&address).is_ok() { self.navigate(&address, true); return; }
        // Only startup arguments can create a local file page.
        if let Ok(html) = read_file(std::path::Path::new(&address)) {
            if let Ok(page) = Page::new(&html, address, false) {
                let tab = self.tab_mut();
                tab.entries[tab.index] = Entry::new(page);
            }
        } else { self.notice = "Die Datei ist nicht mehr lesbar".into(); }
    }
    /// Puts late pictures into their page, if it is still the same.
    fn take_late(&mut self) -> bool {
        let Ok(Late { of, mut page }) = self.late.1.try_recv() else { return false; };
        let typing = self.form_edit.is_some();
        let shown = self.tab().entry().page.id == of;
        let Some(entry) = self.tabs.iter_mut().flat_map(|t| &mut t.entries).find(|e| e.page.id == of) else { return false; };
        // While the scripts work on a click, a new page is on its way
        let session = match entry.page.session.lock() { Ok(mut s) => s.take(), Err(_) => None };
        if shown {
            carry(&entry.page, &mut page, &mut self.form_values, &mut self.passwords, &mut self.form_edit);
            if self.form_edit.is_none() && typing { self.editor.clear(); }
        }
        if page.session.lock().is_ok_and(|s| s.is_none()) { page.session = std::sync::Mutex::new(session); }
        entry.page = Arc::new(page);
        true
    }
    pub fn poll(&mut self) -> bool {
        if let Some(result) = self.download.as_ref().and_then(|(rx, _)| rx.try_recv().ok()) {
            self.download = None;
            self.notice = match result { Ok(name) => format!("Gespeichert in Downloads: {name}"), Err(error) => error };
            return true;
        }
        if self.inflight.is_none() && self.take_late() { return true; }
        let message = match self.receiver.try_recv() {
            Ok(message) => {
                if !self.inflight.as_ref().is_some_and(|job| job.token == message.token && job.tab == message.tab) { return false; }
                self.inflight = None; self.load_cancel = None; message
            }
            Err(_) => {
                let Some(job) = self.inflight.as_ref() else { return false; };
                if Instant::now() < job.deadline { return false; }
                let job = self.inflight.take().unwrap();
                self.cancel_request();
                let Some(tab) = self.tabs.iter_mut().find(|t| t.id == job.tab && t.pending == Some(job.token)) else { return false; };
                tab.pending = None;
                if matches!(job.mode, Mode::Keep) {
                    if self.tab().id == job.tab { self.notice = "Die Seite antwortet nicht, bitte noch einmal versuchen".into(); }
                    return true;
                }
                let page = Page::error(&job.address);
                match job.mode {
                    Mode::Push => tab.push(page),
                    _ => tab.entries[tab.index] = Entry::new(page),
                }
                return true;
            }
        };
        let (active, typing) = (self.tab().id == message.tab, self.form_edit.is_some());
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == message.tab && t.pending == Some(message.token)) else { return false; };
        tab.pending = None;
        if let Some((address, body)) = message.go {
            let was = self.active;
            self.active = self.tabs.iter().position(|t| t.id == message.tab).unwrap_or(was);
            self.navigate_request(&address, false, body);
            self.active = was;
            return true;
        }
        let Some(mut page) = message.page else { return true; };
        if active {
            if let Some(offer) = page.download_offer.take() {
                if self.download.is_some() { self.notice = "Es läuft schon ein Download".into(); }
                else { self.download_prompt = Some(offer); }
                return true;
            }
        }
        match message.mode {
            Mode::Push => tab.push(page),
            Mode::Replace => tab.entries[tab.index] = Entry::new(page),
            Mode::Keep => {
                if active { carry(&tab.entry().page, &mut page, &mut self.form_values, &mut self.passwords, &mut self.form_edit); }
                tab.entry_mut().page = Arc::new(page);
            }
        }
        if active {
            // The fields of the page before are gone, an address that is being typed stays
            if !matches!(message.mode, Mode::Keep) { self.form_values.clear(); self.passwords.clear(); self.form_edit = None; }
            if typing && self.form_edit.is_none() { self.editor.clear(); }
        }
        true
    }
    pub fn link(&mut self, href: &str) {
        if let Some(id) = href.strip_prefix("marder:field/").and_then(|v| v.parse::<usize>().ok()) {
            if let Some(chosen) = self.tab().entry().page.selects.get(&id).map(|s| s.chosen) {
                if self.form_edit.is_some() { self.save_form_edit(); }
                self.select_draft = self.tab().entry().page.selects[&id].selected.clone();
                self.select_prompt = Some((id, chosen)); return;
            }
            // Typed text goes back into the page first, or it would be lost
            if self.form_edit.is_some_and(|edit| edit != id) { self.save_form_edit(); }
            if Arc::get_mut(&mut self.tab_mut().entry_mut().page).is_some_and(|page| page.doc.click_box(id)) { self.folds = self.folds.wrapping_add(1 << 32); return; }
            self.form_control(id); return;
        }
        if let Some(node) = href.strip_prefix("marder:click/").and_then(|v| v.parse().ok()) { self.click(node, false); return; }
        if href.starts_with("marder:details/") {
            if let Some(page) = Arc::get_mut(&mut self.tab_mut().entry_mut().page) {
                if page.doc.toggle_details(href) { self.folds = self.folds.wrapping_add(1 << 32); }
            }
            return;
        }
        if href == "marder:home" { self.navigate(href, false); return; }
        let base = &self.tab().entry().page.base;
        let target = Url::parse(base).ok().and_then(|u| u.join(href).ok()).map(|u| direct(&u))
            .unwrap_or_else(|| href.to_owned());
        if https(&target).is_ok() { self.navigate(&target, false); }
        else { self.notice = "Nur Links mit HTTPS gehen".into(); }
    }
    pub fn open_link_tab(&mut self, href: &str) {
        if self.tabs.len() >= MAX_TABS { return; }
        if self.inflight.is_some() { self.notice = "Bitte warten, bis die Seite geladen ist".into(); return; }
        let target = Url::parse(&self.tab().entry().page.base).ok().and_then(|u| u.join(href).ok()).map(|u| direct(&u));
        let Some(target) = target.filter(|u| https(u).is_ok()) else { return; };
        self.new_tab();
        self.navigate(&target, false);
    }
    pub fn link_address(&self, href: &str) -> Option<String> {
        let target = Url::parse(&self.tab().entry().page.base).ok()?.join(href).ok()?;
        let address = direct(&target);
        https(&address).ok().map(Into::into)
    }
    pub fn form_state(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        self.form_values.iter().fold(self.folds, |all, value| { let mut h = std::collections::hash_map::DefaultHasher::new(); value.hash(&mut h); all ^ h.finish() })
    }
    fn form_control(&mut self, id: usize) {
        if self.form_edit == Some(id) { return; }
        if self.form_edit.is_some() { self.save_form_edit(); }
        let forms = self.tab().entry().page.doc.forms();
        let Some((form, index)) = forms.iter().find_map(|f|
            f.fields.iter().position(|c| c.id == id).map(|i| (f, i))) else { return; };
        let field = &form.fields[index];
        match field.kind.as_str() {
            "text" | "search" | "textarea" => {
                self.find_edit = false;
                let value = if self.tab().entry().page.password_fields.contains(&id) { self.passwords.get(&id).cloned().unwrap_or_default() }
                    else { self.form_values.get(&id).unwrap_or(&field.value).clone() };
                self.form_edit = Some(id); self.editor.focus(&value);
                if field.kind == "textarea" { self.editor.move_to(2); }
                self.notice = if field.kind == "textarea" { "Strg+Enter übernimmt den Text" } else { "Feld bearbeiten, Enter zum Absenden" }.into();
            }
            "submit" => {
                if self.tab().entry().page.home && form.action == "marder:search" {
                    if let Some(url) = self.home_search(&form) { self.navigate(url.as_str(), false); }
                    else { self.notice = "Bitte einen Suchbegriff eingeben".into(); }
                    return;
                }
                if form.method != "post" && form.fields.iter().any(|f| self.tab().entry().page.password_fields.contains(&f.id)) {
                    self.notice = "Das Formular würde das Passwort in die Adresse schreiben und wird nicht gesendet".into(); return;
                }
                if !matches!(form.method.as_str(), "get" | "post") {
                    self.notice = "Diese Art von Formular geht noch nicht".into(); return;
                }
                let Some(query) = self.form_query(&form, index) else {
                    self.notice = "Das Formular ist zu lang".into(); return;
                };
                let page = &self.tab().entry().page;
                let action = if form.action.trim().is_empty() { page.address.clone() } else { Url::parse(&page.base).and_then(|u| u.join(&form.action)).map(Into::into).unwrap_or_default() };
                if let Some((target, body)) = form_target(&page.address, &action, &form.method, query) {
                    self.navigate_request(target.as_str(), false, body);
                }
                else { self.notice = "Das Formular geht an einen anderen Server und wird nicht gesendet".into(); }
            }
            _ => {}
        }
    }
    pub fn save_form_edit(&mut self) -> bool {
        let Some(id) = self.form_edit.take() else { return false; };
        let value = self.editor.value();
        let password = self.tab().entry().page.password_fields.contains(&id);
        let shown = if password { "•".repeat(value.chars().count()) } else { value.clone() };
        if let Some(page) = Arc::get_mut(&mut self.tab_mut().entry_mut().page) {
            page.doc.set_field_value(id, &shown);
        }
        if password { self.passwords.insert(id, value); self.folds = self.folds.wrapping_add(1 << 32); }
        else { self.form_values.insert(id, value); }
        self.editor.clear();
        self.notice = "Eingabe übernommen".into();
        true
    }
    pub fn enter_form(&mut self) -> bool {
        let Some(id) = self.form_edit else { return false; };
        let page = self.tab().entry().page.clone();
        let field = page.doc.forms().iter().flat_map(|f| &f.fields).find(|c| c.id == id).cloned();
        // Enter does not send a form from a large field
        if field.as_ref().is_some_and(|c| c.kind == "textarea") { drop(page); self.save_form_edit(); return true; }
        let node = field.and_then(|c| c.node);
        if let Some(node) = node.filter(|_| page.session.lock().is_ok_and(|s| s.is_some())) {
            drop(page);
            self.click(node, true);
            return true;
        }
        let submit = self.tab().entry().page.doc.forms().iter()
            .find(|f| f.fields.iter().any(|c| c.id == id))
            .and_then(|f| f.fields.iter().find(|c| c.kind == "submit")).map(|c| c.id);
        self.save_form_edit();
        if let Some(submit) = submit { self.form_control(submit); }
        true
    }
}

#[cfg(test)]
mod tests {
    #[test] fn address_suggestions_use_only_local_https_history() {
        let mut browser = Browser::new(Page::home());
        for address in ["https://example.org/one", "https://example.org/two", "https://example.org/one"] {
            browser.tab_mut().push(Page::new("<title>Example</title><p>Text</p>", address.into(), false).unwrap());
        }
        browser.editor.focus("example.org");
        assert_eq!(browser.address_suggestions(), ["https://example.org/one", "https://example.org/two"]);
        browser.editor.focus("Example");
        assert_eq!(browser.address_suggestions().len(), 2);
        browser.find_edit = true;
        assert!(browser.address_suggestions().is_empty());
    }
    #[test] fn link_menu_resolves_only_safe_web_addresses() {
        let page = Page::new("<p>Text</p>", "https://example.org/path/".into(), false).unwrap();
        let browser = Browser::new(page);
        assert_eq!(browser.link_address("../file.pdf").as_deref(), Some("https://example.org/file.pdf"));
        assert_eq!(browser.link_address("file:///private"), None);
        assert_eq!(browser.link_address("marder:field/2"), None);
        assert_eq!(browser.link_address("https://user:pass@example.org/"), None);
    }
    #[test] fn home_search_encodes_the_entered_query() {
        let mut browser = Browser::new(Page::home());
        let form = browser.tab().entry().page.doc.forms().into_iter().find(|f| f.action == "marder:search").unwrap();
        let field = form.fields.iter().find(|f| f.name == "q").unwrap().id;
        let submit = form.fields.iter().find(|f| f.kind == "submit").unwrap().id;
        assert!(browser.home_search(&form).is_none());
        browser.form_control(submit);
        assert!(browser.inflight.is_none());
        browser.form_control(field);
        browser.editor.insert("C++ & Marder");
        browser.save_form_edit();
        let url = browser.home_search(&form).unwrap();
        assert_eq!(url.host_str(), Some("duckduckgo.com"));
        assert_eq!(url.query_pairs().find(|(k, _)| k == "q").unwrap().1, "C++ & Marder");
    }
    #[test] fn stopping_a_load_ignores_its_late_result() {
        let mut browser = Browser::new(Page::home());
        browser.tab_mut().pending = Some(1);
        browser.inflight = Some(Inflight { tab: 0, token: 1, address: "https://example.org/".into(),
            mode: Mode::Push, deadline: Instant::now() + LOAD_TIMEOUT });
        let cancel = Arc::new(AtomicBool::new(false));
        browser.load_cancel = Some(cancel.clone());
        assert!(browser.loading());
        assert!(browser.stop_loading());
        assert!(cancel.load(Ordering::Acquire));
        assert!(crate::load_after(0, "https://example.invalid/", Duration::ZERO, Duration::ZERO, Some(cancel)).is_err());
        assert!(!browser.loading());
        assert!(browser.tab().pending.is_none());
        browser.tab_mut().pending = Some(2);
        browser.inflight = Some(Inflight { tab: 0, token: 2, address: "https://example.org/new".into(),
            mode: Mode::Push, deadline: Instant::now() + LOAD_TIMEOUT });
        browser.sender.send(ResultMessage { tab: 0, token: 1, mode: Mode::Push, page: Some(Page::home()), go: None }).unwrap();
        assert!(!browser.poll());
        assert!(browser.loading());
        assert_eq!(browser.tab().pending, Some(2));
        assert_eq!(browser.tab().entry().address(), "marder:home");
    }
    #[test] fn file_navigation_asks_before_replacing_the_page() {
        let mut browser = Browser::new(Page::home());
        browser.tab_mut().pending = Some(1);
        browser.inflight = Some(Inflight { tab: 0, token: 1, address: "https://example.org/file.pdf".into(),
            mode: Mode::Push, deadline: Instant::now() + LOAD_TIMEOUT });
        let mut file = Page::new("<p>File</p>", "https://example.org/file.pdf".into(), false).unwrap();
        file.download_offer = Some((file.address.clone(), "file.pdf".into()));
        browser.sender.send(ResultMessage { tab: 0, token: 1, mode: Mode::Push, page: Some(file), go: None }).unwrap();
        assert!(browser.poll());
        assert_eq!(browser.tab().entry().address(), "marder:home");
        assert_eq!(browser.download_prompt.as_ref().map(|p| p.1.as_str()), Some("file.pdf"));
        browser.answer_download(false);
        assert!(browser.download.is_none());
    }
    #[test] fn fragment_links_resolve_against_the_document_base() {
        let mut page = Page::new("<p>Text</p>", "https://example.org/wiki/page?q=1".into(), false).unwrap();
        page.base = "https://example.org/wiki/".into();
        let browser = Browser::new(page);
        assert_eq!(browser.fragment_link("page?q=1#section").as_deref(), Some("section"));
        assert_eq!(browser.fragment_link("https://example.org/wiki/page?q=1#").as_deref(), Some(""));
        assert_eq!(browser.fragment_link("#section"), None);
        assert_eq!(browser.fragment_link("page?q=2#section"), None);
        assert_eq!(browser.fragment_link("https://other.example/wiki/page?q=1#section"), None);
        assert_eq!(browser.fragment_link("page?q=1"), None);
    }
    #[test] fn fragment_navigation_keeps_the_document_and_history() {
        let page = Page::new("<p id='part'>Text</p><form><input name=q></form>",
            "https://example.org/article".into(), false).unwrap();
        let field = page.doc.forms()[0].fields[0].id;
        let mut browser = Browser::new(page);
        browser.tab_mut().entry_mut().scroll = 120.0;
        browser.form_control(field);
        browser.editor.insert("hello");
        browser.jump_fragment("part", 450.0);
        assert_eq!(browser.tab().entry().address(), "https://example.org/article#part");
        assert_eq!(browser.tab().entry().scroll, 450.0);
        assert_eq!(browser.tab().entry().page.doc.forms()[0].fields[0].value, "hello");
        assert!(browser.inflight.is_none());
        browser.jump_fragment("part", 460.0);
        browser.history(false);
        assert_eq!(browser.tab().entry().address(), "https://example.org/article");
        assert_eq!(browser.tab().entry().scroll, 120.0);
        browser.history(true);
        assert_eq!(browser.tab().entry().address(), "https://example.org/article#part");
        assert_eq!(browser.tab().entry().scroll, 460.0);
        browser.jump_fragment("", 0.0);
        assert_eq!(browser.tab().entry().address(), "https://example.org/article");
    }
    use super::*;
    use std::time::Duration;
    #[cfg(windows)]
    #[allow(deprecated)]
    fn test_tls() -> (ureq::rustls::ClientConfig, ureq::rustls::ServerConfig) {
        use std::process::Command;
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", include_str!("../tests/login-certificate.ps1")])
            .output().expect("Create an in-memory test certificate");
        assert!(output.status.success(), "Certificate generation failed: {}", String::from_utf8_lossy(&output.stderr));
        let line = String::from_utf8(output.stdout).unwrap();
        let (cert, key) = line.trim().split_once(':').expect("Read local certificate");
        let decode = |hex: &str| -> Vec<u8> { (0..hex.len()).step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i+2], 16).unwrap()).collect() };
        let cert = ureq::rustls::pki_types::CertificateDer::from(decode(cert));
        let key = ureq::rustls::pki_types::PrivatePkcs8KeyDer::from(decode(key)).into();
        let mut roots = ureq::rustls::RootCertStore::empty();
        roots.add(cert.clone()).unwrap();
        let provider = Arc::new(ureq::rustls::crypto::ring::default_provider());
        let server_config = ureq::rustls::ServerConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions().unwrap().with_no_client_auth()
            .with_single_cert(vec![cert], key).unwrap();
        let tls = ureq::rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions().unwrap().with_root_certificates(roots).with_no_client_auth();
        (tls, server_config)
    }
    #[cfg(windows)]
    #[test] fn verified_https_file_response_can_be_saved_after_confirmation() {
        use std::io::{BufRead, Write};
        let (tls, server_config) = test_tls();
        let agent = ureq::AgentBuilder::new().tls_config(Arc::new(tls)).try_proxy_from_env(false)
            .resolver(crate::resolve).redirects(0).timeout(Duration::from_secs(10)).build();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let server = std::thread::spawn(move || {
          let server_config = Arc::new(server_config);
          for _ in 0..2 {
            let deadline = Instant::now() + Duration::from_secs(15);
            let socket = loop {
                if let Ok((socket, _)) = listener.accept() { break socket; }
                assert!(Instant::now() < deadline, "No test connection");
                std::thread::sleep(Duration::from_millis(10));
            };
            socket.set_nonblocking(false).unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            let connection = ureq::rustls::ServerConnection::new(server_config.clone()).unwrap();
            let mut stream = ureq::rustls::StreamOwned::new(connection, socket);
            let mut reader = std::io::BufReader::new(&mut stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line.trim(), "GET /report.pdf HTTP/1.1");
            loop { line.clear(); assert!(reader.read_line(&mut line).unwrap() > 0); if line == "\r\n" { break; } }
            drop(reader);
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=resume.pdf; filename*=UTF-8''R%C3%A9sum%C3%A9.pdf\r\nContent-Length: 4\r\nConnection: close\r\n\r\ndata").unwrap();
            stream.flush().unwrap();
          }
        });
        let url = Url::parse(&format!("https://localhost:{port}/report.pdf")).unwrap();
        let response = agent.get(url.as_str()).call().unwrap();
        let page = crate::offered_file_page(&response, &url).unwrap().unwrap();
        assert_eq!(page.download_offer.as_ref().map(|p| p.1.as_str()), Some("Résumé.pdf"));
        drop(response);
        let mut browser = Browser::new(Page::home());
        browser.tab_mut().pending = Some(1);
        browser.inflight = Some(Inflight { tab: 0, token: 1, address: url.into(), mode: Mode::Push,
            deadline: Instant::now() + LOAD_TIMEOUT });
        browser.sender.send(ResultMessage { tab: 0, token: 1, mode: Mode::Push, page: Some(page), go: None }).unwrap();
        assert!(browser.poll());
        assert_eq!(browser.download_prompt.as_ref().map(|p| p.1.as_str()), Some("Résumé.pdf"));
        let parent = std::env::var_os("CARGO_TARGET_DIR").map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"));
        let folder = parent.join(format!("file-prompt-test-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(self.0.join("Résumé.pdf"));
                let _ = std::fs::remove_file(self.0.join("Résumé.pdf.part"));
                let _ = std::fs::remove_dir(&self.0);
            }
        }
        let cleanup = Cleanup(folder.clone());
        browser.answer_download_with(true, move |address, name, transfer|
            crate::downloads::save_to_using(address, name, &folder, transfer, &agent));
        let deadline = Instant::now() + Duration::from_secs(15);
        while browser.download.is_some() && Instant::now() < deadline {
            browser.poll(); std::thread::sleep(Duration::from_millis(20));
        }
        assert!(browser.download.is_none(), "Download timed out");
        assert!(browser.notice.starts_with("Gespeichert in Downloads:"), "{}", browser.notice);
        assert_eq!(std::fs::read(cleanup.0.join("Résumé.pdf")).unwrap(), b"data");
        assert!(!cleanup.0.join("Résumé.pdf.part").exists());
        server.join().unwrap();
    }
    #[cfg(windows)]
    #[test] fn password_form_reaches_a_verified_local_https_server() {
        use std::io::{BufRead, Read, Write};
        let (tls, server_config) = test_tls();
        let agent = ureq::AgentBuilder::new().tls_config(Arc::new(tls)).try_proxy_from_env(false)
            .resolver(crate::resolve).redirects(0).build();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let server = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(15);
            let socket = loop {
                if let Ok((socket, _)) = listener.accept() { break socket; }
                assert!(Instant::now() < deadline, "No test connection");
                std::thread::sleep(Duration::from_millis(10));
            };
            socket.set_nonblocking(false).unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            let connection = ureq::rustls::ServerConnection::new(Arc::new(server_config)).unwrap();
            let mut stream = ureq::rustls::StreamOwned::new(connection, socket);
            let mut reader = std::io::BufReader::new(&mut stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line.trim(), "POST /login HTTP/1.1");
            let mut length = 0;
            let mut content_type = false;
            loop {
                line.clear(); reader.read_line(&mut line).unwrap();
                if line == "\r\n" { break; }
                let lower = line.to_ascii_lowercase();
                if let Some(n) = lower.strip_prefix("content-length:") { length = n.trim().parse::<usize>().unwrap(); }
                if let Some(v) = lower.strip_prefix("content-type:") { content_type = v.trim() == "application/x-www-form-urlencoded"; }
            }
            assert!(length <= 8192);
            let mut body = vec![0; length]; reader.read_exact(&mut body).unwrap();
            assert!(content_type);
            assert_eq!(body, b"user=test-user&password=test-pass");
            drop(reader);
            let html = "<title>Login accepted</title><h1>Login accepted</h1>";
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", html.len(), html).unwrap();
            stream.flush().unwrap();
        });
        let address = format!("https://localhost:{port}/login");
        let page = Page::new("<form method=post action=/login><input name=user><input type=password name=password><button>Go</button></form>",
            address.clone(), false).unwrap();
        let fields = page.doc.forms()[0].fields.clone();
        let mut browser = Browser::new(page);
        for (field, value) in fields.iter().zip(["test-user", "test-pass"]) {
            browser.form_control(field.id);
            browser.editor.insert(value);
            assert!(browser.save_form_edit());
        }
        assert!(!browser.form_values.values().any(|v| v == "test-pass"));
        let form = browser.tab().entry().page.doc.forms().remove(0);
        let body = browser.form_query(&form, 2).unwrap();
        let (target, _) = form_target(&address, &form.action, &form.method, body.clone()).unwrap();
        let (result, _) = crate::post_page_using(target.as_str(), &body, &agent).unwrap();
        assert_eq!(result.title(), "Login accepted");
        assert_eq!(result.address, address);
        server.join().unwrap();
    }
    #[cfg(windows)]
    #[test] fn stalled_download_body_times_out() {
        use std::io::{BufRead, Read, Write};
        let (tls, config) = test_tls();
        let agent = ureq::AgentBuilder::new().tls_config(Arc::new(tls)).try_proxy_from_env(false)
            .resolver(crate::resolve).redirects(0).timeout_read(Duration::from_secs(1)).build();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            let connection = ureq::rustls::ServerConnection::new(Arc::new(config)).unwrap();
            let mut stream = ureq::rustls::StreamOwned::new(connection, socket);
            let mut reader = std::io::BufReader::new(&mut stream);
            let mut line = String::new();
            loop {
                line.clear();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" { break; }
            }
            drop(reader);
            write!(stream, "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 1-2/3\r\nETag: \"v1\"\r\nContent-Length: 2\r\nConnection: close\r\n\r\na").unwrap();
            stream.flush().unwrap();
            std::thread::sleep(Duration::from_secs(5));
        });
        let url = Url::parse(&format!("https://localhost:{port}/file")).unwrap();
        let response = crate::downloads::resume(&agent, &url, 1, 3, "\"v1\"").unwrap();
        let mut bytes = Vec::new();
        let started = Instant::now();
        assert!(response.into_reader().read_to_end(&mut bytes).is_err());
        assert!(started.elapsed() < Duration::from_secs(4));
        assert_eq!(bytes, b"a");
        server.join().unwrap();
    }
    #[cfg(windows)]
    #[test] fn download_resume_checks_a_real_https_range_response() {
        use std::io::{BufRead, Read, Write};
        let (tls, config) = test_tls();
        let agent = ureq::AgentBuilder::new().tls_config(Arc::new(tls)).try_proxy_from_env(false)
            .resolver(crate::resolve).redirects(0).build();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let server = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(15);
            let socket = loop {
                if let Ok((socket, _)) = listener.accept() { break socket; }
                assert!(Instant::now() < deadline, "No test connection");
                std::thread::sleep(Duration::from_millis(10));
            };
            socket.set_nonblocking(false).unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            let connection = ureq::rustls::ServerConnection::new(Arc::new(config)).unwrap();
            let mut stream = ureq::rustls::StreamOwned::new(connection, socket);
            let mut reader = std::io::BufReader::new(&mut stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line.trim(), "GET /file HTTP/1.1");
            let mut headers = Vec::new();
            loop {
                line.clear();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" { break; }
                headers.push(line.trim().to_ascii_lowercase());
            }
            assert!(headers.iter().any(|h| h == "range: bytes=5-"));
            assert!(headers.iter().any(|h| h == "if-range: \"v1\""));
            drop(reader);
            write!(stream, "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 5-9/10\r\nETag: \"v1\"\r\nContent-Length: 5\r\nConnection: close\r\n\r\nworld").unwrap();
            stream.flush().unwrap();
        });
        let url = Url::parse(&format!("https://localhost:{port}/file")).unwrap();
        let response = crate::downloads::resume(&agent, &url, 5, 10, "\"v1\"").unwrap();
        let mut body = String::new();
        response.into_reader().read_to_string(&mut body).unwrap();
        assert_eq!(body, "world");
        server.join().unwrap();
    }
    #[test] #[ignore = "Requires HTTPS access to example.org and a project-local test directory"]
    fn live_https_download() {
        let parent = std::path::PathBuf::from(std::env::var_os("MARDER_DOWNLOAD_TEST_DIR").expect("Set the project-local test directory"));
        let folder = parent.join(format!("download-test-{}", std::process::id()));
        std::fs::create_dir(&folder).expect("Create an unused test directory");
        let destination = folder.clone();
        let page = Page::new("<p>Test</p>", "https://example.org/".into(), false).unwrap();
        let mut b = Browser::new(page);
        b.request_download("/");
        assert!(b.download_prompt.is_some());
        b.answer_download_with(true, move |address, name, transfer| crate::downloads::save_to(address, name, &destination, transfer));
        let deadline = Instant::now() + Duration::from_secs(60);
        while b.download.is_some() && Instant::now() < deadline {
            b.poll(); std::thread::sleep(Duration::from_millis(20));
        }
        assert!(b.download.is_none(), "Download timed out; test directory retained");
        let body = std::fs::read(folder.join("download.bin"));
        let _ = std::fs::remove_file(folder.join("download.bin"));
        let _ = std::fs::remove_file(folder.join("download.bin.part"));
        let _ = std::fs::remove_dir(&folder);
        assert!(b.notice.starts_with("Gespeichert in Downloads:"), "{}", b.notice);
        assert!(String::from_utf8_lossy(&body.unwrap()).contains("Example Domain"));
    }
    #[test] fn textarea_keeps_line_breaks_and_encodes_them_for_forms() {
        let page = Page::new("<form><textarea name=note>Erste</textarea><button name=go value=1>Go</button></form>",
            "https://example.org/".into(), false).unwrap();
        let fields = page.doc.forms()[0].fields.clone();
        let mut b = Browser::new(page);
        b.form_control(fields[0].id);
        assert!(b.multiline_edit());
        b.editor.insert_text("\r\nZweite\nDritte", true);
        b.editor.line_move(-1);
        assert_eq!(b.editor.before_caret(), "Erste\nZweite");
        b.editor.line_move(-2);
        b.editor.insert("!");
        assert!(b.save_form_edit());
        let form = b.tab().entry().page.doc.forms().remove(0);
        assert_eq!(b.form_query(&form, 1).as_deref(), Some("note=Erste%0D%0A%21Zweite%0D%0ADritte&go=1"));
    }
    #[test] fn multiple_choices_commit_cancel_and_send_each_value() {
        let html = "<form><select name=lang multiple><option value=en selected>English<option value=de>Deutsch<option value=fr selected>Français</select><button name=go value=1>Go</button></form>";
        let page = || Page::new(html, "https://example.org/".into(), false).unwrap();
        let mut b = Browser::new(page());
        let id = *b.tab().entry().page.selects.keys().next().unwrap();
        let query = |b: &Browser| {
            let form = b.tab().entry().page.doc.forms().remove(0);
            b.form_query(&form, 1).unwrap()
        };
        assert_eq!(query(&b), "lang=en&lang=fr&go=1");
        b.link(&format!("marder:field/{id}"));
        assert!(b.multiple_prompt());
        b.move_choice(-1); b.toggle_choice(); b.answer_select(false);
        assert_eq!(query(&b), "lang=en&lang=fr&go=1");
        b.link(&format!("marder:field/{id}"));
        b.move_choice(-1); b.toggle_choice(); b.answer_select(true);
        assert_eq!(query(&b), "lang=en&lang=de&lang=fr&go=1");
        let mut new = page();
        carry(&b.tab().entry().page, &mut new, &mut Values::new(), &mut Values::new(), &mut None);
        assert_eq!(new.selects[&id].selected, [true, true, true]);
    }
    #[test] fn select_choices_keep_labels_values_and_survive_updates() {
        let html = "<form><select name=lang><option value=en>English<option value=de selected>Deutsch<option disabled value=x>Aus</select><button>Go</button></form>";
        let page = || Page::new(html, "https://example.org/".into(), false).unwrap();
        let mut b = Browser::new(page());
        let id = *b.tab().entry().page.selects.keys().next().unwrap();
        assert_eq!(b.tab().entry().page.selects[&id].options.len(), 2);
        b.link(&format!("marder:field/{id}"));
        assert_eq!(b.select_prompt, Some((id, 1)));
        b.move_choice(-1); b.answer_select(false);
        assert_eq!(b.tab().entry().page.selects[&id].chosen, 1);
        b.link(&format!("marder:field/{id}"));
        b.move_choice(-1); b.answer_select(true);
        let form = b.tab().entry().page.doc.forms().remove(0);
        assert_eq!(form.get_query(&b.form_edits(&form), None).as_deref(), Some("lang=en"));
        let old = &b.tab().entry().page;
        let mut new = page();
        carry(old, &mut new, &mut Values::new(), &mut Values::new(), &mut None);
        assert_eq!(new.selects[&id].chosen, 0);
    }
    #[test] fn typed_text_follows_its_field_and_never_another_one() {
        let page = |html: &str| Page::new(html, "https://example.org/".into(), false).unwrap();
        let old = page("<form method=post action=/a><input name=u><input type=password name=p><button>Go</button></form>");
        let fields = old.doc.forms().remove(0).fields;
        let typed = || (Values::from([(fields[0].id, "me".to_owned())]), Values::from([(fields[1].id, "secret".to_owned())]), Some(fields[1].id));
        // New elements before the form give every field another number
        let mut new = page("<button>x</button><p><button>y</button><form method=post action=/a><input name=new><input name=u><input type=password name=p><button>Go</button></form>");
        let (mut values, mut passwords, mut edit) = typed();
        carry(&old, &mut new, &mut values, &mut passwords, &mut edit);
        let now = new.doc.forms().remove(0).fields;
        assert_eq!((now[1].value.as_str(), now[2].value.as_str(), now[0].value.as_str()), ("me", "••••••", ""));
        assert_eq!((passwords.get(&now[2].id).map(String::as_str), edit), (Some("secret"), Some(now[2].id)));
        // Another form, and a field that is no longer for passwords
        for html in ["<form method=post action=/b><input name=u><input type=password name=p></form>", "<form method=post action=/a><input name=x><input name=p></form>"] {
            let (mut values, mut passwords, mut edit) = typed();
            carry(&old, &mut page(html), &mut values, &mut passwords, &mut edit);
            assert!(values.is_empty() && passwords.is_empty() && edit.is_none(), "{html}");
        }
    }
    #[test] fn password_edits_are_masked_and_only_postable() {
        let page = Page::new("<form method=post action='/login'><input type=password name=p value=ignored><button>Go</button></form>",
            "https://example.org/".into(), false).unwrap();
        let fields = page.doc.forms().remove(0).fields;
        let id = fields[0].id;
        assert!(page.password_fields.contains(&id));
        assert!(fields[0].value.is_empty());
        let mut b = Browser::new(page);
        b.form_control(id); assert!(b.password_edit());
        b.editor.insert("secret"); assert!(b.save_form_edit());
        assert!(!b.form_values.contains_key(&id));
        assert_eq!(b.tab().entry().page.doc.forms()[0].fields[0].value, "••••••");
        assert_eq!(b.passwords.get(&id).map(String::as_str), Some("secret"));
        let mut form = b.tab().entry().page.doc.forms().remove(0); form.method = "get".into();
        assert_eq!(form.get_query(&[(0, b.passwords[&id].clone())], Some(1)).as_deref(), Some("p=secret"));
        b.history(false); assert!(b.passwords.is_empty());
    }
    #[test] fn password_forms_cannot_submit_with_get() {
        let page = Page::new("<form method=get><input type=password name=p><button>Go</button></form>",
            "https://example.org/".into(), false).unwrap();
        let submit = page.doc.forms()[0].fields[1].id;
        let mut b = Browser::new(page); b.form_control(submit);
        assert!(b.inflight.is_none()); assert!(b.notice.contains("Passwort"));
    }
    #[test] fn posts_keep_fields_out_of_addresses_and_reject_other_origins() {
        let (url, body) = form_target("https://example.org/a", "/submit", "post", "q=a+b".into()).unwrap();
        assert_eq!(url.as_str(), "https://example.org/submit");
        assert_eq!(body.as_deref(), Some("q=a+b"));
        assert!(form_target("https://example.org/", "https://other.example/", "post", "x=1".into()).is_none());
        assert!(form_target("https://example.org/", "http://example.org/", "post", "x=1".into()).is_none());
        let (url, body) = form_target("https://example.org/", "/search", "get", "q=a+b".into()).unwrap();
        assert_eq!(url.query(), Some("q=a+b")); assert!(body.is_none());
    }
    #[test] fn download_requires_confirmation_and_can_be_cancelled() {
        let page = Page::new("<p>Page</p>", "https://example.org/".into(), false).unwrap();
        let mut browser = Browser::new(page);
        browser.request_download("/file.txt");
        assert_eq!(browser.download_prompt.as_ref().map(|p| p.1.as_str()), Some("file.txt"));
        assert!(browser.download.is_none());
        browser.answer_download(false);
        assert!(browser.download_prompt.is_none() && browser.download.is_none());
        browser.request_download("file:///private");
        assert!(browser.download_prompt.is_none());
    }
    #[test] fn active_download_can_be_cancelled_from_the_toolbar() {
        let page = Page::new("<p>Page</p>", "https://example.org/".into(), false).unwrap();
        let mut browser = Browser::new(page);
        let (release, wait) = mpsc::channel();
        browser.request_download("/file.txt");
        browser.answer_download_with(true, move |_, _, transfer| {
            wait.recv().unwrap();
            if transfer.cancelled() { Err("Download abgebrochen".into()) } else { Ok("file.txt".into()) }
        });
        assert!(browser.download_status().is_some());
        assert!(crate::chrome::click(&mut browser, 30, 103, 1000));
        assert!(browser.download_paused());
        assert!(browser.download_status().unwrap().contains("pausiert"));
        assert!(crate::chrome::click(&mut browser, 110, 103, 1000));
        assert!(browser.download_status().unwrap().contains("abgebrochen"));
        release.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while browser.download.is_some() && Instant::now() < deadline {
            browser.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(browser.download.is_none());
        assert_eq!(browser.notice, "Download abgebrochen");
    }
    #[test] fn form_fields_edit_and_reject_cross_origin_submission() {
        let page = Page::new("<form action='https://other.example/search'><input name='q'><button>Go</button></form>",
            "https://example.org/".into(), false).unwrap();
        let fields = page.doc.forms().remove(0).fields;
        let mut b = Browser::new(page);
        b.form_control(fields[0].id);
        b.editor.insert("hello");
        assert!(b.save_form_edit());
        assert_eq!(b.form_values.get(&fields[0].id).map(String::as_str), Some("hello"));
        b.form_control(fields[1].id);
        assert!(b.inflight.is_none());
        assert!(b.notice.contains("anderen Server"));
    }
    #[test] fn searches_encode_queries_and_preserve_addresses() {
        let url = search_address("Marder & Wald").unwrap();
        assert_eq!(url.host_str(), Some("duckduckgo.com"));
        assert_eq!(url.query_pairs().next().unwrap().1, "Marder & Wald");
        assert!(search_address("example.org").is_none());
        assert!(search_address("file:/private").is_none());
        assert!(search_address("https://example.org/").is_none());
    }
    #[test] fn editor_handles_unicode_and_selection() {
        let mut e = Editor::default(); e.focus("äbc"); e.insert("https://x");
        assert_eq!(e.value(), "https://x");
        e.move_to(-2); e.delete(); assert_eq!(e.value(), "ttps://x");
        e.select_all(); e.backspace(); assert_eq!(e.value(), "");
        e.insert("é"); e.backspace(); assert_eq!(e.value(), "");
    }
    #[test] fn tabs_and_history_are_independent() {
        let mut b = Browser::new(Page::home());
        b.tab_mut().push(Page::home()); b.tab_mut().entry_mut().scroll = 42.0;
        b.history(false); assert!(b.tab().can_forward());
        b.history(true); assert_eq!(b.tab().entry().scroll, 42.0);
        b.new_tab(); assert_eq!(b.tabs.len(), 2); assert!(b.editor.focused);
        b.close(1); assert_eq!(b.active, 0); assert_eq!(b.tab().entry().scroll, 42.0);
    }
    #[test] fn stale_results_do_not_replace_a_tab() {
        let mut b = Browser::new(Page::home());
        b.sender.send(ResultMessage { tab: 0, token: 999, mode: Mode::Replace, page: Some(Page::home()), go: None }).unwrap();
        assert!(!b.poll()); assert_eq!(b.tab().entry().page.address, "marder:home");
    }
    #[test] fn home_navigation_truncates_forward_history() {
        let mut b = Browser::new(Page::home());
        b.navigate("marder:home", false);
        b.history(false);
        assert!(b.tab().can_forward());
        b.navigate("marder:home", false);
        assert!(!b.tab().can_forward());
        b.navigate("file:/private", false);
        assert!(!b.notice.is_empty());
    }
    #[test] fn timeout_shows_error_without_waiting_for_worker() {
        let mut b = Browser::new(Page::home());
        b.tab_mut().pending = Some(42);
        b.inflight = Some(Inflight { tab: 0, token: 42, address: "https://example.org/".into(),
            mode: Mode::Push, deadline: Instant::now() - std::time::Duration::from_secs(1) });
        assert!(b.poll());
        assert!(b.tab().pending.is_none());
        assert_eq!(b.tab().entry().page.address, "https://example.org/");
        assert!(b.inflight.is_none());
        assert!(!b.poll());
    }
    #[test] fn a_click_without_an_answer_keeps_the_page_and_says_so() {
        let mut b = Browser::new(Page::home());
        b.tab_mut().pending = Some(7);
        b.inflight = Some(Inflight { tab: 0, token: 7, address: "https://example.org/".into(),
            mode: Mode::Keep, deadline: Instant::now() - std::time::Duration::from_secs(1) });
        assert!(b.poll());
        assert!(b.notice.contains("antwortet nicht") && b.inflight.is_none());
        assert_eq!(b.tab().entry().page.address, "marder:home");
    }
    #[test] fn late_result_does_not_cancel_a_new_request() {
        let mut b = Browser::new(Page::home());
        b.tab_mut().pending = Some(2);
        b.inflight = Some(Inflight { tab: 0, token: 2, address: "https://example.org/".into(),
            mode: Mode::Push, deadline: Instant::now() + LOAD_TIMEOUT });
        b.sender.send(ResultMessage { tab: 0, token: 1, mode: Mode::Push, page: Some(Page::home()), go: None }).unwrap();
        assert!(!b.poll());
        assert_eq!(b.inflight.as_ref().unwrap().token, 2);
        assert_eq!(b.tab().pending, Some(2));
    }
    #[test] fn links_lead_to_their_page() {
        for (link, want) in [("https://duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.org%2Fa%3Fb%3D1&rut=x", "https://example.org/a?b=1"), ("http://example.org/a", "https://example.org/a"),
            ("https://example.org/l/?uddg=https://x.org", "https://example.org/l/?uddg=https://x.org"), ("https://duckduckgo.com/l/?uddg=nothing", "https://duckduckgo.com/l/?uddg=nothing")] {
            assert_eq!(direct(&Url::parse(link).unwrap()), want);
        }
    }
}
