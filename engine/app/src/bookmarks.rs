use std::{env, fs, path::PathBuf};
use url::Url;

fn path() -> Option<PathBuf> {
    let base = if cfg!(windows) { env::var_os("LOCALAPPDATA").map(PathBuf::from) }
        else { env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute())
            .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share"))) }?;
    Some(base.join("MarderBrowser").join("bookmarks.txt"))
}

fn valid(address: &str) -> Option<String> {
    if address.len() > 2048 || address.chars().any(char::is_control) { return None; }
    crate::https(address).ok().map(Into::into)
}

fn parse(text: &str) -> Vec<String> {
    let mut list = Vec::new();
    for address in text.lines().take(200).filter_map(valid) {
        if !list.contains(&address) { list.push(address); }
        if list.len() == 100 { break; }
    }
    list
}

pub fn list() -> Vec<String> {
    let Some(path) = path() else { return Vec::new(); };
    let Ok(file) = fs::File::open(path) else { return Vec::new(); };
    let mut text = String::new();
    use std::io::Read;
    if file.take(256 * 1024).read_to_string(&mut text).is_err() { return Vec::new(); }
    parse(&text)
}

pub fn toggle(address: &str) -> Result<bool, String> {
    let address = valid(address).ok_or("Only HTTPS pages can be bookmarked")?;
    let path = path().ok_or("Bookmark folder is unavailable")?;
    let mut list = list();
    let added = if let Some(i) = list.iter().position(|a| a == &address) { list.remove(i); false }
        else { if list.len() >= 100 { return Err("Bookmark limit reached".into()); } list.push(address); true };
    fs::create_dir_all(path.parent().ok_or("Invalid bookmark folder")?).map_err(|_| "Could not create bookmark folder")?;
    fs::write(path, list.join("\n")).map_err(|_| "Could not save bookmarks")?;
    Ok(added)
}

pub fn home_links() -> String {
    let list = list();
    if list.is_empty() { return String::new(); }
    let mut html = String::from("<h2>Lesezeichen</h2><ul>");
    for address in list {
        let label = Url::parse(&address).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_default();
        let escaped = address.replace('&', "&amp;").replace('\"', "&quot;").replace('<', "&lt;").replace('>', "&gt;");
        html.push_str(&format!("<li><a href=\"{escaped}\">{label}</a></li>"));
    }
    html.push_str("</ul>");
    html
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn rejects_unsafe_and_duplicate_addresses() {
        let list = parse("https://example.org/\nhttps://example.org/\nhttp://example.org/\nhttps://user:pass@example.org/\nfile:///tmp/x");
        assert_eq!(list, ["https://example.org/"]);
    }
}
