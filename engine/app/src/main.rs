use chrono::{Local, Timelike};
use image::ImageReader;
use marder_html::{Document, Node, StyleSource};
use marder_view::{layout_page, layout_with_images, Canvas, Family, ImageRun, Layout, Media, Typeface};
use minifb::{CursorStyle, InputCallback, Key, KeyRepeat, MouseButton, MouseMode, Window, WindowOptions};
use std::{cell::RefCell, collections::HashMap, env, fs, io::{self, Read, Write}, path::Path, rc::Rc, sync::{Arc, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}};
use url::Url;

mod blocked;
mod browser;
mod bookmarks;
mod downloads;
mod chrome;
mod cookies;
use browser::Browser;
const CHROME: i32 = 112;
const HOME_CONTENT_Y: f32 = 203.0;
const LOAD_TIMEOUT: Duration = Duration::from_secs(15);
/// Stylesheets and images may take this long, then the page is shown without the rest
const PARTS_TIMEOUT: Duration = Duration::from_secs(8);
/// How long a page waits for its pictures before it is shown without the late ones
const PICTURE_WAIT: Duration = Duration::from_millis(700);
type Pictures = HashMap<String, std::sync::Arc<Picture>>;
const MAX_SHEETS: usize = 64;
const MAX_SHEET_BYTES: usize = 6 * 1024 * 1024;
const MAX_IMAGES: usize = 160;
const MAX_IMAGE_BYTES: usize = 64 * 1024 * 1024;
/// Larger pictures are made smaller when they are loaded
const LARGE: u32 = 1920;
const BAR: i32 = 12;
const HOME: &str = "<h2>Willkommen</h2><p>Der Marder Browser ist ein Experiment mit einem eigenen Kern.</p><form action='marder:search' method='get'><p>Suche mit DuckDuckGo</p><input type='search' name='q'><button type='submit'>Suchen</button></form><p>Oder gib oben eine HTTPS-Adresse ein.</p>";
const DAY: &[u8] = include_bytes!("../../assets/Forest.jpg");
const EVENING: &[u8] = include_bytes!("../../assets/Ember.jpg");
const NIGHT: &[u8] = include_bytes!("../../assets/Night.jpg");
const LOGO: &[u8] = include_bytes!("../../assets/marder.png");

fn font() -> Typeface {
    let mut font = Typeface::fallback();
    for path in [
        "C:/Windows/Fonts/segoeui.ttf",
        "/usr/share/fonts/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
    ] {
        if let Ok(bytes) = fs::read(path) { font = Typeface::from_bytes(&bytes); break; }
    }
    for (family, bold, paths) in [
        (Family::Sans, true, ["C:/Windows/Fonts/segoeuib.ttf", "/usr/share/fonts/dejavu/DejaVuSans-Bold.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"]),
        (Family::Serif, false, ["C:/Windows/Fonts/georgia.ttf", "/usr/share/fonts/dejavu/DejaVuSerif.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf"]),
        (Family::Serif, true, ["C:/Windows/Fonts/georgiab.ttf", "/usr/share/fonts/dejavu/DejaVuSerif-Bold.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSerif-Bold.ttf"]),
        (Family::Mono, false, ["C:/Windows/Fonts/consola.ttf", "/usr/share/fonts/dejavu/DejaVuSansMono.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"]),
        (Family::Mono, true, ["C:/Windows/Fonts/consolab.ttf", "/usr/share/fonts/dejavu/DejaVuSansMono-Bold.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf"]),
    ] {
        for path in paths {
            if let Ok(bytes) = fs::read(path) { font.add_variant(family, bold, &bytes); break; }
        }
    }
    for path in ["C:/Windows/Fonts/seguisym.ttf", "C:/Windows/Fonts/seguiemj.ttf", "C:/Windows/Fonts/msyh.ttc", "C:/Windows/Fonts/YuGothM.ttc", "C:/Windows/Fonts/malgun.ttf",
        "C:/Windows/Fonts/Nirmala.ttc", "C:/Windows/Fonts/LeelawUI.ttf", "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", "/usr/share/fonts/noto/NotoSansSymbols2-Regular.ttf"] {
        if Path::new(path).exists() { font.add_spare(path); }
    }
    font
}

fn https(input: &str) -> Result<Url, String> {
    let url = Url::parse(input).map_err(|_| "Invalid address".to_string())?;
    if url.scheme() != "https" || url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() {
        return Err("Only HTTPS addresses without credentials are supported".into());
    }
    Ok(url)
}

fn remaining(deadline: Instant) -> Result<Duration, String> {
    deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())
        .ok_or_else(|| "Page load timed out".into())
}

/// What is asked for. Everything but pages and files belongs to a page.
#[derive(Clone, Copy)]
enum Want<'a> { Page, File, Part(&'a Url), Data(&'a Url) }

fn read_body(response: ureq::Response, limit: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    response.into_reader().take((limit + 1) as u64).read_to_end(&mut bytes).map_err(|_| "Could not read response")?;
    if bytes.len() > limit { return Err("Response is too large".into()); }
    Ok(bytes)
}

fn escaped(text: &str) -> String { text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;") }

#[derive(Debug, PartialEq, Eq)]
enum Shown { Html, Text, Picture, File }
fn response_kind(response: &ureq::Response) -> Shown {
    let kind = response.header("Content-Type").unwrap_or("").split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let attached = response.header("Content-Disposition").is_some_and(|d| d.trim_start().to_ascii_lowercase().starts_with("attachment"));
    shown_as(&kind, attached)
}
fn download_offer(response: &ureq::Response, url: &Url) -> Option<(String, String)> {
    (response.status() < 300 && response_kind(response) == Shown::File)
        .then(|| (url.to_string(), downloads::suggested_name(response, url)))
}
fn file_notice(url: &Url) -> String {
    let address = escaped(url.as_str());
    format!("<h1>Das ist eine Datei</h1><p>Zum Herunterladen mit der rechten Maustaste auf den Namen klicken:</p><p><a href=\"{address}\">{}</a></p>", escaped(&downloads::filename(url)))
}
fn offered_file_page(response: &ureq::Response, url: &Url) -> Result<Option<Page>, String> {
    let Some(offer) = download_offer(response, url) else { return Ok(None); };
    let mut page = Page::new(&file_notice(url), url.to_string(), false)?;
    page.download_offer = Some(offer);
    Ok(Some(page))
}
fn shown_as(kind: &str, attached: bool) -> Shown {
    match kind {
        _ if attached => Shown::File,
        "" | "text/html" | "application/xhtml+xml" => Shown::Html,
        "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/svg+xml" => Shown::Picture,
        "application/json" | "application/xml" | "application/javascript" => Shown::Text,
        _ if kind.starts_with("text/") || kind.ends_with("+json") || kind.ends_with("+xml") => Shown::Text,
        _ => Shown::File,
    }
}

/// The answer of a server as a page. Only HTML may bring scripts.
fn as_page(response: ureq::Response, url: &Url) -> Result<String, String> {
    let header = response.header("Content-Type").unwrap_or("").to_owned();
    let (shown, address, status) = (response_kind(&response), escaped(url.as_str()), response.status());
    if shown == Shown::Picture { return Ok(format!("<img src=\"{address}\">")); }
    if shown == Shown::File {
        return Ok(file_notice(url));
    }
    let text = document_text(&read_body(response, marder_html::MAX_BYTES)?, Some(&header));
    if status >= 400 && text.trim().is_empty() { return Err(format!("The server answered with {status}")); }
    Ok(if shown == Shown::Html { text } else { format!("<pre>{}</pre>", escaped(&text)) })
}

fn charset_label(value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    let rest = lower.split_once("charset")?.1.trim_start().strip_prefix('=')?.trim_start();
    let rest = rest.trim_start_matches(['\'', '"']);
    let label: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')).take(40).collect();
    (!label.is_empty()).then_some(label)
}

fn document_text(bytes: &[u8], header: Option<&str>) -> String {
    if let Some(data) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) { return String::from_utf8_lossy(data).into_owned(); }
    let utf16 = if bytes.starts_with(&[0xff, 0xfe]) { Some(true) } else if bytes.starts_with(&[0xfe, 0xff]) { Some(false) } else { None };
    if let Some(little) = utf16 {
        let units: Vec<_> = bytes[2..].chunks_exact(2).map(|p| if little { u16::from_le_bytes([p[0], p[1]]) } else { u16::from_be_bytes([p[0], p[1]]) }).collect();
        return String::from_utf16_lossy(&units);
    }
    let meta = || {
        let prefix: String = bytes.iter().take(1024).map(|b| if b.is_ascii() { *b as char } else { ' ' }).collect();
        prefix.split('<').filter(|s| s.to_ascii_lowercase().starts_with("meta")).filter_map(|s| charset_label(s.split('>').next().unwrap_or(""))).next()
    };
    let label = header.and_then(charset_label).or_else(meta).unwrap_or_default();
    if matches!(label.as_str(), "windows-1252" | "cp1252" | "iso-8859-1" | "latin1" | "us-ascii") {
        const C1: [char; 32] = ['€','\u{81}','‚','ƒ','„','…','†','‡','ˆ','‰','Š','‹','Œ','\u{8d}','Ž','\u{8f}','\u{90}','‘','’','“','”','•','–','—','˜','™','š','›','œ','\u{9d}','ž','Ÿ'];
        return bytes.iter().map(|b| if (0x80..=0x9f).contains(b) { C1[(b - 0x80) as usize] } else { *b as char }).collect();
    }
    String::from_utf8_lossy(bytes).into_owned()
}

/// Loads a part of a page. Other servers get no cookies and cannot set any.
fn fetch_part(input: &str, page: &Url, limit: usize, deadline: Instant) -> Option<Vec<u8>> {
    read_body(open(input, Want::Part(page), deadline).ok()?.0, limit).ok()
}

fn fetch_data(input: &str, page: &Url, limit: usize, deadline: Instant) -> Option<Vec<u8>> {
    read_body(open(input, Want::Data(page), deadline).ok()?.0, limit).ok()
}

fn agrees(header: Option<&str>, page: &Url) -> bool {
    header.map(str::trim).is_some_and(|h| h == "*" || h == page.origin().ascii_serialization())
}

/// Styles, scripts and pictures of the last minutes. Every server has its own, so no page
/// can find out what others have loaded.
type Parts = std::collections::VecDeque<(String, Instant, std::sync::Arc<Vec<u8>>)>;
static PARTS: std::sync::Mutex<Parts> = std::sync::Mutex::new(Parts::new());
const PARTS_AGE: Duration = Duration::from_secs(600);
const PARTS_BYTES: usize = 64 * 1024 * 1024;
fn fetch_kept(input: &str, page: &Url, limit: usize, deadline: Instant) -> Option<Vec<u8>> {
    let key = format!("{} {} {input}", page, blocked::status(page).0);
    if let Ok(parts) = PARTS.lock() {
        if let Some((_, _, bytes)) = parts.iter().find(|(k, at, b)| *k == key && at.elapsed() < PARTS_AGE && b.len() <= limit) { return Some(bytes.to_vec()); }
    }
    let bytes = fetch_part(input, page, limit, deadline)?;
    if let Ok(mut parts) = PARTS.lock() {
        parts.retain(|(k, at, _)| *k != key && at.elapsed() < PARTS_AGE);
        parts.push_back((key, Instant::now(), std::sync::Arc::new(bytes.clone())));
        while parts.iter().map(|p| p.2.len()).sum::<usize>() > PARTS_BYTES { parts.pop_front(); }
    }
    Some(bytes)
}
/// A page that is loaded again gets everything new.
fn forget_parts() { if let Ok(mut parts) = PARTS.lock() { parts.clear(); } }

/// The addresses of a server. IPv4 comes first, because many networks announce IPv6 without a way to it.
fn resolve(server: &str) -> io::Result<Vec<std::net::SocketAddr>> {
    let mut all: Vec<_> = std::net::ToSocketAddrs::to_socket_addrs(server)?.collect();
    all.sort_by_key(|a| a.is_ipv6());
    Ok(all)
}

fn cookie_jar() -> &'static std::sync::Mutex<cookies::Jar> {
    static COOKIES: std::sync::OnceLock<std::sync::Mutex<cookies::Jar>> = std::sync::OnceLock::new();
    COOKIES.get_or_init(Default::default)
}

fn http_agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(4)).max_idle_connections_per_host(8).resolver(resolve).redirects(0).user_agent(user_agent()).build())
}

fn file_agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(4))
        .timeout_read(Duration::from_secs(8)).timeout_write(Duration::from_secs(8))
        .max_idle_connections_per_host(4).resolver(resolve).redirects(0).user_agent(user_agent()).build())
}

fn user_agent() -> &'static str {
    if cfg!(windows) { "Mozilla/5.0 (Windows NT 10.0; Win64; x64) MarderBrowser/0.1" } else { "Mozilla/5.0 (X11; Linux x86_64) MarderBrowser/0.1" }
}

/// Follows the way to an answer and returns it with its address.
fn open(input: &str, want: Want<'_>, deadline: Instant) -> Result<(ureq::Response, Url), String> {
    open_with_file_agent(input, want, deadline, None)
}
fn open_with_file_agent(input: &str, want: Want<'_>, deadline: Instant, files: Option<&ureq::Agent>) -> Result<(ureq::Response, Url), String> {
    open_until(input, want, deadline, files, None)
}
fn not_cancelled(cancel: Option<&AtomicBool>) -> Result<(), String> {
    if cancel.is_some_and(|c| c.load(Ordering::Acquire)) { Err("Laden gestoppt".into()) } else { Ok(()) }
}
fn open_until(input: &str, want: Want<'_>, deadline: Instant, files: Option<&ureq::Agent>, cancel: Option<&AtomicBool>) -> Result<(ureq::Response, Url), String> {
    let page = match want { Want::Page | Want::File => None, Want::Part(p) | Want::Data(p) => Some(p) };
    let data = matches!(want, Want::Data(_));
    let longest = match want { Want::File => Duration::MAX, Want::Page => LOAD_TIMEOUT, _ => Duration::from_secs(5) };
    let jar = cookie_jar();
    let mut url = https(input)?;
    for _ in 0..6 {
        not_cancelled(cancel)?;
        if page.is_some_and(|p| blocked::denies(&url, p)) { return Err("Resource blocked".into()); }
        let own = page.is_none_or(|p| p.origin() == url.origin());
        let cookie = if own { jar.lock().ok().and_then(|mut j| j.header(&url)) } else { None };
        let left = remaining(deadline)?.min(longest);
        let mut request = if matches!(want, Want::File) {
            files.unwrap_or_else(|| file_agent()).get(url.as_str()).set("Accept-Encoding", "identity")
        } else { http_agent().get(url.as_str()).timeout(left) };
        if let Some(cookie) = cookie { request = request.set("Cookie", &cookie); }
        if let Some(page) = page.filter(|_| data && !own) { request = request.set("Origin", &page.origin().ascii_serialization()); }
        let response = match request.call() {
            Ok(response) => response,
            // A page about an error is still a page
            Err(ureq::Error::Status(_, response)) if page.is_none() => response,
            Err(_) => return Err("HTTPS request failed".into()),
        };
        not_cancelled(cancel)?;
        if let (true, Ok(mut jar)) = (own, jar.lock()) {
            for value in response.all("Set-Cookie").into_iter().take(32) { jar.store(&url, value); }
        }
        remaining(deadline)?;
        if (300..400).contains(&response.status()) {
            let location = response.header("Location").ok_or("Missing redirect address")?;
            url = https(url.join(location).map_err(|_| "Invalid redirect")?.as_str())?;
            continue;
        }
        if page.is_some_and(|p| data && !own && !agrees(response.header("Access-Control-Allow-Origin"), p)) { return Err("The server does not agree".into()); }
        return Ok((response, url));
    }
    Err("Too many redirects".into())
}

fn load_url(address: &str) -> Result<Page, String> {
    let (mut page, mut later) = load_page(address, PARTS_TIMEOUT / 2, SCRIPT_TIME * 2)?;
    // Command-line captures should include updates that arrive after the first frame.
    for _ in 0..4 {
        let Some((updated, next)) = later.take().and_then(|work| work.0(page.images.clone())) else { break; };
        page = updated;
        later = next;
    }
    Ok(page)
}

/// Submit a bounded form to its own HTTPS origin. Never replay a POST on redirect.
fn post_page(address: &str, body: &str, cancel: Option<Arc<AtomicBool>>) -> Result<Done, String> {
    post_page_using_until(address, body, http_agent(), cancel)
}

#[cfg(test)]
fn post_page_using(address: &str, body: &str, agent: &ureq::Agent) -> Result<Done, String> {
    post_page_using_until(address, body, agent, None)
}
fn post_page_using_until(address: &str, body: &str, agent: &ureq::Agent, cancel: Option<Arc<AtomicBool>>) -> Result<Done, String> {
    not_cancelled(cancel.as_deref())?;
    let url = https(address)?;
    if body.len() > 8192 { return Err("Form is too large".into()); }
    let deadline = Instant::now() + LOAD_TIMEOUT;
    let cookie = cookie_jar().lock().ok().and_then(|mut j| j.header(&url));
    let mut request = agent.post(url.as_str()).timeout(remaining(deadline)?)
        .set("Content-Type", "application/x-www-form-urlencoded");
    if let Some(cookie) = cookie { request = request.set("Cookie", &cookie); }
    let response = match request.send_string(body) {
        Ok(response) | Err(ureq::Error::Status(_, response)) => response,
        Err(_) => return Err("Form submission failed".into()),
    };
    not_cancelled(cancel.as_deref())?;
    if let Ok(mut jar) = cookie_jar().lock() {
        for value in response.all("Set-Cookie").into_iter().take(32) { jar.store(&url, value); }
    }
    if (300..400).contains(&response.status()) {
        if !matches!(response.status(), 301 | 302 | 303) { return Err("Form redirect blocked".into()); }
        let next = url.join(response.header("Location").ok_or("Missing redirect address")?).map_err(|_| "Invalid redirect")?;
        if https(next.as_str()).is_err() || next.origin() != url.origin() { return Err("Form redirect blocked".into()); }
        return load_after(0, next.as_str(), PICTURE_WAIT, SCRIPT_PATIENCE, cancel);
    }
    let html = as_page(response, &url)?;
    remaining(deadline)?;
    blocked::start(&url);
    finish(html, url.into(), None, PICTURE_WAIT, None)
}

/// Work that makes a page better after it is shown. It gets the pictures of the page and returns the new one.
struct Later(Box<dyn FnOnce(Pictures) -> Option<Done> + Send>);
type Done = (Page, Option<Later>);

/// The page as soon as it can be shown. `wait` is for its pictures, `patience` for its scripts.
fn load_page(address: &str, wait: Duration, patience: Duration) -> Result<Done, String> { load_after(0, address, wait, patience, None) }
/// `sent` is how often scripts have already sent the visitor on.
fn load_after(sent: usize, address: &str, wait: Duration, patience: Duration, cancel: Option<Arc<AtomicBool>>) -> Result<Done, String> {
    let deadline = Instant::now() + LOAD_TIMEOUT + patience;
    let mut address = address.to_owned();
    for hop in sent..4 {
        not_cancelled(cancel.as_deref())?;
        let (response, url) = open_until(&address, Want::Page, deadline, None, cancel.as_deref())?;
        if let Some(page) = offered_file_page(&response, &url)? { return Ok((page, None)); }
        let html = as_page(response, &url)?;
        not_cancelled(cancel.as_deref())?;
        remaining(deadline)?;
        address = url.to_string();
        blocked::start(&url);
        let (tell, hear) = std::sync::mpsc::channel();
        let text = html.clone();
        let script_cancel = cancel.clone();
        std::thread::spawn(move || {
            if not_cancelled(script_cancel.as_deref()).is_ok() { let _ = tell.send(run_scripts(&text, &url)); }
        });
        // The page as it came, while its scripts are at work
        let start = Instant::now();
        let first = finish(html.clone(), address.clone(), None, wait, None)?;
        match hear.recv_timeout(patience.saturating_sub(start.elapsed()).min(remaining(deadline)?)) {
            Ok(Some((done, scripts))) => {
                not_cancelled(cancel.as_deref())?;
                // Some pages only send the visitor on
                if let Some(go) = done.go.filter(|go| hop < 3 && go.as_str() != address) { address = go.into(); continue; }
                if done.html.is_empty() { return Ok(first); }
                return finish(done.html, done.address.into(), Some(scripts), wait, Some(&first.0.images));
            }
            Ok(None) => return Ok(first),
            Err(_) => {
                return Ok((first.0, Some(Later(Box::new(move |had| {
                  not_cancelled(cancel.as_deref()).ok()?;
                  let result = hear.recv_timeout(SCRIPT_TIME * 2).ok().flatten();
                  not_cancelled(cancel.as_deref()).ok()?;
                  match result {
                    Some((done, _)) if done.go.as_ref().is_some_and(|go| go.as_str() != address) => load_after(hop + 1, done.go?.as_str(), wait, patience, cancel).ok(),
                    Some((done, scripts)) if !done.html.is_empty() => finish(done.html, done.address.into(), Some(scripts), wait, Some(&had)).ok(),
                    _ => late_pictures(&html, address, had),
                  }
                })))));
            }
        }
    }
    Err("Too many redirects".into())
}

/// Styles and pictures for a page, and what is still to come.
fn finish(html: String, address: String, scripts: Option<marder_script::Session>, wait: Duration, old: Option<&Pictures>) -> Result<Done, String> {
    let (mut page, late) = Page::new_until(&html, address.clone(), false, Instant::now() + LOAD_TIMEOUT, wait, old)?;
    page.session = std::sync::Mutex::new(scripts.filter(|_| html.contains(" marder-click=") || html.contains(" marder-node=")));
    Ok((page, late.then(|| Later(Box::new(move |had| late_pictures(&html, address, had))))))
}

/// The page again with the pictures that were too late. None is for no new ones.
fn late_pictures(html: &str, address: String, had: Pictures) -> Option<Done> {
    let page = Page::new_until(html, address, false, Instant::now() + LOAD_TIMEOUT, PARTS_TIMEOUT, Some(&had)).ok()?.0;
    (page.images.len() > had.len()).then_some((page, None))
}

enum Clicked { Same, Changed(Page), Go(String, Option<String>) }

/// Gives a click, or Enter in a field, to the scripts of a page.
fn click_page(old: &Page, session: marder_script::Session, node: usize, fields: Vec<(usize, String)>, enter: bool) -> Clicked {
    let Some(done) = session.click(node, fields, enter) else { return Clicked::Same; };
    show_log(&done);
    if done.go.is_some() || done.html.is_empty() {
        if let Ok(mut place) = old.session.lock() { *place = Some(session); }
        return done.go.map_or(Clicked::Same, |go| Clicked::Go(go.into(), done.post));
    }
    let Ok((mut page, _)) = Page::new_until(&done.html, done.address.into(), false, Instant::now() + LOAD_TIMEOUT, PICTURE_WAIT, Some(&old.images)) else { return Clicked::Same; };
    page.session = std::sync::Mutex::new(Some(session));
    Clicked::Changed(page)
}
/// `MARDER_LOG=1` shows what scripts write. With a directory instead, the page they made is also kept there.
fn show_log(done: &marder_script::Outcome) {
    let Some(place) = env::var_os("MARDER_LOG") else { return; };
    if Path::new(&place).is_dir() && !done.html.is_empty() {
        let name = format!("{}-{}.html", done.address.host_str().unwrap_or("page"), Local::now().format("%H%M%S%3f"));
        let _ = fs::write(Path::new(&place).join(name), &done.html);
    }
}

/// Whether pages may run scripts. `--no-scripts` turns them off.
static SCRIPTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// How long the scripts of a page may take
const SCRIPT_TIME: Duration = Duration::from_secs(12);
/// How long the window waits for them before it shows the page without
const SCRIPT_PATIENCE: Duration = Duration::from_millis(900);

/// Scripts get data from the server of their page, and from others that agree to it.
fn run_scripts(html: &str, address: &Url) -> Option<(marder_script::Outcome, marder_script::Session)> {
    if !SCRIPTS.load(std::sync::atomic::Ordering::Relaxed) { return None; }
    marder_script::LOUD.store(env::var_os("MARDER_LOG").is_some(), std::sync::atomic::Ordering::Relaxed);
    let end = || Instant::now() + SCRIPT_TIME;
    let (one, two) = (address.clone(), address.clone());
    let loader = marder_script::Loader {
        scripts: std::sync::Arc::new(move |all| parallel(all, |u| fetch_kept(u.as_str(), &one, 4 * 1024 * 1024, end()).map(|b| String::from_utf8_lossy(&b).into_owned()))),
        data: std::sync::Arc::new(move |u| {
            let text = String::from_utf8_lossy(&fetch_data(u.as_str(), &two, 4 * 1024 * 1024, end())?).into_owned();
            let kind = if text.trim_start().starts_with(['{', '[']) { "application/json" } else { "text/html" };
            Some((200, kind.into(), text))
        }),
    };
    let mut done = marder_script::run(html, address, user_agent(), Media { width: 1280.0, height: 800.0, dark: false }, loader, SCRIPT_TIME);
    if let Some((done, _)) = &mut done {
        show_log(done);
        // Nobody has clicked yet, so nothing is sent
        if done.post.is_some() { done.go = None; }
    }
    done
}

// DNS resolution may outlive socket timeouts. The caller never waits for the worker after the deadline.
fn bounded<T: Send + 'static>(timeout: Duration, work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || { let _ = tx.send(work()); });
    rx.recv_timeout(timeout).map_err(|_| "Page load timed out".to_string())?
}

fn bounded_load(address: String) -> Result<Page, String> {
    bounded(LOAD_TIMEOUT * 2, move || load_url(&address))
}

fn read_file(path: &Path) -> Result<String, String> {
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take((marder_html::MAX_BYTES + 1) as u64).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() > marder_html::MAX_BYTES { return Err("Page is too large".into()); }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Works on several things at the same time and keeps their order.
fn parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut done: Vec<(usize, R)> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..items.len().min(8)).map(|_| scope.spawn(|| {
            let mut own = Vec::new();
            while let Some((i, item)) = { let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed); items.get(i).map(|item| (i, item)) } { own.push((i, work(item))); }
            own
        })).collect();
        threads.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
    });
    done.sort_by_key(|d| d.0);
    done.into_iter().map(|d| d.1).collect()
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(bytes.len()), 0);
    while i < bytes.len() {
        let code = (bytes[i] == b'%').then(|| text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(code.unwrap_or(bytes[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The content of an address that begins with `data:`.
fn inside(data: &str) -> Option<Vec<u8>> {
    let (kind, body) = data.split_once(',')?;
    if !kind.ends_with(";base64") { return Some(if body.trim_start().starts_with('<') { body.to_owned() } else { decode(body) }.into_bytes()); }
    let (mut out, mut bits, mut count) = (Vec::new(), 0u32, 0);
    for c in body.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        let n = match c { b'A'..=b'Z' => c - b'A', b'a'..=b'z' => c - b'a' + 26, b'0'..=b'9' => c - b'0' + 52, b'+' | b'-' => 62, b'/' | b'_' => 63, _ => return None };
        bits = bits << 6 | n as u32; count += 6;
        if count >= 8 { count -= 8; out.push((bits >> count) as u8); }
    }
    Some(out)
}

fn draw_picture(page: &Page, image: &ImageRun, c: &mut Canvas<'_>, x: i32, y: i32) {
    let Some(picture) = page.images.get(&image.src) else { return; };
    let (width, height) = ((image.width.round() as i32).max(1), (image.height.round() as i32).max(1));
    let seen = 255 - image.veil as u32;
    for dy in 0.max(c.clip_top - y)..height.min(c.clip_bottom - y) {
        for dx in 0.max(c.clip_left - x)..width.min(c.clip_right - x) {
            // The middle of the pixels that become one, so that small images stay readable
            let (sx, sy) = (dx as u32 * picture.width / width as u32, dy as u32 * picture.height / height as u32);
            let (ex, ey) = (((dx as u32 + 1) * picture.width / width as u32).clamp(sx + 1, sx + 4), ((dy as u32 + 1) * picture.height / height as u32).clamp(sy + 1, sy + 4));
            let (mut sum, mut count) = ([0u32; 4], 0);
            for yy in sy..ey.min(picture.height) { for xx in sx..ex.min(picture.width) {
                let i = ((yy * picture.width + xx) * 4) as usize;
                let p = &picture.rgba[i..i + 4];
                for k in 0..3 { sum[k] += p[k] as u32 * p[3] as u32; }
                sum[3] += p[3] as u32; count += 1;
            }}
            if count == 0 || sum[3] == 0 { continue; }
            if let Some(color) = image.tint { c.pixel(x + dx, y + dy, color, (sum[3] / count * seen / 255) as u8); continue; }
            c.pixel(x + dx, y + dy, (sum[0] / sum[3]) << 16 | (sum[1] / sum[3]) << 8 | sum[2] / sum[3], (sum[3] / count * seen / 255) as u8);
        }
    }
}

/// `size` is how large it wants to be, drawings have more points than that.
struct Picture { width: u32, height: u32, rgba: Vec<u8>, size: (u32, u32) }
impl Picture {
    /// Drawings are made of lines. They cannot load anything, no files and no addresses.
    fn draw(bytes: &[u8]) -> Option<Self> {
        use resvg::{tiny_skia, usvg};
        if bytes.len() > 1024 * 1024 { return None; }
        let mut options = usvg::Options::default();
        options.image_href_resolver.resolve_string = Box::new(|_, _| None);
        let tree = usvg::Tree::from_data(bytes, &options).ok()?;
        let (w, h) = (tree.size().width(), tree.size().height());
        // Small drawings are often shown larger
        let scale = (2048.0 / w.max(h)).min((192.0 / w.max(h)).clamp(1.0, 12.0));
        let (width, height) = ((w * scale).ceil().max(1.0) as u32, (h * scale).ceil().max(1.0) as u32);
        let mut canvas = tiny_skia::Pixmap::new(width, height)?;
        resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut canvas.as_mut());
        let rgba = canvas.pixels().iter().flat_map(|p| { let p = p.demultiply(); [p.red(), p.green(), p.blue(), p.alpha()] }).collect();
        Some(Self { width, height, rgba, size: (w.ceil().max(1.0) as u32, h.ceil().max(1.0) as u32) })
    }
    fn decode(bytes: &[u8]) -> Option<Self> {
        let start = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]);
        if start.trim_start_matches('\u{feff}').trim_start().starts_with('<') && start.contains("<svg") { return Self::draw(bytes); }
        let mut reader = ImageReader::new(io::Cursor::new(bytes)).with_guessed_format().ok()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(3 * MAX_IMAGE_BYTES as u64);
        reader.limits(limits);
        // They need much memory for a moment, so only one of them at a time
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let (w, h) = ImageReader::new(io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()?;
        let large = w.max(h) > LARGE;
        let _turn = large.then(|| ONE.lock().unwrap_or_else(|e| e.into_inner()));
        let mut image = reader.decode().ok()?;
        if large { image = image.thumbnail(LARGE, LARGE); }
        let image = image.to_rgba8();
        Some(Self { width: image.width(), height: image.height(), size: (w, h), rgba: image.into_raw() })
    }
}

fn image_sources(nodes: &[Node], out: &mut Vec<String>) {
    for node in nodes {
        if out.len() >= MAX_IMAGES { return; }
        if let Node::Element { image, children, .. } = node {
            if let Some(info) = image {
                if !out.contains(&info.src) { out.push(info.src.clone()); }
            }
            image_sources(children, out);
        }
    }
}

/// Makes the addresses of a stylesheet complete, they count from the place of the sheet.
fn complete_addresses(css: &str, base: &Url) -> String {
    let (mut out, mut rest) = (String::with_capacity(css.len()), css);
    while let Some(i) = rest.find("url(") {
        let (before, after) = rest.split_at(i + 4);
        out.push_str(before);
        let trimmed = after.trim_start();
        let quote = trimmed.chars().next().filter(|c| matches!(c, '"' | '\''));
        let start = after.len() - trimmed.len() + usize::from(quote.is_some());
        let Some(end) = after[start..].find(|c| quote.map_or(c == ')', |q| c == q)) else { rest = after; break; };
        let address = after[start..start + end].trim();
        let whole = if address.is_empty() || address.starts_with('#') || address.starts_with("data:") { None } else { base.join(address).ok() };
        let mark = quote.unwrap_or('"');
        out.push(mark);
        out.push_str(whole.as_ref().map_or(address, |u| u.as_str()));
        out.push(mark);
        rest = &after[start + end + usize::from(quote.is_some())..];
    }
    out + rest
}

/// The sheets that a sheet names at its beginning, and the rest of it.
fn imports(css: &str) -> (Vec<String>, &str) {
    let (mut found, mut rest) = (Vec::new(), css);
    loop {
        rest = rest.trim_start_matches('\u{feff}').trim_start();
        if let Some(comment) = rest.strip_prefix("/*") { let Some(i) = comment.find("*/") else { return (found, ""); }; rest = &comment[i + 2..]; continue; }
        let start = rest.chars().take(8).collect::<String>().to_ascii_lowercase();
        if !start.starts_with("@import") && start != "@charset" { return (found, rest); }
        // A semicolon inside of quotes does not end it
        let mut quote = None;
        let end = rest.char_indices().find_map(|(i, c)| match quote {
            Some(q) => { if c == q { quote = None; } None }
            None if c == ';' => Some(i),
            None => { if matches!(c, '"' | '\'') { quote = Some(c); } None }
        });
        let line = &rest[..end.unwrap_or(rest.len())];
        if start.starts_with("@import") {
            let value = line[7..].trim();
            let inner = if value.to_ascii_lowercase().starts_with("url(") { value[4..].trim_start() } else { value };
            let (address, more) = match inner.chars().next() {
                Some(q @ ('"' | '\'')) => inner[1..].split_once(q).unwrap_or(("", "")),
                _ => inner.split_once(')').unwrap_or((inner, "")),
            };
            if !address.trim().is_empty() && !more.contains("print") && found.len() < 16 { found.push(address.trim().to_owned()); }
        }
        rest = end.map_or("", |i| &rest[i + 1..]);
    }
}

/// A sheet with the ones that it names. Those come first.
fn whole_sheet(css: &str, base: &Url, depth: usize, load: &(dyn Fn(&Url) -> Option<String> + Sync)) -> String {
    let (names, rest) = imports(css);
    let mut out = String::new();
    if depth < 3 {
        for part in parallel(&names, |name| base.join(name).ok().and_then(|u| Some(whole_sheet(&load(&u)?, &u, depth + 1, load)))) { out.push_str(&part.unwrap_or_default()); out.push('\n'); }
    }
    out + &complete_addresses(rest, base)
}

/// How much the sheets of a page may have together, with the ones that they name.
const SHEET_BUDGET: usize = 64 * 1024 * 1024;
fn spend(left: &std::sync::atomic::AtomicUsize, css: String) -> Option<String> {
    use std::sync::atomic::Ordering::Relaxed;
    // Even an empty one costs something, so there are never too many
    left.try_update(Relaxed, Relaxed, |n| n.checked_sub(css.len().max(256 * 1024))).ok().map(|_| css)
}

/// The place that the addresses of a page count from.
fn base_of(nodes: &[Node], page: &Url) -> Option<Url> {
    nodes.iter().find_map(|node| match node {
        Node::Element { tag, attrs, .. } if tag == "base" => attrs.iter().find(|(n, _)| n == "href").and_then(|(_, v)| page.join(v).ok()).filter(|u| u.scheme() == "https"),
        Node::Element { children, .. } => base_of(children, page),
        Node::Text(_) => None,
    })
}

struct Page {
    id: u64,
    doc: Document, address: String, base: String, home: bool,
    password_fields: std::collections::HashSet<usize>,
    selects: HashMap<usize, Select>,
    download_offer: Option<(String, String)>,
    images: Pictures, dimensions: HashMap<String, (u32, u32)>,
    /// The scripts, as long as they can be asked
    session: std::sync::Mutex<Option<marder_script::Session>>,
}

#[derive(Clone)]
struct Select {
    options: Vec<(String, String)>,
    chosen: usize,
    selected: Vec<bool>,
    multiple: bool,
}

fn choice_label(label: &str) -> String { format!("{label} ▾") }
fn multiple_label(s: &Select) -> String {
    let labels: Vec<_> = s.options.iter().zip(&s.selected).filter(|(_, on)| **on).map(|((label, _), _)| label.as_str()).collect();
    let label: String = if labels.is_empty() { "Keine Auswahl".into() } else { labels.join(", ").chars().take(100).collect() };
    choice_label(&label)
}

fn prepare_selects(nodes: &mut [Node], selects: &mut HashMap<usize, Select>, sources: &mut impl Iterator<Item = Vec<Node>>) {
    fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
        attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
    fn text(nodes: &[Node], out: &mut String) {
        for node in nodes { match node {
            Node::Text(s) => out.push_str(s),
            Node::Element { children, .. } => text(children, out),
        } }
    }
    fn options(nodes: &[Node], out: &mut Vec<(String, String)>, selected: &mut Vec<bool>) {
        for node in nodes {
            if out.len() >= 256 { break; }
            if let Node::Element { tag, attrs, children, .. } = node {
                if attr(attrs, "disabled").is_some() { continue; }
                if tag == "option" {
                    let mut label = String::new(); text(children, &mut label);
                    let label = attr(attrs, "label").unwrap_or(&label).split_whitespace().collect::<Vec<_>>().join(" ");
                    selected.push(attr(attrs, "selected").is_some());
                    let value = attr(attrs, "value").unwrap_or(&label).to_owned();
                    out.push((label, value));
                } else { options(children, out, selected); }
            }
        }
    }
    for node in nodes {
        if let Node::Element { tag, control, attrs, children, .. } = node {
            if tag == "select" {
                let source = sources.next();
                let multiple = attr(attrs, "multiple").is_some();
                let mut choices = Vec::new(); let mut selected = Vec::new();
                if let Some(source) = source { options(&source, &mut choices, &mut selected); }
                if !choices.is_empty() && choices.len() < 256 && selects.len() < 1024 {
                    let chosen = selected.iter().rposition(|on| *on).unwrap_or(0);
                    if !multiple { selected.fill(false); selected[chosen] = true; }
                    let selection = Select { options: choices, chosen, selected, multiple };
                    let id = usize::MAX - 1 - selects.len();
                    let name = attr(attrs, "name").unwrap_or("").to_owned();
                    let disabled = attr(attrs, "disabled").is_some();
                    *control = Some(marder_html::FormData { id, action: String::new(), method: String::new(),
                        name, value: if multiple { multiple_label(&selection) } else { choice_label(&selection.options[chosen].0) }, kind: if disabled { "disabled" } else { "text" }.into(), node: None });
                    *tag = "input".into();
                    attrs.retain(|(n, _)| n != "marder-click");
                    children.clear();
                    if !disabled { selects.insert(id, selection); }
                    continue;
                }
            }
            prepare_selects(children, selects, sources);
        }
    }
}

fn select_sources(nodes: &[Node], out: &mut Vec<Vec<Node>>) {
    for node in nodes {
        if out.len() >= 1024 { break; }
        if let Node::Element { tag, children, .. } = node {
            if tag == "select" { out.push(children.clone()); }
            else if !matches!(tag.as_str(), "script" | "style" | "template") { select_sources(children, out); }
        }
    }
}

fn prepare_passwords(nodes: &mut [Node], fields: &mut std::collections::HashSet<usize>) {
    for node in nodes {
        if let Node::Element { tag, control, attrs, children, .. } = node {
            if tag == "input" {
                if let Some(c) = control.as_mut().filter(|c| c.kind == "password") {
                    fields.insert(c.id);
                    c.kind = "text".into(); c.value.clear();
                    attrs.retain(|(name, _)| name != "value");
                    if !attrs.iter().any(|(name, _)| name == "placeholder") { attrs.push(("placeholder".into(), "Passwort".into())); }
                }
            }
            prepare_passwords(children, fields);
        }
    }
}
impl Page {
    fn next_id() -> u64 {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }
    fn fragment(&self, address: String) -> Self {
        let session = self.session.lock().ok().and_then(|mut s| s.take());
        Self { id: Self::next_id(), doc: self.doc.clone(), address, base: self.base.clone(), home: self.home,
            password_fields: self.password_fields.clone(), selects: self.selects.clone(), download_offer: None, images: self.images.clone(),
            dimensions: self.dimensions.clone(), session: std::sync::Mutex::new(session) }
    }
    fn new(html: &str, address: String, home: bool) -> Result<Self, String> {
        Self::new_until(html, address, home, Instant::now() + LOAD_TIMEOUT, PARTS_TIMEOUT, None).map(|p| p.0)
    }
    /// Pictures of `old`, an earlier state of the page, are used again. Tells whether some were too late.
    fn new_until(html: &str, address: String, home: bool, deadline: Instant, wait: Duration, old: Option<&Pictures>) -> Result<(Self, bool), String> {
        let mut doc = marder_html::parse(html).map_err(|e| format!("HTML limit: {e:?}"))?;
        let mut password_fields = std::collections::HashSet::new();
        prepare_passwords(&mut doc.children, &mut password_fields);
        let mut selects = HashMap::new();
        if html.as_bytes().windows(7).any(|s| s.eq_ignore_ascii_case(b"<select")) {
            if let Ok(whole) = marder_html::parse_whole(html) {
                let mut sources = Vec::new();
                select_sources(&whole.children, &mut sources);
                prepare_selects(&mut doc.children, &mut selects, &mut sources.into_iter());
            }
        }
        let own = https(&address).ok();
        let base = own.as_ref().map(|own| base_of(&doc.children, own).unwrap_or_else(|| own.clone()));
        let deadline = deadline.min(Instant::now() + PARTS_TIMEOUT);
        let part = |link: &str, limit: usize, until: Instant| fetch_kept(base.as_ref()?.join(link).ok()?.as_str(), own.as_ref()?, limit, until);
        let mut left = MAX_SHEETS;
        doc.styles.retain(|s| match s { StyleSource::Inline(_) => true, StyleSource::Link(_) if left > 0 => { left -= 1; true } _ => false });
        let budget = std::sync::atomic::AtomicUsize::new(SHEET_BUDGET);
        let sheet = |url: &Url| part(url.as_str(), MAX_SHEET_BYTES, deadline).and_then(|b| spend(&budget, String::from_utf8_lossy(&b).into_owned()));
        doc.styles = parallel(&doc.styles, |source| match (source, &base) {
            (StyleSource::Inline(css), Some(base)) => whole_sheet(css, base, 0, &sheet),
            (StyleSource::Inline(css), None) => css.clone(),
            (StyleSource::Link(link), Some(base)) => base.join(link).ok().and_then(|u| Some(whole_sheet(&sheet(&u)?, &u, 0, &sheet))).unwrap_or_default(),
            _ => String::new(),
        }).into_iter().map(StyleSource::Inline).collect();
        let (mut images, mut dimensions, decoded) = (HashMap::new(), HashMap::new(), std::sync::atomic::AtomicUsize::new(0));
        let until = deadline.min(Instant::now() + wait);
        let mut late = false;
        let mut load = |sources: Vec<String>, images: &mut Pictures, dimensions: &mut HashMap<String, (u32, u32)>| {
            use std::sync::atomic::Ordering::Relaxed;
            let pictures = parallel(&sources, |src| {
                let picture = match old.and_then(|o| o.get(src)) {
                    Some(picture) => picture.clone(),
                    None if src == "marder:logo" => std::sync::Arc::new(Picture::decode(LOGO)?),
                    None => std::sync::Arc::new(match src.strip_prefix("data:") { Some(data) => Picture::decode(&inside(data)?)?, None => Picture::decode(&part(src, 8 * 1024 * 1024, until)?)? }),
                };
                // Counted at once, so that not all of them are in memory first
                let size = picture.rgba.len();
                if decoded.fetch_add(size, Relaxed) + size > MAX_IMAGE_BYTES { decoded.fetch_sub(size, Relaxed); return None; }
                Some(picture)
            });
            late |= Instant::now() >= until && pictures.iter().any(Option::is_none);
            for (src, picture) in sources.into_iter().zip(pictures) {
                let Some(picture) = picture else { continue; };
                dimensions.insert(src.clone(), picture.size);
                images.insert(src, picture);
            }
        };
        let mut sources = Vec::new();
        image_sources(&doc.children, &mut sources);
        load(sources, &mut images, &mut dimensions);
        // Which pictures are behind the content is only known after the styles were used
        if !home && doc.styles.iter().any(|s| matches!(s, StyleSource::Inline(css) if css.contains("url("))) {
            let wanted = layout_page(&doc, Media { width: 1280.0, height: 800.0, dark: false }, &Typeface::fallback(), &dimensions).wanted;
            load(wanted, &mut images, &mut dimensions);
        }
        let id = Self::next_id();
        let base = base.map_or_else(|| address.clone(), Into::into);
        Ok((Self { id, doc, address, base, home, password_fields, selects, download_offer: None, images, dimensions, session: Default::default() }, late))
    }
    fn home() -> Self {
        Self::new(&format!("{HOME}{}", bookmarks::home_links()), "marder:home".into(), true).unwrap()
    }
    fn error(address: &str) -> Self {
        Self::new("<img src='marder:logo' width='64' alt='Marder'><h1>Seite nicht erreichbar</h1><p>Die Seite konnte nicht geladen werden.</p><p><a href='marder:home'>Zur Startseite</a></p>",
            address.into(), false).unwrap()
    }
    fn title(&self) -> String {
        fn find(nodes: &[Node]) -> Option<String> {
            for node in nodes {
                if let Node::Element { tag, children, .. } = node {
                    if tag == "title" {
                        let title: String = children.iter().filter_map(|n| match n {
                            Node::Text(s) => Some(s.as_str()), _ => None,
                        }).collect();
                        if !title.trim().is_empty() { return Some(title.trim().chars().take(80).collect()); }
                    }
                    if let Some(title) = find(children) { return Some(title); }
                }
            }
            None
        }
        if self.home { return "Startseite".into(); }
        find(&self.doc.children).unwrap_or_else(|| Url::parse(&self.address).ok()
            .and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_else(|| "Dokument".into()))
    }
}

fn background(width: usize, height: usize) -> Vec<u32> {
    background_at(width, height, Local::now().hour())
}

fn background_at(width: usize, height: usize, hour: u32) -> Vec<u32> {
    let night = !(6..21).contains(&hour);
    let bytes = if (6..17).contains(&hour) { DAY } else if (17..21).contains(&hour) { EVENING } else { NIGHT };
    let mut pixels = vec![0x251a2b; width * height];
    if let Ok(reader) = ImageReader::new(io::Cursor::new(bytes)).with_guessed_format() {
        if let Ok(img) = reader.decode() {
            let (iw, ih) = (img.width() as usize, img.height() as usize);
            let top = (CHROME as usize).min(height);
            let content_height = (height - top).max(1);
            let scale = (width as f64 / iw as f64).max(content_height as f64 / ih as f64);
            let (ox, oy) = ((iw as f64 * scale - width as f64) / 2.0, (ih as f64 * scale - content_height as f64) / 2.0);
            let rgb = img.to_rgb8();
            for y in 0..height - top { for x in 0..width {
                // The night image has a quiet left edge. Mirror that edge when shifting the face right.
                let offset = if night { width as f64 * 0.18 } else { 0.0 };
                let sx = (((x as f64 + ox - offset).abs() / scale) as usize).min(iw - 1);
                let sy = (((y as f64 + oy) / scale) as usize).min(ih - 1);
                let p = rgb.get_pixel(sx as u32, sy as u32).0;
                pixels[(y + top) * width + x] = ((p[0] as u32) << 16) | ((p[1] as u32) << 8) | p[2] as u32;
            }}
        }
    }
    pixels
}

struct Scene {
    width: usize, height: usize, hour: u32, bg: Vec<u32>, pixels: Vec<u32>, layout: Layout, scroll: f32,
    zoom: f32,
    /// The page and the state of its fields that the layout is for
    laid: Option<(u64, u64)>,
    /// The page that was drawn last
    shown: u64,
    hover: Option<String>,
    find_query: String, find_hits: Vec<usize>, find_index: usize, find_page: u64,
    selection: Option<(usize, usize)>,
    focus_targets: Vec<FocusTarget>,
    focus_index: Option<usize>,
    focus_page: u64,
}
#[derive(Clone)]
struct FocusTarget { href: String, x: f32, y: f32, width: f32, height: f32 }
impl FocusTarget {
    fn outline(&self, c: &mut Canvas<'_>, left: i32, top: i32, scroll: f32, zoom: f32) {
        let x = left + (self.x * zoom) as i32;
        let y = top + ((self.y - scroll) * zoom) as i32;
        let width = (self.width * zoom).ceil().max(3.0) as i32;
        let height = (self.height * zoom).ceil().max(3.0) as i32;
        for (x, y, w, h) in [(x, y, width, 2), (x, y + height - 2, width, 2),
            (x, y, 2, height), (x + width - 2, y, 2, height)] {
            c.round_rect(x, y, w, h, 0, 0xb45c00, 255);
        }
    }
}
fn focus_targets(layout: &Layout) -> Vec<FocusTarget> {
    let mut targets: Vec<_> = layout.runs.iter().filter_map(|r| Some(FocusTarget {
        href: r.href.clone()?, x: r.x, y: r.y, width: r.width, height: r.size as f32 * 1.45,
    })).chain(layout.images.iter().filter_map(|i| Some(FocusTarget {
        href: i.href.clone()?, x: i.x, y: i.y, width: i.width, height: i.height,
    }))).collect();
    targets.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    targets.dedup_by(|a, b| a.href == b.href);
    targets
}
fn draw_field_editor(c: &mut Canvas<'_>, font: &Typeface, layout: &Layout, browser: &Browser, x: i32, y: i32) {
    let Some(id) = browser.form_edit else { return; };
    if !browser.editor.focused || browser.multiline_edit() { return; }
    let target = format!("marder:field/{id}");
    let Some(run) = layout.runs.iter().find(|r| r.href.as_deref() == Some(target.as_str())) else { return; };
    let left = x + run.x as i32;
    let top = y + run.y as i32;
    let value = if browser.password_edit() { "•".repeat(browser.editor.value().chars().count()) } else { browser.editor.value() };
    let width = (font.measure(&value, run.size) as i32 + 18).max(130).min((c.width as i32 - left - 12).max(20));
    c.round_rect(left - 4, top - 3, width, run.size as i32 + 10, 4, 0x49364c, 255);
    if browser.editor.selected() {
        c.round_rect(left, top, (font.measure(&value, run.size) as i32 + 2).min(width - 8), run.size as i32 + 3, 2, 0x996c8d, 255);
    }
    c.text(font, left as f32, top as f32, run.size, &value, 0xf6e8d8);
    let before = if browser.password_edit() { "•".repeat(browser.editor.before_caret().chars().count()) } else { browser.editor.before_caret() };
    let caret = left + font.measure(&before, run.size) as i32;
    if caret < left + width - 8 { c.round_rect(caret, top, 2, run.size as i32 + 3, 0, 0xffc46b, 255); }
}

fn field_lines(value: &str, font: &Typeface, width: f32) -> Vec<(usize, String)> {
    let mut lines = vec![(0, String::new())];
    for (i, ch) in value.chars().enumerate() {
        if ch == '\n' { lines.push((i + 1, String::new())); continue; }
        let line = &mut lines.last_mut().unwrap().1;
        let mut next = line.clone(); next.push(ch);
        if !line.is_empty() && font.measure(&next, 16) > width {
            lines.push((i, ch.to_string()));
        } else { line.push(ch); }
    }
    lines
}
fn field_rect(w: usize, h: usize) -> (i32, i32, i32, i32, usize) {
    let width = (w as i32 - 24).clamp(1, 560);
    let height = (h as i32 - 24).clamp(1, 270);
    let rows = ((height - 76) / 22).max(1) as usize;
    (((w as i32 - width) / 2).max(0), ((h as i32 - height) / 2).max(0), width, height, rows)
}
fn field_view(browser: &Browser, font: &Typeface, width: i32, rows: usize) -> (Vec<(usize, String)>, usize, usize) {
    let lines = field_lines(&browser.editor.value(), font, (width - 40).max(1) as f32);
    let caret = browser.editor.caret_position();
    let line = lines.iter().rposition(|(start, _)| *start <= caret).unwrap_or(0);
    let first = line.saturating_sub(rows - 1).min(lines.len().saturating_sub(rows));
    (lines, line, first)
}
fn field_dialog(scene: &mut Scene, browser: &Browser, font: &Typeface) {
    if !browser.multiline_edit() || !browser.editor.focused { return; }
    let (x, y, width, height, rows) = field_rect(scene.width, scene.height);
    let (lines, caret_line, first) = field_view(browser, font, width, rows);
    let caret = browser.editor.caret_position();
    let selected = browser.editor.selection_range();
    let mut c = Canvas::new(&mut scene.pixels, scene.width, scene.height, 0, scene.height as i32);
    c.round_rect(x, y, width, height, 12, 0x281a2b, 255);
    c.text(font, (x + 16) as f32, (y + 8) as f32, 18, "Text bearbeiten", 0xffe6c6);
    for (row, (start, line)) in lines.iter().enumerate().skip(first).take(rows) {
        let top = y + 34 + (row - first) as i32 * 22;
        let chars: Vec<char> = line.chars().collect();
        let left = selected.start.saturating_sub(*start).min(chars.len());
        let right = selected.end.saturating_sub(*start).min(chars.len());
        let measure = |n: usize| font.measure(&chars[..n].iter().collect::<String>(), 16) as i32;
        if right > left { c.round_rect(x + 16 + measure(left), top, measure(right) - measure(left), 20, 2, 0x996c8d, 255); }
        c.text(font, (x + 16) as f32, top as f32, 16, line, 0xf6e8d8);
        if row == caret_line {
            let pos = caret.saturating_sub(*start).min(chars.len());
            c.round_rect(x + 16 + measure(pos), top, 2, 19, 0, 0xffc46b, 255);
        }
    }
    c.text(font, (x + 16) as f32, (y + height - 27) as f32, 13, "Enter: neue Zeile   Strg+Enter: übernehmen   Esc: verwerfen", 0xffc46b);
}
fn field_click(scene: &Scene, browser: &mut Browser, font: &Typeface, mx: f32, my: f32) -> bool {
    let (x, y, width, height, rows) = field_rect(scene.width, scene.height);
    if mx < x as f32 || mx >= (x + width) as f32 || my < y as f32 || my >= (y + height) as f32 { return false; }
    let (lines, _, first) = field_view(browser, font, width, rows);
    let row = ((my as i32 - y - 34) / 22).clamp(0, rows as i32 - 1) as usize;
    if let Some((start, line)) = lines.get(first + row) {
        let mut prefix = String::new(); let mut pos = 0;
        for ch in line.chars() {
            let before = font.measure(&prefix, 16);
            prefix.push(ch);
            let after = font.measure(&prefix, 16);
            if (mx - (x + 16) as f32) < (before + after) / 2.0 { break; }
            pos += 1;
        }
        browser.editor.set_caret(start + pos);
    }
    true
}

fn paint_contents(c: &mut Canvas<'_>, font: &Typeface, page: &Page, browser: &Browser, layout: &Layout,
    top: i32, show_marks: bool, hits: &[usize], index: usize, selection: Option<(usize, usize)>) {
    layout.paint(c, font, 0, top, |image, c, x, y| draw_picture(page, image, c, x, y));
    if show_marks {
        if let Some((a, b)) = selection {
            for r in layout.runs.iter().skip(a.min(b)).take(a.abs_diff(b) + 1) {
                c.round_rect(r.x as i32, top + r.y as i32, r.width as i32, r.size as i32 + 3, 2, 0x996c8d, 90);
            }
        }
        if let Some(run) = hits.get(index).and_then(|&i| layout.runs.get(i)) {
            c.round_rect(run.x as i32, top + run.y as i32, run.width as i32, run.size as i32 + 3, 2, 0xffc46b, 85);
        }
    }
    draw_field_editor(c, font, layout, browser, 0, top);
}

fn download_rect(w: usize, h: usize) -> (i32, i32, i32) {
    let width = (w as i32 - 24).min(440).max(1);
    (((w as i32 - width) / 2), ((h as i32 - 128) / 2).max(0), width)
}

fn download_button(w: usize, h: usize, mx: f32, my: f32) -> Option<bool> {
    let (x, y, width) = download_rect(w, h);
    if my < (y + 88) as f32 || my >= (y + 118) as f32 { return None; }
    if mx >= (x + 12) as f32 && mx < (x + width / 2) as f32 { Some(true) }
    else if mx >= (x + width / 2) as f32 && mx < (x + width - 12) as f32 { Some(false) }
    else { None }
}

fn download_dialog(scene: &mut Scene, browser: &Browser, font: &Typeface) {
    let Some((address, name)) = &browser.download_prompt else { return; };
    let (x, y, width) = download_rect(scene.width, scene.height);
    let mut c = Canvas::new(&mut scene.pixels, scene.width, scene.height, 0, scene.height as i32);
    c.round_rect(x, y, width, 128, 12, 0x281a2b, 255);
    c.text(font, (x + 16) as f32, (y + 10) as f32, 18, "Datei herunterladen?", 0xffe6c6);
    // The end of the name says what kind of file it is
    let (letters, most) = (name.chars().collect::<Vec<_>>(), (width as usize / 10).saturating_sub(3).max(20));
    let name: String = if letters.len() <= most { name.clone() } else { letters[..most - 15].iter().chain(&['.'; 3]).chain(&letters[letters.len() - 12..]).collect() };
    let host = Url::parse(address).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_default();
    let host: String = host.chars().take((width as usize / 10).saturating_sub(3)).collect();
    c.text(font, (x + 16) as f32, (y + 38) as f32, 15, &name, 0xf6e8d8);
    c.text(font, (x + 16) as f32, (y + 58) as f32, 14, &host, 0xf6e8d8);
    c.round_rect(x + 12, y + 88, width / 2 - 16, 30, 8, 0x61445c, 255);
    c.round_rect(x + width / 2 + 4, y + 88, width / 2 - 16, 30, 8, 0x49364c, 255);
    c.text(font, (x + 20) as f32, (y + 92) as f32, 14, "Laden (Enter)", 0xffc46b);
    c.text(font, (x + width / 2 + 12) as f32, (y + 92) as f32, 14, "Abbrechen (Esc)", 0xffc46b);
}

struct LinkMenu { address: String, x: i32, y: i32, selected: usize }
#[derive(Default)]
struct AddressMenu { query: String, tab: usize, items: Vec<String>, selected: Option<usize> }
impl AddressMenu {
    fn refresh(&mut self, browser: &Browser) -> bool {
        let query = if browser.editor.focused && browser.form_edit.is_none() && !browser.find_edit { browser.editor.value() } else { String::new() };
        if query != self.query || self.tab != browser.active {
            self.query = query; self.tab = browser.active; self.selected = None;
            self.items = browser.address_suggestions();
            true
        } else { false }
    }
    fn rect(width: usize) -> Option<(i32, i32, i32)> {
        let w = (width as i32 - 192 - if width >= 340 { 70 } else { 0 }).min(680);
        (w >= 80).then_some((180, 96, w))
    }
    fn row(&self, width: usize, x: f32, y: f32) -> Option<usize> {
        let (left, top, w) = Self::rect(width)?;
        if x < left as f32 || x >= (left + w) as f32 || y < top as f32 { return None; }
        let i = ((y as i32 - top) / 30) as usize;
        (i < self.items.len()).then_some(i)
    }
    fn step(&mut self, backwards: bool) {
        let n = self.items.len(); if n == 0 { return; }
        self.selected = Some(match self.selected { Some(i) if backwards => (i + n - 1) % n,
            Some(i) => (i + 1) % n, None if backwards => n - 1, None => 0 });
    }
    fn draw(&self, scene: &mut Scene, font: &Typeface) {
        let Some((x, y, w)) = Self::rect(scene.width) else { return; };
        if self.items.is_empty() { return; }
        let mut c = Canvas::new(&mut scene.pixels, scene.width, scene.height, 0, scene.height as i32);
        c.round_rect(x, y, w, self.items.len() as i32 * 30 + 4, 8, 0x281a2b, 255);
        for (i, address) in self.items.iter().enumerate() {
            let top = y + 2 + i as i32 * 30;
            if self.selected == Some(i) { c.round_rect(x + 4, top, w - 8, 29, 5, 0x61445c, 255); }
            let mut shown: String = address.chars().take((w as usize / 5).max(1)).collect();
            while !shown.is_empty() && font.measure(&shown, 15) > (w - 20) as f32 { shown.pop(); }
            c.text(font, (x + 10) as f32, (top + 5) as f32, 15, &shown, 0xf6e8d8);
        }
    }
}
impl LinkMenu {
    const LABELS: [&'static str; 3] = ["In neuem Tab öffnen", "Link kopieren", "Datei herunterladen"];
    fn rect(&self, width: usize, height: usize) -> (i32, i32, i32) {
        let w = 220.min(width as i32).max(1);
        let bottom = (height as i32 - 108).max(0);
        (self.x.clamp(0, (width as i32 - w).max(0)), self.y.clamp(CHROME.min(bottom), bottom), w)
    }
    fn row(&self, width: usize, height: usize, x: f32, y: f32) -> Option<usize> {
        let (left, top, w) = self.rect(width, height);
        if x < left as f32 || x >= (left + w) as f32 || y < (top + 6) as f32 || y >= (top + 102) as f32 { return None; }
        Some(((y as i32 - top - 6) / 32) as usize)
    }
    fn draw(&self, scene: &mut Scene, font: &Typeface) {
        let (x, y, w) = self.rect(scene.width, scene.height);
        let mut c = Canvas::new(&mut scene.pixels, scene.width, scene.height, 0, scene.height as i32);
        c.round_rect(x, y, w, 108, 10, 0x281a2b, 255);
        for (i, label) in Self::LABELS.iter().enumerate() {
            let top = y + 6 + i as i32 * 32;
            if i == self.selected { c.round_rect(x + 5, top, w - 10, 31, 5, 0x61445c, 255); }
            c.text(font, (x + 12) as f32, (top + 5) as f32, 16, label, 0xf6e8d8);
        }
    }
}
fn choice_rect(w: usize, h: usize, count: usize, selected: usize) -> (i32, i32, i32, usize, usize) {
    let rows = count.min(8).min((h.saturating_sub(84) / 26).max(1));
    let start = selected.saturating_sub(rows / 2).min(count.saturating_sub(rows));
    let width = (w as i32 - 24).clamp(1, 460);
    let height = 68 + rows as i32 * 26;
    (((w as i32 - width) / 2).max(0), ((h as i32 - height) / 2).max(0), width, rows, start)
}
fn choice_dialog(scene: &mut Scene, browser: &Browser, font: &Typeface) {
    let Some((id, index)) = browser.select_prompt else { return; };
    let Some(s) = browser.tab().entry().page.selects.get(&id) else { return; };
    let (x, y, width, rows, start) = choice_rect(scene.width, scene.height, s.options.len(), index);
    let mut c = Canvas::new(&mut scene.pixels, scene.width, scene.height, 0, scene.height as i32);
    c.round_rect(x, y, width, 68 + rows as i32 * 26, 12, 0x281a2b, 255);
    c.text(font, (x + 14) as f32, (y + 8) as f32, 18, "Auswahl", 0xffe6c6);
    for (row, (label, _)) in s.options.iter().skip(start).take(rows).enumerate() {
        let top = y + 34 + row as i32 * 26;
        if start + row == index { c.round_rect(x + 8, top, width - 16, 25, 4, 0x61445c, 255); }
        let label: String = label.chars().take((width as usize / 10).saturating_sub(7)).collect();
        let label = if s.multiple { format!("{} {label}", if browser.choice_checked(start + row) { "☑" } else { "☐" }) } else { label };
        c.text(font, (x + 16) as f32, (top + 3) as f32, 15, if label.is_empty() { "(leer)" } else { &label }, 0xf6e8d8);
    }
    c.text(font, (x + 14) as f32, (y + 38 + rows as i32 * 26) as f32, 13,
        if s.multiple { "Klick oder Leertaste: wechseln   OK hier klicken" } else { "Pfeile: wählen   Enter: OK   Esc: Abbrechen" }, 0xffc46b);
}
impl Scene {
    fn set_zoom(&mut self, zoom: f32) {
        self.zoom = (zoom.clamp(0.75, 2.0) * 100.0).round() / 100.0;
        self.laid = None;
        self.selection = None;
        self.find_hits.clear();
        self.find_query.clear();
    }
    fn new(width: usize, height: usize) -> Self {
        let bg = background(width, height);
        Self { width, height, hour: Local::now().hour(), pixels: bg.clone(), bg, layout: Layout::default(), scroll: 0.0, zoom: 1.0, laid: None, shown: 0, hover: None,
            find_query: String::new(), find_hits: Vec::new(), find_index: 0, find_page: 0, selection: None,
            focus_targets: Vec::new(), focus_index: None, focus_page: 0 }
    }
    fn focus_step(&mut self, browser: &mut Browser, backwards: bool) {
        if self.focus_page != browser.tab().entry().page.id || self.focus_targets.is_empty() { return; }
        if browser.editor.focused && browser.form_edit.is_none() { self.focus_index = None; }
        if let Some(id) = browser.form_edit {
            let href = format!("marder:field/{id}");
            if let Some(i) = self.focus_targets.iter().position(|t| t.href == href) { self.focus_index = Some(i); }
            browser.save_form_edit();
        }
        browser.editor.focused = false; browser.find_edit = false;
        let n = self.focus_targets.len();
        let index = match self.focus_index {
            Some(i) if backwards => (i + n - 1) % n,
            Some(i) => (i + 1) % n,
            None if backwards => n - 1,
            None => 0,
        };
        self.focus_index = Some(index);
        let target = &self.focus_targets[index];
        let href = target.href.clone();
        let home = browser.tab().entry().page.home;
        let view = (self.height as f32 - CHROME as f32).max(1.0) / if home { 1.0 } else { self.zoom };
        let y = target.y + if home { HOME_CONTENT_Y } else { 0.0 };
        let entry = browser.tab_mut().entry_mut();
        if y < entry.scroll { entry.scroll = y.max(0.0); }
        else if y + target.height > entry.scroll + view { entry.scroll = (y + target.height - view).max(0.0); }
        if let Some(id) = href.strip_prefix("marder:field/").and_then(|v| v.parse::<usize>().ok()) {
            let editable = browser.tab().entry().page.doc.forms().iter().flat_map(|f| &f.fields)
                .any(|f| f.id == id && matches!(f.kind.as_str(), "text" | "search" | "textarea"));
            if editable { browser.link(&href); }
        }
    }
    fn activate_link(&self, browser: &mut Browser, link: &str) {
        match browser.fragment_link(link) {
            Some(name) => {
                let place = if name.is_empty() || name == "top" { Some(0.0) } else { self.place(&name) };
                let scroll = place.unwrap_or(browser.tab().entry().scroll);
                browser.jump_fragment(&name, scroll);
            }
            None => browser.link(link),
        }
    }
    fn run_at(&self, x: f32, y: f32) -> Option<usize> {
        let x = x / self.zoom;
        let y = (y - CHROME as f32) / self.zoom + self.scroll;
        self.layout.runs.iter().enumerate().find(|(_, r)| x >= r.x && x <= r.x + r.width &&
            y >= r.y - 2.0 && y < r.y + r.size as f32 * 1.45).map(|(i, _)| i)
    }
    fn selected_text(&self) -> Option<String> {
        let (a, b) = self.selection?;
        let start = a.min(b); let end = a.max(b).min(self.layout.runs.len().saturating_sub(1));
        if start > end { return None; }
        Some(self.layout.runs[start..=end].iter().map(|r| r.text.as_str()).collect::<Vec<_>>().join(" "))
    }
    fn find(&mut self, query: &str, browser: &mut Browser) {
        let query = query.trim().to_lowercase();
        if query != self.find_query || self.find_page != browser.tab().entry().page.id {
            self.find_query = query.clone(); self.find_page = browser.tab().entry().page.id;
            self.find_hits.clear(); self.find_index = 0;
            if !query.is_empty() {
                let mut text = String::new();
                let mut starts = Vec::new();
                for run in &self.layout.runs {
                    starts.push(text.len()); text.push_str(&run.text.to_lowercase()); text.push(' ');
                }
                for (offset, _) in text.match_indices(&query).take(10000) {
                    let index = starts.partition_point(|&start| start <= offset).saturating_sub(1);
                    self.find_hits.push(index);
                }
            }
        } else if !self.find_hits.is_empty() { self.find_index = (self.find_index + 1) % self.find_hits.len(); }
        if let Some(run) = self.find_hits.get(self.find_index).and_then(|&i| self.layout.runs.get(i)) {
            browser.tab_mut().entry_mut().scroll = (run.y - 60.0).max(0.0);
            browser.notice = format!("Treffer {} von {}", self.find_index + 1, self.find_hits.len());
        } else { browser.notice = "Keine Treffer".into(); }
    }
    fn draw(&mut self, browser: &mut Browser, font: &Typeface) {
        let page = browser.tab().entry().page.clone();
        self.scroll = browser.tab().entry().scroll;
        self.shown = page.id;
        if !page.home { self.draw_page(&page, browser, font); return; }
        if self.focus_page != page.id { self.focus_index = None; self.focus_page = page.id; }
        self.laid = None;
        self.pixels.copy_from_slice(&self.bg);
        let w = self.width as i32;
        let h = self.height as i32;
        let margin = 32.min(w / 12).max(8);
        let panel_x = margin;
        let home_width = if !(6..21).contains(&self.hour) { 260 } else { 360 };
        let panel_w = (w - margin * 2).min(home_width);
        self.layout = layout_with_images(&page.doc, (panel_w - 48).max(40) as f32, font, &page.dimensions);
        self.focus_targets = focus_targets(&self.layout);
        if self.focus_index.is_some_and(|i| i >= self.focus_targets.len()) { self.focus_index = None; }
        let hero = 185;
        let total = hero as f32 + self.layout.height + 64.0;
        self.scroll = self.scroll.clamp(0.0, (total - (h - CHROME) as f32).max(0.0));
        browser.tab_mut().entry_mut().scroll = self.scroll;
        let top = CHROME - self.scroll as i32;
        let mut c = Canvas::new(&mut self.pixels, self.width, self.height, CHROME, h);
        c.round_rect(0, CHROME, w, h - CHROME, 0, 0x160e1c, 18);
        {
            c.round_rect(panel_x, top + 12, panel_w, 163, 24, 0xd5a982, 85);
            c.round_rect(panel_x + 1, top + 13, panel_w - 2, 161, 23, 0x281a2b, 115);
            let greeting = match self.hour {
                5..=11 => "Guten Morgen", 12..=17 => "Guten Tag", 18..=22 => "Guten Abend", _ => "Gute Nacht",
            };
            c.text(font, (panel_x + 20) as f32, (top + 26) as f32, 20, greeting, 0xfff4e8);
            let clock = format!("{:02}:{:02}", self.hour, Local::now().minute());
            c.text(font, (panel_x + 20) as f32, (top + 55) as f32, 48, &clock, 0xffe6c6);
            c.text(font, (panel_x + 20) as f32, (top + 135) as f32, 12, "MARDER  /  EXPERIMENT", 0xffc46b);
        }
        let body_y = top + hero;
        let body_h = (self.layout.height as i32 + 44).max(60);
        c.round_rect(panel_x, body_y, panel_w, body_h, 22, 0xd5a982, 70);
        c.round_rect(panel_x + 1, body_y + 1, panel_w - 2, body_h - 2, 21, 0x281a2b, 135);
        self.layout.paint(&mut c, font, panel_x + 24, body_y + 18, |image, c, x, y| draw_picture(&page, image, c, x, y));
        draw_field_editor(&mut c, font, &self.layout, browser, panel_x + 24, body_y + 18);
        if let Some(target) = self.focus_index.and_then(|i| self.focus_targets.get(i)) {
            target.outline(&mut c, panel_x + 24, CHROME + HOME_CONTENT_Y as i32, self.scroll, 1.0);
        }
        chrome::draw(&mut c, browser, font);
    }

    /// A page of the web uses the whole window. It is only laid out again when something has changed.
    fn draw_page(&mut self, page: &Page, browser: &mut Browser, font: &Typeface) {
        let (w, h) = (self.width as i32, self.height as i32);
        let view = (h - CHROME).max(1) as f32 / self.zoom;
        let key = (page.id, browser.form_state());
        if self.laid != Some(key) {
            let media = Media { width: (w - BAR).max(40) as f32 / self.zoom, height: view, dark: false };
            self.layout = layout_page(&page.doc, media, font, &page.dimensions);
            if self.focus_page != page.id { self.focus_index = None; self.focus_page = page.id; }
            self.focus_targets = focus_targets(&self.layout);
            if self.focus_index.is_some_and(|i| i >= self.focus_targets.len()) { self.focus_index = None; }
            // A new page begins at the place that its address names
            if self.laid.is_none_or(|old| old.0 != page.id) && self.scroll == 0.0 {
                if let Some(place) = Url::parse(&page.address).ok().and_then(|u| u.fragment().and_then(|f| self.place(f))) { self.scroll = place; }
            }
            self.laid = Some(key);
        }
        self.scroll = self.scroll.clamp(0.0, (self.layout.height + 24.0 - view).max(0.0));
        browser.tab_mut().entry_mut().scroll = self.scroll;
        let (bar_top, bar_length) = self.bar();
        if self.find_page != page.id { self.selection = None; }
        if self.zoom == 1.0 {
            let mut c = Canvas::new(&mut self.pixels, self.width, self.height, CHROME, h);
            c.round_rect(0, CHROME, w, h - CHROME, 0, self.layout.background.unwrap_or(0xffffff), 255);
            paint_contents(&mut c, font, page, browser, &self.layout, CHROME - self.scroll as i32,
                self.find_page == page.id, &self.find_hits, self.find_index, self.selection);
        } else {
            let vw = ((w as f32 / self.zoom).ceil() as usize).max(1);
            let vh = (view.ceil() as usize).max(1);
            let mut pixels = vec![self.layout.background.unwrap_or(0xffffff); vw * vh];
            let mut canvas = Canvas::new(&mut pixels, vw, vh, 0, vh as i32);
            paint_contents(&mut canvas, font, page, browser, &self.layout, -(self.scroll as i32),
                self.find_page == page.id, &self.find_hits, self.find_index, self.selection);
            for y in 0..(h - CHROME).max(0) as usize {
                let sy = ((y as f32 / self.zoom) as usize).min(vh - 1);
                for x in 0..self.width {
                    let sx = ((x as f32 / self.zoom) as usize).min(vw - 1);
                    self.pixels[(y + CHROME as usize) * self.width + x] = pixels[sy * vw + sx];
                }
            }
        }
        let mut c = Canvas::new(&mut self.pixels, self.width, self.height, CHROME, h);
        if self.focus_page == page.id {
            if let Some(target) = self.focus_index.and_then(|i| self.focus_targets.get(i)) {
                target.outline(&mut c, 0, CHROME, self.scroll, self.zoom);
            }
        }
        if self.layout.height + 24.0 > view {
            c.round_rect(w - BAR, CHROME, BAR, h - CHROME, 0, 0x808080, 40);
            c.round_rect(w - BAR + 2, bar_top as i32, BAR - 4, bar_length as i32, 4, 0x6b5870, 220);
        }
        if let Some(link) = self.hover.as_ref().filter(|l| !l.starts_with("marder:")) {
            let text: String = link.chars().take(((w - 40) / 9).max(1) as usize).collect();
            let width = font.measure(&text, 14) as i32 + 20;
            c.round_rect(0, h - 27, width, 27, 6, 0x201526, 235);
            c.text(font, 10.0, (h - 24) as f32, 14, &text, 0xf6e8d8);
        }
        chrome::draw(&mut c, browser, font);
    }

    fn bar(&self) -> (f32, f32) {
        let view = (self.height as f32 - CHROME as f32).max(1.0) / self.zoom;
        let screen = view * self.zoom;
        let all = (self.layout.height + 24.0).max(view);
        let length = (screen * view / all).max(30.0).min(screen);
        (CHROME as f32 + (screen - length) * (self.scroll / (all - view).max(1.0)).clamp(0.0, 1.0), length)
    }

    /// The height of the element with this id. The name may come from an address.
    fn place(&self, name: &str) -> Option<f32> {
        let plain = decode(name);
        self.layout.anchors.iter().find(|a| a.0 == name || a.0 == plain).map(|a| a.1)
    }

    fn link_at(&self, x: f32, y: f32, home: bool) -> Option<String> {
        if y < CHROME as f32 { return None; }
        let margin = 32.min(self.width as i32 / 12).max(8) as f32;
        let (x, y) = if home { (x - margin - 24.0, y - CHROME as f32 + self.scroll - 203.0) }
            else { (x / self.zoom, (y - CHROME as f32) / self.zoom + self.scroll) };
        self.layout.link_at(x, y).map(str::to_owned)
    }
    /// What a click hits. The window still shows the page before when a new one has just arrived.
    fn hit(&self, x: f32, y: f32, page: &Page) -> Option<String> {
        if self.shown == page.id { self.link_at(x, y, page.home) } else { None }
    }
    fn snapshot(&self, path: &Path) -> io::Result<()> {
        if path.extension().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case("png")) {
            let mut rgb = Vec::with_capacity(self.pixels.len() * 3);
            for &p in &self.pixels { rgb.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]); }
            return image::save_buffer_with_format(path, &rgb, self.width as u32, self.height as u32,
                image::ColorType::Rgb8, image::ImageFormat::Png).map_err(io::Error::other);
        }
        let mut file = fs::File::create(path)?;
        write!(file, "P6\n{} {}\n255\n", self.width, self.height)?;
        for &p in &self.pixels { file.write_all(&[(p >> 16) as u8, (p >> 8) as u8, p as u8])?; }
        Ok(())
    }
}

struct TextInput(Rc<RefCell<Vec<char>>>);
impl InputCallback for TextInput {
    fn add_char(&mut self, value: u32) {
        if let Some(c) = char::from_u32(value).filter(|c| !c.is_control()) {
            if self.0.borrow().len() < 2048 { self.0.borrow_mut().push(c); }
        }
    }
}

fn snapshot(page: Page, path: &str, tabs: bool) -> Result<(), String> {
    let mut browser = if tabs {
        let mut b = Browser::new(Page::home());
        b.new_tab();
        b.tab_mut().push(page);
        b.editor.focused = false;
        b
    } else { Browser::new(page) };
    let mut scene = Scene::new(1000, 720);
    scene.draw(&mut browser, &font());
    scene.snapshot(Path::new(path)).map_err(|e| e.to_string())
}

fn run() -> Result<(), String> {
    let mut args: Vec<String> = env::args().skip(1).collect();
    args.retain(|a| { let off = a == "--no-scripts"; if off { SCRIPTS.store(false, std::sync::atomic::Ordering::Relaxed); } !off });
    if let [flag, url] = args.as_slice() {
        if flag == "--check-url" || flag == "--check-file" {
            let page = if flag == "--check-url" {
                bounded_load(url.clone())?
            } else {
                Page::new(&read_file(Path::new(url))?, url.clone(), false)?
            };
            let rendered = layout_with_images(&page.doc, 800.0, &font(), &page.dimensions);
            println!("Page read and laid out: {} runs", rendered.runs.len());
            return Ok(());
        }
    }
    let smoke = args.as_slice() == ["--smoke-window"] || env::var_os("MARDER_SMOKE_WINDOW").is_some();
    let initial_url = match args.as_slice() {
        [url] if url.starts_with("https://") => Some(url.clone()),
        [flag, url] if flag == "--url" => Some(url.clone()),
        _ => None,
    };
    let page = match args.as_slice() {
        [] => Page::home(),
        [_] if initial_url.is_some() => Page::home(),
        [flag] if flag == "--smoke-window" => Page::home(),
        [flag, path] if flag == "--snapshot-css" => {
            let page = Page::new(include_str!("../../example.html"), "marder:css-demo".into(), false)?;
            return snapshot(page, path, false);
        }
        [flag, path] if flag == "--snapshot-download" => {
            let page = Page::new("<h1>Download</h1><p>Choose a file to download.</p>", "https://example.org/".into(), false)?;
            let mut browser = Browser::new(page);
            browser.request_download("/example.pdf");
            let mut scene = Scene::new(1000, 720);
            let font = font();
            scene.draw(&mut browser, &font);
            download_dialog(&mut scene, &browser, &font);
            return scene.snapshot(Path::new(path)).map_err(|e| e.to_string());
        }
        [flag, file, path] if flag == "--snapshot-textarea" => {
            let page = Page::new(&read_file(Path::new(file))?, file.clone(), false)?;
            let id = page.doc.forms().iter().flat_map(|f| &f.fields).find(|f| f.kind == "textarea")
                .map(|f| f.id).ok_or("Kein Textfeld auf der Seite")?;
            let mut browser = Browser::new(page);
            browser.link(&format!("marder:field/{id}"));
            let mut scene = Scene::new(1000, 720);
            let font = font();
            scene.draw(&mut browser, &font);
            field_dialog(&mut scene, &browser, &font);
            return scene.snapshot(Path::new(path)).map_err(|e| e.to_string());
        }
        [flag, file, path] if flag == "--snapshot-choice" => {
            let page = Page::new(&read_file(Path::new(file))?, file.clone(), false)?;
            let id = page.selects.keys().max().copied().ok_or("Keine Auswahl auf der Seite")?;
            let mut browser = Browser::new(page);
            browser.link(&format!("marder:field/{id}"));
            let mut scene = Scene::new(1000, 720);
            let font = font();
            scene.draw(&mut browser, &font);
            choice_dialog(&mut scene, &browser, &font);
            return scene.snapshot(Path::new(path)).map_err(|e| e.to_string());
        }
        [flag, file, path] if flag == "--snapshot-file" => {
            let page = Page::new(&read_file(Path::new(file))?, file.clone(), false)?;
            return snapshot(page, path, false);
        }        [flag, file, path, width] if flag == "--snapshot-file" => {
            let page = Page::new(&read_file(Path::new(file))?, file.clone(), false)?;
            let mut scene = Scene::new(width.parse::<usize>().unwrap_or(1000).clamp(200, 4000), 900);
            scene.draw(&mut Browser::new(page), &font());
            return scene.snapshot(Path::new(path)).map_err(|e| e.to_string());
        }
        [flag, url, path] if flag == "--snapshot-url" => { return snapshot(bounded_load(url.clone())?, path, false); }
        [flag, url, path, width] if flag == "--snapshot-url" => {
            let mut scene = Scene::new(width.parse::<usize>().unwrap_or(1000).clamp(200, 4000), 900);
            scene.draw(&mut Browser::new(bounded_load(url.clone())?), &font());
            return scene.snapshot(Path::new(path)).map_err(|e| e.to_string());
        }
        // Clicks what has these words, one after the other, and paints the page after that
        [flag, url, path, width, words @ ..] if flag == "--snapshot-url" => {
            let (font, mut scene) = (font(), Scene::new(width.parse::<usize>().unwrap_or(1000).clamp(200, 4000), 900));
            let mut browser = Browser::new(bounded_load(url.clone())?);
            for word in words {
                scene.draw(&mut browser, &font);
                let at = scene.layout.runs.iter().find(|r| r.text.contains(word.as_str())).map(|r| (r.x + 2.0, r.y + r.size as f32 / 2.0)).ok_or(format!("{word} is not on the page"))?;
                let link = scene.layout.link_at(at.0, at.1).ok_or(format!("{word} cannot be clicked"))?.to_owned();
                eprintln!("{word}: {link}");
                browser.link(&link);
                while browser.tab().pending.is_some() { browser.poll(); std::thread::sleep(Duration::from_millis(10)); }
            }
            scene.draw(&mut browser, &font);
            return scene.snapshot(Path::new(path)).map_err(|e| e.to_string());
        }
        // How long a page takes to load, to be laid out and to be painted while scrolling
        [flag, url] if flag == "--time-url" => {
            let (font, start) = (font(), Instant::now());
            // The same way as in the window: the page first, slow scripts and pictures later
            let mut browser = Browser::new(Page::home());
            browser.navigate(url, false);
            let (mut loaded, mut last, mut changes) = (Duration::ZERO, Duration::ZERO, 0);
            while start.elapsed() < loaded.max(Duration::from_secs(7)) + Duration::from_secs(5) {
                if browser.poll() { last = start.elapsed(); if changes == 0 { loaded = last; } changes += 1; }
                std::thread::sleep(Duration::from_millis(5));
            }
            println!("{changes} changes, the last one after {last:.0?}");
            let mut scene = Scene::new(1400, 900);
            let start = Instant::now();
            scene.draw(&mut browser, &font);
            let first = start.elapsed();
            let mut frames = Vec::new();
            for i in 1..=40 {
                browser.tab_mut().entry_mut().scroll = i as f32 * 60.0;
                let start = Instant::now();
                scene.draw(&mut browser, &font);
                frames.push(start.elapsed());
            }
            frames.sort();
            println!("shown after {loaded:.0?}, first picture {first:.1?}, scrolling {:.1?} in the middle, {:.1?} at most", frames[20], frames[39]);
            return Ok(());
        }
        [flag, path] if flag == "--snapshot-browser" => {
            let page = Page::new(include_str!("../../browser-example.html"), "marder:demo".into(), false)?;
            return snapshot(page, path, true);
        }
        [flag, path] if flag == "--file" => Page::new(&read_file(Path::new(path))?, path.clone(), false)?,
        [flag, _] if flag == "--url" => Page::home(),
        [flag, path] if flag == "--snapshot" => {
            return snapshot(Page::home(), path, false);
        }
        [flag, path] if flag == "--snapshot-night" => {
            let mut scene = Scene::new(1000, 720);
            scene.hour = 23;
            scene.bg = background_at(scene.width, scene.height, 23);
            scene.draw(&mut Browser::new(Page::home()), &font());
            return scene.snapshot(Path::new(path)).map_err(|e| e.to_string());
        }
        _ => return Err("Usage: marder-browser [--file PATH | --url HTTPS_URL | --check-url HTTPS_URL | --snapshot-url HTTPS_URL PATH [WIDTH] | --snapshot PPM_PATH | --smoke-window]".into()),
    };
    let font = font();
    let mut window = Window::new("Marder Browser · Experiment", 1000, 720, WindowOptions { resize: true, ..WindowOptions::default() })
        .map_err(|e| e.to_string())?;
    window.set_target_fps(30);
    let input = Rc::new(RefCell::new(Vec::new()));
    window.set_input_callback(Box::new(TextInput(input.clone())));
    let mut browser = Browser::new(page);
    if let Some(url) = initial_url { browser.navigate(&url, false); }
    let mut clipboard: Option<arboard::Clipboard> = None;
    let mut scene = Scene::new(1000, 720);
    let mut pressed = false;
    let mut middle_pressed = false;
    let mut right_pressed = false;
    let mut link_menu: Option<LinkMenu> = None;
    let mut address_menu = AddressMenu::default();
    let mut last_progress = 0;
    let mut dragging = false;
    let mut wheel_target: Option<(u64, f32)> = None;
    let mut dirty = true;
    let mut shield = browser.shield();
    let started = Instant::now();
    let mut last_minute = Local::now().timestamp() / 60;
    let mut last_hour = Local::now().hour();
    while window.is_open() {
        if smoke && started.elapsed() > Duration::from_secs(2) { break; }
        let now = Local::now();
        let progress = now.timestamp_millis() / 100;
        if (browser.tab().pending.is_some() || browser.download_status().is_some()) && progress != last_progress { dirty = true; }
        last_progress = progress;
        if now.timestamp() / 60 != last_minute {
            last_minute = now.timestamp() / 60;
            if now.hour() != last_hour {
                last_hour = now.hour();
                scene.hour = last_hour;
                scene.bg = background(scene.width, scene.height);
            }
            dirty = true;
        }
        let changed = browser.poll();
        dirty |= changed;
        let current_shield = browser.shield();
        if current_shield != shield { shield = current_shield; dirty = true; }
        let pressed_key = |key| window.is_key_pressed(key, KeyRepeat::No);
        let ctrl = window.is_key_down(Key::LeftCtrl) || window.is_key_down(Key::RightCtrl);
        let alt = window.is_key_down(Key::LeftAlt) || window.is_key_down(Key::RightAlt);
        let typed: String = input.borrow_mut().drain(..).collect();
        dirty |= address_menu.refresh(&browser);
        if let Some(menu) = link_menu.as_mut() {
            let (w, h) = window.get_size();
            if w > 0 && h > 0 && w <= 4096 && h <= 4096 && (w, h) != (scene.width, scene.height) {
                let zoom = scene.zoom; scene = Scene::new(w, h); scene.set_zoom(zoom); dirty = true;
            }
            let down = window.get_mouse_down(MouseButton::Left);
            let right = window.get_mouse_down(MouseButton::Right);
            let mut action = None;
            let mut close = pressed_key(Key::Escape) || (right && !right_pressed);
            if pressed_key(Key::Up) { menu.selected = (menu.selected + 2) % 3; dirty = true; }
            if pressed_key(Key::Down) { menu.selected = (menu.selected + 1) % 3; dirty = true; }
            if pressed_key(Key::Enter) || pressed_key(Key::NumPadEnter) { action = Some(menu.selected); close = true; }
            if down && !pressed {
                action = window.get_mouse_pos(MouseMode::Discard).and_then(|(x, y)| menu.row(scene.width, scene.height, x, y));
                close = true;
            }
            if close {
                let address = menu.address.clone();
                link_menu = None;
                match action {
                    Some(0) => browser.open_link_tab(&address),
                    Some(1) => {
                        if clipboard.is_none() { clipboard = arboard::Clipboard::new().ok(); }
                        browser.notice = if clipboard.as_mut().is_some_and(|c| c.set_text(&address).is_ok()) {
                            "Link kopiert".into()
                        } else { "Zwischenablage nicht erreichbar".into() };
                    }
                    Some(2) => browser.request_download(&address),
                    _ => {}
                }
                dirty = true;
            }
            pressed = down; right_pressed = right;
            if dirty {
                scene.draw(&mut browser, &font);
                if let Some(menu) = &link_menu { menu.draw(&mut scene, &font); }
                dirty = false;
            }
            window.update_with_buffer(&scene.pixels, scene.width, scene.height).map_err(|e| e.to_string())?;
            continue;
        }
        if browser.select_prompt.is_some() {
            let (w, h) = window.get_size();
            if w > 0 && h > 0 && w <= 4096 && h <= 4096 && (w, h) != (scene.width, scene.height) {
                let zoom = scene.zoom; scene = Scene::new(w, h); scene.set_zoom(zoom);
            }
            if pressed_key(Key::Escape) { browser.answer_select(false); }
            else if pressed_key(Key::Enter) || pressed_key(Key::NumPadEnter) { browser.answer_select(true); }
            else if pressed_key(Key::Space) { browser.toggle_choice(); }
            else if window.is_key_pressed(Key::Up, KeyRepeat::Yes) { browser.move_choice(-1); }
            else if window.is_key_pressed(Key::Down, KeyRepeat::Yes) { browser.move_choice(1); }
            else if let Some((_, dy)) = window.get_scroll_wheel() {
                if dy != 0.0 { browser.move_choice(-(dy.signum() as i32)); }
            }
            let down = window.get_mouse_down(MouseButton::Left);
            if down && !pressed {
                if let Some((mx, my)) = window.get_mouse_pos(MouseMode::Discard) {
                    if let Some((id, index)) = browser.select_prompt {
                        if let Some(s) = browser.tab().entry().page.selects.get(&id) {
                            let (x, y, width, rows, start) = choice_rect(scene.width, scene.height, s.options.len(), index);
                            let row = (my as i32 - y - 34) / 26;
                            if mx >= x as f32 && mx < (x + width) as f32 && my >= (y + 34) as f32 && row >= 0 && (row as usize) < rows {
                                browser.move_choice(start as i32 + row - index as i32);
                                if browser.multiple_prompt() { browser.toggle_choice(); }
                                else { browser.answer_select(true); }
                            } else if browser.multiple_prompt() && mx >= x as f32 && mx < (x + width) as f32
                                && my >= (y + 34 + rows as i32 * 26) as f32 && my < (y + 68 + rows as i32 * 26) as f32 {
                                browser.answer_select(true);
                            } else { browser.answer_select(false); }
                        }
                    }
                }
            }
            pressed = down;
            scene.draw(&mut browser, &font);
            choice_dialog(&mut scene, &browser, &font);
            window.update_with_buffer(&scene.pixels, scene.width, scene.height).map_err(|e| e.to_string())?;
            dirty = true;
            continue;
        }
        if browser.download_prompt.is_some() {
            let (w, h) = window.get_size();
            if w > 0 && h > 0 && w <= 4096 && h <= 4096 && (w, h) != (scene.width, scene.height) {
                let zoom = scene.zoom; scene = Scene::new(w, h); scene.set_zoom(zoom);
            }
            if pressed_key(Key::Escape) { browser.answer_download(false); }
            else if pressed_key(Key::Enter) || pressed_key(Key::NumPadEnter) { browser.answer_download(true); }
            let down = window.get_mouse_down(MouseButton::Left);
            if down && !pressed {
                if let Some((x, y)) = window.get_mouse_pos(MouseMode::Discard) {
                    if let Some(accept) = download_button(scene.width, scene.height, x, y) { browser.answer_download(accept); }
                }
            }
            pressed = down;
            scene.draw(&mut browser, &font);
            download_dialog(&mut scene, &browser, &font);
            window.update_with_buffer(&scene.pixels, scene.width, scene.height).map_err(|e| e.to_string())?;
            dirty = true;
            continue;
        }
        if pressed_key(Key::Escape) {
            if browser.stop_loading() { dirty = true; }
            else if browser.editor.focused { browser.editor.clear(); browser.form_edit = None; browser.find_edit = false; dirty = true; }
        } else if ctrl && !browser.tab().entry().page.home && (pressed_key(Key::Equal) || pressed_key(Key::NumPadPlus)) {
            scene.set_zoom(scene.zoom + 0.25); dirty = true;
        } else if ctrl && !browser.tab().entry().page.home && (pressed_key(Key::Minus) || pressed_key(Key::NumPadMinus)) {
            scene.set_zoom(scene.zoom - 0.25); dirty = true;
        } else if ctrl && pressed_key(Key::Key0) { scene.set_zoom(1.0); dirty = true; }
        else if ctrl && pressed_key(Key::D) { browser.bookmark(); dirty = true; }
        else if ctrl && pressed_key(Key::L) { scene.focus_index = None; browser.focus(); dirty = true; }
        else if ctrl && pressed_key(Key::F) {
            scene.focus_index = None; browser.form_edit = None; browser.find_edit = true; browser.editor.focus(&scene.find_query);
            browser.notice = "Seitensuche: Enter für nächsten Treffer".into(); dirty = true;
        }
        else if ctrl && pressed_key(Key::T) { browser.new_tab(); dirty = true; }
        else if ctrl && pressed_key(Key::W) { browser.close(browser.active); dirty = true; }
        else if ctrl && pressed_key(Key::Tab) { browser.select((browser.active + 1) % browser.tabs.len()); dirty = true; }
        else if pressed_key(Key::Tab) {
            let backwards = window.is_key_down(Key::LeftShift) || window.is_key_down(Key::RightShift);
            scene.focus_step(&mut browser, backwards); dirty = true;
        }
        else if browser.editor.focused && !address_menu.items.is_empty() &&
            (pressed_key(Key::Up) || pressed_key(Key::Down)) {
            address_menu.step(pressed_key(Key::Up)); dirty = true;
        }
        else if alt && pressed_key(Key::Left) { browser.history(false); dirty = true; }
        else if alt && pressed_key(Key::Right) { browser.history(true); dirty = true; }
        else if pressed_key(Key::F5) || (ctrl && pressed_key(Key::R)) { browser.reload(); dirty = true; }
        else if !browser.editor.focused && (pressed_key(Key::Enter) || pressed_key(Key::NumPadEnter)) &&
            scene.focus_page == browser.tab().entry().page.id && scene.focus_index.is_some() {
            if let Some(target) = scene.focus_index.and_then(|i| scene.focus_targets.get(i)) {
                scene.activate_link(&mut browser, &target.href);
            }
            dirty = true;
        }
        else if browser.editor.focused {
            if pressed_key(Key::Enter) || pressed_key(Key::NumPadEnter) {
                if let Some(address) = address_menu.selected.and_then(|i| address_menu.items.get(i)).cloned() {
                    browser.navigate(&address, false);
                } else if browser.multiline_edit() {
                    if ctrl { browser.save_form_edit(); } else { browser.editor.insert_text("\n", true); }
                } else if browser.find_edit {
                    let query = browser.editor.value(); browser.find_edit = false; browser.editor.focused = false;
                    scene.find(&query, &mut browser);
                } else if !browser.enter_form() {
                    let address = browser.editor.value(); browser.navigate(&address, false);
                }
                dirty = true;
            } else if ctrl && pressed_key(Key::A) { browser.editor.select_all(); dirty = true; }
            else if ctrl && (pressed_key(Key::C) || pressed_key(Key::X)) {
                if browser.editor.selected() && !browser.password_edit() {
                    if clipboard.is_none() { clipboard = arboard::Clipboard::new().ok(); }
                    let copied = clipboard.as_mut().is_some_and(|c| c.set_text(browser.editor.selection()).is_ok());
                    if copied && pressed_key(Key::X) { browser.editor.backspace(); }
                    if !copied { browser.notice = "Zwischenablage nicht erreichbar".into(); }
                    dirty = true;
                }
            } else if ctrl && pressed_key(Key::V) {
                if clipboard.is_none() { clipboard = arboard::Clipboard::new().ok(); }
                if let Some(clipboard) = clipboard.as_mut() {
                    if let Ok(value) = clipboard.get_text() { browser.editor.insert_text(&value, browser.multiline_edit()); dirty = true; }
                }
            } else if window.is_key_pressed(Key::Backspace, KeyRepeat::Yes) { browser.editor.backspace(); dirty = true; }
            else if window.is_key_pressed(Key::Delete, KeyRepeat::Yes) { browser.editor.delete(); dirty = true; }
            else if window.is_key_pressed(Key::Left, KeyRepeat::Yes) { browser.editor.move_to(-1); dirty = true; }
            else if window.is_key_pressed(Key::Right, KeyRepeat::Yes) { browser.editor.move_to(1); dirty = true; }
            else if window.is_key_pressed(Key::Up, KeyRepeat::Yes) && browser.multiline_edit() { browser.editor.line_move(-1); dirty = true; }
            else if window.is_key_pressed(Key::Down, KeyRepeat::Yes) && browser.multiline_edit() { browser.editor.line_move(1); dirty = true; }
            else if pressed_key(Key::Home) { if browser.multiline_edit() && !ctrl { browser.editor.line_move(-2); } else { browser.editor.move_to(-2); } dirty = true; }
            else if pressed_key(Key::End) { if browser.multiline_edit() && !ctrl { browser.editor.line_move(2); } else { browser.editor.move_to(2); } dirty = true; }
            else if !ctrl && !alt && !typed.is_empty() { browser.editor.insert(&typed); dirty = true; }
        } else {
            if ctrl && pressed_key(Key::A) && !scene.layout.runs.is_empty() {
                if scene.find_page != browser.tab().entry().page.id { scene.find_hits.clear(); }
                scene.find_page = browser.tab().entry().page.id;
                scene.selection = Some((0, scene.layout.runs.len() - 1)); dirty = true;
            } else if ctrl && pressed_key(Key::C) {
                if let Some(text) = scene.selected_text() {
                    if clipboard.is_none() { clipboard = arboard::Clipboard::new().ok(); }
                    if !clipboard.as_mut().is_some_and(|c| c.set_text(text).is_ok()) {
                        browser.notice = "Zwischenablage nicht erreichbar".into(); dirty = true;
                    }
                }
            }
            let view = (scene.height as f32 - CHROME as f32 - 48.0).max(48.0) / if browser.tab().entry().page.home { 1.0 } else { scene.zoom };
            let again = |key| window.is_key_pressed(key, KeyRepeat::Yes);
            let way = if again(Key::PageDown) || again(Key::Space) { view } else if again(Key::PageUp) { -view }
                else if again(Key::Down) { 56.0 } else if again(Key::Up) { -56.0 }
                else if pressed_key(Key::Home) { -1e9 } else if pressed_key(Key::End) { 1e9 } else { 0.0 };
            if way != 0.0 { let entry = browser.tab_mut().entry_mut(); entry.scroll = (entry.scroll + way).max(0.0); dirty = true; }
        }
        let (w, h) = window.get_size();
        if w == 0 || h == 0 || w > 4096 || h > 4096 { window.update(); continue; }
        if (w, h) != (scene.width, scene.height) {
            let zoom = scene.zoom; scene = Scene::new(w, h); scene.set_zoom(zoom); dirty = true;
        }
        if let Some((_, dy)) = window.get_scroll_wheel() {
            if ctrl && !browser.tab().entry().page.home {
                if dy != 0.0 { scene.set_zoom(scene.zoom + dy.signum() * 0.25); wheel_target = None; dirty = true; }
            } else {
                let tab = browser.tab().id;
                let base = wheel_target.filter(|(id, _)| *id == tab).map_or(browser.tab().entry().scroll, |(_, y)| y);
                let zoom = if browser.tab().entry().page.home { 1.0 } else { scene.zoom };
                let max = (scene.layout.height + 24.0 - (h as f32 - CHROME as f32) / zoom).max(0.0);
                wheel_target = Some((tab, (base - dy * 64.0 / zoom).clamp(0.0, max)));
            }
        }
        // Smooth while something moves, and little work when nothing does
        window.set_target_fps(if wheel_target.is_some() || dragging { 60 } else { 30 });
        if let Some((tab, target)) = wheel_target {
            if browser.tab().id != tab || dragging { wheel_target = None; }
            else {
                let entry = browser.tab_mut().entry_mut();
                let distance = target - entry.scroll;
                if distance.abs() < 0.8 { entry.scroll = target; wheel_target = None; }
                else { entry.scroll += distance * 0.32; }
                dirty = true;
            }
        }
        dirty |= address_menu.refresh(&browser);
        let down = window.get_mouse_down(MouseButton::Left);
        if down && !pressed && scene.focus_index.take().is_some() { dirty = true; }
        let home = browser.tab().entry().page.home;
        let mouse = window.get_mouse_pos(MouseMode::Discard);
        if down && !pressed && browser.multiline_edit() {
            if let Some((x, y)) = mouse {
                if !field_click(&scene, &mut browser, &font, x, y) { browser.save_form_edit(); }
                pressed = true;
                scene.draw(&mut browser, &font); field_dialog(&mut scene, &browser, &font);
                window.update_with_buffer(&scene.pixels, scene.width, scene.height).map_err(|e| e.to_string())?;
                dirty = true; continue;
            }
        }
        if down && !home && !dragging {
            if let Some((x, y)) = mouse {
                if !pressed && scene.link_at(x, y, false).is_none() {
                    scene.selection = scene.run_at(x, y).map(|i| (i, i)); dirty = true;
                } else if pressed {
                    if let (Some((a, b)), Some(i)) = (scene.selection, scene.run_at(x, y)) {
                        if b != i { scene.selection = Some((a, i)); dirty = true; }
                    }
                }
                if scene.selection.is_some() && scene.find_page != browser.tab().entry().page.id {
                    scene.find_page = browser.tab().entry().page.id;
                }
            }
        }
        let over = mouse.filter(|_| !dirty && !changed).map(|(x, y)| scene.link_at(x, y, home));
        let middle = window.get_mouse_down(MouseButton::Middle);
        let right = window.get_mouse_down(MouseButton::Right);
        if right && !right_pressed {
            if let Some((x, y)) = mouse {
                if let Some(link) = scene.hit(x, y, &browser.tab().entry().page) {
                    if let Some(address) = browser.link_address(&link) {
                        link_menu = Some(LinkMenu { address, x: x as i32, y: y as i32, selected: 0 }); dirty = true;
                    }
                }
            }
        }
        right_pressed = right;
        if middle && !middle_pressed {
            if let Some((x, y)) = mouse {
                if let Some(link) = scene.hit(x, y, &browser.tab().entry().page) {
                    browser.open_link_tab(&link); dirty = true;
                }
            }
        }
        middle_pressed = middle;
        if let Some(over) = &over {
            if *over != scene.hover {
                window.set_cursor_style(if over.is_some() { CursorStyle::OpenHand } else { CursorStyle::Arrow });
                scene.hover = over.clone(); dirty = true;
            }
        }
        if !down { dragging = false; }
        if let (true, Some((x, y))) = (down, window.get_mouse_pos(MouseMode::Clamp)) {
            if !pressed && !home && x >= (w as i32 - BAR) as f32 && y >= CHROME as f32 { dragging = true; }
            if dragging {
                let view = (h as f32 - CHROME as f32).max(1.0);
                let (_, length) = scene.bar();
                let part = ((y - CHROME as f32 - length / 2.0) / (view - length).max(1.0)).clamp(0.0, 1.0);
                browser.tab_mut().entry_mut().scroll = part * (scene.layout.height + 24.0 - view / scene.zoom).max(0.0); dirty = true;
            } else if !pressed {
                if let Some(address) = address_menu.row(w, x, y).and_then(|i| address_menu.items.get(i)).cloned() {
                    browser.navigate(&address, false); dirty = true;
                } else if chrome::click(&mut browser, x as i32, y as i32, w) { dirty = true; }
                else if let Some(link) = scene.hit(x, y, &browser.tab().entry().page) {
                    scene.activate_link(&mut browser, &link);
                    dirty = true;
                } else if browser.editor.focused && y >= CHROME as f32 { browser.save_form_edit(); browser.editor.focused = false; dirty = true; }
            }
        }
        pressed = down;
        if dirty {
            scene.draw(&mut browser, &font); download_dialog(&mut scene, &browser, &font); field_dialog(&mut scene, &browser, &font);
            address_menu.draw(&mut scene, &font);
            if let Some(menu) = &link_menu { menu.draw(&mut scene, &font); }
            dirty = false;
        }
        window.update_with_buffer(&scene.pixels, scene.width, scene.height).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() { eprintln!("Marder Browser: {error}"); std::process::exit(1); }
}

#[cfg(test)]
mod tests {
    #[test] fn address_menu_navigation_and_hit_testing() {
        let mut menu = AddressMenu { items: vec!["https://example.org/".into(), "https://example.org/a".into()], ..Default::default() };
        menu.step(true); assert_eq!(menu.selected, Some(1));
        menu.step(false); assert_eq!(menu.selected, Some(0));
        assert_eq!(menu.row(1000, 190.0, 128.0), Some(1));
        assert_eq!(menu.row(1000, 179.0, 128.0), None);
        assert_eq!(menu.row(1000, 190.0, 156.0), None);
    }
    #[test] fn link_menu_stays_in_the_window_and_selects_only_its_rows() {
        let menu = LinkMenu { address: "https://example.org/".into(), x: 990, y: 710, selected: 0 };
        let (x, y, w) = menu.rect(1000, 720);
        assert!(x >= 0 && x + w <= 1000 && y + 108 <= 720);
        for i in 0..3 { assert_eq!(menu.row(1000, 720, (x + 10) as f32, (y + 6 + i * 32 + 2) as f32), Some(i as usize)); }
        assert_eq!(menu.row(1000, 720, (x - 1) as f32, y as f32), None);
        assert_eq!(menu.row(1000, 720, x as f32, (y + 105) as f32), None);
    }
    #[test] fn keyboard_focus_uses_home_content_coordinates() {
        let html = format!("<p><a href='https://example.org/one'>One</a></p>{}<p><a href='https://example.org/two'>Two</a></p>", "<p>Text</p>".repeat(30));
        let page = Page::new(&html, "marder:home".into(), true).unwrap();
        let mut browser = Browser::new(page);
        let mut scene = Scene::new(500, 300);
        scene.draw(&mut browser, &Typeface::fallback());
        scene.focus_step(&mut browser, true);
        assert_eq!(scene.focus_index.and_then(|i| scene.focus_targets.get(i)).map(|t| t.href.as_str()), Some("https://example.org/two"));
        assert!(browser.tab().entry().scroll > HOME_CONTENT_Y);
        scene.draw(&mut browser, &Typeface::fallback());
        assert!(scene.focus_index.is_some());
        scene.focus_step(&mut browser, false);
        assert_eq!(scene.focus_index.and_then(|i| scene.focus_targets.get(i)).map(|t| t.href.as_str()), Some("https://example.org/one"));
    }
    #[test] fn keyboard_focus_visits_links_and_editable_fields() {
        let html = format!("<p><a href='/one'>First</a></p><form><input name=q></form>{}<p><a href='/two'>Last</a></p>", "<p>Text</p>".repeat(60));
        let page = Page::new(&html, "https://example.org/".into(), false).unwrap();
        let mut browser = Browser::new(page);
        let mut scene = Scene::new(500, 300);
        scene.draw(&mut browser, &Typeface::fallback());
        scene.focus_step(&mut browser, false);
        assert_eq!(scene.focus_index.and_then(|i| scene.focus_targets.get(i)).map(|t| t.href.as_str()), Some("/one"));
        scene.focus_step(&mut browser, false);
        assert!(browser.form_edit.is_some() && browser.editor.focused);
        browser.editor.insert("query");
        scene.focus_step(&mut browser, false);
        assert!(browser.form_edit.is_none());
        assert_eq!(scene.focus_index.and_then(|i| scene.focus_targets.get(i)).map(|t| t.href.as_str()), Some("/two"));
        assert!(browser.tab().entry().scroll > 0.0);
        scene.focus_step(&mut browser, true);
        assert!(browser.form_edit.is_some());
    }
    #[test] fn only_successful_file_responses_offer_downloads() {
        let url = Url::parse("https://example.org/report.pdf").unwrap();
        for (raw, expected) in [
            ("HTTP/1.1 200 OK\r\nContent-Type: application/pdf\r\n\r\n", true),
            ("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Disposition: attachment\r\n\r\n", true),
            ("HTTP/1.1 200 OK\r\nContent-Type: image/png\r\n\r\n", false),
            ("HTTP/1.1 404 Not Found\r\nContent-Type: application/pdf\r\n\r\n", false),
        ] {
            let response: ureq::Response = raw.parse().unwrap();
            assert_eq!(download_offer(&response, &url).is_some(), expected);
        }
    }
    #[test] fn download_buttons_only_accept_clicks_inside_their_row() {
        let (x, y, width) = super::download_rect(1000, 720);
        assert_eq!(super::download_button(1000, 720, (x + 20) as f32, (y + 95) as f32), Some(true));
        assert_eq!(super::download_button(1000, 720, (x + width - 20) as f32, (y + 95) as f32), Some(false));
        assert_eq!(super::download_button(1000, 720, (x + 20) as f32, (y + 40) as f32), None);
    }
    #[test] fn document_encodings_follow_bom_header_and_meta() {
        assert_eq!(document_text(b"<meta charset=windows-1252>Gr\xf6\xdfe", None), "<meta charset=windows-1252>Größe");
        assert_eq!(document_text(b"\x80", Some("text/html; charset=ISO-8859-1")), "€");
        assert_eq!(document_text(&[0xff, 0xfe, 0x41, 0, 0xe4, 0], Some("text/html; charset=windows-1252")), "Aä");
        assert_eq!(document_text("Grüße".as_bytes(), None), "Grüße");
    }
    #[test] fn zoom_preserves_link_hit_testing_and_limits() {
        let page = Page::new("<p><a href='/next'>Next</a></p>", "https://example.org/".into(), false).unwrap();
        let mut browser = Browser::new(page);
        let mut scene = Scene::new(400, 300);
        scene.set_zoom(3.0);
        assert_eq!(scene.zoom, 2.0);
        scene.draw(&mut browser, &Typeface::fallback());
        let run = scene.layout.runs.iter().find(|r| r.href.as_deref() == Some("/next")).unwrap();
        assert_eq!(scene.link_at((run.x + 2.0) * 2.0, CHROME as f32 + (run.y + 2.0) * 2.0, false).as_deref(), Some("/next"));
        scene.set_zoom(0.1);
        assert_eq!(scene.zoom, 0.75);
    }
    use super::*;
    #[test] fn other_servers_have_to_agree() {
        let page = Url::parse("https://example.org/a").unwrap();
        assert!(agrees(Some("*"), &page) && agrees(Some("https://example.org"), &page));
        assert!(!agrees(None, &page) && !agrees(Some("https://example.org.evil.test"), &page) && !agrees(Some("null"), &page));
    }
    #[test] fn page_search_cycles_and_selection_copies() {
        let page = Page::new("<p>Red marder</p><p>Blue marder</p>", "https://example.org/".into(), false).unwrap();
        let mut browser = Browser::new(page);
        let mut scene = Scene::new(500, 300);
        scene.draw(&mut browser, &Typeface::fallback());
        scene.find("marder", &mut browser);
        assert_eq!(scene.find_hits.len(), 2);
        scene.find("marder", &mut browser);
        assert_eq!(scene.find_index, 1);
        scene.selection = Some((0, scene.layout.runs.len() - 1));
        assert!(scene.selected_text().unwrap().contains("Red"));
    }
    #[test] fn only_https_without_credentials() {
        assert!(https("https://example.org/").is_ok());
        for url in ["http://example.org", "file:///etc/passwd", "https://user@example.org", "javascript:alert(1)"] {
            assert!(https(url).is_err());
        }
    }
    #[test] fn only_html_becomes_a_page_with_scripts() {
        for (kind, attached, want) in [("text/html", false, Shown::Html), ("", false, Shown::Html), ("text/plain", false, Shown::Text), ("application/json", false, Shown::Text),
            ("application/atom+xml", false, Shown::Text), ("image/svg+xml", false, Shown::Picture), ("application/octet-stream", false, Shown::File), ("text/html", true, Shown::File)] {
            assert_eq!(shown_as(kind, attached), want, "{kind}");
        }
        assert_eq!(escaped("<script a=\"&\">"), "&lt;script a=&quot;&amp;&quot;&gt;");
    }
    #[test] fn sheets_without_an_end_are_fast() {
        let base = https("https://example.org/a.css").unwrap();
        let start = Instant::now();
        assert!(complete_addresses(&"url(".repeat(500_000), &base).len() >= 2_000_000);
        assert!(start.elapsed() < Duration::from_secs(2));
        // A sheet that names itself comes to an end
        let left = std::sync::atomic::AtomicUsize::new(SHEET_BUDGET);
        let whole = whole_sheet(&"@import 'a.css';".repeat(16), &base, 0, &|_| spend(&left, "@import 'a.css';".repeat(16) + &"a".repeat(1 << 20)));
        assert!(whole.len() < 2 * SHEET_BUDGET);
    }
    #[test] fn links_count_from_the_base_of_the_page() {
        let base = |html: &str| Page::new(html, "https://example.org/a/b".into(), false).unwrap().base;
        assert_eq!(base("<head><base href='/app/'></head><p>x"), "https://example.org/app/");
        assert_eq!(base("<head><base href='javascript:x'></head><p>x"), "https://example.org/a/b");
        assert_eq!(base("<p>x"), "https://example.org/a/b");
    }
    #[test] fn deadline_bounds_blocking_work() {
        let result = bounded(Duration::from_millis(20), || {
            std::thread::sleep(Duration::from_millis(100)); Ok(())
        });
        assert_eq!(result, Err("Page load timed out".into()));
        assert!(remaining(Instant::now() - Duration::from_secs(1)).is_err());
    }
    #[test] fn headings_and_links_in_body_are_visible() {
        let html = "<!doctype html><html><head><title>Example Domain</title><style>p{color:red}</style></head><body><h1>Example Domain</h1><p>Text</p><p><a href='https://example.org/info'>More information</a></p></body></html>";
        let page = Page::new(html, "marder:fixture".into(), false).unwrap();
        let rendered = layout_with_images(&page.doc, 800.0, &Typeface::fallback(), &page.dimensions);
        assert!(rendered.runs.iter().any(|r| r.text == "Example" && r.size == 38));
        assert!(rendered.runs.iter().any(|r| r.href.as_deref() == Some("https://example.org/info")));
        assert_eq!(page.title(), "Example Domain");
    }
    #[test] fn home_renders() {
        let mut scene = Scene::new(320, 240);
        scene.draw(&mut Browser::new(Page::home()), &Typeface::fallback());
        assert!(!scene.layout.runs.is_empty());
        assert_eq!(scene.pixels.len(), 320 * 240);
    }
    #[test] fn pages_fill_the_window_and_have_links() {
        let html = format!("<body style='background:#eeeeff'><p><a href='/next'>Next</a></p>{}<p id='Größe'>End</p>", "<p>Text</p>".repeat(100));
        let mut browser = Browser::new(Page::new(&html, "https://example.org/#Gr%C3%B6%C3%9Fe".into(), false).unwrap());
        let mut scene = Scene::new(400, 300);
        scene.draw(&mut browser, &Typeface::fallback());
        assert_eq!(scene.pixels[299 * 400 + 200], 0xeeeeff);
        assert!(scene.scroll > 1000.0 && browser.tab().entry().scroll == scene.scroll);
        assert!(scene.link_at(12.0, CHROME as f32 + 22.0, false).is_none());
        browser.tab_mut().entry_mut().scroll = 0.0;
        scene.draw(&mut browser, &Typeface::fallback());
        assert_eq!(scene.link_at(12.0, CHROME as f32 + 22.0, false).as_deref(), Some("/next"));
        assert_eq!(scene.bar().0, CHROME as f32);
        // A click hits what the window shows, also while the page moves on
        browser.tab_mut().entry_mut().scroll = 500.0;
        assert_eq!(scene.hit(12.0, CHROME as f32 + 22.0, &browser.tab().entry().page).as_deref(), Some("/next"));
        browser.tab_mut().push(Page::new("<p><a href='/other'>Other</a></p>", "https://example.org/".into(), false).unwrap());
        assert!(scene.hit(12.0, CHROME as f32 + 22.0, &browser.tab().entry().page).is_none());
    }
    #[test] fn drawings_and_data_are_images() {
        let html = "<svg width='20' height='10' viewBox='0 0 20 10'><rect width='20' height='10' fill='red'/></svg><img src='data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSI0IiBoZWlnaHQ9IjQiLz4='><img src='data:image/png;base64,!!'>";
        let page = Page::new(html, "https://example.org/".into(), false).unwrap();
        let mut sizes: Vec<_> = page.dimensions.values().copied().collect(); sizes.sort();
        assert_eq!(sizes, [(4, 4), (20, 10)]);
        assert!(page.images.values().any(|p| p.rgba[..4] == [255, 0, 0, 255]));
        assert!(Picture::decode(b"<svg xmlns='http://www.w3.org/2000/svg'><image href='C:/Windows/win.ini' width='9' height='9'/></svg>").is_some());
        assert!(Picture::decode(b"<svg").is_none());
    }
    #[test] fn parts_keep_their_order() {
        let items: Vec<u64> = (0..50).collect();
        assert_eq!(parallel(&items, |n| { std::thread::sleep(Duration::from_millis(50 - n)); n * 2 }), items.iter().map(|n| n * 2).collect::<Vec<_>>());
        assert!(parallel(&[] as &[u8], |n| *n).is_empty());
        assert_eq!((decode("a%20b%C3%BC%"), decode("%zz%4")), ("a bü%".into(), "%zz%4".into()));
    }
    #[test] fn sheets_name_other_sheets_and_pictures() {
        let (names, rest) = imports("/* a */ @charset 'utf-8'; @import url(\"a;b.css\") screen;\n@import 'c.css';@import url(d.css) print; p{color:red} @import 'x.css';");
        assert_eq!((names, rest), (vec!["a;b.css".to_owned(), "c.css".to_owned()], "p{color:red} @import 'x.css';"));
        assert_eq!(imports("/* never ends"), (vec![], ""));
        assert_eq!(imports("@import"), (vec![], ""));
        let base = https("https://example.org/css/main.css").unwrap();
        assert_eq!(complete_addresses("a{b:url(x.png)}c{d:url( '/y.png' ) no-repeat}e{f:url(data:a,b)}g{h:url(", &base),
            "a{b:url(\"https://example.org/css/x.png\")}c{d:url('https://example.org/y.png' ) no-repeat}e{f:url(\"data:a,b\")}g{h:url(");
    }
}
