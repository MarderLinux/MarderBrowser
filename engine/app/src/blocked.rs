//! Servers that only show advertisements or follow people around. Pages work without them and load faster.

const SERVERS: &[&str] = &[
    "2mdn.net", "3lift.com", "adalyser.com", "adform.net", "adition.com", "adjust.com", "adnxs.com", "adobedtm.com", "adroll.com", "ads-twitter.com",
    "adsafeprotected.com", "adscale.de", "adservice.google.com", "adsrvr.org", "agkn.com", "amazon-adsystem.com", "amplitude.com", "analytics.tiktok.com", "analytics.yahoo.com",
    "appsflyer.com", "bat.bing.com", "bidswitch.net", "bluekai.com", "bounceexchange.com", "branch.io", "casalemedia.com", "chartbeat.com", "chartbeat.net", "clarity.ms",
    "connect.facebook.net", "contentsquare.net", "crazyegg.com", "criteo.com", "criteo.net", "crwdcntrl.net", "demdex.net", "dotomi.com", "doubleclick.net", "doubleverify.com",
    "emetriq.de", "everesttech.net", "exelator.com", "flashtalking.com", "fullstory.com", "google-analytics.com", "googleadservices.com", "googlesyndication.com",
    "googletagmanager.com", "googletagservices.com", "heapanalytics.com", "hotjar.com", "hotjar.io", "id5-sync.com", "imasdk.googleapis.com", "imrworldwide.com", "indexww.com",
    "ioam.de", "iocnt.net", "kissmetrics.com", "krxd.net", "liadm.com", "liveramp.com", "mathtag.com", "media.net", "meetrics.net", "mixpanel.com", "moatads.com", "mookie1.com",
    "mouseflow.com", "mparticle.com", "mxpnl.com", "nr-data.net", "omtrdc.net", "openx.net", "optimizely.com", "outbrain.com", "permutive.com", "pubmatic.com", "quantcount.com",
    "quantserve.com", "rlcdn.com", "rubiconproject.com", "scorecardresearch.com", "segment.com", "segment.io", "sharethrough.com", "smartadserver.com", "snap.licdn.com",
    "taboola.com", "tapad.com", "teads.tv", "theadex.com", "tiqcdn.com", "trc.taboola.com", "turn.com", "vgwort.de", "wt-safetag.com", "wt-eu02.net", "xiti.com", "yieldlab.net", "yieldlove.com",
];

/// Whether a part of a page comes from one of these servers. A visit to the server itself is never blocked.
pub fn blocked(part: &url::Url, page: &url::Url) -> bool {
    let Some(host) = part.host_str() else { return false; };
    page.host_str() != Some(host) && SERVERS.iter().any(|s| host.strip_suffix(s).is_some_and(|before| before.is_empty() || before.ends_with('.')))
}

#[derive(Default)]
struct Shield { off: bool, hosts: std::collections::HashSet<String> }
static PAGES: std::sync::Mutex<std::collections::VecDeque<(String, Shield)>> = std::sync::Mutex::new(std::collections::VecDeque::new());

fn key(page: &url::Url) -> String {
    let mut page = page.clone(); page.set_fragment(None); page.into()
}

fn with_shield<T>(page: &url::Url, f: impl FnOnce(&mut Shield) -> T) -> Option<T> {
    let key = key(page);
    let mut pages = PAGES.lock().ok()?;
    let index = if let Some(i) = pages.iter().position(|(k, _)| *k == key) { i } else {
        if pages.len() >= 128 { pages.pop_front(); }
        pages.push_back((key, Shield::default())); pages.len() - 1
    };
    Some(f(&mut pages[index].1))
}

pub fn start(page: &url::Url) { with_shield(page, |s| s.hosts.clear()); }
pub fn status(page: &url::Url) -> (bool, usize) {
    with_shield(page, |s| (!s.off, s.hosts.len())).unwrap_or((true, 0))
}
pub fn toggle(page: &url::Url) { with_shield(page, |s| s.off = !s.off); }

pub fn denies(part: &url::Url, page: &url::Url) -> bool {
    if !blocked(part, page) { return false; }
    with_shield(page, |s| {
        if s.off { return false; }
        if s.hosts.len() < 256 { if let Some(host) = part.host_str() { s.hosts.insert(host.into()); } }
        true
    }).unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn shield_counts_hosts_and_toggles_per_page() {
        let page = url::Url::parse("https://shield-test.example/article").unwrap();
        let other = url::Url::parse("https://shield-test.example/other").unwrap();
        let ad = url::Url::parse("https://hotjar.com/a.js").unwrap();
        start(&page);
        assert!(denies(&ad, &page)); assert!(denies(&ad, &page));
        assert_eq!(status(&page), (true, 1));
        toggle(&page);
        assert!(!denies(&ad, &page)); assert!(denies(&ad, &other));
        start(&page); assert_eq!(status(&page), (false, 0));
        toggle(&page); start(&page);
    }
    #[test] fn only_parts_of_other_pages() {
        let at = |a: &str| url::Url::parse(a).unwrap();
        let page = at("https://news.example.org/");
        assert!(blocked(&at("https://www.googletagmanager.com/gtag/js?id=1"), &page));
        assert!(blocked(&at("https://hotjar.com/a.js"), &page));
        assert!(!blocked(&at("https://nothotjar.com/a.js"), &page));
        assert!(!blocked(&at("https://cdn.example.org/doubleclick.net/a.js"), &page));
        assert!(!blocked(&at("https://www.hotjar.com/a.js"), &at("https://www.hotjar.com/")));
    }
}
