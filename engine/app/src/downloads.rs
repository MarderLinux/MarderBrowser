use std::{env, fs, io::{Read, Write}, path::{Path, PathBuf}, sync::atomic::{AtomicBool, AtomicU64, Ordering}};
use url::Url;

/// Letters that nobody sees, some of them turn the order of the others around.
fn hidden(c: char) -> bool { matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}') }

pub fn filename(url: &Url) -> String {
    let raw = url.path_segments().and_then(|mut s| s.next_back()).unwrap_or("");
    let decoded = crate::decode(raw);
    let name: String = decoded.chars().take(100).filter(|c| !c.is_control() && !"<>:\"/\\|?*".contains(*c) && !hidden(*c)).collect();
    let name = name.trim_matches([' ', '.']);
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") ||
        (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && matches!(stem.as_bytes()[3], b'1'..=b'9'));
    if name.is_empty() || reserved { "download.bin".into() } else { name.into() }
}

fn folder() -> Option<PathBuf> {
    if cfg!(windows) { env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Downloads")) }
    else { env::var_os("XDG_DOWNLOAD_DIR").map(PathBuf::from).filter(|p| p.is_absolute())
        .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join("Downloads"))) }
}

const MAX_FILE: u64 = 4 * 1024 * 1024 * 1024;

#[derive(Default)]
pub struct Transfer {
    cancelled: AtomicBool,
    bytes: AtomicU64,
}

impl Transfer {
    pub fn cancel(&self) { self.cancelled.store(true, Ordering::Relaxed); }
    pub fn cancelled(&self) -> bool { self.cancelled.load(Ordering::Relaxed) }
    pub fn bytes(&self) -> u64 { self.bytes.load(Ordering::Relaxed) }
}

fn copy_file(mut input: impl Read, mut output: impl Write, transfer: &Transfer, limit: u64) -> Result<(), &'static str> {
    let mut buffer = [0; 64 * 1024];
    let mut written = 0u64;
    loop {
        if transfer.cancelled() { return Err("Download abgebrochen"); }
        let n = input.read(&mut buffer).map_err(|_| "Der Download wurde unterbrochen")?;
        if transfer.cancelled() { return Err("Download abgebrochen"); }
        if n == 0 { return Ok(()); }
        written = written.checked_add(n as u64).filter(|n| *n <= limit).ok_or("Die Datei ist zu groß")?;
        output.write_all(&buffer[..n]).map_err(|_| "Die Datei konnte nicht gespeichert werden")?;
        transfer.bytes.store(written, Ordering::Relaxed);
    }
}

pub fn save(address: &str, name: &str, transfer: &Transfer) -> Result<String, String> {
    let folder = folder().filter(|p| p.is_dir()).ok_or("Der Ordner Downloads fehlt")?;
    save_to(address, name, &folder, transfer)
}

pub(super) fn save_to(address: &str, name: &str, folder: &Path, transfer: &Transfer) -> Result<String, String> {
    if transfer.cancelled() { return Err("Download abgebrochen".into()); }
    let url = crate::https(address)?;
    if filename(&url) != name { return Err("Ungültiger Dateiname".into()); }
    if !folder.is_dir() { return Err("Der Ordner Downloads fehlt".into()); }
    let (response, from) = crate::open(url.as_str(), crate::Want::File, std::time::Instant::now() + std::time::Duration::from_secs(3600)).map_err(|_| "Der Server antwortet nicht")?;
    if response.status() >= 400 { return Err(format!("Der Server meldet Fehler {}", response.status())); }
    let (path, part) = (folder.join(name), folder.join(format!("{name}.part")));
    let create = |path: &Path| fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(|_| "Die Datei gibt es schon");
    // The empty file keeps the name free until the download is complete
    create(&path)?;
    let mut file = match create(&part) { Ok(file) => file, Err(e) => { let _ = fs::remove_file(&path); return Err(e.into()); } };
    let copied = copy_file(response.into_reader(), &mut file, transfer, MAX_FILE);
    drop(file);
    let done = match copied {
        Ok(()) if transfer.cancelled() => Err("Download abgebrochen"),
        Ok(()) => fs::rename(&part, &path).map_err(|_| "Die Datei konnte nicht gespeichert werden"),
        Err(error) => Err(error),
    };
    if let Err(e) = done { let _ = fs::remove_file(&part); let _ = fs::remove_file(&path); return Err(e.into()); }
    Ok(match from.host_str() { Some(host) if from.host_str() != url.host_str() => format!("{name} (von {host})"), _ => name.into() })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn copying_reports_progress_and_enforces_the_limit() {
        let transfer = Transfer::default();
        let mut output = Vec::new();
        assert!(copy_file(&b"hello"[..], &mut output, &transfer, 5).is_ok());
        assert_eq!(output, b"hello");
        assert_eq!(transfer.bytes(), 5);
        assert!(copy_file(&b"hello"[..], Vec::new(), &Transfer::default(), 4).is_err());
    }
    #[test] fn cancelled_copies_write_nothing() {
        let transfer = Transfer::default();
        transfer.cancel();
        let mut output = Vec::new();
        assert_eq!(copy_file(&b"hello"[..], &mut output, &transfer, 10), Err("Download abgebrochen"));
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
