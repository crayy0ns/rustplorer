use crate::core::tabs::TabId;
use crate::ipc::is_safe_web_link_url;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Extracted article content for Reader Mode (`Ctrl+Alt+R`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReaderArticle {
    pub title: String,
    pub byline: String,
    pub site_name: String,
    pub content_html: String,
    pub text_length: usize,
    pub source_url: String,
}

/// Thread-safe / window-scoped store of extracted Reader Mode articles keyed by TabId,
/// plus explicit per-tab extraction request tracking so unsolicited pages cannot self-promote.
#[derive(Debug, Default)]
pub struct ReaderStore {
    articles: HashMap<TabId, ReaderArticle>,
    requested_tabs: HashSet<TabId>,
}

impl ReaderStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks `tab_id` as having an explicit user-initiated Reader Mode extraction in flight.
    pub fn request_extraction(&mut self, tab_id: TabId) {
        self.requested_tabs.insert(tab_id);
    }

    /// Clears any pending Reader Mode extraction request for `tab_id` (e.g. on navigation or reload).
    pub fn clear_request(&mut self, tab_id: &str) {
        self.requested_tabs.remove(tab_id);
    }

    /// Accepts `PageReaderExtracted` only if `target_tab_id` is currently active and explicitly
    /// requested Reader Mode via user action. Consumes the pending request and sanitizes content.
    pub fn accept_extracted(
        &mut self,
        active_tab_id: Option<&str>,
        target_tab_id: &str,
        mut article: ReaderArticle,
        fallback_url: &str,
    ) -> bool {
        let was_requested = self.requested_tabs.remove(target_tab_id);
        if active_tab_id != Some(target_tab_id) || !was_requested {
            return false;
        }
        if !is_safe_web_link_url(&article.source_url, false) {
            if is_safe_web_link_url(fallback_url, false) {
                article.source_url = fallback_url.to_string();
            } else {
                return false;
            }
        }
        self.insert(target_tab_id.to_string(), article);
        true
    }

    pub fn insert(&mut self, tab_id: TabId, mut article: ReaderArticle) {
        article.content_html = sanitize_reader_html(&article.content_html);
        self.articles.insert(tab_id, article);
    }

    pub fn get(&self, tab_id: &str) -> Option<&ReaderArticle> {
        self.articles.get(tab_id)
    }

    pub fn remove(&mut self, tab_id: &str) {
        self.articles.remove(tab_id);
        self.requested_tabs.remove(tab_id);
    }
}

/// Sanitizes extracted Reader Mode HTML using a strict tokenizing tag and attribute allowlist.
/// Strips dangerous block tags (and their inner contents), blocks all `on*` event handlers,
/// `style`/`srcdoc`/`formaction`/DOM-clobbering attributes, and rejects `javascript:`, `vbscript:`,
/// and unsafe `data:` URLs even when obfuscated with whitespace, control chars, or HTML entities.
pub fn sanitize_reader_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;

    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        let after_lt = &rest[lt..];

        // Strip HTML comments completely
        if let Some(comment_body) = after_lt.strip_prefix("<!--") {
            if let Some(end_comment) = comment_body.find("-->") {
                rest = &comment_body[end_comment + 3..];
                continue;
            }
            break;
        }

        // Strip declarations / CDATA / processing instructions
        if after_lt.starts_with("<!") || after_lt.starts_with("<?") {
            if let Some(gt) = after_lt.find('>') {
                rest = &after_lt[gt + 1..];
                continue;
            }
            break;
        }

        // Find the closing '>' of this tag respecting quoted attribute values
        let Some(tag_end) = find_tag_end(after_lt) else {
            // Drop unclosed trailing tag fragment
            break;
        };

        let tag_inner = &after_lt[1..tag_end];
        rest = &after_lt[tag_end + 1..];

        if tag_inner.is_empty() || tag_inner.starts_with(|c: char| c.is_ascii_whitespace()) {
            out.push_str("&lt;");
            out.push_str(tag_inner);
            out.push('>');
            continue;
        }

        let (is_closing, name_and_attrs) = if let Some(s) = tag_inner.strip_prefix('/') {
            if s.starts_with(|c: char| c.is_ascii_whitespace()) {
                continue;
            }
            (true, s)
        } else {
            (false, tag_inner)
        };

        let name_len = name_and_attrs
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .unwrap_or(name_and_attrs.len());
        let tag_name = name_and_attrs[..name_len].to_ascii_lowercase();
        if tag_name.is_empty() || !tag_name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            continue;
        }

        if is_closing {
            if is_allowed_reader_tag(&tag_name) && !is_void_reader_tag(&tag_name) {
                out.push_str("</");
                out.push_str(&tag_name);
                out.push('>');
            }
            continue;
        }

        // Dangerous block tags: discard the entire element and its inner content
        if is_blocked_content_tag(&tag_name) {
            let self_closing = tag_inner.trim_end().ends_with('/');
            if !self_closing {
                rest = skip_until_closing_tag(rest, &tag_name);
            }
            continue;
        }

        // Drop disallowed tags (such as meta, base, form, input, button, video, audio, source, details, link)
        if !is_allowed_reader_tag(&tag_name) {
            continue;
        }

        let attr_str = &name_and_attrs[name_len..];
        let sanitized_attrs = sanitize_tag_attributes(&tag_name, attr_str);
        out.push('<');
        out.push_str(&tag_name);
        out.push_str(&sanitized_attrs);
        out.push('>');
    }

    if rest.contains('<') {
        // Any remaining '<' had no matching '>' and was dropped above; only plain text reaches here
    } else {
        out.push_str(rest);
    }
    out
}

fn find_tag_end(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 1usize;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) => {
                if b == q {
                    quote = None;
                }
            }
            None => {
                if b == b'"' || b == b'\'' {
                    quote = Some(b);
                } else if b == b'>' {
                    return Some(i);
                }
            }
        }
        i += 1;
    }
    None
}

fn skip_until_closing_tag<'a>(mut rest: &'a str, tag: &str) -> &'a str {
    let close_prefix = format!("</{tag}");
    loop {
        let lower = rest.to_ascii_lowercase();
        let Some(pos) = lower.find(&close_prefix) else {
            return "";
        };
        let after_name = &rest[pos + close_prefix.len()..];
        let boundary_ok = after_name
            .chars()
            .next()
            .map(|c| c == '>' || c == '/' || c.is_ascii_whitespace())
            .unwrap_or(false);
        if boundary_ok {
            if let Some(gt) = after_name.find('>') {
                return &after_name[gt + 1..];
            }
            return "";
        }
        rest = &rest[pos + close_prefix.len()..];
    }
}

fn is_blocked_content_tag(tag: &str) -> bool {
    matches!(
        tag,
        "script"
            | "style"
            | "noscript"
            | "iframe"
            | "object"
            | "embed"
            | "svg"
            | "math"
            | "template"
            | "textarea"
            | "title"
            | "xmp"
            | "noembed"
            | "noframes"
    )
}

fn is_void_reader_tag(tag: &str) -> bool {
    matches!(tag, "br" | "hr" | "img" | "col")
}

fn is_allowed_reader_tag(tag: &str) -> bool {
    matches!(
        tag,
        "p" | "br"
            | "hr"
            | "div"
            | "span"
            | "section"
            | "article"
            | "main"
            | "aside"
            | "header"
            | "footer"
            | "nav"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "blockquote"
            | "pre"
            | "code"
            | "kbd"
            | "samp"
            | "var"
            | "em"
            | "strong"
            | "b"
            | "i"
            | "u"
            | "s"
            | "del"
            | "ins"
            | "mark"
            | "small"
            | "sub"
            | "sup"
            | "abbr"
            | "cite"
            | "q"
            | "time"
            | "address"
            | "ul"
            | "ol"
            | "li"
            | "dl"
            | "dt"
            | "dd"
            | "table"
            | "thead"
            | "tbody"
            | "tfoot"
            | "tr"
            | "th"
            | "td"
            | "caption"
            | "colgroup"
            | "col"
            | "a"
            | "img"
            | "figure"
            | "figcaption"
            | "picture"
    )
}

fn sanitize_tag_attributes(tag: &str, raw_attrs: &str) -> String {
    let mut out = String::new();
    let bytes = raw_attrs.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        // Skip whitespace and stray '/' (prevents `<img/onerror=...>` bypasses)
        while i < bytes.len()
            && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/' || bytes[i] == 0)
        {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }

        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let attr_name = raw_attrs[name_start..i].to_ascii_lowercase();

        // Skip whitespace before potential '='
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }

        let attr_val = if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let q = bytes[i];
                i += 1;
                let val_start = i;
                while i < bytes.len() && bytes[i] != q {
                    i += 1;
                }
                let val = &raw_attrs[val_start..i];
                if i < bytes.len() {
                    i += 1;
                }
                val
            } else {
                let val_start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                &raw_attrs[val_start..i]
            }
        } else {
            ""
        };

        if attr_name.is_empty()
            || attr_name.starts_with("on")
            || matches!(
                attr_name.as_str(),
                "style" | "srcdoc" | "formaction" | "action" | "srcset" | "id" | "name" | "ping"
            )
        {
            continue;
        }

        let decoded_val = decode_html_entities(attr_val);
        let kept: Option<String> = match (tag, attr_name.as_str()) {
            ("a", "href") => {
                if is_safe_reader_url(&decoded_val, false) {
                    Some(decoded_val)
                } else {
                    None
                }
            }
            ("a", "target") => {
                if decoded_val.trim().eq_ignore_ascii_case("_blank") {
                    Some("_blank".to_string())
                } else {
                    None
                }
            }
            ("a", "rel") => Some("noopener noreferrer".to_string()),
            ("img", "src") => {
                if is_safe_reader_url(&decoded_val, true) {
                    Some(decoded_val)
                } else {
                    None
                }
            }
            ("img", "width" | "height") => {
                let digits: String = decoded_val
                    .trim()
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if digits.is_empty() {
                    None
                } else {
                    Some(digits)
                }
            }
            ("th" | "td" | "col" | "colgroup", "colspan" | "rowspan" | "span") => {
                let digits: String = decoded_val
                    .trim()
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if digits.is_empty() {
                    None
                } else {
                    Some(digits)
                }
            }
            ("ol", "start") => {
                let digits: String = decoded_val
                    .trim()
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if digits.is_empty() {
                    None
                } else {
                    Some(digits)
                }
            }
            ("time", "datetime") => Some(decoded_val),
            (_, "title" | "alt" | "dir" | "lang" | "aria-label") => Some(decoded_val),
            _ => None,
        };

        if let Some(val) = kept {
            out.push(' ');
            out.push_str(&attr_name);
            out.push_str("=\"");
            push_html_attr_escaped(&mut out, &val);
            out.push('"');
        }
    }

    if tag == "a" && out.contains(" href=") && !out.contains(" rel=") {
        out.push_str(" rel=\"noopener noreferrer\"");
    }
    out
}

fn push_html_attr_escaped(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
}

fn decode_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after_amp = &rest[amp + 1..];

        if let Some(hex_body) = after_amp
            .strip_prefix("#x")
            .or_else(|| after_amp.strip_prefix("#X"))
        {
            let digits_len = hex_body
                .bytes()
                .take(7)
                .take_while(|b| b.is_ascii_hexdigit())
                .count();
            if digits_len > 0 {
                if let Ok(code) = u32::from_str_radix(&hex_body[..digits_len], 16) {
                    if let Some(ch) = char::from_u32(code) {
                        out.push(ch);
                        let skip = if hex_body.as_bytes().get(digits_len) == Some(&b';') {
                            digits_len + 1
                        } else {
                            digits_len
                        };
                        rest = &hex_body[skip..];
                        continue;
                    }
                }
            }
        } else if let Some(dec_body) = after_amp.strip_prefix('#') {
            let digits_len = dec_body
                .bytes()
                .take(7)
                .take_while(|b| b.is_ascii_digit())
                .count();
            if digits_len > 0 {
                if let Ok(code) = dec_body[..digits_len].parse::<u32>() {
                    if let Some(ch) = char::from_u32(code) {
                        out.push(ch);
                        let skip = if dec_body.as_bytes().get(digits_len) == Some(&b';') {
                            digits_len + 1
                        } else {
                            digits_len
                        };
                        rest = &dec_body[skip..];
                        continue;
                    }
                }
            }
        } else if let Some(semi) = after_amp.find(';').filter(|&p| p <= 16) {
            let name = &after_amp[..semi];
            let decoded = match name.to_ascii_lowercase().as_str() {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                "colon" => Some(':'),
                "tab" => Some('\t'),
                "newline" => Some('\n'),
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after_amp[semi + 1..];
                continue;
            }
        }

        out.push('&');
        rest = after_amp;
    }

    out.push_str(rest);
    out
}

fn is_safe_reader_url(url: &str, allow_raster_data: bool) -> bool {
    let collapsed: String = url
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && !c.is_control())
        .collect();
    if collapsed.is_empty() {
        return false;
    }
    let lower = collapsed.to_ascii_lowercase();

    if lower.starts_with("javascript:")
        || lower.starts_with("vbscript:")
        || lower.starts_with("rustplorer:")
        || lower.starts_with("about:")
        || lower.starts_with("file:")
        || lower.starts_with("blob:")
    {
        return false;
    }

    if lower.starts_with("data:") {
        if !allow_raster_data {
            return false;
        }
        if let Some(after) = lower.strip_prefix("data:image/") {
            let Some(subtype) = after.split([';', ',']).next() else {
                return false;
            };
            return after.contains(',')
                && matches!(
                    subtype,
                    "png" | "jpeg" | "jpg" | "webp" | "gif" | "x-icon" | "vnd.microsoft.icon" | "bmp" | "avif"
                );
        }
        return false;
    }

    if lower.starts_with("http://") || lower.starts_with("https://") {
        if let Ok(parsed) = url::Url::parse(&collapsed) {
            let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
            return !host.is_empty() && host != "rustplorer" && !host.starts_with("rustplorer.");
        }
        return false;
    }

    if lower.starts_with("mailto:") {
        return !allow_raster_data;
    }

    // Allow fragment links (`#section`) and relative paths (`/article/1`), disallow unknown `scheme:`
    if lower.starts_with('#') || lower.starts_with('/') {
        return !lower.starts_with("//rustplorer.");
    }

    // Relative URL without scheme (no ':' before first '/')
    let before_slash = lower.split(['/', '?', '#']).next().unwrap_or("");
    !before_slash.contains(':')
}
