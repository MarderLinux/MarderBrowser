use std::{env, fs, io::Read, path::{Path, PathBuf}};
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

pub fn save(address: &str, name: &str) -> Result<String, String> {
    let folder = folder().filter(|p| p.is_dir()).ok_or("Der Ordner Downloads fehlt")?;
    save_to(address, name, &folder)
}

pub(super) fn save_to(address: &str, name: &str, folder: &Path) -> Result<String, String> {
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
    let copied = std::io::copy(&mut response.into_reader().take(MAX_FILE + 1), &mut file);
    drop(file);
    let done = match copied {
        Ok(n) if n > MAX_FILE => Err("Die Datei ist zu groß"),
        Ok(_) => fs::rename(&part, &path).map_err(|_| "Die Datei konnte nicht gespeichert werden"),
        Err(_) => Err("Der Download wurde unterbrochen"),
    };
    if let Err(e) = done { let _ = fs::remove_file(&part); let _ = fs::remove_file(&path); return Err(e.into()); }
    Ok(match from.host_str() { Some(host) if from.host_str() != url.host_str() => format!("{name} (von {host})"), _ => name.into() })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn names_cannot_escape_the_download_folder() {
        assert_eq!(filename(&Url::parse("https://example.org/a%2Fb.txt").unwrap()), "ab.txt");
        assert_eq!(filename(&Url::parse("https://example.org/CON.txt").unwrap()), "download.bin");
        assert_eq!(filename(&Url::parse("https://example.org/a%E2%80%AEfdp.exe").unwrap()), "afdp.exe");
        assert_eq!(filename(&Url::parse("https://example.org/").unwrap()), "download.bin");
    }
}
