use chrono::{Local, Timelike};
use image::ImageReader;
use marder_html::{Document, Node, StyleSource};
use marder_view::{layout_with_images, Canvas, Family, Layout, Typeface};
use minifb::{InputCallback, Key, KeyRepeat, MouseButton, MouseMode, Window, WindowOptions};
use std::{cell::RefCell, collections::HashMap, env, fs, io::{self, Read, Write}, path::Path, rc::Rc, time::{Duration, Instant}};
use url::Url;

mod browser;
mod chrome;
use browser::Browser;
const CHROME: i32 = 112;
const HOME: &str = "<h2>Dein Platz zum Entdecken</h2><p>Willkommen im Marder Browser. Dieser Browser ist ein Experiment mit einem eigenen HTML-Kern.</p><p>Öffne eine lokale HTML-Datei oder eine HTTPS-Adresse über die Startoptionen. Der Röntgenblick und weitere Funktionen folgen.</p>";
const DAY: &[u8] = include_bytes!("../../assets/Forest.jpg");
const EVENING: &[u8] = include_bytes!("../../assets/Ember.jpg");
const NIGHT: &[u8] = include_bytes!("../../assets/Night.jpg");
const LOGO: &[u8] = include_bytes!("../../assets/marder.png");

fn font() -> Typeface {
    let mut font = Typeface::fallback();
    for path in [
        "C:/Windows/Fonts/segoeui.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
    ] {
        if let Ok(bytes) = fs::read(path) { font = Typeface::from_bytes(&bytes); break; }
    }
    for (family, bold, paths) in [
        (Family::Sans, true, ["C:/Windows/Fonts/segoeuib.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"]),
        (Family::Serif, false, ["C:/Windows/Fonts/georgia.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf"]),
        (Family::Serif, true, ["C:/Windows/Fonts/georgiab.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSerif-Bold.ttf"]),
        (Family::Mono, false, ["C:/Windows/Fonts/consola.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"]),
        (Family::Mono, true, ["C:/Windows/Fonts/consolab.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf"]),
    ] {
        for path in paths {
            if let Ok(bytes) = fs::read(path) { font.add_variant(family, bold, &bytes); break; }
        }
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

fn fetch(input: &str) -> Result<(String, String), String> {
    fetch_scoped(input, None, marder_html::MAX_BYTES)
}

fn fetch_scoped(input: &str, origin: Option<&Url>, limit: usize) -> Result<(String, String), String> {
    let (bytes, address) = fetch_bytes(input, origin, limit)?;
    Ok((String::from_utf8_lossy(&bytes).into_owned(), address))
}

fn fetch_bytes(input: &str, origin: Option<&Url>, limit: usize) -> Result<(Vec<u8>, String), String> {
    let timeout = if origin.is_some() { 5 } else { 15 };
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(timeout)).redirects(0).build();
    let mut url = https(input)?;
    for _ in 0..6 {
        if origin.is_some_and(|o| o.origin() != url.origin()) { return Err("Cross-origin stylesheet blocked".into()); }
        let response = agent.get(url.as_str()).call().map_err(|_| "HTTPS request failed".to_string())?;
        if (300..400).contains(&response.status()) {
            let location = response.header("Location").ok_or("Missing redirect address")?;
            url = https(url.join(location).map_err(|_| "Invalid redirect")?.as_str())?;
            continue;
        }
        let mut bytes = Vec::new();
        response.into_reader().take((limit + 1) as u64)
            .read_to_end(&mut bytes).map_err(|_| "Could not read response")?;
        if bytes.len() > limit { return Err("Response is too large".into()); }
        return Ok((bytes, url.to_string()));
    }
    Err("Too many redirects".into())
}

fn read_file(path: &Path) -> Result<String, String> {
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take((marder_html::MAX_BYTES + 1) as u64).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() > marder_html::MAX_BYTES { return Err("Page is too large".into()); }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

struct Picture { width: u32, height: u32, rgba: Vec<u8> }
impl Picture {
    fn decode(bytes: &[u8]) -> Option<Self> {
        let mut reader = ImageReader::new(io::Cursor::new(bytes)).with_guessed_format().ok()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(2048);
        limits.max_image_height = Some(2048);
        limits.max_alloc = Some(32 * 1024 * 1024);
        reader.limits(limits);
        let image = reader.decode().ok()?.to_rgba8();
        Some(Self { width: image.width(), height: image.height(), rgba: image.into_raw() })
    }
}

fn image_sources(nodes: &[Node], out: &mut Vec<String>) {
    for node in nodes {
        if out.len() >= 8 { return; }
        if let Node::Element { image, children, .. } = node {
            if let Some(info) = image {
                if !out.contains(&info.src) { out.push(info.src.clone()); }
            }
            image_sources(children, out);
        }
    }
}

struct Page {
    doc: Document, address: String, home: bool,
    images: HashMap<String, Picture>, dimensions: HashMap<String, (u32, u32)>,
}
impl Page {
    fn new(html: &str, address: String, home: bool) -> Result<Self, String> {
        let mut doc = marder_html::parse(html).map_err(|e| format!("HTML limit: {e:?}"))?;
        let base = https(&address).ok();
        let mut loaded = 0;
        let mut total = 0;
        let mut sheets = Vec::new();
        for source in doc.styles.drain(..) {
            let css = match source {
                StyleSource::Inline(css) => Some(css),
                StyleSource::Link(link) if loaded < 8 => {
                    loaded += 1;
                    base.as_ref().and_then(|b| b.join(&link).ok())
                        .and_then(|u| fetch_scoped(u.as_str(), base.as_ref(), 65_536).ok())
                        .map(|(css, _)| css)
                }
                _ => None,
            };
            if let Some(css) = css {
                if total + css.len() <= 65_536 {
                    total += css.len();
                    sheets.push(StyleSource::Inline(css));
                }
            }
        }
        doc.styles = sheets;
        let mut sources = Vec::new();
        image_sources(&doc.children, &mut sources);
        let mut images = HashMap::new();
        let mut dimensions = HashMap::new();
        let mut decoded_bytes = 0usize;
        for src in sources {
            let bytes = if src == "marder:logo" { Some(LOGO.to_vec()) }
                else { base.as_ref().and_then(|b| b.join(&src).ok())
                    .and_then(|u| fetch_bytes(u.as_str(), base.as_ref(), 4 * 1024 * 1024).ok())
                    .map(|(bytes, _)| bytes) };
            if let Some(pic) = bytes.as_deref().and_then(Picture::decode) {
                if decoded_bytes + pic.rgba.len() > 8 * 1024 * 1024 { continue; }
                decoded_bytes += pic.rgba.len();
                dimensions.insert(src.clone(), (pic.width, pic.height));
                images.insert(src, pic);
            }
        }
        Ok(Self { doc, address, home, images, dimensions })
    }
    fn home() -> Self { Self::new(HOME, "marder:home".into(), true).unwrap() }
    fn error(address: &str) -> Self {
        Self::new("<img src='marder:logo' width='64' alt='Marder'><h1>Seite nicht erreichbar</h1><p>Die HTTPS-Verbindung konnte nicht hergestellt werden.</p><p><a href='marder:home'>Zur Startseite</a></p>",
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
    let hour = Local::now().hour();
    let bytes = if (6..17).contains(&hour) { DAY } else if (17..21).contains(&hour) { EVENING } else { NIGHT };
    let mut pixels = vec![0x251a2b; width * height];
    if let Ok(reader) = ImageReader::new(io::Cursor::new(bytes)).with_guessed_format() {
        if let Ok(img) = reader.decode() {
            let (iw, ih) = (img.width() as usize, img.height() as usize);
            let scale = (width as f64 / iw as f64).max(height as f64 / ih as f64);
            let (ox, oy) = ((iw as f64 * scale - width as f64) / 2.0, (ih as f64 * scale - height as f64) / 2.0);
            let rgb = img.to_rgb8();
            for y in 0..height { for x in 0..width {
                let sx = (((x as f64 + ox) / scale) as usize).min(iw - 1);
                let sy = (((y as f64 + oy) / scale) as usize).min(ih - 1);
                let p = rgb.get_pixel(sx as u32, sy as u32).0;
                pixels[y * width + x] = ((p[0] as u32) << 16) | ((p[1] as u32) << 8) | p[2] as u32;
            }}
        }
    }
    pixels
}

struct Scene { width: usize, height: usize, bg: Vec<u32>, pixels: Vec<u32>, layout: Layout, scroll: f32 }
impl Scene {
    fn new(width: usize, height: usize) -> Self {
        let bg = background(width, height);
        Self { width, height, pixels: bg.clone(), bg, layout: Layout::default(), scroll: 0.0 }
    }
    fn draw(&mut self, browser: &mut Browser, font: &Typeface) {
        let page = browser.tab().entry().page.clone();
        self.scroll = browser.tab().entry().scroll;
        if page.home { self.pixels.copy_from_slice(&self.bg); }
        else { self.pixels.fill(0x291e30); }
        let w = self.width as i32;
        let h = self.height as i32;
        let margin = 32.min(w / 12).max(8);
        let panel_x = margin;
        let panel_w = if page.home { (w - margin * 2).min(480) } else { w - margin * 2 };
        self.layout = layout_with_images(&page.doc, (panel_w - 48).max(40) as f32, font, &page.dimensions);
        let hero = if page.home { 185 } else { 20 };
        let total = hero as f32 + self.layout.height + 64.0;
        self.scroll = self.scroll.clamp(0.0, (total - (h - CHROME) as f32).max(0.0));
        browser.tab_mut().entry_mut().scroll = self.scroll;
        let top = CHROME - self.scroll as i32;
        let mut c = Canvas { pixels: &mut self.pixels, width: self.width, height: self.height, clip_top: CHROME, clip_bottom: h };
        c.round_rect(0, CHROME, w, h - CHROME, 0, 0x160e1c, 62);
        if page.home {
            c.round_rect(panel_x, top + 20, panel_w, 150, 25, 0x201424, 192);
            c.text(font, (panel_x + 24) as f32, (top + 36) as f32, 15, "MARDER BROWSER  /  EXPERIMENT", 0xffc46b);
            let greeting = match Local::now().hour() {
                5..=11 => "Guten Morgen", 12..=17 => "Guten Tag", 18..=22 => "Guten Abend", _ => "Gute Nacht",
            };
            c.text(font, (panel_x + 24) as f32, (top + 62) as f32, 34, greeting, 0xfff4e8);
            c.text(font, (panel_x + 24) as f32, (top + 116) as f32, 18, &Local::now().format("%H:%M").to_string(), 0xffc46b);
        }
        let body_y = top + hero;
        c.round_rect(panel_x, body_y, panel_w, (self.layout.height as i32 + 44).max(60), 22, 0x201424, 220);
        for b in &self.layout.boxes {
            let x = panel_x + 24 + b.x.round() as i32;
            let y = body_y + 18 + b.y.round() as i32;
            let width = b.width.round() as i32;
            let height = b.height.round() as i32;
            if let Some(color) = b.background { c.round_rect(x, y, width, height, 0, color, 255); }
            let border = b.border.ceil() as i32;
            if border > 0 && width > 0 && height > 0 {
                for (dx, dy, w, h) in [(0,0,width,border), (0,height-border,width,border),
                    (0,0,border,height), (width-border,0,border,height)] {
                    c.round_rect(x + dx, y + dy, w, h, 0, b.border_color, 255);
                }
            }
        }
        for image in &self.layout.images {
            let Some(picture) = page.images.get(&image.src) else { continue; };
            let x = panel_x + 24 + image.x.round() as i32;
            let y = body_y + 18 + image.y.round() as i32;
            let width = (image.width.round() as i32).max(1);
            let height = (image.height.round() as i32).max(1);
            for dy in 0.max(CHROME - y)..height.min(h - y) {
                for dx in 0.max(-x)..width.min(w - x) {
                    let sx = (dx as u32 * picture.width / width as u32).min(picture.width - 1);
                    let sy = (dy as u32 * picture.height / height as u32).min(picture.height - 1);
                    let i = ((sy * picture.width + sx) * 4) as usize;
                    let p = &picture.rgba[i..i+4];
                    c.pixel(x + dx, y + dy, (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32, p[3]);
                }
            }
        }
        for r in &self.layout.runs {
            let y = body_y as f32 + 18.0 + r.y;
            if y + r.size as f32 * 1.5 < CHROME as f32 || y > h as f32 { continue; }
            c.text_with(font, (panel_x + 24) as f32 + r.x, y, r.size, &r.text, r.color, r.family, r.bold);
        }
        chrome::draw(&mut c, browser, font);
    }
    fn snapshot(&self, path: &Path) -> io::Result<()> {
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
    let args: Vec<String> = env::args().skip(1).collect();
    if let [flag, url] = args.as_slice() {
        if flag == "--check-url" || flag == "--check-file" {
            let (html, address) = if flag == "--check-url" {
                fetch(url)?
            } else {
                (read_file(Path::new(url))?, url.clone())
            };
            let page = Page::new(&html, address, false)?;
            let rendered = layout_with_images(&page.doc, 800.0, &font(), &page.dimensions);
            println!("Page read and laid out: {} runs", rendered.runs.len());
            return Ok(());
        }
    }
    let smoke = args.as_slice() == ["--smoke-window"];
    let page = match args.as_slice() {
        [] => Page::home(),
        [flag] if flag == "--smoke-window" => Page::home(),
        [flag, path] if flag == "--snapshot-css" => {
            let page = Page::new(include_str!("../../example.html"), "marder:css-demo".into(), false)?;
            return snapshot(page, path, false);
        }
        [flag, path] if flag == "--snapshot-browser" => {
            let page = Page::new(include_str!("../../browser-example.html"), "marder:demo".into(), false)?;
            return snapshot(page, path, true);
        }
        [flag, path] if flag == "--file" => Page::new(&read_file(Path::new(path))?, path.clone(), false)?,
        [flag, url] if flag == "--url" => { let (html, address) = fetch(url)?; Page::new(&html, address, false)? },
        [flag, path] if flag == "--snapshot" => {
            return snapshot(Page::home(), path, false);
        }
        _ => return Err("Usage: marder-browser [--file PATH | --url HTTPS_URL | --check-url HTTPS_URL | --snapshot PPM_PATH | --smoke-window]".into()),
    };
    let font = font();
    let mut window = Window::new("Marder Browser · Experiment", 1000, 720, WindowOptions { resize: true, ..WindowOptions::default() })
        .map_err(|e| e.to_string())?;
    window.set_target_fps(30);
    let input = Rc::new(RefCell::new(Vec::new()));
    window.set_input_callback(Box::new(TextInput(input.clone())));
    let mut browser = Browser::new(page);
    let mut clipboard: Option<arboard::Clipboard> = None;
    let mut scene = Scene::new(1000, 720);
    let mut pressed = false;
    let mut dirty = true;
    let started = Instant::now();
    while window.is_open() {
        if smoke && started.elapsed() > Duration::from_secs(2) { break; }
        let changed = browser.poll();
        dirty |= changed;
        let pressed_key = |key| window.is_key_pressed(key, KeyRepeat::No);
        let ctrl = window.is_key_down(Key::LeftCtrl) || window.is_key_down(Key::RightCtrl);
        let alt = window.is_key_down(Key::LeftAlt) || window.is_key_down(Key::RightAlt);
        let typed: String = input.borrow_mut().drain(..).collect();
        if pressed_key(Key::Escape) {
            if browser.editor.focused { browser.editor.focused = false; dirty = true; } else { break; }
        } else if ctrl && pressed_key(Key::L) { browser.focus(); dirty = true; }
        else if ctrl && pressed_key(Key::T) { browser.new_tab(); dirty = true; }
        else if ctrl && pressed_key(Key::W) { browser.close(browser.active); dirty = true; }
        else if ctrl && pressed_key(Key::Tab) { browser.select((browser.active + 1) % browser.tabs.len()); dirty = true; }
        else if (alt && pressed_key(Key::Left)) { browser.history(false); dirty = true; }
        else if (alt && pressed_key(Key::Right)) { browser.history(true); dirty = true; }
        else if pressed_key(Key::F5) || (ctrl && pressed_key(Key::R)) { browser.reload(); dirty = true; }
        else if browser.editor.focused {
            if pressed_key(Key::Enter) || pressed_key(Key::NumPadEnter) {
                let address = browser.editor.value(); browser.navigate(&address, false); dirty = true;
            } else if ctrl && pressed_key(Key::A) { browser.editor.select_all(); dirty = true; }
            else if ctrl && (pressed_key(Key::C) || pressed_key(Key::X)) {
                if browser.editor.selected() {
                    if clipboard.is_none() { clipboard = arboard::Clipboard::new().ok(); }
                    let copied = clipboard.as_mut().is_some_and(|c| c.set_text(browser.editor.selection()).is_ok());
                    if copied && pressed_key(Key::X) { browser.editor.backspace(); }
                    if !copied { browser.notice = "Zwischenablage nicht erreichbar".into(); }
                    dirty = true;
                }
            } else if ctrl && pressed_key(Key::V) {
                if clipboard.is_none() { clipboard = arboard::Clipboard::new().ok(); }
                if let Some(clipboard) = clipboard.as_mut() {
                    if let Ok(value) = clipboard.get_text() { browser.editor.insert(&value); dirty = true; }
                }
            } else if window.is_key_pressed(Key::Backspace, KeyRepeat::Yes) { browser.editor.backspace(); dirty = true; }
            else if window.is_key_pressed(Key::Delete, KeyRepeat::Yes) { browser.editor.delete(); dirty = true; }
            else if window.is_key_pressed(Key::Left, KeyRepeat::Yes) { browser.editor.move_to(-1); dirty = true; }
            else if window.is_key_pressed(Key::Right, KeyRepeat::Yes) { browser.editor.move_to(1); dirty = true; }
            else if pressed_key(Key::Home) { browser.editor.move_to(-2); dirty = true; }
            else if pressed_key(Key::End) { browser.editor.move_to(2); dirty = true; }
            else if !ctrl && !alt && !typed.is_empty() { browser.editor.insert(&typed); dirty = true; }
        }
        let (w, h) = window.get_size();
        if w == 0 || h == 0 || w > 4096 || h > 4096 { window.update(); continue; }
        if (w, h) != (scene.width, scene.height) { scene = Scene::new(w, h); dirty = true; }
        if let Some((_, dy)) = window.get_scroll_wheel() {
            let entry = browser.tab_mut().entry_mut();
            entry.scroll = (entry.scroll - dy * 48.0).max(0.0); dirty = true;
        }
        let down = window.get_mouse_down(MouseButton::Left);
        if down && !pressed {
            if let Some((x, y)) = window.get_mouse_pos(MouseMode::Discard) {
                if chrome::click(&mut browser, x as i32, y as i32, w) { dirty = true; }
                else if !changed && y >= CHROME as f32 {
                    let margin = 32.min(w as i32 / 12).max(8) as f32;
                    let entry = browser.tab().entry();
                    let body_y = CHROME as f32 - entry.scroll + if entry.page.home { 185.0 } else { 20.0 } + 18.0;
                    let link = scene.layout.runs.iter().find(|r| r.href.is_some() && x >= margin + 24.0 + r.x
                        && x <= margin + 24.0 + r.x + font.measure_with(&r.text, r.size, r.family, r.bold)
                        && y >= body_y + r.y && y < body_y + r.y + r.size as f32 * 1.45)
                        .and_then(|r| r.href.clone())
                        .or_else(|| scene.layout.images.iter().find(|r| r.href.is_some() && x >= margin + 24.0 + r.x
                            && x < margin + 24.0 + r.x + r.width && y >= body_y + r.y && y < body_y + r.y + r.height)
                            .and_then(|r| r.href.clone()));
                    if let Some(link) = link { browser.link(&link); dirty = true; }
                }
            }
        }
        pressed = down;
        if dirty { scene.draw(&mut browser, &font); dirty = false; }
        window.update_with_buffer(&scene.pixels, scene.width, scene.height).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() { eprintln!("Marder Browser: {error}"); std::process::exit(1); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn only_https_without_credentials() {
        assert!(https("https://example.org/").is_ok());
        for url in ["http://example.org", "file:///etc/passwd", "https://user@example.org", "javascript:alert(1)"] {
            assert!(https(url).is_err());
        }
    }
    #[test] fn stylesheet_origin_is_checked_before_network_access() {
        let origin = https("https://example.org/page").unwrap();
        assert_eq!(fetch_scoped("https://other.invalid/style.css", Some(&origin), 1024),
            Err("Cross-origin stylesheet blocked".into()));
    }
    #[test] fn home_renders() {
        let mut scene = Scene::new(320, 240);
        scene.draw(&mut Browser::new(Page::home()), &Typeface::fallback());
        assert!(!scene.layout.runs.is_empty());
        assert_eq!(scene.pixels.len(), 320 * 240);
    }
}
