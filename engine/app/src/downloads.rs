use std::{env, fs, io::Write, path::PathBuf};
use url::Url;

pub fn filename(url: &Url) -> String {
    let raw = url.path_segments().and_then(|mut s| s.next_back()).unwrap_or("");
    let decoded = crate::decode(raw);
    let name: String = decoded.chars().take(100).filter(|c| !c.is_control() && !"<>:\"/\\|?*".contains(*c)).collect();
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

pub fn save(address: &str, name: &str) -> Result<String, String> {
    let url = crate::https(address)?;
    if filename(&url) != name { return Err("Invalid file name".into()); }
    let folder = folder().filter(|p| p.is_dir()).ok_or("Downloads folder is unavailable")?;
    let (bytes, _, _) = crate::fetch_for(url.as_str(), None, None, false, 64 * 1024 * 1024, std::time::Instant::now() + crate::LOAD_TIMEOUT)?;
    let path = folder.join(name);
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(path)
        .map_err(|_| "Could not create file. It may already exist.")?;
    file.write_all(&bytes).map_err(|_| "Could not finish saving the file")?;
    Ok(name.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn names_cannot_escape_the_download_folder() {
        assert_eq!(filename(&Url::parse("https://example.org/a%2Fb.txt").unwrap()), "ab.txt");
        assert_eq!(filename(&Url::parse("https://example.org/CON.txt").unwrap()), "download.bin");
        assert_eq!(filename(&Url::parse("https://example.org/").unwrap()), "download.bin");
    }
}
