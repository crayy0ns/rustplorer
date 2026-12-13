use crate::core::tabs::TabId;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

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

/// Thread-safe / window-scoped store of extracted Reader Mode articles keyed by TabId.
#[derive(Debug, Default)]
pub struct ReaderStore {
    articles: HashMap<TabId, ReaderArticle>,
}

impl ReaderStore {
    pub fn new() -> Self {
        Self::default()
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
    }
}

/// Strips `<script>`, `<iframe>`, `<object>`, `<embed>`, `<style>`, and inline `on*=` attributes
/// so Reader Mode renders clean, tracker-free HTML.
pub fn sanitize_reader_html(raw: &str) -> String {
    let mut out = raw.to_string();
    for tag in ["script", "style", "iframe", "object", "embed", "noscript", "svg"] {
        out = strip_tag_block(&out, tag);
    }
    // Neutralize inline javascript: hrefs and basic on* event handlers
    out = out.replace("javascript:", "#");
    strip_inline_event_handlers(&out)
}

fn strip_tag_block(html: &str, tag: &str) -> String {
    let open_pat = format!("<{tag}");
    let close_pat = format!("</{tag}>");
    let mut result = String::with_capacity(html.len());
    let mut rest = html;

    loop {
        let lower_rest = rest.to_ascii_lowercase();
        let Some(start) = lower_rest.find(&open_pat) else {
            result.push_str(rest);
            break;
        };
        result.push_str(&rest[..start]);
        let after_open = &rest[start..];
        let lower_after = after_open.to_ascii_lowercase();
        if let Some(end_rel) = lower_after.find(&close_pat) {
            rest = &after_open[end_rel + close_pat.len()..];
        } else if let Some(gt_rel) = after_open.find('>') {
            rest = &after_open[gt_rel + 1..];
        } else {
            break;
        }
    }
    result
}

fn strip_inline_event_handlers(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let lower = html.to_ascii_lowercase();
    let bytes = html.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b' ' && i + 4 < bytes.len() && lower[i + 1..].starts_with("on") {
            // Check if this looks like ` on<event>=`
            let rest = &lower[i + 1..];
            if let Some(eq_idx) = rest.find('=') {
                let attr_name = &rest[..eq_idx];
                if attr_name.len() <= 24
                    && attr_name.chars().all(|c| c.is_ascii_alphabetic())
                {
                    let val_start = i + 1 + eq_idx + 1;
                    let after_eq = html[val_start..].trim_start();
                    let ws_offset = html[val_start..].len() - after_eq.len();
                    let quote_pos = val_start + ws_offset;
                    if quote_pos < bytes.len() {
                        let q = bytes[quote_pos];
                        if q == b'"' || q == b'\'' {
                            if let Some(end_q) = html[quote_pos + 1..].find(q as char) {
                                i = quote_pos + 1 + end_q + 1;
                                continue;
                            }
                        }
                    }
                }
            }
        }
        if let Some(ch) = html[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}
