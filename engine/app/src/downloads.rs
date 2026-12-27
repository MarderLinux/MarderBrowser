use std::{env, fs, io::{Read, Write}, path::{Path, PathBuf}, sync::{atomic::{AtomicBool, AtomicU64, Ordering}, Condvar, Mutex}, time::{Duration, Instant}};
use url::Url;

/// Letters that nobody sees, some of them turn the order of the others around.
fn hidden(c: char) -> bool { matches!(c, '\u{00ad}' | '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}') }

fn reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end_matches(' ').to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$") { return true; }
    let suffix = stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"));
    suffix.is_some_and(|s| matches!(s, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"))
}

fn safe_name(raw: &str) -> String {
    let name: String = raw.chars().take(100).filter(|c| !c.is_control() && !"<>:\"/\\|?*".contains(*c) && !hidden(*c))
        .scan(0usize, |bytes, c| { *bytes += c.len_utf8(); (*bytes <= 200).then_some(c) }).collect();
    let name = name.trim_matches([' ', '.']);
    if name.is_empty() || reserved_name(name) { "download.bin".into() } else { name.into() }
}
fn header_name(raw: &str) -> String { safe_name(raw.rsplit(['/', '\\']).next().unwrap_or("")) }
pub fn filename(url: &Url) -> String {
    let raw = url.path_segments().and_then(|mut s| s.next_back()).unwrap_or("");
    safe_name(&crate::decode(raw))
}

/// Prefer the UTF-8 extended filename when the server supplies one.
pub fn suggested_name(response: &ureq::Response, url: &Url) -> String {
    let Some(header) = response.header("Content-Disposition").filter(|h| h.len() <= 4096) else { return filename(url); };
    let mut parts = Vec::new();
    let (mut part, mut quoted, mut escaped) = (String::new(), false, false);
    for c in header.chars() {
        if escaped { part.push(c); escaped = false; }
        else if quoted && c == '\\' { escaped = true; }
        else if c == '"' { quoted = !quoted; }
        else if c == ';' && !quoted { parts.push(std::mem::take(&mut part)); }
        else { part.push(c); }
    }
    if quoted || escaped { return filename(url); }
    parts.push(part);
    let value = |key: &str| parts.iter().skip(1).filter_map(|p| p.split_once('='))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case(key)).map(|(_, v)| v.trim());
    if let Some(ext) = value("filename*") {
        if let Some((charset, rest)) = ext.split_once('\'') {
            if charset.eq_ignore_ascii_case("utf-8") {
                if let Some((_, encoded)) = rest.split_once('\'') {
                    let bytes = encoded.as_bytes();
                    let valid = bytes.iter().enumerate().all(|(i, b)| *b != b'%' ||
                        (bytes.get(i + 1).is_some_and(u8::is_ascii_hexdigit) && bytes.get(i + 2).is_some_and(u8::is_ascii_hexdigit)));
                    let decoded = crate::decode(encoded);
                    if valid && !decoded.is_empty() && !decoded.contains('\u{fffd}') { return header_name(&decoded); }
                }
            }
        }
    }
    value("filename").filter(|v| !v.is_empty()).map(header_name).unwrap_or_else(|| filename(url))
}

fn folder() -> Option<PathBuf> {
    if cfg!(windows) { env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Downloads")) }
    else { env::var_os("XDG_DOWNLOAD_DIR").map(PathBuf::from).filter(|p| p.is_absolute())
        .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join("Downloads"))) }
}

const MAX_FILE: u64 = 4 * 1024 * 1024 * 1024;
fn deadline() -> Instant { Instant::now() + Duration::from_secs(3600) }

#[derive(Default)]
pub struct Transfer {
    cancelled: AtomicBool,
    bytes: AtomicU64,
    paused: Mutex<bool>,
    wake: Condvar,
}

impl Transfer {
    pub fn cancel(&self) {
        let _guard = self.paused.lock();
        self.cancelled.store(true, Ordering::Relaxed);
        self.wake.notify_all();
    }
    pub fn cancelled(&self) -> bool { self.cancelled.load(Ordering::Relaxed) }
    pub fn bytes(&self) -> u64 { self.bytes.load(Ordering::Relaxed) }
    pub fn paused(&self) -> bool { self.paused.lock().is_ok_and(|p| *p) }
    pub fn toggle_pause(&self) {
        if let Ok(mut paused) = self.paused.lock() {
            if !self.cancelled() { *paused = !*paused; }
            self.wake.notify_all();
        }
    }
    fn ready(&self) -> bool {
        let Ok(paused) = self.paused.lock() else { return false; };
        self.wake.wait_while(paused, |p| *p && !self.cancelled()).is_ok() && !self.cancelled()
    }
}

fn copy_file(mut input: impl Read, mut output: impl Write, transfer: &Transfer, limit: u64, deadline: Instant) -> Result<(), &'static str> {
    let mut buffer = [0; 64 * 1024];
    let mut written = transfer.bytes();
    loop {
        if !transfer.ready() { return Err("Download abgebrochen"); }
        if Instant::now() >= deadline { return Err("Der Download wurde unterbrochen"); }
        let n = input.read(&mut buffer).map_err(|_| "Der Download wurde unterbrochen")?;
        if !transfer.ready() { return Err("Download abgebrochen"); }
        if n == 0 { return Ok(()); }
        written = written.checked_add(n as u64).filter(|n| *n <= limit).ok_or("Die Datei ist zu groß")?;
        output.write_all(&buffer[..n]).map_err(|_| "Die Datei konnte nicht gespeichert werden")?;
        transfer.bytes.store(written, Ordering::Relaxed);
    }
}

fn strong_tag(value: &str) -> bool {
    value.len() >= 2 && value.starts_with('"') && value.ends_with('"') &&
        value[1..value.len()-1].bytes().all(|b| b >= 0x21 && b != b'"' && b != 0x7f)
}

fn valid_range(range: &str, offset: u64, total: u64) -> bool {
    offset > 0 && offset < total && range == format!("bytes {offset}-{}/{total}", total - 1)
}

pub(super) fn resume(agent: &ureq::Agent, url: &Url, offset: u64, total: u64, tag: &str) -> Result<ureq::Response, &'static str> {
    if !strong_tag(tag) || offset == 0 || offset >= total { return Err("Der Download wurde unterbrochen"); }
    let mut request = agent.get(url.as_str())
        .set("Accept-Encoding", "identity").set("Range", &format!("bytes={offset}-")).set("If-Range", tag);
    if let Some(cookie) = crate::cookie_jar().lock().ok().and_then(|mut j| j.header(url)) {
        request = request.set("Cookie", &cookie);
    }
    let response = request.call().map_err(|_| "Der Download wurde unterbrochen")?;
    let identity = response.header("Content-Encoding").is_none_or(|v| v.eq_ignore_ascii_case("identity"));
    if response.status() != 206 || response.header("ETag") != Some(tag) || !identity ||
        !response.header("Content-Range").is_some_and(|r| valid_range(r, offset, total)) ||
        response.header("Content-Length").is_some_and(|v| v.parse::<u64>().ok() != Some(total - offset)) {
        return Err("Der Server kann den Download nicht fortsetzen");
    }
    Ok(response)
}

pub fn save(address: &str, name: &str, transfer: &Transfer) -> Result<String, String> {
    let folder = folder().filter(|p| p.is_dir()).ok_or("Der Ordner Downloads fehlt")?;
    save_to(address, name, &folder, transfer)
}

fn copy_new(part: &Path, path: &Path, transfer: &Transfer) -> std::io::Result<()> {
    let mut input = fs::File::open(part)?;
    let mut output = fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    let result = (|| {
        let mut buffer = [0; 64 * 1024];
        loop {
            if !transfer.ready() { return Err(std::io::Error::other("Download abgebrochen")); }
            let n = input.read(&mut buffer)?;
            if n == 0 { return output.flush(); }
            output.write_all(&buffer[..n])?;
        }
    })();
    drop(output);
    if result.is_err() { let _ = fs::remove_file(path); }
    result
}

fn publish(part: &Path, path: &Path, transfer: &Transfer) -> std::io::Result<()> {
    fs::hard_link(part, path).or_else(|_| copy_new(part, path, transfer))
}

pub(super) fn save_to(address: &str, name: &str, folder: &Path, transfer: &Transfer) -> Result<String, String> {
    save_to_using(address, name, folder, transfer, crate::file_agent())
}
pub(super) fn save_to_using(address: &str, name: &str, folder: &Path, transfer: &Transfer, files: &ureq::Agent) -> Result<String, String> {
    if transfer.cancelled() { return Err("Download abgebrochen".into()); }
    let url = crate::https(address)?;
    if safe_name(name) != name { return Err("Ungültiger Dateiname".into()); }
    if !folder.is_dir() { return Err("Der Ordner Downloads fehlt".into()); }
    let deadline = deadline();
    let (response, from) = crate::open_with_file_agent(url.as_str(), crate::Want::File, deadline, Some(files)).map_err(|_| "Der Server antwortet nicht")?;
    if filename(&url) != name && suggested_name(&response, &from) != name { return Err("Ungültiger Dateiname".into()); }
    if response.status() >= 400 { return Err(format!("Der Server meldet Fehler {}", response.status())); }
    if response.status() == 206 { return Err("Der Server hat nur einen Teil der Datei geschickt".into()); }
    let identity = response.header("Content-Encoding").is_none_or(|v| v.eq_ignore_ascii_case("identity"));
    let total = identity.then(|| response.header("Content-Length").and_then(|v| v.parse::<u64>().ok())).flatten();
    if total.is_some_and(|n| n > MAX_FILE) { return Err("Die Datei ist zu groß".into()); }
    let tag = response.header("ETag").filter(|v| strong_tag(v)).map(str::to_owned);
    let (path, part) = (folder.join(name), folder.join(format!("{name}.part")));
    if path.exists() { return Err("Die Datei gibt es schon".into()); }
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&part)
        .map_err(|_| "Die Teildatei konnte nicht angelegt werden")?;
    let copied = (|| {
        let first = copy_file(response.into_reader(), &mut file, transfer, total.unwrap_or(MAX_FILE), deadline);
        let offset = transfer.bytes();
        let incomplete = total.is_some_and(|n| offset < n);
        if first.is_ok() && !incomplete { return Ok(()); }
        if transfer.cancelled() { return Err("Download abgebrochen"); }
        if first.is_err_and(|e| e != "Der Download wurde unterbrochen") { return first; }
        let (Some(total), Some(tag)) = (total, tag.as_deref()) else { return Err("Der Download wurde unterbrochen"); };
        if Instant::now() >= deadline { return Err("Der Download wurde unterbrochen"); }
        let response = resume(files, &from, offset, total, tag)?;
        copy_file(response.into_reader(), &mut file, transfer, total, deadline)?;
        if transfer.bytes() != total { return Err("Der Download wurde unterbrochen"); }
        Ok(())
    })();
    drop(file);
    let done = match copied {
        Ok(()) if transfer.cancelled() => Err("Download abgebrochen"),
        Ok(()) => publish(&part, &path, transfer).map_err(|_| if transfer.cancelled() { "Download abgebrochen" } else { "Die Datei konnte nicht gespeichert werden" }),
        Err(error) => Err(error),
    };
    let _ = fs::remove_file(&part);
    if let Err(e) = done { return Err(e.into()); }
    Ok(match from.host_str() { Some(host) if from.host_str() != url.host_str() => format!("{name} (von {host})"), _ => name.into() })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn disposition_names_are_decoded_and_sanitized() {
        let url = Url::parse("https://example.org/download?id=1").unwrap();
        for (disposition, expected) in [
            ("attachment; filename=plain.pdf; filename*=UTF-8''R%C3%A9sum%C3%A9.pdf", "Résumé.pdf"),
            ("attachment; filename=plain.pdf; filename*=UTF-8''bad%ZZ", "plain.pdf"),
            ("attachment; filename=plain.pdf; filename*=ISO-8859-1''other", "plain.pdf"),
            ("attachment; filename=\"a;b.pdf\"", "a;b.pdf"),
            ("attachment; filename=\"../../CON.txt\"", "download.bin"),
            ("attachment; filename*=UTF-8''..%2Fsafe%E2%80%AE.txt", "safe.txt"),
            ("attachment; filename=\"unterminated", "download"),
        ] {
            let raw = format!("HTTP/1.1 200 OK\r\nContent-Disposition: {disposition}\r\n\r\n");
            let response: ureq::Response = raw.parse().unwrap();
            assert_eq!(suggested_name(&response, &url), expected, "{disposition}");
        }
        assert!(safe_name(&"界".repeat(100)).len() <= 200);
    }
    #[test] fn expired_downloads_do_not_write() {
        let transfer = Transfer::default();
        let mut output = Vec::new();
        assert_eq!(copy_file(&b"data"[..], &mut output, &transfer, 4, Instant::now()),
            Err("Der Download wurde unterbrochen"));
        assert!(output.is_empty());
    }
    #[test] fn windows_device_names_and_hidden_controls_are_safe() {
        for name in ["CON.txt", "con .txt", "COM¹.log", "LPT³.txt", "CONIN$.txt", "CONOUT$.txt", "CLOCK$.txt"] {
            assert!(reserved_name(name), "{name}");
            let url = Url::parse(&format!("https://example.org/{name}")).unwrap();
            assert_eq!(filename(&url), "download.bin");
        }
        for name in ["COM12.txt", "LPT9notes.txt", "console.txt"] { assert!(!reserved_name(name)); }
        let url = Url::parse("https://example.org/report%E2%80%A8%E2%80%AEtxt.exe").unwrap();
        assert_eq!(filename(&url), "reporttxt.exe");
    }
    #[test] fn publishing_never_replaces_an_existing_file() {
        struct Folder(PathBuf);
        impl Drop for Folder {
            fn drop(&mut self) {
                for name in ["file.part", "file", "copy"] { let _ = fs::remove_file(self.0.join(name)); }
                let _ = fs::remove_dir(&self.0);
            }
        }
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(".download-test-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let folder = Folder(folder);
        let (part, file, copy) = (folder.0.join("file.part"), folder.0.join("file"), folder.0.join("copy"));
        fs::write(&part, b"new").unwrap();
        fs::write(&file, b"existing").unwrap();
        let transfer = Transfer::default();
        assert!(publish(&part, &file, &transfer).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"existing");
        copy_new(&part, &copy, &transfer).unwrap();
        assert_eq!(fs::read(&copy).unwrap(), b"new");
        fs::remove_file(&copy).unwrap();
        transfer.cancel();
        assert!(copy_new(&part, &copy, &transfer).is_err());
        assert!(!copy.exists());
        assert_eq!(fs::read(&part).unwrap(), b"new");
    }
    #[test] fn paused_copies_wake_on_resume_and_cancel() {
        use std::{sync::{mpsc, Arc}, time::Duration};
        for cancel in [false, true] {
            let transfer = Arc::new(Transfer::default());
            transfer.toggle_pause();
            let worker = transfer.clone();
            let (done, result) = mpsc::channel();
            let thread = std::thread::spawn(move || {
                let mut output = Vec::new();
                let copied = copy_file(&b"data"[..], &mut output, &worker, 4, deadline());
                done.send((copied, output)).unwrap();
            });
            assert!(result.recv_timeout(Duration::from_millis(30)).is_err());
            assert_eq!(transfer.bytes(), 0);
            if cancel { transfer.cancel(); } else { transfer.toggle_pause(); }
            let (copied, output) = result.recv_timeout(Duration::from_secs(5)).unwrap();
            if cancel { assert_eq!(copied, Err("Download abgebrochen")); assert!(output.is_empty()); }
            else { assert!(copied.is_ok()); assert_eq!(output, b"data"); }
            thread.join().unwrap();
        }
    }
    #[test] fn resume_requires_a_strong_tag_and_the_exact_remaining_range() {
        assert!(strong_tag("\"version-1\""));
        for tag in ["", "W/\"version-1\"", "\"bad\nvalue\"", "plain"] { assert!(!strong_tag(tag)); }
        assert!(valid_range("bytes 5-9/10", 5, 10));
        for range in ["bytes 0-9/10", "bytes 5-8/10", "bytes 5-9/11", "bytes */10"] {
            assert!(!valid_range(range, 5, 10));
        }
        assert!(!valid_range("bytes 0-9/10", 0, 10));
    }
    #[test] fn interrupted_copy_can_continue_at_the_recorded_offset() {
        struct Interrupted;
        impl Read for Interrupted {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("connection lost"))
            }
        }
        let transfer = Transfer::default();
        let mut output = Vec::new();
        assert_eq!(copy_file((&b"hello"[..]).chain(Interrupted), &mut output, &transfer, 10, deadline()),
            Err("Der Download wurde unterbrochen"));
        assert_eq!(transfer.bytes(), 5);
        assert!(copy_file(&b"world"[..], &mut output, &transfer, 10, deadline()).is_ok());
        assert_eq!(output, b"helloworld");
        assert_eq!(transfer.bytes(), 10);
    }
    #[test] fn copying_reports_progress_and_enforces_the_limit() {
        let transfer = Transfer::default();
        let mut output = Vec::new();
        assert!(copy_file(&b"hello"[..], &mut output, &transfer, 5, deadline()).is_ok());
        assert_eq!(output, b"hello");
        assert_eq!(transfer.bytes(), 5);
        assert!(copy_file(&b"hello"[..], Vec::new(), &Transfer::default(), 4, deadline()).is_err());
    }
    #[test] fn cancelled_copies_write_nothing() {
        let transfer = Transfer::default();
        transfer.cancel();
        let mut output = Vec::new();
        assert_eq!(copy_file(&b"hello"[..], &mut output, &transfer, 10, deadline()), Err("Download abgebrochen"));
        assert!(output.is_empty());
        assert_eq!(transfer.bytes(), 0);
    }
    #[test] fn names_cannot_escape_the_download_folder() {
        assert_eq!(filename(&Url::parse("https://example.org/a%2Fb.txt").unwrap()), "ab.txt");
        assert_eq!(filename(&Url::parse("https://example.org/CON.txt").unwrap()), "download.bin");
        assert_eq!(filename(&Url::parse("https://example.org/a%E2%80%AEfdp.exe").unwrap()), "afdp.exe");
        assert_eq!(filename(&Url::parse("https://example.org/").unwrap()), "download.bin");
    }
}
