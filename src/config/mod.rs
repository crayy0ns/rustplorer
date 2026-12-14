pub mod paths;

use crate::error::{BrowserError, Result};
use paths::AppPaths;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TabLayout {
    #[default]
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ReaderTheme {
    Light,
    #[default]
    Sepia,
    Dark,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpeedDialItem {
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub icon: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SearchEngine {
    pub id: String,
    pub name: String,
    pub keyword: String,
    pub url_template: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TabGroupConfig {
    pub id: String,
    pub name: String,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub home_page: String,
    pub restore_session: bool,
    pub newtab_wallpaper: String,
    pub pinned_shortcuts: Vec<SpeedDialItem>,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            home_page: "about:newtab".to_string(),
            restore_session: true,
            newtab_wallpaper: String::new(),
            pinned_shortcuts: vec![
                SpeedDialItem {
                    title: "DuckDuckGo".to_string(),
                    url: "https://duckduckgo.com".to_string(),
                    icon: "".to_string(),
                },
                SpeedDialItem {
                    title: "GitHub".to_string(),
                    url: "https://github.com".to_string(),
                    icon: "".to_string(),
                },
                SpeedDialItem {
                    title: "Wikipedia".to_string(),
                    url: "https://en.wikipedia.org".to_string(),
                    icon: "".to_string(),
                },
                SpeedDialItem {
                    title: "Rust Lang".to_string(),
                    url: "https://www.rust-lang.org".to_string(),
                    icon: "".to_string(),
                },
                SpeedDialItem {
                    title: "MDN Web Docs".to_string(),
                    url: "https://developer.mozilla.org".to_string(),
                    icon: "".to_string(),
                },
                SpeedDialItem {
                    title: "Crates.io".to_string(),
                    url: "https://crates.io".to_string(),
                    icon: "".to_string(),
                },
            ],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceConfig {
    pub theme: ThemeMode,
    pub accent_color: String,
    pub tab_layout: TabLayout,
    pub show_bookmarks_bar: bool,
    pub sidebar_width: u32,
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            accent_color: "#4c8bf5".to_string(),
            tab_layout: TabLayout::Horizontal,
            show_bookmarks_bar: false,
            sidebar_width: 240,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchConfig {
    pub default_engine: String,
    pub engines: Vec<SearchEngine>,
}

impl Default for SearchConfig {
    fn default() -> Self {
        Self {
            default_engine: "duckduckgo".to_string(),
            engines: vec![
                SearchEngine {
                    id: "duckduckgo".to_string(),
                    name: "DuckDuckGo".to_string(),
                    keyword: "@ddg".to_string(),
                    url_template: "https://duckduckgo.com/?q={query}".to_string(),
                },
                SearchEngine {
                    id: "google".to_string(),
                    name: "Google".to_string(),
                    keyword: "@g".to_string(),
                    url_template: "https://www.google.com/search?q={query}".to_string(),
                },
                SearchEngine {
                    id: "brave".to_string(),
                    name: "Brave Search".to_string(),
                    keyword: "@b".to_string(),
                    url_template: "https://search.brave.com/search?q={query}".to_string(),
                },
                SearchEngine {
                    id: "startpage".to_string(),
                    name: "Startpage".to_string(),
                    keyword: "@sp".to_string(),
                    url_template: "https://www.startpage.com/do/search?query={query}".to_string(),
                },
                SearchEngine {
                    id: "kagi".to_string(),
                    name: "Kagi".to_string(),
                    keyword: "@k".to_string(),
                    url_template: "https://kagi.com/search?q={query}".to_string(),
                },
                SearchEngine {
                    id: "youtube".to_string(),
                    name: "YouTube".to_string(),
                    keyword: "@yt".to_string(),
                    url_template: "https://www.youtube.com/results?search_query={query}".to_string(),
                },
                SearchEngine {
                    id: "github".to_string(),
                    name: "GitHub".to_string(),
                    keyword: "@gh".to_string(),
                    url_template: "https://github.com/search?q={query}".to_string(),
                },
                SearchEngine {
                    id: "wikipedia".to_string(),
                    name: "Wikipedia".to_string(),
                    keyword: "@w".to_string(),
                    url_template: "https://en.wikipedia.org/wiki/Special:Search?search={query}".to_string(),
                },
                SearchEngine {
                    id: "crates".to_string(),
                    name: "Crates.io".to_string(),
                    keyword: "@rs".to_string(),
                    url_template: "https://crates.io/search?q={query}".to_string(),
                },
            ],
        }
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacyConfig {
    pub adblock_enabled: bool,
    pub https_only: bool,
    pub do_not_track: bool,
    pub clear_on_exit: bool,
    pub dns_mode: String,
    pub dns_provider: String,
    pub dns_custom_url: String,
    pub block_webrtc_ip_leak: bool,
    pub fingerprint_protection: bool,
    pub block_third_party_cookies: bool,
    #[serde(default = "default_true")]
    pub strip_cross_origin_referrer: bool,
    #[serde(default = "default_true")]
    pub block_hardware_apis: bool,
    #[serde(default = "default_true")]
    pub block_device_permissions: bool,
    #[serde(default = "default_true")]
    pub strict_tracking_prevention: bool,
}

impl Default for PrivacyConfig {
    fn default() -> Self {
        Self {
            adblock_enabled: true,
            https_only: false,
            do_not_track: true,
            clear_on_exit: false,
            dns_mode: "system".to_string(),
            dns_provider: "cloudflare".to_string(),
            dns_custom_url: String::new(),
            block_webrtc_ip_leak: true,
            fingerprint_protection: true,
            block_third_party_cookies: false,
            strip_cross_origin_referrer: true,
            block_hardware_apis: true,
            block_device_permissions: true,
            strict_tracking_prevention: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TabsConfig {
    pub sleep_enabled: bool,
    pub sleep_timeout_minutes: u64,
    pub max_loaded_tabs: usize,
    pub lazy_restore_pinned: bool,
    pub lazy_background_tabs: bool,
    pub aggressive_ram_trim: bool,
    pub block_background_autoplay: bool,
    pub default_groups: Vec<TabGroupConfig>,
}

impl Default for TabsConfig {
    fn default() -> Self {
        Self {
            sleep_enabled: true,
            sleep_timeout_minutes: 3,
            max_loaded_tabs: 2,
            lazy_restore_pinned: true,
            lazy_background_tabs: true,
            aggressive_ram_trim: true,
            block_background_autoplay: true,
            default_groups: vec![
                TabGroupConfig {
                    id: "work".to_string(),
                    name: "Work".to_string(),
                    color: "#3b82f6".to_string(),
                },
                TabGroupConfig {
                    id: "personal".to_string(),
                    name: "Personal".to_string(),
                    color: "#10b981".to_string(),
                },
                TabGroupConfig {
                    id: "dev".to_string(),
                    name: "Dev".to_string(),
                    color: "#a855f7".to_string(),
                },
            ],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GoonCornerConfig {
    pub enabled: bool,
    pub pin_code: String,
    pub panic_decoy_title: String,
    pub panic_decoy_mode: String,
    pub touch_grass_minutes: u32,
}

impl Default for GoonCornerConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            pin_code: String::new(),
            panic_decoy_title: "rust-analyzer — cargo check --workspace".to_string(),
            panic_decoy_mode: "terminal".to_string(),
            touch_grass_minutes: 45,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DownloadsConfig {
    pub directory: String,
    pub ask_where_to_save: bool,
}

impl Default for DownloadsConfig {
    fn default() -> Self {
        Self {
            directory: AppPaths::resolve()
                .default_downloads_dir
                .to_string_lossy()
                .to_string(),
            ask_where_to_save: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ReaderConfig {
    pub font_family: String,
    pub font_size: u32,
    pub line_width: u32,
    pub theme: ReaderTheme,
}

impl Default for ReaderConfig {
    fn default() -> Self {
        Self {
            font_family: "Georgia, serif".to_string(),
            font_size: 18,
            line_width: 680,
            theme: ReaderTheme::Sepia,
        }
    }
}

/// Default Firefox-inspired keyboard shortcuts (all remappable via config.toml).
pub fn default_shortcuts() -> HashMap<String, String> {
    let pairs = [
        ("new_tab", "Ctrl+T"),
        ("close_tab", "Ctrl+W"),
        ("reopen_closed_tab", "Ctrl+Shift+T"),
        ("next_tab", "Ctrl+Tab"),
        ("prev_tab", "Ctrl+Shift+Tab"),
        ("quick_tab_search", "Ctrl+Shift+A"),
        ("new_window", "Ctrl+N"),
        ("new_private_window", "Ctrl+Shift+P"),
        ("focus_omnibox", "Ctrl+L"),
        ("reload", "Ctrl+R"),
        ("hard_reload", "Ctrl+Shift+R"),
        ("back", "Alt+Left"),
        ("forward", "Alt+Right"),
        ("home", "Alt+Home"),
        ("find_in_page", "Ctrl+F"),
        ("bookmark_page", "Ctrl+D"),
        ("toggle_bookmarks_bar", "Ctrl+Shift+B"),
        ("open_history", "Ctrl+H"),
        ("open_downloads", "Ctrl+J"),
        ("open_bookmarks", "Ctrl+Shift+O"),
        ("reader_mode", "Ctrl+Alt+R"),
        ("zoom_in", "Ctrl++"),
        ("zoom_out", "Ctrl+-"),
        ("zoom_reset", "Ctrl+0"),
        ("devtools", "F12"),
        ("devtools_alt", "Ctrl+Shift+I"),
        ("toggle_sidebar_tabs", "Ctrl+Shift+E"),
        ("screenshot", "Ctrl+Shift+S"),
        ("open_settings", "Ctrl+,"),
        ("free_ram_now", "Ctrl+Shift+M"),
        ("open_goon_corner", "Ctrl+Shift+G"),
        ("panic_boss_key", "F9"),
        ("command_palette", "Ctrl+K"),
        ("toggle_split_view", "Ctrl+Alt+S"),
        ("toggle_compact_mode", "Ctrl+Shift+C"),
        ("toggle_force_dark", "Alt+Shift+D"),
        ("toggle_pip", "Alt+P"),
        ("toggle_notes_panel", "Alt+N"),
        ("copy_clean_url", "Ctrl+Shift+U"),
        ("toggle_mute_tab", "Ctrl+M"),
        ("select_tab_1", "Ctrl+1"),
        ("select_tab_2", "Ctrl+2"),
        ("select_tab_3", "Ctrl+3"),
        ("select_tab_4", "Ctrl+4"),
        ("select_tab_5", "Ctrl+5"),
        ("select_tab_6", "Ctrl+6"),
        ("select_tab_7", "Ctrl+7"),
        ("select_tab_8", "Ctrl+8"),
        ("select_tab_9", "Ctrl+9"),
        ("toggle_fullscreen", "F11"),
    ];
    pairs
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// Top-level application configuration stored in `config.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub general: GeneralConfig,
    pub appearance: AppearanceConfig,
    pub search: SearchConfig,
    pub privacy: PrivacyConfig,
    pub tabs: TabsConfig,
    pub downloads: DownloadsConfig,
    pub reader: ReaderConfig,
    pub goon_corner: GoonCornerConfig,
    pub shortcuts: HashMap<String, String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            general: GeneralConfig::default(),
            appearance: AppearanceConfig::default(),
            search: SearchConfig::default(),
            privacy: PrivacyConfig::default(),
            tabs: TabsConfig::default(),
            downloads: DownloadsConfig::default(),
            reader: ReaderConfig::default(),
            goon_corner: GoonCornerConfig::default(),
            shortcuts: default_shortcuts(),
        }
    }
}

impl AppConfig {
    /// Loads configuration from `path`, creating a default `config.toml` if missing.
    pub fn load_or_default(path: &Path) -> Result<Self> {
        if !path.exists() {
            let cfg = Self::default();
            cfg.save(path)?;
            return Ok(cfg);
        }

        let contents = std::fs::read_to_string(path)?;
        let mut parsed: Self = toml::from_str(&contents)?;

        // Ensure newly added shortcut keys always have defaults when loading older configs.
        for (k, v) in default_shortcuts() {
            parsed.shortcuts.entry(k).or_insert(v);
        }

        Ok(parsed)
    }

    /// Atomically writes configuration to `path` via a temporary sibling file and rename.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let serialized = toml::to_string_pretty(self)?;
        let parent = path
            .parent()
            .ok_or_else(|| BrowserError::Config("Config path has no parent directory".into()))?;
        let tmp = tempfile::NamedTempFile::new_in(parent)?;
        std::fs::write(tmp.path(), serialized.as_bytes())?;
        tmp.persist(path)
            .map_err(|e| BrowserError::Io(e.error))?;
        Ok(())
    }

    /// Resolves the active default SearchEngine, falling back to the first configured engine.
    pub fn active_search_engine(&self) -> Option<&SearchEngine> {
        self.search
            .engines
            .iter()
            .find(|e| e.id.eq_ignore_ascii_case(&self.search.default_engine))
            .or_else(|| self.search.engines.first())
    }
}
