use crate::{browser::Browser, Canvas, Typeface, LOGO, CHROME};

fn tab_width(width: usize, count: usize) -> i32 {
    ((width as i32 - 60) / count.max(1) as i32).clamp(12, 210)
}

pub fn draw(c: &mut Canvas<'_>, browser: &Browser, font: &Typeface) {
    let w = c.width as i32;
    c.clip_top = 0;
    c.round_rect(0, 0, w, CHROME, 0, 0x201526, 255);
    c.round_rect(0, 36, w, 1, 0, 0x59405a, 255);
    let tw = tab_width(c.width, browser.tabs.len());
    for (i, tab) in browser.tabs.iter().enumerate() {
        let x = 10 + i as i32 * tw;
        if x >= w - 35 { break; }
        let width = tw.min(w - 35 - x);
        c.round_rect(x, 5, width - 3, 29, 9, if i == browser.active { 0x59405a } else { 0x322338 }, 255);
        let title: String = tab.entry().page.title().chars().take(((width - 34) / 8).max(1) as usize).collect();
        c.text(font, (x + 9) as f32, 10.0, 15, &title, 0xf6e8d8);
        if browser.tabs.len() > 1 { c.text(font, (x + width - 20) as f32, 10.0, 15, "×", 0xffc46b); }
    }
    let plus = 10 + browser.tabs.len() as i32 * tw;
    if plus < w - 25 { c.text(font, plus as f32 + 4.0, 8.0, 21, "+", 0xffc46b); }
    if let Ok(logo) = image::load_from_memory(LOGO) {
        let icon = logo.resize_exact(36, 36, image::imageops::FilterType::Triangle).to_rgba8();
        for y in 0..36 { for x in 0..36 {
            let p = icon.get_pixel(x, y).0;
            c.pixel(12 + x as i32, 56 + y as i32, (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32, p[3]);
        }}
    }
    for (x, label, enabled) in [(56, "‹", browser.tab().can_back()), (96, "›", browser.tab().can_forward())] {
        c.round_rect(x, 56, 34, 36, 12, 0x49364c, 255);
        c.text(font, (x + 9) as f32, 58.0, 22, label, if enabled { 0xffc46b } else { 0x887586 });
    }
    c.round_rect(136, 56, 34, 36, 12, 0x49364c, 255);
    if browser.loading() {
        c.text(font, 145.0, 60.0, 23, "×", 0xffc46b);
    } else {
      for dy in -9i32..=9 { for dx in -9i32..=9 {
        let d = dx * dx + dy * dy;
        if (42..=75).contains(&d) && !(dx > 0 && dy < -3) {
            c.pixel(153 + dx, 74 + dy, 0xffc46b, 255);
        }
    }}
      for row in 0..5 { for col in 0..=row {
        c.pixel(155 + col, 65 + row, 0xffc46b, 255);
      }}
    }
    if w > 200 {
        let shield_space = if w >= 340 { 70 } else { 0 };
        c.round_rect(180, 53, w - 192 - shield_space, 42, 18, if browser.editor.focused { 0x765573 } else { 0x49364c }, 255);
        let address_focused = browser.editor.focused && browser.form_edit.is_none();
    let value = if address_focused { browser.editor.value() } else { browser.tab().entry().address().to_owned() };
        let max = (w - 216 - shield_space).max(10) as f32;
        let fits = |text: &str| font.measure(text, 17) <= max;
        let shown = if address_focused { tail(&value, fits) } else { address_line(&value, fits) };
        let skipped = value.chars().count().saturating_sub(shown.chars().count());
        if address_focused && browser.editor.selected() {
            c.round_rect(192, 61, (font.measure(&shown, 17) as i32 + 2).min(max as i32), 27, 4, 0x996c8d, 255);
        }
        c.text(font, 194.0, 64.0, 17, &shown, 0xf6e8d8);
        if address_focused {
            let before = browser.editor.before_caret();
            let visible: String = before.chars().skip(skipped).collect();
            let x = 194 + font.measure(&visible, 17).min(max) as i32;
            c.round_rect(x, 63, 2, 24, 0, 0xffc46b, 255);
        }
    }
    if w >= 340 {
        let (enabled, count) = browser.shield().unwrap_or((false, 0));
        let x = w - 70;
        c.round_rect(x, 53, 60, 42, 14, 0x49364c, 255);
        let color = if enabled { 0x91d5ab } else { 0x887586 };
        for dy in 0..18 {
            let half = if dy < 10 { 7 } else { 17 - dy };
            for dx in -half..=half { c.pixel(x + 13 + dx, 65 + dy, color, 255); }
        }
        c.text(font, (x + 25) as f32, 65.0, 15, &count.to_string(), color);
    }
    let download = browser.download_status();
    if download.is_some() {
        c.round_rect(8, 96, 78, 16, 5, 0x59405a, 255);
        c.round_rect(92, 96, 78, 16, 5, 0x59405a, 255);
        c.text(font, 15.0, 96.0, 12, if browser.download_paused() { "Weiter" } else { "Pause" }, 0xffc46b);
        c.text(font, 99.0, 96.0, 12, "Abbrechen", 0xffc46b);
    }
    let message = if let Some(status) = &download { status.as_str() }
        else if !browser.notice.is_empty() { browser.notice.as_str() }
        else if browser.tab().pending.is_some() { "Seite wird geladen …" } else { "" };
    if !message.is_empty() { c.text(font, 184.0, 96.0, 12, message, 0xffc46b); }
    if browser.tab().pending.is_some() {
        let span = (w / 4).max(10);
        let x = (chrono::Local::now().timestamp_millis().rem_euclid(1600) as i32 * (w + span) / 1600) - span;
        c.round_rect(x, CHROME - 3, span, 3, 0, 0xffc46b, 255);
    }
}

pub fn click(browser: &mut Browser, x: i32, y: i32, width: usize) -> bool {
    if y >= CHROME { return false; }
    if (96..CHROME).contains(&y) && browser.download_status().is_some() {
        if (8..86).contains(&x) { browser.pause_download(); return true; }
        if (92..170).contains(&x) { browser.cancel_download(); return true; }
    }
    if y < 36 {
        let tw = tab_width(width, browser.tabs.len());
        if x >= 10 {
            let index = ((x - 10) / tw) as usize;
            if index < browser.tabs.len() {
                if x - (10 + index as i32 * tw) >= tw - 23 && browser.tabs.len() > 1 { browser.close(index); }
                else { browser.select(index); }
            } else if index == browser.tabs.len() { browser.new_tab(); }
        }
    } else if (50..100).contains(&y) {
        match x {
            56..=89 => browser.history(false),
            96..=129 => browser.history(true),
            136..=169 => { if !browser.stop_loading() { browser.reload(); } },
            _ if width >= 340 && x >= width as i32 - 70 => browser.toggle_shield(),
            180.. => browser.focus(),
            _ => {}
        }
    }
    true
}

/// As much of the end of a text as fits.
fn tail(text: &str, fits: impl Fn(&str) -> bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let part = |from: usize| chars[from..].iter().collect::<String>();
    let (mut low, mut high) = (0, chars.len());
    while low < high {
        let middle = (low + high) / 2;
        if fits(&part(middle)) { high = middle; } else { low = middle + 1; }
    }
    part(low)
}

/// The beginning of an address. A server name that is too long loses its own beginning,
/// so nobody can hide who owns the page.
fn address_line(address: &str, fits: impl Fn(&str) -> bool) -> String {
    if fits(address) { return address.to_owned(); }
    let from = address.find("://").map_or(0, |i| i + 3);
    let host = address[from..].find('/').map_or(address.len(), |i| from + i);
    let cut = |end: usize| format!("{}...", &address[..end]);
    if !fits(&cut(host)) { return tail(&address[from..host], fits); }
    let ends: Vec<usize> = address[host..].char_indices().map(|(i, c)| host + i + c.len_utf8()).collect();
    let n = ends.partition_point(|&end| fits(&cut(end)));
    cut(n.checked_sub(1).map_or(host, |i| ends[i]))
}

#[cfg(test)]
mod address_tests {
    use super::*;
    #[test] fn a_long_address_shows_its_server() {
        let fits = |text: &str| text.chars().count() <= 30;
        assert_eq!(address_line("https://example.org/a", fits), "https://example.org/a");
        assert_eq!(address_line("https://evil.example/aaaaaaaaaaaaaaaaaaaa/https://www.bank.example/login", fits), "https://evil.example/aaaaaa...");
        assert_eq!(address_line("https://www.bank.example.aaaaaaaaaaaaaaaaaaaaaaaa.evil.example/login", fits), "aaaaaaaaaaaaaaaaa.evil.example");
        assert_eq!(tail("0123456789", |t| t.len() <= 4), "6789");
        assert_eq!(tail("", |_| true), "");
    }
}
