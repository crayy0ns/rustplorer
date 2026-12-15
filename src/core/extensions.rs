use crate::error::{BrowserError, Result};
use chrono::Utc;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};
use url::Url;
use zip::ZipArchive;

pub const MAX_XPI_UNPACKED_BYTES: u64 = 50 * 1024 * 1024; // 50 MB
pub const MAX_XPI_ENTRIES: usize = 2000;
pub const MAX_XPI_DOWNLOAD_BYTES: usize = 50 * 1024 * 1024; // 50 MB

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum IconSpec {
    Single(String),
    Map(HashMap<String, String>),
}

impl IconSpec {
    pub fn best_icon(&self) -> Option<String> {
        match self {
            IconSpec::Single(s) => {
                let t = s.trim();
                if t.is_empty() {
                    None
                } else {
                    Some(t.trim_start_matches('/').to_string())
                }
            }
            IconSpec::Map(map) => {
                let mut entries: Vec<(u32, &str)> = map
                    .iter()
                    .filter_map(|(k, v)| {
                        let t = v.trim();
                        if t.is_empty() {
                            None
                        } else {
                            Some((k.parse::<u32>().unwrap_or(0), t))
                        }
                    })
                    .collect();
                entries.sort_by_key(|(sz, _)| *sz);
                // Prefer 48 or 64 or largest available
                entries
                    .iter()
                    .find(|(sz, _)| *sz >= 32)
                    .or_else(|| entries.last())
                    .map(|(_, p)| p.trim_start_matches('/').to_string())
            }
        }
    }
}

fn deserialize_opt_icon_spec<'de, D>(deserializer: D) -> std::result::Result<Option<IconSpec>, D::Error>
where
    D: Deserializer<'de>,
{
    Option::<IconSpec>::deserialize(deserializer)
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ActionSpec {
    #[serde(default)]
    pub default_popup: Option<String>,
    #[serde(default)]
    pub default_title: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_icon_spec")]
    pub default_icon: Option<IconSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct OptionsUiSpec {
    #[serde(default)]
    pub page: Option<String>,
    #[serde(default)]
    pub open_in_tab: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BackgroundSpec {
    #[serde(default)]
    pub scripts: Vec<String>,
    #[serde(default)]
    pub page: Option<String>,
    #[serde(default)]
    pub service_worker: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GeckoSettings {
    #[serde(default)]
    pub id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BrowserSpecificSettings {
    #[serde(default)]
    pub gecko: Option<GeckoSettings>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ContentScriptSpec {
    #[serde(default)]
    pub matches: Vec<String>,
    #[serde(default)]
    pub exclude_matches: Vec<String>,
    #[serde(default)]
    pub js: Vec<String>,
    #[serde(default)]
    pub css: Vec<String>,
    #[serde(default)]
    pub run_at: Option<String>,
    #[serde(default)]
    pub all_frames: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WebExtensionManifest {
    #[serde(default)]
    pub manifest_version: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub default_locale: Option<String>,
    #[serde(default)]
    pub icons: HashMap<String, String>,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub host_permissions: Vec<String>,
    #[serde(default)]
    pub content_scripts: Vec<ContentScriptSpec>,
    #[serde(default)]
    pub action: Option<ActionSpec>,
    #[serde(default)]
    pub browser_action: Option<ActionSpec>,
    #[serde(default)]
    pub options_ui: Option<OptionsUiSpec>,
    #[serde(default)]
    pub options_page: Option<String>,
    #[serde(default)]
    pub background: Option<BackgroundSpec>,
    #[serde(default)]
    pub browser_specific_settings: Option<BrowserSpecificSettings>,
    #[serde(default)]
    pub applications: Option<BrowserSpecificSettings>,
    #[serde(default)]
    pub sidebar_action: Option<serde_json::Value>,
    #[serde(default)]
    pub devtools_page: Option<String>,
}

impl WebExtensionManifest {
    pub fn effective_action(&self) -> Option<&ActionSpec> {
        self.action.as_ref().or(self.browser_action.as_ref())
    }

    pub fn effective_options_page(&self) -> Option<String> {
        self.options_ui
            .as_ref()
            .and_then(|o| o.page.clone())
            .or_else(|| self.options_page.clone())
            .map(|p| p.trim_start_matches('/').to_string())
            .filter(|p| !p.is_empty())
    }

    pub fn effective_popup_page(&self) -> Option<String> {
        self.effective_action()
            .and_then(|a| a.default_popup.as_deref())
            .map(|p| p.trim_start_matches('/').to_string())
            .filter(|p| !p.is_empty())
    }

    pub fn effective_icon_path(&self) -> Option<String> {
        if let Some(action_icon) = self
            .effective_action()
            .and_then(|a| a.default_icon.as_ref())
            .and_then(|i| i.best_icon())
        {
            return Some(action_icon);
        }
        if !self.icons.is_empty() {
            return IconSpec::Map(self.icons.clone()).best_icon();
        }
        None
    }

    pub fn gecko_id(&self) -> Option<String> {
        self.browser_specific_settings
            .as_ref()
            .and_then(|b| b.gecko.as_ref())
            .and_then(|g| g.id.clone())
            .or_else(|| {
                self.applications
                    .as_ref()
                    .and_then(|a| a.gecko.as_ref())
                    .and_then(|g| g.id.clone())
            })
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionRecord {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub enabled: bool,
    pub install_dir: String,
    pub source_url: String,
    pub manifest_json: String,
    pub popup_path: Option<String>,
    pub options_path: Option<String>,
    pub icon_path: Option<String>,
    pub compat_status: String,
    pub compat_notes: String,
    pub installed_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub enabled: bool,
    pub source_url: String,
    pub popup_path: Option<String>,
    pub options_path: Option<String>,
    pub icon_url: Option<String>,
    pub permissions: Vec<String>,
    pub compat_status: String,
    pub compat_notes: String,
    pub installed_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionToolbarItem {
    pub id: String,
    pub name: String,
    pub title: String,
    pub icon_url: Option<String>,
    pub has_popup: bool,
    pub has_options: bool,
    pub compat_status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AmoAddonResult {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub summary: String,
    pub version: String,
    pub author: String,
    pub icon_url: Option<String>,
    pub download_url: Option<String>,
    pub homepage_url: Option<String>,
    pub users_count: u64,
    pub rating: f64,
}

#[derive(Debug, Deserialize)]
struct LocaleMessageEntry {
    #[serde(default)]
    message: String,
}

/// Loads `_locales/<locale>/messages.json` (with fallback to `_locales/en/messages.json`).
pub fn load_locale_messages(ext_dir: &Path, default_locale: Option<&str>) -> HashMap<String, String> {
    let mut candidates = Vec::new();
    if let Some(loc) = default_locale {
        let clean = loc.trim().replace('-', "_");
        if !clean.is_empty() && is_safe_relative_path(&clean) {
            candidates.push(clean);
        }
        if let Some((lang, _)) = loc.split_once(['-', '_']) {
            if !lang.is_empty() && is_safe_relative_path(lang) {
                candidates.push(lang.to_string());
            }
        }
    }
    candidates.push("en".to_string());
    candidates.push("en_US".to_string());

    for locale in candidates {
        let msg_path = ext_dir.join("_locales").join(&locale).join("messages.json");
        if let Ok(raw) = std::fs::read_to_string(&msg_path) {
            let clean_raw = raw.trim_start_matches('\u{feff}');
            if let Ok(parsed) = serde_json::from_str::<HashMap<String, LocaleMessageEntry>>(clean_raw) {
                return parsed
                    .into_iter()
                    .map(|(k, v)| (k, v.message))
                    .collect();
            }
        }
    }
    HashMap::new()
}

/// Resolves `__MSG_key__` placeholders in `input` using `messages`.
pub fn resolve_i18n_placeholders(input: &str, messages: &HashMap<String, String>) -> String {
    if !input.contains("__MSG_") {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("__MSG_") {
        out.push_str(&rest[..start]);
        let after_prefix = &rest[start + 6..];
        if let Some(end) = after_prefix.find("__") {
            let key = &after_prefix[..end];
            if let Some(val) = messages.get(key).or_else(|| {
                let lower = key.to_ascii_lowercase();
                messages
                    .iter()
                    .find(|(k, _)| k.to_ascii_lowercase() == lower)
                    .map(|(_, v)| v)
            }) {
                out.push_str(val);
            } else {
                out.push_str(&rest[start..start + 6 + end + 2]);
            }
            rest = &after_prefix[end + 2..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

/// Validates that a ZIP entry or relative extension path has no traversal, drive prefixes, or absolute components.
pub fn is_safe_relative_path(raw: &str) -> bool {
    if raw.is_empty() || raw.contains('\0') {
        return false;
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return false;
    }
    // Reject Windows drive prefixes like C:foo or C:\foo
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return false;
    }
    let normalized = raw.replace('\\', "/");
    for seg in normalized.split('/') {
        if seg == ".." {
            return false;
        }
    }
    let path = Path::new(&normalized);
    for comp in path.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    true
}

/// Sanitizes an extension ID so it is safe for filesystem directory names and `rustplorer://ext/<id>/`.
pub fn sanitize_extension_id(raw: &str) -> String {
    let filtered: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' || c == '@' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = filtered.trim_matches('.').to_string();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." || trimmed.contains("..") {
        format!("ext-{}", uuid::Uuid::new_v4().simple())
    } else {
        trimmed
    }
}

/// Classifies extension compatibility and notes Firefox-only or privileged APIs.
pub fn classify_compatibility(manifest: &WebExtensionManifest) -> (String, String) {
    let privileged_apis = [
        "webRequestBlocking",
        "webRequest",
        "nativeMessaging",
        "declarativeNetRequest",
        "declarativeNetRequestWithHostAccess",
        "proxy",
        "privacy",
        "pkcs11",
        "dns",
        "captivePortal",
        "theme",
        "experiments",
        "geckoProfiler",
        "cookies",
        "downloads",
        "history",
        "bookmarks",
        "management",
        "contextMenus",
        "notifications",
        "alarms",
        "webNavigation",
        "scripting",
    ];

    let mut unsupported: Vec<String> = Vec::new();
    for perm in &manifest.permissions {
        if privileged_apis.contains(&perm.as_str()) && !unsupported.contains(perm) {
            unsupported.push(perm.clone());
        }
    }
    if manifest.sidebar_action.is_some() {
        unsupported.push("sidebar_action".to_string());
    }
    if manifest.devtools_page.is_some() {
        unsupported.push("devtools_page".to_string());
    }

    let has_background = manifest.background.as_ref().is_some_and(|b| {
        !b.scripts.is_empty() || b.page.is_some() || b.service_worker.is_some()
    });

    if unsupported.is_empty() && !has_background {
        ("full".to_string(), "Full content-script & popup support".to_string())
    } else if unsupported.is_empty() && has_background {
        (
            "partial".to_string(),
            "Background script/service worker runs in shim mode; content scripts & popup active"
                .to_string(),
        )
    } else {
        let mut notes = format!(
            "Partial support — privileged APIs shimmed or unavailable: {}",
            unsupported.join(", ")
        );
        if has_background {
            notes.push_str("; background script limited");
        }
        ("partial".to_string(), notes)
    }
}

/// Safely extracts an `.xpi` / `.zip` archive into `ext_root_dir/<ext_id>/` with ZIP-slip & zip-bomb guards.
pub fn install_xpi_bytes(
    bytes: &[u8],
    ext_root_dir: &Path,
    source_url: &str,
) -> Result<ExtensionRecord> {
    std::fs::create_dir_all(ext_root_dir)?;
    let cursor = Cursor::new(bytes);
    let mut archive = ZipArchive::new(cursor)
        .map_err(|e| BrowserError::InvalidInput(format!("Invalid XPI/ZIP archive: {e}")))?;

    if archive.len() > MAX_XPI_ENTRIES {
        return Err(BrowserError::InvalidInput(format!(
            "Archive exceeds maximum entry count ({MAX_XPI_ENTRIES})"
        )));
    }

    let staging_dir = ext_root_dir.join(format!(".staging-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&staging_dir)?;

    let extract_res = (|| -> Result<ExtensionRecord> {
        let mut total_unpacked: u64 = 0;

        for idx in 0..archive.len() {
            let mut file = archive.by_index(idx).map_err(|e| {
                BrowserError::InvalidInput(format!("Corrupt archive entry #{idx}: {e}"))
            })?;

            if file.is_symlink() {
                return Err(BrowserError::InvalidInput(format!(
                    "Symlinks are forbidden in extensions: {}",
                    file.name()
                )));
            }
            if let Some(mode) = file.unix_mode() {
                // Reject unix symlink file type (0o120000)
                if (mode & 0o170000) == 0o120000 {
                    return Err(BrowserError::InvalidInput(format!(
                        "Symlink mode forbidden in extensions: {}",
                        file.name()
                    )));
                }
            }

            let raw_name = file.name().to_string();
            if !is_safe_relative_path(&raw_name) {
                return Err(BrowserError::InvalidInput(format!(
                    "Unsafe path in XPI archive: {raw_name}"
                )));
            }

            let rel_path = PathBuf::from(raw_name.replace('\\', "/"));
            let dest_path = staging_dir.join(&rel_path);

            if file.is_dir() || raw_name.ends_with('/') {
                std::fs::create_dir_all(&dest_path)?;
                continue;
            }

            if let Some(parent) = dest_path.parent() {
                std::fs::create_dir_all(parent)?;
            }

            let remaining = MAX_XPI_UNPACKED_BYTES.saturating_sub(total_unpacked);
            let mut buf = Vec::new();
            let mut limited = (&mut file).take(remaining + 1);
            limited.read_to_end(&mut buf)?;

            if (buf.len() as u64) > remaining {
                return Err(BrowserError::InvalidInput(
                    "Extension exceeds 50 MB unpacked size limit".to_string(),
                ));
            }
            total_unpacked += buf.len() as u64;
            std::fs::write(&dest_path, &buf)?;
        }

        let manifest_path = staging_dir.join("manifest.json");
        let manifest_raw = std::fs::read_to_string(&manifest_path).map_err(|_| {
            BrowserError::InvalidInput("Extension archive missing manifest.json".to_string())
        })?;
        let manifest_clean = manifest_raw.trim_start_matches('\u{feff}').to_string();
        let manifest: WebExtensionManifest = serde_json::from_str(&manifest_clean).map_err(|e| {
            BrowserError::InvalidInput(format!("Invalid manifest.json: {e}"))
        })?;

        let raw_id = manifest
            .gecko_id()
            .unwrap_or_else(|| format!("{}@rustplorer.local", manifest.name.to_ascii_lowercase()));
        let ext_id = sanitize_extension_id(&raw_id);
        let final_dir = ext_root_dir.join(&ext_id);

        if final_dir.exists() {
            std::fs::remove_dir_all(&final_dir)?;
        }
        std::fs::rename(&staging_dir, &final_dir)?;

        let messages = load_locale_messages(&final_dir, manifest.default_locale.as_deref());
        let name = resolve_i18n_placeholders(&manifest.name, &messages);
        let description = manifest
            .description
            .as_deref()
            .map(|d| resolve_i18n_placeholders(d, &messages))
            .unwrap_or_default();
        let popup_path = manifest.effective_popup_page();
        let options_path = manifest.effective_options_page();
        let icon_path = manifest.effective_icon_path();
        let (compat_status, compat_notes) = classify_compatibility(&manifest);

        Ok(ExtensionRecord {
            id: ext_id,
            name: if name.trim().is_empty() {
                "Unnamed Extension".to_string()
            } else {
                name
            },
            version: if manifest.version.trim().is_empty() {
                "0.0.0".to_string()
            } else {
                manifest.version.clone()
            },
            description,
            enabled: true,
            install_dir: final_dir.to_string_lossy().to_string(),
            source_url: source_url.to_string(),
            manifest_json: manifest_clean,
            popup_path,
            options_path,
            icon_path,
            compat_status,
            compat_notes,
            installed_at: Utc::now().timestamp(),
        })
    })();

    if extract_res.is_err() && staging_dir.exists() {
        let _ = std::fs::remove_dir_all(&staging_dir);
    }
    extract_res
}

/// Evaluates a WebExtension match pattern (e.g. `<all_urls>`, `*://*.example.com/*`) against a URL.
pub fn matches_pattern(pattern: &str, target_url: &str) -> bool {
    let pat = pattern.trim();
    if pat.is_empty() {
        return false;
    }
    let Ok(url) = Url::parse(target_url) else {
        return false;
    };
    let scheme = url.scheme().to_ascii_lowercase();

    if pat == "<all_urls>" {
        return matches!(scheme.as_str(), "http" | "https" | "ws" | "wss" | "ftp");
    }

    let Some((pat_scheme, rest)) = pat.split_once("://") else {
        return false;
    };
    let pat_scheme_low = pat_scheme.to_ascii_lowercase();
    if pat_scheme_low == "*" {
        if scheme != "http" && scheme != "https" {
            return false;
        }
    } else if pat_scheme_low != scheme {
        return false;
    }

    let (pat_host, pat_path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => return false,
    };

    if scheme == "file" {
        if !pat_host.is_empty() {
            return false;
        }
        return wildcard_match(pat_path, url.path());
    }

    let Some(url_host) = url.host_str() else {
        return false;
    };
    let url_host_low = url_host.to_ascii_lowercase();
    let pat_host_low = pat_host.to_ascii_lowercase();

    if pat_host_low != "*" {
        if let Some(domain) = pat_host_low.strip_prefix("*.") {
            if url_host_low != domain && !url_host_low.ends_with(&format!(".{domain}")) {
                return false;
            }
        } else if pat_host_low.contains('*') || url_host_low != pat_host_low {
            return false;
        }
    }

    let mut url_path_and_query = url.path().to_string();
    if let Some(q) = url.query() {
        url_path_and_query.push('?');
        url_path_and_query.push_str(q);
    }
    wildcard_match(pat_path, &url_path_and_query)
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_idx: Option<usize> = None;
    let mut match_idx = 0usize;

    while ti < t.len() {
        if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(si) = star_idx {
            pi = si + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }

    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Returns true when a content script's `matches` and `exclude_matches` apply to `url`.
pub fn matches_content_script(script: &ContentScriptSpec, url: &str) -> bool {
    let included = script.matches.iter().any(|p| matches_pattern(p, url));
    if !included {
        return false;
    }
    let excluded = script
        .exclude_matches
        .iter()
        .any(|p| matches_pattern(p, url));
    !excluded
}

/// Validates that an AMO download URL targets `https://addons.mozilla.org/` or `https://*.mozilla.net/`.
pub fn is_valid_amo_download_url(raw_url: &str) -> bool {
    let Ok(parsed) = Url::parse(raw_url.trim()) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host_low = host.to_ascii_lowercase();
    host_low == "addons.mozilla.org" || host_low.ends_with(".mozilla.net")
}

#[derive(Debug, Deserialize)]
struct AmoSearchResponse {
    #[serde(default)]
    results: Vec<AmoApiAddon>,
}

#[derive(Debug, Deserialize)]
struct AmoApiAddon {
    #[serde(default)]
    guid: Option<String>,
    #[serde(default)]
    slug: String,
    #[serde(default)]
    name: serde_json::Value,
    #[serde(default)]
    summary: serde_json::Value,
    #[serde(default)]
    icon_url: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    average_daily_users: Option<u64>,
    #[serde(default)]
    ratings: Option<AmoRatings>,
    #[serde(default)]
    authors: Vec<AmoAuthor>,
    #[serde(default)]
    current_version: Option<AmoVersion>,
}

#[derive(Debug, Deserialize)]
struct AmoRatings {
    #[serde(default)]
    average: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct AmoAuthor {
    #[serde(default)]
    name: String,
}

#[derive(Debug, Deserialize)]
struct AmoVersion {
    #[serde(default)]
    version: String,
    #[serde(default)]
    file: Option<AmoFile>,
    #[serde(default)]
    files: Vec<AmoFile>,
}

#[derive(Debug, Deserialize)]
struct AmoFile {
    #[serde(default)]
    url: Option<String>,
}

fn extract_amo_localized(val: &serde_json::Value) -> String {
    if let Some(s) = val.as_str() {
        return s.to_string();
    }
    if let Some(map) = val.as_object() {
        if let Some(en) = map.get("en-US").and_then(|v| v.as_str()) {
            return en.to_string();
        }
        if let Some(first) = map.values().find_map(|v| v.as_str()) {
            return first.to_string();
        }
    }
    String::new()
}

/// Parses the JSON body returned by the AMO v5 addons search API.
pub fn parse_amo_search_results(body: &str) -> Result<Vec<AmoAddonResult>> {
    let parsed: AmoSearchResponse = serde_json::from_str(body)?;

    Ok(parsed
        .results
        .into_iter()
        .map(|item| {
            let version = item
                .current_version
                .as_ref()
                .map(|v| v.version.clone())
                .unwrap_or_default();
            let download_url = item
                .current_version
                .and_then(|v| {
                    v.file
                        .and_then(|f| f.url)
                        .or_else(|| v.files.into_iter().find_map(|f| f.url))
                })
                .filter(|u| is_valid_amo_download_url(u));
            let author = item
                .authors
                .first()
                .map(|a| a.name.clone())
                .unwrap_or_else(|| "Mozilla Add-ons".to_string());
            AmoAddonResult {
                id: item.guid.unwrap_or_else(|| item.slug.clone()),
                slug: item.slug,
                name: extract_amo_localized(&item.name),
                summary: extract_amo_localized(&item.summary),
                version,
                author,
                icon_url: item.icon_url,
                download_url,
                homepage_url: item.url,
                users_count: item.average_daily_users.unwrap_or(0),
                rating: item.ratings.and_then(|r| r.average).unwrap_or(0.0),
            }
        })
        .collect())
}

/// Queries the public Mozilla Add-ons (AMO) v5 search API for Firefox extensions.
pub async fn search_amo_addons(
    client: &reqwest::Client,
    query: &str,
) -> Result<Vec<AmoAddonResult>> {
    let mut endpoint = Url::parse("https://addons.mozilla.org/api/v5/addons/search/")?;
    endpoint
        .query_pairs_mut()
        .append_pair("app", "firefox")
        .append_pair("type", "extension")
        .append_pair("sort", "users")
        .append_pair("page_size", "12")
        .append_pair("q", query.trim());

    let resp = client
        .get(endpoint)
        .header(reqwest::header::USER_AGENT, "Rustplorer/1.0")
        .send()
        .await?
        .error_for_status()?;
    let body = resp.text().await?;
    parse_amo_search_results(&body)
}

/// Downloads an `.xpi` package from AMO after validating the host is `addons.mozilla.org` or `*.mozilla.net`.
pub async fn download_amo_xpi(client: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    if !is_valid_amo_download_url(url) {
        return Err(BrowserError::InvalidInput(
            "AMO download URL must use https://addons.mozilla.org/ or https://*.mozilla.net/"
                .to_string(),
        ));
    }
    let resp = client
        .get(url.trim())
        .header(reqwest::header::USER_AGENT, "Rustplorer/1.0")
        .send()
        .await?
        .error_for_status()?;
    if !is_valid_amo_download_url(resp.url().as_str()) {
        return Err(BrowserError::InvalidInput(
            "AMO download redirected to an untrusted host".to_string(),
        ));
    }
    if let Some(len) = resp.content_length() {
        if len > MAX_XPI_DOWNLOAD_BYTES as u64 {
            return Err(BrowserError::InvalidInput(
                "Extension download exceeds 50 MB limit".to_string(),
            ));
        }
    }
    let bytes = resp.bytes().await?;
    if bytes.len() > MAX_XPI_DOWNLOAD_BYTES {
        return Err(BrowserError::InvalidInput(
            "Extension download exceeds 50 MB limit".to_string(),
        ));
    }
    Ok(bytes.to_vec())
}

fn to_safe_js_json<T: serde::Serialize + ?Sized>(val: &T, fallback: &str) -> String {
    serde_json::to_string(val)
        .unwrap_or_else(|_| fallback.to_string())
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

/// Builds the isolated `browser` & `chrome` WebExtension API shim script for an extension.
pub fn build_webextension_shim_js(
    ext: &ExtensionRecord,
    storage_data: &HashMap<String, serde_json::Value>,
    messages: &HashMap<String, String>,
) -> String {
    let ext_id_json = to_safe_js_json(&ext.id, "\"\"");
    let ext_base_url = crate::browser::protocol::extension_asset_url(&ext.id, "");
    let ext_base_url_json = to_safe_js_json(&ext_base_url, "\"\"");
    let manifest_val: serde_json::Value =
        serde_json::from_str(ext.manifest_json.trim_start_matches('\u{feff}').trim())
            .unwrap_or_else(|_| serde_json::json!({}));
    let manifest_json = to_safe_js_json(&manifest_val, "{}");
    let storage_json = to_safe_js_json(storage_data, "{}");
    let messages_json = to_safe_js_json(messages, "{}");
    let platform_os = if cfg!(target_os = "windows") {
        "win"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    };
    let platform_arch = if cfg!(target_arch = "aarch64") {
        "arm"
    } else if cfg!(target_arch = "x86") {
        "x86-32"
    } else {
        "x86-64"
    };

    format!(
        r#"
const __extId = {ext_id_json};
const __extBaseUrl = {ext_base_url_json};
const __manifest = {manifest_json};
const __storage = Object.assign({{}}, {storage_json});
const __messages = {messages_json};
const __msgListeners = new Set();
const __storageListeners = new Set();

function __postCmd(payload) {{
  try {{
    if (window.ipc && typeof window.ipc.postMessage === 'function') {{
      window.ipc.postMessage(JSON.stringify(payload));
    }}
  }} catch (_e) {{}}
}}

function __resolveWithCb(promise, cb) {{
  if (typeof cb === 'function') {{
    promise.then((res) => cb(res), () => cb(undefined));
  }}
  return promise;
}}

const __extGetUrl = (p) => __extBaseUrl + String(p || '').replace(/^\/+/, '');

const __localStorage = {{
  get: (keys, cb) => {{
    const out = {{}};
    if (keys == null) {{
      Object.assign(out, __storage);
    }} else if (typeof keys === 'string') {{
      if (Object.prototype.hasOwnProperty.call(__storage, keys)) out[keys] = __storage[keys];
    }} else if (Array.isArray(keys)) {{
      for (const k of keys) {{
        if (Object.prototype.hasOwnProperty.call(__storage, k)) out[k] = __storage[k];
      }}
    }} else if (typeof keys === 'object') {{
      for (const [k, defVal] of Object.entries(keys)) {{
        out[k] = Object.prototype.hasOwnProperty.call(__storage, k) ? __storage[k] : defVal;
      }}
    }}
    return __resolveWithCb(Promise.resolve(out), cb);
  }},
  set: (items, cb) => {{
    const changes = {{}};
    if (items && typeof items === 'object') {{
      for (const [k, v] of Object.entries(items)) {{
        changes[k] = {{ oldValue: __storage[k], newValue: v }};
        __storage[k] = v;
      }}
      __postCmd({{ cmd: 'ext_storage_set', ext_id: __extId, items }});
      for (const fn of __storageListeners) {{
        try {{ fn(changes, 'local'); }} catch (_e) {{}}
      }}
    }}
    return __resolveWithCb(Promise.resolve(), cb);
  }},
  remove: (keys, cb) => {{
    const list = Array.isArray(keys) ? keys : [keys];
    const changes = {{}};
    for (const k of list) {{
      if (typeof k === 'string' && Object.prototype.hasOwnProperty.call(__storage, k)) {{
        changes[k] = {{ oldValue: __storage[k], newValue: undefined }};
        delete __storage[k];
      }}
    }}
    __postCmd({{ cmd: 'ext_storage_remove', ext_id: __extId, keys: list.filter((k) => typeof k === 'string') }});
    for (const fn of __storageListeners) {{
      try {{ fn(changes, 'local'); }} catch (_e) {{}}
    }}
    return __resolveWithCb(Promise.resolve(), cb);
  }},
  clear: (cb) => {{
    for (const k of Object.keys(__storage)) delete __storage[k];
    __postCmd({{ cmd: 'ext_storage_clear', ext_id: __extId }});
    return __resolveWithCb(Promise.resolve(), cb);
  }},
}};

const __noopEvent = () => ({{
  addListener: () => {{}},
  removeListener: () => {{}},
  hasListener: () => false,
}});

const __noopAction = {{
  setBadgeText: (_details, cb) => __resolveWithCb(Promise.resolve(), cb),
  getBadgeText: (_details, cb) => __resolveWithCb(Promise.resolve(''), cb),
  setBadgeBackgroundColor: (_details, cb) => __resolveWithCb(Promise.resolve(), cb),
  setTitle: (_details, cb) => __resolveWithCb(Promise.resolve(), cb),
  getTitle: (_details, cb) => __resolveWithCb(Promise.resolve(__manifest.name || ''), cb),
  setIcon: (_details, cb) => __resolveWithCb(Promise.resolve(), cb),
  setPopup: (_details, cb) => __resolveWithCb(Promise.resolve(), cb),
  enable: (_tabId, cb) => __resolveWithCb(Promise.resolve(), cb),
  disable: (_tabId, cb) => __resolveWithCb(Promise.resolve(), cb),
  onClicked: __noopEvent(),
}};

const __api = {{
  runtime: {{
    id: __extId,
    getManifest: () => __manifest,
    getURL: __extGetUrl,
    getPlatformInfo: (cb) => __resolveWithCb(Promise.resolve({{ os: '{platform_os}', arch: '{platform_arch}' }}), cb),
    getBrowserInfo: (cb) => __resolveWithCb(Promise.resolve({{ name: 'Rustplorer', vendor: 'Rustplorer', version: '1.0', buildID: '1' }}), cb),
    connect: (connectInfo) => ({{
      name: (connectInfo && typeof connectInfo.name === 'string') ? connectInfo.name : '',
      disconnect: () => {{}},
      postMessage: () => {{}},
      onMessage: __noopEvent(),
      onDisconnect: __noopEvent(),
    }}),
    openOptionsPage: (cb) => {{
      __postCmd({{ cmd: 'open_extension_options', ext_id: __extId }});
      return __resolveWithCb(Promise.resolve(), cb);
    }},
    sendMessage: (msg, cb) => {{
      const p = Promise.resolve(undefined);
      return __resolveWithCb(p, cb);
    }},
    onMessage: {{
      addListener: (fn) => {{ if (typeof fn === 'function') __msgListeners.add(fn); }},
      removeListener: (fn) => __msgListeners.delete(fn),
      hasListener: (fn) => __msgListeners.has(fn),
    }},
    lastError: null,
  }},
  extension: {{
    getURL: __extGetUrl,
    inIncognitoContext: false,
  }},
  storage: {{
    local: __localStorage,
    sync: __localStorage,
    managed: __localStorage,
    onChanged: {{
      addListener: (fn) => {{ if (typeof fn === 'function') __storageListeners.add(fn); }},
      removeListener: (fn) => __storageListeners.delete(fn),
    }},
  }},
  i18n: {{
    getUILanguage: () => (typeof navigator !== 'undefined' && navigator.language ? navigator.language : 'en-US'),
    getMessage: (key, substitutions) => {{
      let msg = __messages[key];
      if (!msg && typeof key === 'string') {{
        const low = key.toLowerCase();
        for (const [k, v] of Object.entries(__messages)) {{
          if (k.toLowerCase() === low) {{ msg = v; break; }}
        }}
      }}
      if (!msg) return '';
      if (substitutions != null) {{
        const arr = Array.isArray(substitutions) ? substitutions : [substitutions];
        arr.forEach((s, i) => {{ msg = msg.replace('$' + (i + 1), String(s)); }});
      }}
      return msg;
    }},
  }},
  permissions: {{
    contains: (perms, cb) => {{
      const declared = new Set([
        ...(Array.isArray(__manifest.permissions) ? __manifest.permissions : []),
        ...(Array.isArray(__manifest.host_permissions) ? __manifest.host_permissions : []),
      ]);
      const reqPerms = perms && Array.isArray(perms.permissions) ? perms.permissions : [];
      const reqOrigins = perms && Array.isArray(perms.origins) ? perms.origins : [];
      const ok = reqPerms.every((p) => declared.has(p)) && reqOrigins.every((o) => declared.has(o) || declared.has('<all_urls>'));
      return __resolveWithCb(Promise.resolve(ok), cb);
    }},
    getAll: (cb) => {{
      const permissions = Array.isArray(__manifest.permissions) ? __manifest.permissions : [];
      const origins = Array.isArray(__manifest.host_permissions) ? __manifest.host_permissions : [];
      return __resolveWithCb(Promise.resolve({{ permissions, origins }}), cb);
    }},
    request: (_perms, cb) => __resolveWithCb(Promise.resolve(false), cb),
    remove: (_perms, cb) => __resolveWithCb(Promise.resolve(false), cb),
    onAdded: __noopEvent(),
    onRemoved: __noopEvent(),
  }},
  tabs: {{
    query: (_q, cb) => {{
      const tabs = [{{ id: 1, active: true, url: location.href, title: document.title }}];
      return __resolveWithCb(Promise.resolve(tabs), cb);
    }},
    getCurrent: (cb) => __resolveWithCb(Promise.resolve({{ id: 1, active: true, url: location.href, title: document.title }}), cb),
    sendMessage: (_tabId, _msg, _opts, cb) => {{
      const fn = typeof _opts === 'function' ? _opts : cb;
      return __resolveWithCb(Promise.resolve(undefined), fn);
    }},
    create: (opts, cb) => {{
      const u = opts && typeof opts.url === 'string' ? opts.url : '';
      if (u && (u.startsWith('http://') || u.startsWith('https://'))) {{
        __postCmd({{ cmd: 'open_link_in_tab', url: u, active: opts.active !== false }});
      }}
      return __resolveWithCb(Promise.resolve({{ id: 2, url: u }}), cb);
    }},
  }},
  action: __noopAction,
  browserAction: __noopAction,
}};
"#
    )
}

/// Builds an isolated IIFE injection bundle for all enabled extensions matching `page_url`.
/// Never injects into `about:*` or `rustplorer://*` pages.
pub fn build_extension_injection_script(
    extensions: &[ExtensionRecord],
    storage_by_ext: &HashMap<String, HashMap<String, serde_json::Value>>,
    page_url: &str,
) -> Option<String> {
    let low = page_url.trim().to_ascii_lowercase();
    if !low.starts_with("http://") && !low.starts_with("https://") {
        return None;
    }

    let mut bundles = Vec::new();
    let empty_storage = HashMap::new();

    for ext in extensions {
        if !ext.enabled {
            continue;
        }
        let Ok(manifest) = serde_json::from_str::<WebExtensionManifest>(
            ext.manifest_json.trim_start_matches('\u{feff}'),
        ) else {
            continue;
        };
        let ext_dir = Path::new(&ext.install_dir);

        let mut matched_css = Vec::new();
        let mut matched_js = Vec::new();
        let mut seen_css = HashSet::new();
        let mut seen_js = HashSet::new();

        for cs in &manifest.content_scripts {
            if !matches_content_script(cs, page_url) {
                continue;
            }
            for css_rel in &cs.css {
                let rel = css_rel.trim_start_matches('/');
                if is_safe_relative_path(rel) && seen_css.insert(rel.to_string()) {
                    if let Ok(content) = std::fs::read_to_string(ext_dir.join(rel)) {
                        matched_css.push(content);
                    }
                }
            }
            for js_rel in &cs.js {
                let rel = js_rel.trim_start_matches('/');
                if is_safe_relative_path(rel) && seen_js.insert(rel.to_string()) {
                    if let Ok(content) = std::fs::read_to_string(ext_dir.join(rel)) {
                        matched_js.push(content);
                    }
                }
            }
        }

        if matched_css.is_empty() && matched_js.is_empty() {
            continue;
        }

        let messages = load_locale_messages(ext_dir, manifest.default_locale.as_deref());
        let storage_map = storage_by_ext.get(&ext.id).unwrap_or(&empty_storage);
        let shim = build_webextension_shim_js(ext, storage_map, &messages);

        let mut css_inject = String::new();
        if !matched_css.is_empty() {
            let combined_css = matched_css.join("\n");
            let css_json = serde_json::to_string(&combined_css).unwrap_or_else(|_| "\"\"".into());
            let ext_id_json = serde_json::to_string(&ext.id).unwrap_or_else(|_| "\"\"".into());
            css_inject = format!(
                r#"
try {{
  const __style = document.createElement('style');
  __style.setAttribute('data-rp-ext', {ext_id_json});
  __style.textContent = {css_json};
  (document.head || document.documentElement).appendChild(__style);
}} catch (_e) {{}}
"#
            );
        }

        let js_body = matched_js.join("\n;\n");
        let ext_id_guard = to_safe_js_json(&ext.id, "\"\"");
        bundles.push(format!(
            "(function() {{\nwindow.__rpExtInjected = window.__rpExtInjected || {{}};\nif (window.__rpExtInjected[{ext_id_guard}] === location.href) return;\nwindow.__rpExtInjected[{ext_id_guard}] = location.href;\n{shim}\nconst browser = __api;\nconst chrome = __api;\n{css_inject}\ntry {{\n{js_body}\n}} catch (err) {{ console.warn('[Rustplorer Ext]', __extId, err); }}\n}})();"
        ));
    }

    if bundles.is_empty() {
        None
    } else {
        Some(bundles.join("\n"))
    }
}

/// Builds the initialization script for an extension popup or options page.
pub fn build_extension_page_init_script(
    ext: &ExtensionRecord,
    storage_data: &HashMap<String, serde_json::Value>,
) -> String {
    let ext_dir = Path::new(&ext.install_dir);
    let default_locale = serde_json::from_str::<WebExtensionManifest>(
        ext.manifest_json.trim_start_matches('\u{feff}'),
    )
    .ok()
    .and_then(|m| m.default_locale);
    let messages = load_locale_messages(ext_dir, default_locale.as_deref());
    let shim = build_webextension_shim_js(ext, storage_data, &messages);
    format!(
        "(function() {{\n{shim}\nwindow.browser = __api;\nwindow.chrome = __api;\n}})();"
    )
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct ExtensionPopupContext {
    pub active_tab_url: String,
    pub active_tab_title: String,
    pub active_host: String,
    pub active_blocked_count: u64,
    pub active_whitelisted: bool,
    pub is_light_theme: bool,
    pub icon_url: Option<String>,
}

/// Builds the initialization script for an extension toolbar popup, injecting active-tab context,
/// `Escape` close handling, and a blank-popup watchdog fallback control panel.
pub fn build_extension_popup_init_script(
    ext: &ExtensionRecord,
    storage_data: &HashMap<String, serde_json::Value>,
    ctx: &ExtensionPopupContext,
) -> String {
    let ext_dir = Path::new(&ext.install_dir);
    let default_locale = serde_json::from_str::<WebExtensionManifest>(
        ext.manifest_json.trim_start_matches('\u{feff}'),
    )
    .ok()
    .and_then(|m| m.default_locale);
    let messages = load_locale_messages(ext_dir, default_locale.as_deref());
    let shim = build_webextension_shim_js(ext, storage_data, &messages);
    let ctx_json = to_safe_js_json(ctx, "{}")
        .replace("</script", "<\\/script")
        .replace("</SCRIPT", "<\\/SCRIPT");
    let ext_meta = serde_json::json!({
        "id": ext.id,
        "name": ext.name,
        "version": ext.version,
        "compat_status": ext.compat_status,
        "compat_notes": ext.compat_notes,
        "has_options": ext.options_path.is_some(),
    });
    let ext_meta_json = to_safe_js_json(&ext_meta, "{}")
        .replace("</script", "<\\/script")
        .replace("</SCRIPT", "<\\/SCRIPT");

    format!(
        r#"(function() {{
{shim}
const __rpCtx = {ctx_json};
const __rpExt = {ext_meta_json};
__api.tabs.query = (_q, cb) => {{
  const tabs = [{{
    id: 1,
    active: true,
    currentWindow: true,
    url: __rpCtx.active_tab_url || location.href,
    title: __rpCtx.active_tab_title || document.title || ''
  }}];
  return __resolveWithCb(Promise.resolve(tabs), cb);
}};
__api.windows = {{
  getCurrent: (cb) => __resolveWithCb(Promise.resolve({{ id: 1, focused: true, type: 'normal' }}), cb)
}};
__api.runtime.getBackgroundPage = (cb) => __resolveWithCb(Promise.resolve(null), cb);
window.browser = __api;
window.chrome = __api;

let __rpPopupRuntimeError = false;
window.addEventListener('error', () => {{ __rpPopupRuntimeError = true; }});
window.addEventListener('keydown', (e) => {{
  if (e.key === 'Escape') {{
    e.preventDefault();
    __postCmd({{ cmd: 'close_app_menu' }});
  }}
}});

function __rpEsc(s) {{
  return String(s == null ? '' : s)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}}

function __rpPopupLooksBlank() {{
  const b = document.body;
  if (!b) return true;
  if (b.classList.contains('loading')) return true;
  let cs = null;
  try {{ cs = getComputedStyle(b); }} catch (_e) {{}}
  if (cs) {{
    const op = parseFloat(cs.opacity || '1');
    if (!Number.isNaN(op) && op < 0.1) return true;
    if (cs.visibility === 'hidden' || cs.display === 'none') return true;
  }}
  const textLen = (b.innerText || '').trim().length;
  const h = b.getBoundingClientRect ? b.getBoundingClientRect().height : 0;
  if (textLen === 0 && h < 28) return true;
  return __rpPopupRuntimeError && textLen < 8;
}}

function __rpMountFallbackPanel() {{
  if (document.getElementById('rp-ext-fallback')) return;
  if (document.documentElement) {{
    document.documentElement.style.background = '';
  }}
  const light = !!__rpCtx.is_light_theme;
  const bg = light ? '#ffffff' : '#18181c';
  const surface = light ? '#f4f5f7' : '#212127';
  const hoverSurface = light ? '#e9ebef' : '#2b2b33';
  const border = light ? 'rgba(0,0,0,0.1)' : 'rgba(255,255,255,0.1)';
  const hoverBorder = light ? 'rgba(0,0,0,0.2)' : 'rgba(255,255,255,0.22)';
  const fg = light ? '#111827' : '#f0f0f3';
  const muted = light ? '#4b5563' : '#9b9ba6';
  const accent = light ? '#2563eb' : '#5b8def';
  const accentHover = light ? '#1d4ed8' : '#4a7de0';
  const warnBg = light ? 'rgba(217,119,6,0.12)' : 'rgba(245,158,11,0.14)';
  const warnFg = light ? '#b45309' : '#fbbf24';

  const root = document.createElement('div');
  root.id = 'rp-ext-fallback';
  root.style.cssText = `position:fixed;inset:0;z-index:2147483647;background:${{bg}};color:${{fg}};font-family:"Segoe UI Variable Text","Segoe UI",system-ui,sans-serif;font-size:12.5px;line-height:1.45;padding:14px;box-sizing:border-box;display:flex;flex-direction:column;gap:10px;overflow-y:auto;`;

  const iconHtml = __rpCtx.icon_url
    ? `<img src="${{__rpEsc(__rpCtx.icon_url)}}" alt="" style="width:24px;height:24px;border-radius:5px;object-fit:contain;" />`
    : `<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="${{accent}}" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M19.439 7.85c-.049.322.059.648.289.878l1.568 1.568c.47.47.706 1.087.706 1.704s-.235 1.233-.706 1.704l-1.611 1.611a.98.98 0 0 1-.837.276c-.47-.07-.802-.48-.968-.925a2.501 2.501 0 1 0-3.214 3.214c.446.166.855.497.925.968a.979.979 0 0 1-.276.837l-1.61 1.61a2.404 2.404 0 0 1-1.705.707 2.402 2.402 0 0 1-1.704-.706l-1.568-1.568a1.026 1.026 0 0 0-.877-.29c-.493.074-.84.504-1.02.968a2.5 2.5 0 1 1-3.237-3.237c.464-.18.894-.527.967-1.02a1.026 1.026 0 0 0-.289-.877l-1.568-1.568A2.402 2.402 0 0 1 1.998 12c0-.617.236-1.234.706-1.704L4.315 8.685a.98.98 0 0 1 .837-.276c.47.07.802.48.968.925a2.501 2.501 0 1 0 3.214-3.214c-.446-.166-.855-.497-.925-.968a.979.979 0 0 1 .276-.837l1.61-1.61a2.404 2.404 0 0 1 1.705-.707c.617 0 1.234.236 1.704.706l1.568 1.568c.23.23.556.338.877.29.493-.074.84-.504 1.02-.968a2.5 2.5 0 1 1 3.237 3.237c-.464.18-.894.527-.967 1.02Z"/></svg>`;

  const badgeLabel = String(__rpExt.compat_status || '').toLowerCase() === 'partial' ? 'Background API' : 'Control Panel';
  const activeHost = String(__rpCtx.active_host || '').trim();
  const hostRow = activeHost ? `
    <div style="background:${{surface}};border:1px solid ${{border}};border-radius:9px;padding:10px 12px;display:flex;align-items:center;justify-content:space-between;gap:8px;">
      <div style="min-width:0;">
        <div style="font-weight:600;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;">${{__rpEsc(activeHost)}}</div>
        <div style="font-size:11.5px;color:${{muted}};">${{Number(__rpCtx.active_blocked_count || 0)}} blocked · Shield ${{__rpCtx.active_whitelisted ? 'Paused' : 'Active'}}</div>
      </div>
      <button id="rp-fb-shield" type="button" class="rp-fb-primary" style="background:${{accent}};color:#fff;border:none;border-radius:7px;padding:6px 10px;font-size:11.5px;font-weight:600;cursor:pointer;flex-shrink:0;">
        ${{__rpCtx.active_whitelisted ? 'Resume Shield' : 'Pause Shield'}}
      </button>
    </div>` : `
    <div style="background:${{surface}};border:1px solid ${{border}};border-radius:9px;padding:9px 11px;font-size:11.5px;color:${{muted}};">
      No active website on this tab — per-site Privacy Shield controls appear when browsing a page.
    </div>`;

  const optBtn = __rpExt.has_options
    ? `<button id="rp-fb-options" type="button" class="rp-fb-primary" style="background:${{accent}};color:#fff;border:none;border-radius:7px;padding:7px 10px;font-size:12px;font-weight:600;cursor:pointer;text-align:center;">Open Options / Dashboard</button>`
    : '';

  root.innerHTML = `
    <style>
      #rp-ext-fallback button {{ transition: background 0.12s ease, color 0.12s ease, border-color 0.12s ease, opacity 0.12s ease; }}
      #rp-ext-fallback button:focus-visible {{ outline: 2px solid ${{accent}}; outline-offset: 1px; }}
      #rp-ext-fallback .rp-fb-close:hover {{ background: ${{surface}} !important; color: ${{fg}} !important; border-color: ${{border}} !important; }}
      #rp-ext-fallback .rp-fb-primary:hover {{ background: ${{accentHover}} !important; }}
      #rp-ext-fallback .rp-fb-sec:hover {{ background: ${{hoverSurface}} !important; border-color: ${{hoverBorder}} !important; }}
      #rp-ext-fallback .rp-fb-link:hover {{ color: ${{fg}} !important; }}
    </style>
    <div style="display:flex;align-items:center;gap:10px;padding-bottom:8px;border-bottom:1px solid ${{border}};">
      <div style="width:34px;height:34px;border-radius:8px;background:${{surface}};border:1px solid ${{border}};display:flex;align-items:center;justify-content:center;flex-shrink:0;">${{iconHtml}}</div>
      <div style="min-width:0;flex:1;">
        <div style="display:flex;align-items:center;gap:6px;">
          <span style="font-weight:700;font-size:13.5px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;">${{__rpEsc(__rpExt.name || __rpExt.id)}}</span>
          <span style="font-size:11px;color:${{muted}};">v${{__rpEsc(__rpExt.version || '0.0.0')}}</span>
        </div>
        <span style="display:inline-block;margin-top:2px;font-size:10.5px;font-weight:600;padding:1px 7px;border-radius:999px;background:${{warnBg}};color:${{warnFg}};">${{badgeLabel}}</span>
      </div>
      <button id="rp-fb-close" type="button" class="rp-fb-close" title="Close" aria-label="Close" style="width:26px;height:26px;border-radius:6px;border:1px solid transparent;background:transparent;color:${{muted}};display:inline-flex;align-items:center;justify-content:center;cursor:pointer;flex-shrink:0;padding:0;">
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
      </button>
    </div>
    <div style="background:${{surface}};border:1px solid ${{border}};border-radius:9px;padding:9px 11px;font-size:11.5px;color:${{muted}};">
      ${{__rpEsc(__rpExt.compat_notes || 'This extension popup relies on Firefox background APIs.')}}
      <div style="margin-top:4px;color:${{fg}};font-weight:500;">Rustplorer's native Privacy Shield handles network ad &amp; tracker blocking automatically.</div>
    </div>
    ${{hostRow}}
    <div style="display:flex;flex-direction:column;gap:6px;margin-top:auto;">
      ${{optBtn}}
      <div style="display:flex;gap:6px;">
        <button id="rp-fb-addons" type="button" class="rp-fb-sec" style="flex:1;background:${{surface}};color:${{fg}};border:1px solid ${{border}};border-radius:7px;padding:7px 8px;font-size:12px;font-weight:600;cursor:pointer;">Manage Add-ons</button>
        <button id="rp-fb-disable" type="button" class="rp-fb-sec" style="flex:1;background:${{surface}};color:${{fg}};border:1px solid ${{border}};border-radius:7px;padding:7px 8px;font-size:12px;font-weight:600;cursor:pointer;">Disable</button>
      </div>
      <button id="rp-fb-raw" type="button" class="rp-fb-link" style="background:transparent;color:${{muted}};border:none;padding:4px;font-size:11px;cursor:pointer;text-decoration:underline;">Show Raw Popup</button>
    </div>
  `;

  (document.documentElement || document.body).appendChild(root);
  document.getElementById('rp-fb-close')?.addEventListener('click', () => {{
    __postCmd({{ cmd: 'close_app_menu' }});
  }});
  document.getElementById('rp-fb-shield')?.addEventListener('click', () => {{
    if (activeHost) __postCmd({{ cmd: 'toggle_site_shield', host: activeHost }});
  }});
  document.getElementById('rp-fb-options')?.addEventListener('click', () => {{
    __postCmd({{ cmd: 'open_extension_options', ext_id: __rpExt.id }});
  }});
  document.getElementById('rp-fb-addons')?.addEventListener('click', () => {{
    __postCmd({{ cmd: 'new_tab', url: 'about:addons', group_id: null, active: true }});
  }});
  document.getElementById('rp-fb-disable')?.addEventListener('click', () => {{
    __postCmd({{ cmd: 'toggle_extension', id: __rpExt.id, enabled: false }});
  }});
  document.getElementById('rp-fb-raw')?.addEventListener('click', () => {{
    if (document.body) {{
      document.body.classList.remove('loading');
      document.body.style.opacity = '1';
      document.body.style.visibility = 'visible';
    }}
    root.remove();
  }});
}}

function __rpScheduleWatchdog() {{
  setTimeout(() => {{
    if (__rpPopupLooksBlank()) __rpMountFallbackPanel();
  }}, 420);
}}

if (document.readyState === 'loading') {{
  document.addEventListener('DOMContentLoaded', __rpScheduleWatchdog, {{ once: true }});
}} else {{
  __rpScheduleWatchdog();
}}
}})();"#,
    )
}
