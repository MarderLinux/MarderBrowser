use crate::{https, read_file, Page, LOAD_TIMEOUT};
use std::sync::{mpsc, Arc};
use std::time::Instant;
use std::sync::atomic::{AtomicUsize, Ordering};
use url::Url;

const MAX_TABS: usize = 8;
const MAX_HISTORY: usize = 16;

fn search_address(input: &str) -> Option<Url> {
    let input = input.trim();
    if input.is_empty() || input.len() > 2048 || input.contains(':') ||
        (!input.chars().any(char::is_whitespace) && (input.contains('.') || input == "localhost")) {
        return None;
    }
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

fn form_query(page: &Page, form: &marder_html::Form, index: usize,
    passwords: &std::collections::HashMap<usize, String>, values: &std::collections::HashMap<usize, String>) -> Option<String> {
    let submit_id = form.fields.get(index)?.id;
    let mut encoded = form.clone();
    encoded.method = "get".into();
    encoded.fields.retain_mut(|f| {
        if let Some(c) = page.checks.get(&f.id) {
            if !c.checked { return false; }
            f.kind = "hidden".into();
            f.value = c.value.clone();
        }
        true
    });
    let submit = encoded.fields.iter().position(|f| f.id == submit_id);
    let edits: Vec<_> = encoded.fields.iter().enumerate().filter(|(_, f)| !page.checks.contains_key(&f.id))
        .filter_map(|(i, f)| passwords.get(&f.id).or_else(|| values.get(&f.id)).map(|v| (i, v.clone()))).collect();
    encoded.get_query(&edits, submit)
}

pub struct Entry { pub page: Arc<Page>, pub scroll: f32 }
pub struct Tab { pub id: u64, entries: Vec<Entry>, index: usize, pub pending: Option<u64> }
impl Tab {
    fn new(id: u64, page: Page) -> Self {
        Self { id, entries: vec![Entry { page: Arc::new(page), scroll: 0.0 }], index: 0, pending: None }
    }
    pub fn entry(&self) -> &Entry { &self.entries[self.index] }
    pub fn entry_mut(&mut self) -> &mut Entry { &mut self.entries[self.index] }
    pub fn can_back(&self) -> bool { self.index > 0 }
    pub fn can_forward(&self) -> bool { self.index + 1 < self.entries.len() }
    pub fn push(&mut self, page: Page) {
        // Only the page that is shown keeps its scripts
        if let Ok(mut session) = self.entry().page.session.lock() { *session = None; }
        self.entries.truncate(self.index + 1);
        self.entries.push(Entry { page: Arc::new(page), scroll: 0.0 });
        if self.entries.len() > MAX_HISTORY { self.entries.remove(0); }
        self.index = self.entries.len() - 1;
    }
}

#[derive(Clone, Copy)]
enum Mode { Push, Replace, Keep }
/// Without a page nothing has changed
struct ResultMessage { tab: u64, token: u64, mode: Mode, page: Option<Page> }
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
        self.erase_selection();
        for c in text.chars().filter(|c| !c.is_control()).take(2048 - self.chars.len()) {
            self.chars.insert(self.caret, c); self.caret += 1;
        }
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
    pub form_edit: Option<usize>, form_values: std::collections::HashMap<usize, String>,
    passwords: std::collections::HashMap<usize, String>,
    pub download_prompt: Option<(String, String)>,
    download: Option<mpsc::Receiver<Result<String, String>>>,
    /// How often a part of a page was opened or closed
    folds: u64,
    next_id: u64, next_token: u64, inflight: Option<Inflight>,
    sender: mpsc::Sender<ResultMessage>, receiver: mpsc::Receiver<ResultMessage>,
    late: (mpsc::Sender<Late>, mpsc::Receiver<Late>),
}
impl Browser {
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
        if self.download.is_some() { self.notice = "A download is already running".into(); return; }
        let target = Url::parse(&self.tab().entry().page.address).ok().and_then(|u| u.join(href).ok());
        let Some(target) = target.filter(|u| https(u.as_str()).is_ok()) else {
            self.notice = "Only HTTPS downloads are supported".into(); return;
        };
        self.download_prompt = Some((target.to_string(), crate::downloads::filename(&target)));
    }
    pub fn answer_download(&mut self, accept: bool) {
        let Some((address, name)) = self.download_prompt.take() else { return; };
        if !accept { self.notice = "Download cancelled".into(); return; }
        let (sender, receiver) = mpsc::channel();
        self.download = Some(receiver);
        self.notice = "Download in progress".into();
        std::thread::spawn(move || { let _ = sender.send(crate::downloads::save(&address, &name)); });
    }
    pub fn bookmark(&mut self) {
        let address = self.tab().entry().page.address.clone();
        self.notice = match crate::bookmarks::toggle(&address) {
            Ok(true) => "Lesezeichen gespeichert".into(),
            Ok(false) => "Lesezeichen entfernt".into(),
            Err(error) => error,
        };
    }
    pub fn new(page: Page) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self { tabs: vec![Tab::new(0, page)], active: 0, editor: Editor::default(), notice: String::new(),
            form_edit: None, find_edit: false, form_values: std::collections::HashMap::new(), passwords: std::collections::HashMap::new(), folds: 0,
            next_id: 1, next_token: 1, inflight: None, sender, receiver, late: mpsc::channel(),
            download_prompt: None, download: None }
    }
    pub fn tab(&self) -> &Tab { &self.tabs[self.active] }
    pub fn tab_mut(&mut self) -> &mut Tab { &mut self.tabs[self.active] }
    pub fn select(&mut self, index: usize) {
        if index < self.tabs.len() { self.active = index; self.editor.clear(); self.form_edit = None; self.find_edit = false; self.form_values.clear(); self.passwords.clear(); self.notice.clear(); }
    }
    pub fn new_tab(&mut self) {
        if self.tabs.len() >= MAX_TABS { self.notice = "Maximum of eight tabs".into(); return; }
        self.tabs.push(Tab::new(self.next_id, Page::home())); self.next_id += 1;
        self.select(self.tabs.len() - 1);
        self.focus();
    }
    pub fn close(&mut self, index: usize) {
        if self.tabs.len() <= 1 || index >= self.tabs.len() { return; }
        self.tabs.remove(index);
        if self.active > index { self.active -= 1; }
        self.active = self.active.min(self.tabs.len() - 1);
        self.editor.clear(); self.passwords.clear(); self.form_edit = None;
    }
    pub fn focus(&mut self) {
        self.find_edit = false;
        self.form_edit = None;
        self.passwords.clear();
        let address = self.tab().entry().page.address.clone();
        self.editor.focus(&address);
    }
    pub fn history(&mut self, forward: bool) {
        self.form_edit = None; self.form_values.clear(); self.passwords.clear(); self.editor.clear();
        let tab = self.tab_mut();
        if forward && tab.can_forward() { tab.index += 1; tab.pending = None; }
        else if !forward && tab.can_back() { tab.index -= 1; tab.pending = None; }
        self.editor.focused = false; self.notice.clear();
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
            self.passwords.clear(); self.form_values.clear(); self.form_edit = None; self.editor.clear();
            let tab = self.tab_mut();
            if reload { tab.entries[tab.index] = Entry { page: Arc::new(Page::home()), scroll: 0.0 }; }
            else { tab.push(Page::home()); }
            tab.pending = None; self.editor.focused = false; self.notice.clear(); return;
        }
        if input.contains(':') && !input.contains("://") { self.notice = "Enter an HTTPS address".into(); return; }
        let candidate = if input.contains("://") { input.to_owned() } else { format!("https://{input}") };
        let Ok(url) = https(&candidate) else { self.notice = "Enter an HTTPS address".into(); return; };
        if input.is_empty() || input.chars().any(char::is_whitespace) {
            self.notice = "Enter an HTTPS address".into(); return;
        }
        if self.inflight.is_some() { self.notice = "A previous request is still stopping".into(); return; }
        let Some(slot) = WorkerSlot::acquire() else { self.notice = "Too many requests are still stopping".into(); return; };
        let id = self.tab().id;
        let token = self.next_token; self.next_token += 1;
        self.tab_mut().pending = Some(token);
        let mode = if reload { Mode::Replace } else { Mode::Push };
        let address = url.to_string();
        self.inflight = Some(Inflight { tab: id, token, address: address.clone(), mode,
            deadline: Instant::now() + LOAD_TIMEOUT });
        self.form_edit = None; self.form_values.clear(); self.passwords.clear(); self.editor.clear();
        self.editor.focused = false; self.notice.clear();
        let (sender, late) = (self.sender.clone(), self.late.0.clone());
        std::thread::spawn(move || {
            let _slot = slot;
            let result = match body {
                Some(body) => crate::post_page(&address, &body),
                None => crate::load_page(&address, crate::PICTURE_WAIT, crate::SCRIPT_PATIENCE),
            };
            let (page, mut later) = result.unwrap_or_else(|_| (Page::error(&address), None));
            let (mut of, mut had) = (page.id, page.images.clone());
            let _ = sender.send(ResultMessage { tab: id, token, mode, page: Some(page) });
            while let Some((page, next)) = later.take().and_then(|work| work.0(std::mem::take(&mut had))) {
                let old = std::mem::replace(&mut of, page.id);
                had = page.images.clone();
                if late.send(Late { of: old, page }).is_err() { break; }
                later = next;
            }
        });
    }
    /// Gives a click to the scripts of the page.
    fn click(&mut self, node: usize) {
        if self.inflight.is_some() { return; }
        let Some(slot) = WorkerSlot::acquire() else { self.notice = "Too many requests are still stopping".into(); return; };
        let page = self.tab().entry().page.clone();
        // A page from the history has to be loaded again before it can do something
        let Some(session) = page.session.lock().ok().and_then(|mut s| s.take()) else { self.reload(); return; };
        let fields = page.doc.forms().iter().flat_map(|f| &f.fields).filter_map(|f| Some((f.name.clone(), self.form_values.get(&f.id)?.clone()))).collect();
        let (tab, token) = (self.tab().id, self.next_token);
        self.next_token += 1;
        self.tab_mut().pending = Some(token);
        self.inflight = Some(Inflight { tab, token, address: page.address.clone(), mode: Mode::Keep, deadline: Instant::now() + LOAD_TIMEOUT });
        self.editor.focused = false; self.form_edit = None;
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let _slot = slot;
            let (page, mode) = match crate::click_page(&page, session, node, fields) { Some((page, true)) => (Some(page), Mode::Push), Some((page, false)) => (Some(page), Mode::Keep), None => (None, Mode::Keep) };
            let _ = sender.send(ResultMessage { tab, token, mode, page });
        });
    }
    pub fn reload(&mut self) {
        crate::forget_parts();
        let address = self.tab().entry().page.address.clone();
        if address == "marder:home" || https(&address).is_ok() { self.navigate(&address, true); return; }
        // Only startup arguments can create a local file page.
        if let Ok(html) = read_file(std::path::Path::new(&address)) {
            if let Ok(page) = Page::new(&html, address, false) {
                let tab = self.tab_mut();
                tab.entries[tab.index] = Entry { page: Arc::new(page), scroll: 0.0 };
            }
        } else { self.notice = "The file could not be reloaded".into(); }
    }
    /// Puts late pictures into their page, if it is still the same.
    fn take_late(&mut self) -> bool {
        let Ok(Late { of, mut page }) = self.late.1.try_recv() else { return false; };
        if self.tab().entry().page.id == of && (self.password_edit() || !self.passwords.is_empty()) { return false; }
        let Some(entry) = self.tabs.iter_mut().flat_map(|t| &mut t.entries).find(|e| e.page.id == of) else { return false; };
        // While the scripts work on a click, a new page is on its way
        let session = match entry.page.session.lock() { Ok(mut s) => s.take(), Err(_) => None };
        let had = page.doc.forms().iter().any(|f| !f.fields.is_empty());
        if had { for (id, value) in &self.form_values { page.restore_field(*id, value); } }
        if page.session.lock().is_ok_and(|s| s.is_none()) { page.session = std::sync::Mutex::new(session); }
        entry.page = Arc::new(page);
        true
    }
    pub fn poll(&mut self) -> bool {
        if let Some(result) = self.download.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.download = None;
            self.notice = match result { Ok(name) => format!("Saved to Downloads: {name}"), Err(error) => error };
            return true;
        }
        if self.inflight.is_none() && self.take_late() { return true; }
        let message = match self.receiver.try_recv() {
            Ok(message) => {
                if !self.inflight.as_ref().is_some_and(|job| job.token == message.token && job.tab == message.tab) { return false; }
                self.inflight = None; message
            }
            Err(_) => {
                let Some(job) = self.inflight.as_ref() else { return false; };
                if Instant::now() < job.deadline { return false; }
                let job = self.inflight.take().unwrap();
                let Some(tab) = self.tabs.iter_mut().find(|t| t.id == job.tab && t.pending == Some(job.token)) else { return false; };
                tab.pending = None;
                if matches!(job.mode, Mode::Keep) { return true; }
                let page = Page::error(&job.address);
                match job.mode {
                    Mode::Push => tab.push(page),
                    _ => tab.entries[tab.index] = Entry { page: Arc::new(page), scroll: 0.0 },
                }
                return true;
            }
        };
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == message.tab && t.pending == Some(message.token)) else { return false; };
        tab.pending = None;
        let Some(mut page) = message.page else { return true; };
        match message.mode {
            Mode::Push => { tab.push(page); if tab.id == self.tabs[self.active].id { self.form_values.clear(); } }
            Mode::Replace => tab.entries[tab.index] = Entry { page: Arc::new(page), scroll: 0.0 },
            Mode::Keep => {
                for (id, value) in &self.form_values { page.restore_field(*id, value); }
                tab.entry_mut().page = Arc::new(page);
            }
        }
        true
    }
    pub fn link(&mut self, href: &str) {
        if let Some(id) = href.strip_prefix("marder:field/").and_then(|v| v.parse::<usize>().ok()) {
            self.form_control(id); return;
        }
        if let Some(node) = href.strip_prefix("marder:click/").and_then(|v| v.parse().ok()) { self.click(node); return; }
        if href.starts_with("marder:details/") {
            if let Some(page) = Arc::get_mut(&mut self.tab_mut().entry_mut().page) {
                if page.doc.toggle_details(href) { self.folds = self.folds.wrapping_add(1 << 32); }
            }
            return;
        }
        if href == "marder:home" { self.navigate(href, false); return; }
        let base = &self.tab().entry().page.address;
        let target = Url::parse(base).ok().and_then(|u| u.join(href).ok()).map(|u| direct(&u))
            .unwrap_or_else(|| href.to_owned());
        if https(&target).is_ok() { self.navigate(&target, false); }
        else { self.notice = "Only HTTPS links are supported".into(); }
    }
    pub fn open_link_tab(&mut self, href: &str) {
        if self.tabs.len() >= MAX_TABS { return; }
        let target = Url::parse(&self.tab().entry().page.address).ok().and_then(|u| u.join(href).ok());
        let Some(target) = target.filter(|u| https(u.as_str()).is_ok()) else { return; };
        self.new_tab();
        self.navigate(target.as_str(), false);
    }
    /// Changes whenever a field has another content.
    pub fn form_state(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        self.form_values.iter().fold(self.folds, |all, value| { let mut h = std::collections::hash_map::DefaultHasher::new(); value.hash(&mut h); all ^ h.finish() })
    }
    fn form_control(&mut self, id: usize) {
        if self.tab().entry().page.checks.contains_key(&id) {
            if self.form_edit.is_some() { self.save_form_edit(); }
            let group = self.tab().entry().page.doc.forms().into_iter()
                .find(|f| f.fields.iter().any(|c| c.id == id))
                .map(|f| f.fields.into_iter().map(|c| c.id).collect::<Vec<_>>())
                .unwrap_or_else(|| vec![id]);
            let mut labels = Vec::new();
            if let Some(page) = Arc::get_mut(&mut self.tab_mut().entry_mut().page) {
                let check = &page.checks[&id];
                let (radio, name, checked) = (check.radio, check.name.clone(), check.checked);
                for member in group {
                    if let Some(c) = page.checks.get_mut(&member) {
                        if member == id { c.checked = radio || !checked; }
                        else if radio && !name.is_empty() && c.radio && c.name == name { c.checked = false; }
                        let label = crate::check_label(c.radio, c.checked);
                        page.doc.set_field_value(member, label);
                        labels.push((member, label.into()));
                    }
                }
            }
            self.form_values.extend(labels);
            return;
        }
        if self.form_edit == Some(id) { return; }
        if self.form_edit.is_some() { self.save_form_edit(); }
        let forms = self.tab().entry().page.doc.forms();
        let Some((form, index)) = forms.iter().find_map(|f|
            f.fields.iter().position(|c| c.id == id).map(|i| (f, i))) else { return; };
        let field = &form.fields[index];
        match field.kind.as_str() {
            "text" | "search" => {
                self.find_edit = false;
                let value = if self.tab().entry().page.password_fields.contains(&id) { self.passwords.get(&id).cloned().unwrap_or_default() }
                    else { self.form_values.get(&id).unwrap_or(&field.value).clone() };
                self.form_edit = Some(id); self.editor.focus(&value);
                self.notice = "Feld bearbeiten, Enter zum Absenden".into();
            }
            "submit" => {
                if form.method != "post" && form.fields.iter().any(|f| self.tab().entry().page.password_fields.contains(&f.id)) {
                    self.notice = "Password forms require HTTPS POST".into(); return;
                }
                if !matches!(form.method.as_str(), "get" | "post") {
                    self.notice = "Unsupported form method".into(); return;
                }
                let page = self.tab().entry().page.as_ref();
                let Some(query) = form_query(page, &form, index, &self.passwords, &self.form_values) else {
                    self.notice = "Form is too large".into(); return;
                };
                let base = &self.tab().entry().page.address;
                if let Some((target, body)) = form_target(base, &form.action, &form.method, query) {
                    self.navigate_request(target.as_str(), false, body);
                }
                else { self.notice = "Only same-origin HTTPS forms are supported".into(); }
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
        self.notice = "Field saved. Select the submit button to continue.".into();
        true
    }
    pub fn enter_form(&mut self) -> bool {
        let Some(id) = self.form_edit else { return false; };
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
    use super::*;
    #[test] fn checks_toggle_and_only_selected_values_are_sent() {
        let page = Page::new("<form><input type=checkbox name=news checked><input type=checkbox name=updates value=yes><input type=radio name=color value=red checked><input type=radio name=color value=blue><button name=go value=ok>Go</button></form>",
            "https://example.org/".into(), false).unwrap();
        let fields = page.doc.forms()[0].fields.clone();
        let mut b = Browser::new(page);
        b.form_control(fields[0].id);
        b.form_control(fields[1].id);
        b.form_control(fields[3].id);
        let page = b.tab().entry().page.as_ref();
        let form = &page.doc.forms()[0];
        assert_eq!(form_query(page, form, 4, &b.passwords, &b.form_values).as_deref(),
            Some("updates=yes&color=blue&go=ok"));
        assert!(!page.checks[&fields[0].id].checked);
        assert!(!page.checks[&fields[2].id].checked);
        assert!(page.checks[&fields[3].id].checked);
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
        assert!(b.inflight.is_none()); assert!(b.notice.contains("POST"));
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
        assert!(b.notice.contains("same-origin"));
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
        b.sender.send(ResultMessage { tab: 0, token: 999, mode: Mode::Replace, page: Some(Page::home()) }).unwrap();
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
    #[test] fn late_result_does_not_cancel_a_new_request() {
        let mut b = Browser::new(Page::home());
        b.tab_mut().pending = Some(2);
        b.inflight = Some(Inflight { tab: 0, token: 2, address: "https://example.org/".into(),
            mode: Mode::Push, deadline: Instant::now() + LOAD_TIMEOUT });
        b.sender.send(ResultMessage { tab: 0, token: 1, mode: Mode::Push, page: Some(Page::home()) }).unwrap();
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
