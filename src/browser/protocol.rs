use crate::config::{AppConfig, ThemeMode};
use crate::core::extensions::is_safe_relative_path;
use std::borrow::Cow;
use std::path::Path;
use wry::http::{header, Request, Response, StatusCode};

pub const CHROME_HTML: &str = include_str!("../ui/chrome.html");
pub const CHROME_CSS: &str = include_str!("../ui/chrome.css");
pub const CHROME_JS: &str = include_str!("../ui/chrome.js");
pub const MENU_HTML: &str = include_str!("../ui/menu.html");
pub const POPUP_HTML: &str = include_str!("../ui/popup.html");
pub const OMNIBOX_HTML: &str = include_str!("../ui/omnibox.html");
pub const INJECT_PAGE_JS: &str = include_str!("../ui/inject_page.js");
pub const ABOUT_PAGES_CSS: &str = include_str!("../ui/about_pages.css");
pub const NEWTAB_HTML: &str = include_str!("../ui/newtab.html");
pub const SETTINGS_HTML: &str = include_str!("../ui/settings.html");
pub const HISTORY_HTML: &str = include_str!("../ui/history.html");
pub const BOOKMARKS_HTML: &str = include_str!("../ui/bookmarks.html");
pub const DOWNLOADS_HTML: &str = include_str!("../ui/downloads.html");
pub const READER_HTML: &str = include_str!("../ui/reader.html");
pub const HTTPS_WARNING_HTML: &str = include_str!("../ui/https_warning.html");
pub const GOON_HTML: &str = include_str!("../ui/goon.html");
pub const PRIVACY_HTML: &str = include_str!("../ui/privacy.html");
pub const ADDONS_HTML: &str = include_str!("../ui/addons.html");

/// Maps `about:*` URLs to internal `rustplorer://about/*` URLs.
pub fn resolve_about_to_protocol(url: &str) -> String {
    let lower = url.trim().to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("about:") {
        let (before_frag, frag) = match rest.split_once('#') {
            Some((bf, f)) => (bf, Some(f)),
            None => (rest, None),
        };
        let (page, query) = match before_frag.split_once('?') {
            Some((p, q)) => (p.trim(), Some(q)),
            None => (before_frag.trim(), None),
        };
        let target = match page {
            "" | "newtab" | "home" | "blank" => "rustplorer://about/newtab",
            "settings" | "preferences" | "config" => "rustplorer://about/settings",
            "history" => "rustplorer://about/history",
            "bookmarks" => "rustplorer://about/bookmarks",
            "downloads" => "rustplorer://about/downloads",
            "reader" => "rustplorer://about/reader",
            "https-warning" => "rustplorer://about/https-warning",
            "goon" => "rustplorer://about/goon",
            "privacy" => "rustplorer://about/privacy",
            "addons" | "extensions" => "rustplorer://about/addons",
            _ => "rustplorer://about/newtab",
        };
        let mut out = target.to_string();
        if let Some(q) = query {
            out.push('?');
            out.push_str(q);
        }
        if let Some(f) = frag {
            out.push('#');
            out.push_str(f);
        }
        return out;
    }
    url.to_string()
}

/// Maps `rustplorer://about/*` (or Windows `http://rustplorer.about/*`) back to clean `about:*` display strings,
/// and normalizes Windows `http(s)://rustplorer.ext/*` to `rustplorer://ext/*`.
pub fn protocol_to_display_about(url: &str) -> String {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    let stripped = lower
        .strip_prefix("rustplorer://about/")
        .or_else(|| lower.strip_prefix("http://rustplorer.about/"))
        .or_else(|| lower.strip_prefix("https://rustplorer.about/"));
    if let Some(rest) = stripped {
        let page = rest
            .split('#')
            .next()
            .unwrap_or(rest)
            .split('?')
            .next()
            .unwrap_or("newtab")
            .trim_end_matches('/');
        let page = if page.is_empty() { "newtab" } else { page };
        return format!("about:{page}");
    }
    if lower.starts_with("http://rustplorer.ext/") {
        return format!("rustplorer://ext/{}", &trimmed["http://rustplorer.ext/".len()..]);
    }
    if lower.starts_with("https://rustplorer.ext/") {
        return format!("rustplorer://ext/{}", &trimmed["https://rustplorer.ext/".len()..]);
    }
    if lower.starts_with("rustplorer://ext/") {
        return format!("rustplorer://ext/{}", &trimmed["rustplorer://ext/".len()..]);
    }
    url.to_string()
}

/// Generates dynamic CSS variables for theme and accent color.
pub fn build_theme_override_css(config: &AppConfig) -> String {
    let theme_attr = match config.appearance.theme {
        ThemeMode::Dark => "dark",
        ThemeMode::Light => "light",
        ThemeMode::System => "system",
    };
    let accent = sanitize_css_color(&config.appearance.accent_color);
    format!(
        ":root {{ --rp-accent: {accent}; --rp-theme-mode: {theme_attr}; }}\n"
    )
}

fn sanitize_css_color(color: &str) -> String {
    let trimmed = color.trim();
    if trimmed.starts_with('#')
        && (trimmed.len() == 4 || trimmed.len() == 7 || trimmed.len() == 9)
        && trimmed[1..].chars().all(|c| c.is_ascii_hexdigit())
    {
        trimmed.to_string()
    } else {
        "#4c8bf5".to_string()
    }
}

fn mime_for_ext_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("png") => "image/png",
        Some("svg") => "image/svg+xml",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        _ => "application/octet-stream",
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            ) {
                out.push(((hi << 4) | lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Builds the platform-appropriate URL for an extension asset (`http://rustplorer.ext/<id>/<rel>` on Windows,
/// `rustplorer://ext/<id>/<rel>` on other platforms).
pub fn extension_asset_url(ext_id: &str, rel_path: &str) -> String {
    let clean_rel = rel_path.trim_start_matches('/');
    #[cfg(target_os = "windows")]
    {
        format!("http://rustplorer.ext/{ext_id}/{clean_rel}")
    }
    #[cfg(not(target_os = "windows"))]
    {
        format!("rustplorer://ext/{ext_id}/{clean_rel}")
    }
}

/// Serves `rustplorer://ext/<ext_id>/<rel_path>` strictly canonicalized inside `<extensions_dir>/<ext_id>`.
pub fn serve_extension_asset(
    extensions_dir: &Path,
    raw_path: &str,
) -> (StatusCode, &'static str, Cow<'static, [u8]>) {
    let trimmed = raw_path.trim_matches('/');
    let Some((raw_ext_id, raw_rel)) = trimmed.split_once('/') else {
        return (
            StatusCode::NOT_FOUND,
            "text/plain; charset=utf-8",
            Cow::Borrowed(b"Missing extension asset path"),
        );
    };

    let ext_id = percent_decode(raw_ext_id);
    let rel_path = percent_decode(raw_rel);

    if ext_id.is_empty()
        || ext_id == "."
        || ext_id.contains('/')
        || ext_id.contains('\\')
        || !is_safe_relative_path(&ext_id)
        || !is_safe_relative_path(&rel_path)
    {
        return (
            StatusCode::FORBIDDEN,
            "text/plain; charset=utf-8",
            Cow::Borrowed(b"Forbidden extension path"),
        );
    }

    let Ok(ext_dir) = std::fs::canonicalize(extensions_dir.join(&ext_id)) else {
        return (
            StatusCode::NOT_FOUND,
            "text/plain; charset=utf-8",
            Cow::Borrowed(b"Extension not found"),
        );
    };
    let Ok(target) = std::fs::canonicalize(ext_dir.join(rel_path.replace('\\', "/"))) else {
        return (
            StatusCode::NOT_FOUND,
            "text/plain; charset=utf-8",
            Cow::Borrowed(b"Extension asset not found"),
        );
    };
    if !target.starts_with(&ext_dir) || !target.is_file() {
        return (
            StatusCode::FORBIDDEN,
            "text/plain; charset=utf-8",
            Cow::Borrowed(b"Forbidden extension path"),
        );
    }

    match std::fs::read(&target) {
        Ok(bytes) => (StatusCode::OK, mime_for_ext_path(&target), Cow::Owned(bytes)),
        Err(_) => (
            StatusCode::NOT_FOUND,
            "text/plain; charset=utf-8",
            Cow::Borrowed(b"Failed to read extension asset"),
        ),
    }
}

/// Serves `rustplorer://` custom protocol requests for Chrome UI, `about:` internal pages, and `ext` assets.
pub fn handle_rustplorer_protocol(
    request: Request<Vec<u8>>,
    config: &AppConfig,
    user_chrome_css: &str,
    extensions_dir: Option<&Path>,
) -> Response<Cow<'static, [u8]>> {
    let uri = request.uri().to_string();
    let host = request.uri().host().unwrap_or("");
    let path = request.uri().path().trim_matches('/');

    let (status, mime, body): (StatusCode, &str, Cow<'static, [u8]>) = match (host, path) {
        ("chrome", "" | "index.html") => (
            StatusCode::OK,
            "text/html; charset=utf-8",
            Cow::Borrowed(CHROME_HTML.as_bytes()),
        ),
        ("chrome", "chrome.css") => (
            StatusCode::OK,
            "text/css; charset=utf-8",
            Cow::Borrowed(CHROME_CSS.as_bytes()),
        ),
        ("chrome", "chrome.js") => (
            StatusCode::OK,
            "application/javascript; charset=utf-8",
            Cow::Borrowed(CHROME_JS.as_bytes()),
        ),
        ("chrome", "menu.html") => (
            StatusCode::OK,
            "text/html; charset=utf-8",
            Cow::Borrowed(MENU_HTML.as_bytes()),
        ),
        ("chrome", "popup.html") => (
            StatusCode::OK,
            "text/html; charset=utf-8",
            Cow::Borrowed(POPUP_HTML.as_bytes()),
        ),
        ("chrome", "omnibox.html") => (
            StatusCode::OK,
            "text/html; charset=utf-8",
            Cow::Borrowed(OMNIBOX_HTML.as_bytes()),
        ),
        ("chrome", "theme.css") => {
            let mut css = build_theme_override_css(config);
            if !user_chrome_css.is_empty() {
                css.push('\n');
                css.push_str(user_chrome_css);
            }
            (
                StatusCode::OK,
                "text/css; charset=utf-8",
                Cow::Owned(css.into_bytes()),
            )
        }
        ("about", "about_pages.css") => (
            StatusCode::OK,
            "text/css; charset=utf-8",
            Cow::Borrowed(ABOUT_PAGES_CSS.as_bytes()),
        ),
        ("about", "theme.css") => (
            StatusCode::OK,
            "text/css; charset=utf-8",
            Cow::Owned(build_theme_override_css(config).into_bytes()),
        ),
        ("about", "" | "newtab") => (
            StatusCode::OK,
            "text/html; charset=utf-8",
            Cow::Borrowed(NEWTAB_HTML.as_bytes()),
        ),
        ("about", "settings") => (
            StatusCode::OK,
            "text/html; charset=utf-8",
            Cow::Borrowed(SETTINGS_HTML.as_bytes()),
        ),
        ("about", "history") => (
            StatusCode::OK,
            "text/html; charset=utf-8",
            Cow::Borrowed(HISTORY_HTML.as_bytes()),
        ),
        ("about", "bookmarks") => (
            StatusCode::OK,
            "text/html; charset=utf-8",
            Cow::Borrowed(BOOKMARKS_HTML.as_bytes()),
        ),
        ("about", "downloads") => (
            StatusCode::OK,
            "text/html; charset=utf-8",
            Cow::Borrowed(DOWNLOADS_HTML.as_bytes()),
        ),
        ("about", "reader") => (
            StatusCode::OK,
            "text/html; charset=utf-8",
            Cow::Borrowed(READER_HTML.as_bytes()),
        ),
        ("about", "https-warning") => (
            StatusCode::OK,
            "text/html; charset=utf-8",
            Cow::Borrowed(HTTPS_WARNING_HTML.as_bytes()),
        ),
        ("about", "goon") => (
            StatusCode::OK,
            "text/html; charset=utf-8",
            Cow::Borrowed(GOON_HTML.as_bytes()),
        ),
        ("about", "privacy") => (
            StatusCode::OK,
            "text/html; charset=utf-8",
            Cow::Borrowed(PRIVACY_HTML.as_bytes()),
        ),
        ("about", "addons") => (
            StatusCode::OK,
            "text/html; charset=utf-8",
            Cow::Borrowed(ADDONS_HTML.as_bytes()),
        ),
        ("ext", ext_path) => match extensions_dir {
            Some(dir) => serve_extension_asset(dir, ext_path),
            None => (
                StatusCode::NOT_FOUND,
                "text/plain; charset=utf-8",
                Cow::Borrowed(b"Extensions directory unavailable"),
            ),
        },
        _ => (
            StatusCode::NOT_FOUND,
            "text/plain; charset=utf-8",
            Cow::Owned(format!("Unknown rustplorer resource: {uri}").into_bytes()),
        ),
    };

    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .body(body)
        .unwrap_or_else(|_| Response::new(Cow::Borrowed(&[])))
}
