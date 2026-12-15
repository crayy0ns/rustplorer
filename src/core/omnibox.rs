use crate::config::AppConfig;
use crate::core::tabs::TabState;
use crate::storage::bookmarks::Bookmark;
use crate::storage::history::HistoryEntry;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use url::Url;

/// Result of parsing user input in the Smart Omnibox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum OmniboxResolution {
    InternalAbout {
        about_url: String,
    },
    Url {
        url: String,
        upgraded_https: bool,
    },
    Search {
        engine_name: String,
        query: String,
        url: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutocompleteKind {
    OpenTab,
    Bookmark,
    History,
    TopDomain,
    SearchShortcut,
    Search,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutocompleteItem {
    pub kind: AutocompleteKind,
    pub title: String,
    pub subtitle: String,
    pub url: String,
    pub tab_id: Option<String>,
    pub score: i64,
}

const TOP_DOMAINS: &[(&str, &str)] = &[
    ("github.com", "GitHub"),
    ("duckduckgo.com", "DuckDuckGo"),
    ("en.wikipedia.org", "Wikipedia"),
    ("www.rust-lang.org", "Rust Programming Language"),
    ("docs.rs", "Docs.rs"),
    ("crates.io", "crates.io"),
    ("developer.mozilla.org", "MDN Web Docs"),
    ("stackoverflow.com", "Stack Overflow"),
    ("news.ycombinator.com", "Hacker News"),
    ("www.youtube.com", "YouTube"),
    ("www.reddit.com", "Reddit"),
    ("www.google.com", "Google"),
    ("search.brave.com", "Brave Search"),
    ("archlinux.org", "Arch Linux"),
];

/// Parses raw omnibox input into an internal page, direct URL, or search engine query.
pub fn parse_input(raw: &str, config: &AppConfig) -> OmniboxResolution {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return OmniboxResolution::InternalAbout {
            about_url: "about:newtab".to_string(),
        };
    }

    let lower = trimmed.to_ascii_lowercase();

    // 1. Internal `about:` pages
    if lower.starts_with("about:") {
        return OmniboxResolution::InternalAbout {
            about_url: lower,
        };
    }

    // 2. Internal `rustplorer://` URLs
    if lower.starts_with("rustplorer://") {
        return OmniboxResolution::Url {
            url: trimmed.to_string(),
            upgraded_https: false,
        };
    }

    // 3. Keyword search shortcuts: `@yt <query>`, `@gh <query>`, `@w <query>`, etc.
    if trimmed.starts_with('@') {
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let kw = parts.next().unwrap_or("");
        let query = parts.next().unwrap_or("").trim();
        if let Some(engine) = config
            .search
            .engines
            .iter()
            .find(|e| e.keyword.eq_ignore_ascii_case(kw))
        {
            if !query.is_empty() {
                let encoded = encode_query(query);
                let url = engine.url_template.replace("{query}", &encoded);
                return OmniboxResolution::Search {
                    engine_name: engine.name.clone(),
                    query: query.to_string(),
                    url,
                };
            }
        }
    }

    // 4. Explicit schemes: http://, https://, file://, data:
    if (lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("file://"))
        && Url::parse(trimmed).is_ok()
    {
        let upgraded = lower.starts_with("http://")
            && config.privacy.https_only
            && !is_local_http(trimmed);
        let final_url = if upgraded {
            format!("https://{}", &trimmed[7..])
        } else {
            trimmed.to_string()
        };
        return OmniboxResolution::Url {
            url: final_url,
            upgraded_https: upgraded,
        };
    }

    // 5. Local filesystem paths (Windows `C:\...` or Unix `/...`)
    if looks_like_file_path(trimmed) {
        if let Ok(url) = Url::from_file_path(trimmed) {
            return OmniboxResolution::Url {
                url: url.to_string(),
                upgraded_https: false,
            };
        }
        let normalized = trimmed.replace('\\', "/");
        let file_url = if normalized.starts_with('/') {
            format!("file://{normalized}")
        } else {
            format!("file:///{normalized}")
        };
        return OmniboxResolution::Url {
            url: file_url,
            upgraded_https: false,
        };
    }

    // 6. localhost or IPv4 / IPv6 (with optional :port and /path)
    if !trimmed.contains(char::is_whitespace) && is_localhost_or_ip(trimmed) {
        return OmniboxResolution::Url {
            url: format!("http://{trimmed}"),
            upgraded_https: false,
        };
    }

    // 7. Domain-like string (no whitespace, contains `.` with valid TLD/host, or `[::1]`)
    if !trimmed.contains(char::is_whitespace) && looks_like_domain(trimmed) {
        let candidate = format!("https://{trimmed}");
        if Url::parse(&candidate).is_ok() {
            return OmniboxResolution::Url {
                url: candidate,
                upgraded_https: false,
            };
        }
    }

    // 8. Fallback: default search engine
    let (engine_name, template) = config
        .active_search_engine()
        .map(|e| (e.name.clone(), e.url_template.clone()))
        .unwrap_or_else(|| {
            (
                "DuckDuckGo".to_string(),
                "https://duckduckgo.com/?q={query}".to_string(),
            )
        });
    let encoded = encode_query(trimmed);
    OmniboxResolution::Search {
        engine_name,
        query: trimmed.to_string(),
        url: template.replace("{query}", &encoded),
    }
}

fn is_local_http(url_str: &str) -> bool {
    if let Ok(u) = Url::parse(url_str) {
        if let Some(host) = u.host_str() {
            return host.eq_ignore_ascii_case("localhost")
                || host == "127.0.0.1"
                || host == "::1"
                || host.ends_with(".local");
        }
    }
    false
}

fn looks_like_file_path(input: &str) -> bool {
    let bytes = input.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return true;
    }
    if input.starts_with('/') && !input.starts_with("//") {
        return true;
    }
    false
}

fn is_localhost_or_ip(input: &str) -> bool {
    let host_part = input.split('/').next().unwrap_or(input);
    // Strip optional :port (handling bracketed IPv6 like [::1]:8080)
    let host = if host_part.starts_with('[') {
        if let Some(end) = host_part.find(']') {
            &host_part[1..end]
        } else {
            return false;
        }
    } else if let Some((h, port)) = host_part.rsplit_once(':') {
        if port.chars().all(|c| c.is_ascii_digit()) && !port.is_empty() {
            h
        } else {
            host_part
        }
    } else {
        host_part
    };

    if host.eq_ignore_ascii_case("localhost") || host.ends_with(".localhost") {
        return true;
    }
    host.parse::<IpAddr>().is_ok()
}

const ABOUT_PAGES: &[(&str, &str, &str)] = &[
    (
        "about:settings",
        "Settings",
        "preferences config options appearance search",
    ),
    (
        "about:addons",
        "Add-ons & Extensions",
        "extensions plugins themes xpi",
    ),
    (
        "about:privacy",
        "Privacy & Security",
        "adblock trackers doh fingerprint https",
    ),
    ("about:history", "History", "browsing history visited"),
    ("about:bookmarks", "Bookmarks", "saved favorites"),
    ("about:downloads", "Downloads", "files downloaded"),
    ("about:newtab", "New Tab", "home start page"),
];

const NON_DOMAIN_EXTENSIONS: &[&str] = &[
    "rs", "js", "mjs", "cjs", "ts", "tsx", "jsx", "py", "pyw", "rb", "go", "java", "kt", "kts",
    "c", "h", "cpp", "hpp", "cc", "cxx", "cs", "swift", "php", "lua", "pl", "sh", "bash", "zsh",
    "ps1", "bat", "cmd", "html", "htm", "css", "scss", "sass", "less", "xml", "svg", "json",
    "jsonc", "yaml", "yml", "toml", "ini", "cfg", "conf", "env", "lock", "md", "markdown", "txt",
    "rst", "csv", "tsv", "log", "sql", "zip", "tar", "gz", "bz2", "xz", "7z", "rar", "xpi", "crx",
    "exe", "msi", "dll", "so", "dylib", "bin", "iso", "img", "dmg", "deb", "rpm", "apk", "png",
    "jpg", "jpeg", "gif", "webp", "ico", "bmp", "mp3", "mp4", "mkv", "avi", "mov", "wav", "flac",
    "ogg", "webm", "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "wasm", "map", "vue",
    "svelte", "astro", "prisma", "graphql", "gql", "proto",
];

fn looks_like_domain(input: &str) -> bool {
    let has_slash = input.contains('/');
    let host_part = input.split('/').next().unwrap_or(input);
    let host = host_part.split(':').next().unwrap_or(host_part);
    if host.starts_with('.') || host.ends_with('.') || !host.contains('.') || host.contains("..") {
        return false;
    }
    if !host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
    {
        return false;
    }
    let last_label = host.rsplit('.').next().unwrap_or("");
    if last_label.len() < 2
        || !last_label.chars().all(|c| c.is_ascii_alphanumeric())
        || last_label.chars().all(|c| c.is_ascii_digit())
    {
        return false;
    }
    let host_lower = host.to_ascii_lowercase();
    let is_known_top = TOP_DOMAINS
        .iter()
        .any(|(d, _)| d.eq_ignore_ascii_case(&host_lower));
    if !has_slash && !host_lower.starts_with("www.") && !is_known_top {
        let ext_lower = last_label.to_ascii_lowercase();
        if NON_DOMAIN_EXTENSIONS.contains(&ext_lower.as_str()) {
            return false;
        }
    }
    true
}

pub fn encode_query(input: &str) -> String {
    url::form_urlencoded::byte_serialize(input.as_bytes()).collect()
}

/// Fuzzy subsequence + substring scorer. Higher score = better match.
pub fn fuzzy_score(query: &str, target: &str) -> Option<i64> {
    let q = query.trim().to_lowercase();
    let mut scratch = String::new();
    fuzzy_score_prelowered(&q, target, &mut scratch)
}

fn lowercase_into(src: &str, dst: &mut String) {
    dst.clear();
    if src.is_ascii() {
        dst.reserve(src.len());
        for b in src.bytes() {
            dst.push(b.to_ascii_lowercase() as char);
        }
    } else {
        for c in src.chars() {
            for lc in c.to_lowercase() {
                dst.push(lc);
            }
        }
    }
}

fn fuzzy_score_prelowered(q_lower: &str, target: &str, scratch: &mut String) -> Option<i64> {
    if q_lower.is_empty() {
        return Some(0);
    }
    lowercase_into(target, scratch);
    let t = scratch.as_str();

    if t == q_lower {
        return Some(1000);
    }
    if t.starts_with(q_lower) {
        return Some(850 - (t.len() as i64).min(200));
    }
    if let Some(idx) = t.find(q_lower) {
        return Some(700 - (idx as i64 * 2).min(300));
    }

    // Subsequence fuzzy match
    let mut t_chars = t.char_indices();
    let mut score: i64 = 300;
    let mut prev_idx: Option<usize> = None;

    for qc in q_lower.chars() {
        let mut found = None;
        for (idx, tc) in t_chars.by_ref() {
            if tc == qc {
                found = Some(idx);
                break;
            }
        }
        let idx = found?;
        if let Some(prev) = prev_idx {
            if idx == prev + 1 {
                score += 18;
            } else {
                score -= ((idx - prev) as i64).min(15);
            }
        }
        prev_idx = Some(idx);
    }

    Some(score.max(50))
}

/// Generates ranked real-time autocomplete suggestions across tabs, bookmarks, history, and top domains.
pub fn autocomplete(
    query: &str,
    config: &AppConfig,
    open_tabs: &[TabState],
    bookmarks: &[Bookmark],
    history: &[HistoryEntry],
    limit: usize,
) -> Vec<AutocompleteItem> {
    let trimmed = query.trim();
    let mut items: Vec<AutocompleteItem> = Vec::new();

    if trimmed.is_empty() {
        // Show pinned/top bookmarks and recent history when omnibox focused empty
        for bm in bookmarks.iter().take(4) {
            items.push(AutocompleteItem {
                kind: AutocompleteKind::Bookmark,
                title: bm.title.clone(),
                subtitle: bm.url.clone(),
                url: bm.url.clone(),
                tab_id: None,
                score: 500,
            });
        }
        for h in history.iter().take(4) {
            items.push(AutocompleteItem {
                kind: AutocompleteKind::History,
                title: h.title.clone(),
                subtitle: h.url.clone(),
                url: h.url.clone(),
                tab_id: None,
                score: 300 + h.visit_count.min(100),
            });
        }
        items.truncate(limit);
        return items;
    }

    let q_lower = trimmed.to_lowercase();
    let is_short_query = q_lower.chars().count() <= 3;
    // Substring/prefix/exact matches score >= 400; subsequence-only matches for len <= 3 score <= 336.
    let min_score = if is_short_query { 400 } else { 0 };
    let mut has_exact_or_prefix_nav = false;
    let mut scratch = String::with_capacity(128);

    // Search engine shortcut hint if typing `@...`
    if trimmed.starts_with('@') && !trimmed.contains(' ') {
        for engine in &config.search.engines {
            if let Some(s) = fuzzy_score_prelowered(&q_lower, &engine.keyword, &mut scratch)
                .or_else(|| fuzzy_score_prelowered(&q_lower, &engine.name, &mut scratch))
            {
                items.push(AutocompleteItem {
                    kind: AutocompleteKind::SearchShortcut,
                    title: format!("{} — Search {}", engine.keyword, engine.name),
                    subtitle: format!("Type `{} <query>`", engine.keyword),
                    url: format!("{} ", engine.keyword),
                    tab_id: None,
                    score: s + 400,
                });
            }
        }
    }

    // 0. Internal about:* pages
    let about_prefix = q_lower.starts_with("about");
    for (about_url, label, keywords) in ABOUT_PAGES {
        let s_url = fuzzy_score_prelowered(&q_lower, about_url, &mut scratch).unwrap_or(-1);
        let s_label = fuzzy_score_prelowered(&q_lower, label, &mut scratch).unwrap_or(-1);
        let s_kw = fuzzy_score_prelowered(&q_lower, keywords, &mut scratch).unwrap_or(-1);
        let best = s_url.max(s_label).max(s_kw);
        if best >= min_score || (about_prefix && best >= 0) {
            items.push(AutocompleteItem {
                kind: AutocompleteKind::TopDomain,
                title: (*label).to_string(),
                subtitle: (*about_url).to_string(),
                url: (*about_url).to_string(),
                tab_id: None,
                score: best + if about_prefix { 300 } else { 140 },
            });
        }
    }

    // 1. Open Tabs (Switch to tab)
    for tab in open_tabs {
        if tab.url == "about:newtab" {
            continue;
        }
        let title_score = fuzzy_score_prelowered(&q_lower, &tab.title, &mut scratch).unwrap_or(-1);
        let url_score = fuzzy_score_prelowered(&q_lower, &tab.url, &mut scratch).unwrap_or(-1);
        let best = title_score.max(url_score);
        if best >= min_score {
            if best >= 650 {
                has_exact_or_prefix_nav = true;
            }
            items.push(AutocompleteItem {
                kind: AutocompleteKind::OpenTab,
                title: tab.title.clone(),
                subtitle: format!("Switch to tab · {}", tab.url),
                url: tab.url.clone(),
                tab_id: Some(tab.id.clone()),
                score: best + 320,
            });
        }
    }

    // 2. Bookmarks
    for bm in bookmarks {
        let s_title = fuzzy_score_prelowered(&q_lower, &bm.title, &mut scratch).unwrap_or(-1);
        let s_url = fuzzy_score_prelowered(&q_lower, &bm.url, &mut scratch).unwrap_or(-1);
        let s_tags = fuzzy_score_prelowered(&q_lower, &bm.tags, &mut scratch).unwrap_or(-1);
        let best = s_title.max(s_url).max(s_tags);
        if best >= min_score {
            if best >= 650 {
                has_exact_or_prefix_nav = true;
            }
            items.push(AutocompleteItem {
                kind: AutocompleteKind::Bookmark,
                title: bm.title.clone(),
                subtitle: bm.url.clone(),
                url: bm.url.clone(),
                tab_id: None,
                score: best + 240,
            });
        }
    }

    // 3. History (frecency boosted)
    for h in history {
        let s_title = fuzzy_score_prelowered(&q_lower, &h.title, &mut scratch).unwrap_or(-1);
        let s_url = fuzzy_score_prelowered(&q_lower, &h.url, &mut scratch).unwrap_or(-1);
        let best = s_title.max(s_url);
        if best >= min_score {
            let frecency = (h.visit_count * 12).min(180);
            items.push(AutocompleteItem {
                kind: AutocompleteKind::History,
                title: h.title.clone(),
                subtitle: h.url.clone(),
                url: h.url.clone(),
                tab_id: None,
                score: best + 120 + frecency,
            });
        }
    }

    // 4. Top Domains
    for (domain, label) in TOP_DOMAINS {
        let s_dom = fuzzy_score_prelowered(&q_lower, domain, &mut scratch).unwrap_or(-1);
        let s_lbl = fuzzy_score_prelowered(&q_lower, label, &mut scratch).unwrap_or(-1);
        let best = s_dom.max(s_lbl);
        if best >= min_score {
            let url = format!("https://{domain}");
            items.push(AutocompleteItem {
                kind: AutocompleteKind::TopDomain,
                title: (*label).to_string(),
                subtitle: url.clone(),
                url,
                tab_id: None,
                score: best + 40,
            });
        }
    }

    // Deduplicate by (kind == OpenTab, url), keeping highest score
    items.sort_by_key(|a| std::cmp::Reverse(a.score));
    let mut deduped: Vec<AutocompleteItem> = Vec::with_capacity(limit);
    for item in items {
        let is_dup = deduped
            .iter()
            .any(|existing| existing.url == item.url && existing.tab_id == item.tab_id);
        if !is_dup {
            deduped.push(item);
            if deduped.len() >= limit.saturating_sub(1).max(1) {
                break;
            }
        }
    }

    // Always append primary resolution (Go to URL or Search) at the top or bottom
    match parse_input(trimmed, config) {
        OmniboxResolution::Search {
            engine_name,
            query: q,
            url,
        } => {
            if has_exact_or_prefix_nav {
                deduped.push(AutocompleteItem {
                    kind: AutocompleteKind::Search,
                    title: format!("Search {engine_name} for \"{q}\""),
                    subtitle: url.clone(),
                    url,
                    tab_id: None,
                    score: 10,
                });
            } else {
                deduped.insert(
                    0,
                    AutocompleteItem {
                        kind: AutocompleteKind::Search,
                        title: format!("Search {engine_name} for \"{q}\""),
                        subtitle: url.clone(),
                        url,
                        tab_id: None,
                        score: 2000,
                    },
                );
            }
        }
        OmniboxResolution::Url { url, .. } => {
            if !deduped.iter().any(|i| i.url == url) {
                deduped.insert(
                    0,
                    AutocompleteItem {
                        kind: AutocompleteKind::TopDomain,
                        title: format!("Visit {trimmed}"),
                        subtitle: url.clone(),
                        url,
                        tab_id: None,
                        score: 2000,
                    },
                );
            }
        }
        OmniboxResolution::InternalAbout { about_url } => {
            if !deduped.iter().any(|i| i.url == about_url) {
                deduped.insert(
                    0,
                    AutocompleteItem {
                        kind: AutocompleteKind::TopDomain,
                        title: format!("Open {about_url}"),
                        subtitle: about_url.clone(),
                        url: about_url,
                        tab_id: None,
                        score: 2000,
                    },
                );
            }
        }
    }

    deduped.truncate(limit);
    deduped
}
