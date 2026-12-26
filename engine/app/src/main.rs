use chrono::{Local, Timelike};
use image::ImageReader;
use marder_html::{Document, StyleSource};
use marder_view::{layout, Canvas, Family, Layout, Typeface};
use minifb::{Key, MouseButton, MouseMode, Window, WindowOptions};
use std::{env, fs, io::{self, Read, Write}, path::Path, time::{Duration, Instant}};
use url::Url;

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
        return Ok((String::from_utf8_lossy(&bytes).into_owned(), url.to_string()));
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

struct Page { doc: Document, address: String, home: bool }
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
        Ok(Self { doc, address, home })
    }
    fn home() -> Self { Self::new(HOME, "marder:home".into(), true).unwrap() }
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
    fn draw(&mut self, page: &Page, font: &Typeface) {
        if page.home { self.pixels.copy_from_slice(&self.bg); }
        else { self.pixels.fill(0x291e30); }
        let w = self.width as i32;
        let h = self.height as i32;
        let margin = 32.min(w / 12).max(8);
        let panel_x = margin;
        let panel_w = if page.home { (w - margin * 2).min(480) } else { w - margin * 2 };
        self.layout = layout(&page.doc, (panel_w - 48).max(40) as f32, font);
        let hero = if page.home { 185 } else { 20 };
        let total = hero as f32 + self.layout.height + 64.0;
        self.scroll = self.scroll.clamp(0.0, (total - (h - 76) as f32).max(0.0));
        let top = 72 - self.scroll as i32;
        let mut c = Canvas { pixels: &mut self.pixels, width: self.width, height: self.height, clip_top: 72, clip_bottom: h };
        c.round_rect(0, 72, w, h - 72, 0, 0x160e1c, 62);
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
        for r in &self.layout.runs {
            let y = body_y as f32 + 18.0 + r.y;
            if y + r.size as f32 * 1.5 < 72.0 || y > h as f32 { continue; }
            c.text_with(font, (panel_x + 24) as f32 + r.x, y, r.size, &r.text, r.color, r.family, r.bold);
        }
        c.clip_top = 0;
        c.round_rect(0, 0, w, 72, 0, 0x201526, 255);
        if let Ok(logo) = image::load_from_memory(LOGO) {
            let icon = logo.resize_exact(42, 42, image::imageops::FilterType::Triangle).to_rgba8();
            for y in 0..42 { for x in 0..42 {
                let p = icon.get_pixel(x, y).0;
                let color = ((p[0] as u32) << 16) | ((p[1] as u32) << 8) | p[2] as u32;
                c.pixel(14 + x as i32, 14 + y as i32, color, p[3]);
            }}
        }
        c.text(font, 66.0, 22.0, 21, "Marder", 0xffe6c6);
        if w > 360 {
            c.round_rect(160, 14, w - 176, 42, 18, 0x49364c, 255);
            let label: String = page.address.chars().take(((w - 200) / 10).max(1) as usize).collect();
            c.text(font, 176.0, 23.0, 17, &label, 0xf2e9e3);
        }
    }
    fn snapshot(&self, path: &Path) -> io::Result<()> {
        let mut file = fs::File::create(path)?;
        write!(file, "P6\n{} {}\n255\n", self.width, self.height)?;
        for &p in &self.pixels { file.write_all(&[(p >> 16) as u8, (p >> 8) as u8, p as u8])?; }
        Ok(())
    }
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
            let rendered = layout(&page.doc, 800.0, &font());
            println!("Page read and laid out: {} runs", rendered.runs.len());
            return Ok(());
        }
    }
    let smoke = args.as_slice() == ["--smoke-window"];
    let mut page = match args.as_slice() {
        [] => Page::home(),
        [flag] if flag == "--smoke-window" => Page::home(),
        [flag, path] if flag == "--snapshot-css" => {
            let mut scene = Scene::new(1000, 720);
            let page = Page::new(include_str!("../../example.html"), "marder:css-demo".into(), false)?;
            scene.draw(&page, &font());
            return scene.snapshot(Path::new(path)).map_err(|e| e.to_string());
        }
        [flag, path] if flag == "--file" => Page::new(&read_file(Path::new(path))?, path.clone(), false)?,
        [flag, url] if flag == "--url" => { let (html, address) = fetch(url)?; Page::new(&html, address, false)? },
        [flag, path] if flag == "--snapshot" => {
            let mut scene = Scene::new(1000, 720);
            scene.draw(&Page::home(), &font());
            return scene.snapshot(Path::new(path)).map_err(|e| e.to_string());
        }
        _ => return Err("Usage: marder-browser [--file PATH | --url HTTPS_URL | --check-url HTTPS_URL | --snapshot PPM_PATH | --smoke-window]".into()),
    };
    let font = font();
    let mut window = Window::new("Marder Browser · Experiment", 1000, 720, WindowOptions { resize: true, ..WindowOptions::default() })
        .map_err(|e| e.to_string())?;
    window.set_target_fps(30);
    let mut scene = Scene::new(1000, 720);
    let mut pressed = false;
    let mut dirty = true;
    let started = Instant::now();
    while window.is_open() && !window.is_key_down(Key::Escape) {
        if smoke && started.elapsed() > Duration::from_secs(2) { break; }
        let (w, h) = window.get_size();
        if w == 0 || h == 0 || w > 4096 || h > 4096 { window.update(); continue; }
        if (w, h) != (scene.width, scene.height) { scene = Scene::new(w, h); dirty = true; }
        if let Some((_, dy)) = window.get_scroll_wheel() { scene.scroll = (scene.scroll - dy * 48.0).max(0.0); dirty = true; }
        let down = window.get_mouse_down(MouseButton::Left);
        if down && !pressed {
            if let Some((x, y)) = window.get_mouse_pos(MouseMode::Discard) {
                let margin = 32.min(w as i32 / 12).max(8) as f32;
                let body_y = 72.0 - scene.scroll + if page.home { 185.0 } else { 20.0 } + 18.0;
                let link = scene.layout.runs.iter().find(|r| r.href.is_some() && x >= margin + 24.0 + r.x
                    && x <= margin + 24.0 + r.x + font.measure_with(&r.text, r.size, r.family, r.bold)
                    && y >= 72.0 && y >= body_y + r.y && y < body_y + r.y + r.size as f32 * 1.45)
                    .and_then(|r| r.href.clone());
                if let Some(link) = link {
                    let target = Url::parse(&page.address).ok().and_then(|base| base.join(&link).ok()).map(|u| u.to_string()).unwrap_or(link);
                    match fetch(&target).and_then(|(html, address)| Page::new(&html, address, false)) {
                        Ok(next) => { page = next; scene.scroll = 0.0; dirty = true; }
                        Err(error) => eprintln!("{error}"),
                    }
                }
            }
        }
        pressed = down;
        if dirty { scene.draw(&page, &font); dirty = false; }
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
        scene.draw(&Page::home(), &Typeface::fallback());
        assert!(!scene.layout.runs.is_empty());
        assert_eq!(scene.pixels.len(), 320 * 240);
    }
}
