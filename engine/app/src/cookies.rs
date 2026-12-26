use std::time::{Duration, Instant};
use url::Url;

struct Cookie {
    origin: String, path: String, name: String, value: String, expires: Option<Instant>,
}

#[derive(Default)]
pub struct Jar { cookies: Vec<Cookie> }

impl Jar {
    pub fn store(&mut self, url: &Url, header: &str) {
        if url.scheme() != "https" || header.len() > 4096 { return; }
        let mut parts = header.split(';');
        let Some((name, value)) = parts.next().and_then(|p| p.trim().split_once('=')) else { return; };
        let name = name.trim();
        let value = value.trim();
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
            || !value.bytes().all(|b| (0x21..=0x7e).contains(&b) && b != b';' && b != b',') { return; }
        let default_path = url.path().rsplit_once('/').map_or("/", |(p, _)| if p.is_empty() { "/" } else { p });
        let mut path = default_path.to_owned();
        let mut max_age = None;
        let mut expires_date = None;
        let mut secure = false;
        for part in parts {
            let (key, val) = part.trim().split_once('=').unwrap_or((part.trim(), ""));
            match key.to_ascii_lowercase().as_str() {
                "domain" => return,
                "path" if val.starts_with('/') && val.len() <= 1024 => path = val.to_owned(),
                "secure" => secure = true,
                "max-age" => if let Ok(seconds) = val.parse::<i64>() { max_age = Some(seconds); },
                "expires" => {
                    if let Ok(date) = chrono::DateTime::parse_from_rfc2822(val) {
                        expires_date = Some(date.timestamp());
                    } else if let Ok(date) = chrono::NaiveDateTime::parse_from_str(val, "%a, %d %b %Y %H:%M:%S GMT") {
                        expires_date = Some(date.and_utc().timestamp());
                    }
                }
                _ => {}
            }
        }
        if name.starts_with("__Secure-") && !secure { return; }
        if name.starts_with("__Host-") && (!secure || path != "/") { return; }
        let seconds = max_age.or_else(|| expires_date.map(|t| t.saturating_sub(chrono::Utc::now().timestamp())));
        let expires = seconds.map(|n| Instant::now() + Duration::from_secs(n.clamp(0, 86400 * 30) as u64));
        let origin = url.origin().ascii_serialization();
        self.cookies.retain(|c| !(c.origin == origin && c.path == path && c.name == name));
        if expires.is_some_and(|t| t <= Instant::now()) { return; }
        if self.cookies.len() >= 128 { self.cookies.remove(0); }
        self.cookies.push(Cookie { origin, path, name: name.into(), value: value.into(), expires });
    }

    pub fn header(&mut self, url: &Url) -> Option<String> {
        self.cookies.retain(|c| c.expires.is_none_or(|t| t > Instant::now()));
        if url.scheme() != "https" { return None; }
        let origin = url.origin().ascii_serialization();
        let path = url.path();
        let mut matches: Vec<_> = self.cookies.iter().filter(|c| c.origin == origin &&
            (path == c.path || path.strip_prefix(&c.path).is_some_and(|rest| c.path.ends_with('/') || rest.starts_with('/')))).collect();
        matches.sort_by_key(|c| std::cmp::Reverse(c.path.len()));
        if matches.is_empty() { None } else {
            let mut header = String::new();
            for c in matches {
                let pair = format!("{}={}", c.name, c.value);
                if header.len() + pair.len() + 2 > 8192 { break; }
                if !header.is_empty() { header.push_str("; "); }
                header.push_str(&pair);
            }
            (!header.is_empty()).then_some(header)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn expiry_and_max_age_precedence() {
        let mut jar = Jar::default();
        let url = Url::parse("https://example.org/").unwrap();
        jar.store(&url, "a=1; Expires=Thu, 01 Jan 1970 00:00:00 GMT");
        assert!(jar.header(&url).is_none());
        jar.store(&url, "a=2; Expires=Thu, 01 Jan 1970 00:00:00 GMT; Max-Age=60");
        assert_eq!(jar.header(&url).as_deref(), Some("a=2"));
        jar.store(&url, "a=3; Expires=Wed, 01 Jan 2099 00:00:00 GMT; Max-Age=0");
        assert!(jar.header(&url).is_none());
    }
    #[test] fn cookies_are_host_and_path_scoped() {
        let mut jar = Jar::default();
        let url = Url::parse("https://example.org/a/page").unwrap();
        jar.store(&url, "session=abc; Secure; HttpOnly");
        jar.store(&url, "bad=1; Domain=example.org");
        assert_eq!(jar.header(&url).as_deref(), Some("session=abc"));
        assert!(jar.header(&Url::parse("https://sub.example.org/a/page").unwrap()).is_none());
        assert!(jar.header(&Url::parse("https://example.org/another").unwrap()).is_none());
        jar.store(&url, "session=; Max-Age=0");
        assert!(jar.header(&url).is_none());
    }
}
