pub mod internal_pages;

use crate::config::{AppConfig, ReaderTheme, TabLayout};
use crate::core::extensions::{AmoAddonResult, ExtensionInfo, ExtensionToolbarItem};
use crate::core::omnibox::AutocompleteItem;
use crate::core::privacy_check::PrivacyReport;
use crate::core::reader::ReaderArticle;
use crate::core::screenshot::{CaptureRegion, ScreenshotResult};
use crate::core::tabs::{HistoryNavEntry, TabGroup, TabState};
use crate::storage::bookmarks::Bookmark;
use crate::storage::downloads::DownloadRecord;
use crate::storage::goon::GoonStashItem;
use crate::storage::history::{ClearTimeRange, HistoryEntry};
use crate::storage::notes::QuickNote;
use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

/// Messages sent from the browser chrome UI or internal `about:` pages to the Rust host.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum ChromeCommand {
    // Tabs & Groups
    NewTab {
        url: Option<String>,
        group_id: Option<String>,
        #[serde(default = "default_true")]
        active: bool,
    },
    OpenLinkInTab {
        url: String,
        #[serde(default)]
        active: bool,
    },
    CloseTab {
        tab_id: String,
    },
    SelectTab {
        tab_id: String,
    },
    ReopenClosedTab,
    TogglePinTab {
        tab_id: String,
    },
    ReorderTab {
        tab_id: String,
        to_index: usize,
    },
    AssignTabGroup {
        tab_id: String,
        group_id: Option<String>,
    },
    UpsertGroup {
        id: String,
        name: String,
        color: String,
    },
    SleepTab {
        tab_id: String,
    },
    ToggleMuteTab {
        tab_id: String,
    },
    DuplicateTab {
        tab_id: String,
    },

    // Navigation & Omnibox
    Navigate {
        url: String,
    },
    GoBack,
    GoForward,
    JumpHistory {
        index: usize,
    },
    Reload {
        #[serde(default)]
        hard: bool,
    },
    StopLoading,
    GoHome,
    OmniboxQuery {
        query: String,
    },
    UpdateOmniboxPopup {
        x: f64,
        y: f64,
        width: f64,
        #[serde(default)]
        items: Vec<AutocompleteItem>,
        #[serde(default)]
        selected: i32,
    },
    CloseOmniboxPopup,
    OmniboxPick {
        url: String,
        #[serde(default)]
        tab_id: Option<String>,
        #[serde(default)]
        kind: String,
        #[serde(default)]
        new_tab: bool,
        #[serde(default = "default_true")]
        active: bool,
    },

    // Privacy & Security
    ToggleSiteShield {
        host: String,
    },
    AllowHttpsFallback {
        host: String,
        url: String,
    },
    ClearBrowsingData {
        range: ClearTimeRange,
        history: bool,
        cookies: bool,
        cache: bool,
        downloads: bool,
    },
    NewWindow,
    NewPrivateWindow,

    // Bookmarks, History & Downloads
    UpsertBookmark {
        title: String,
        url: String,
        folder: String,
        tags: String,
    },
    RemoveBookmark {
        url: Option<String>,
        id: Option<i64>,
    },
    ToggleBookmarksBar,
    ListBookmarks {
        query: Option<String>,
        folder: Option<String>,
    },
    ExportBookmarksHtml,
    ImportBookmarksHtml,
    ListHistory {
        query: Option<String>,
        limit: Option<usize>,
    },
    DeleteHistoryEntry {
        id: i64,
    },
    DeleteHistoryDomain {
        domain: String,
    },
    DeleteHistoryDay {
        day: String,
    },
    ListDownloads,
    CancelDownload {
        id: String,
    },
    RetryDownload {
        id: String,
    },
    OpenDownloadFile {
        path: String,
    },
    ShowDownloadInFolder {
        path: String,
    },
    DeleteDownload {
        id: String,
    },

    // Reading, Media & Page Tools
    FindInPage {
        query: String,
        case_sensitive: bool,
        highlight_all: bool,
    },
    FindNext,
    FindPrev,
    CloseFindBar,
    ToggleReaderMode,
    UpdateReaderPrefs {
        font_family: Option<String>,
        font_size: Option<u32>,
        line_width: Option<u32>,
        theme: Option<ReaderTheme>,
    },
    SetZoom {
        delta: Option<f64>,
        #[serde(default)]
        reset: bool,
    },
    CaptureScreenshot {
        mode: String,
        region: Option<CaptureRegion>,
        #[serde(default)]
        copy_only: bool,
    },
    ToggleDevTools,

    // Layout & Chrome Sync
    ToggleTabLayout,
    SetSidebarWidth {
        width: u32,
    },
    SetOverlayState {
        modal_open: bool,
        dropdown_height: u32,
        find_bar_open: bool,
        #[serde(default)]
        right_overlay_width: u32,
    },
    RequestStateSync,
    ToggleAppMenu,
    CloseAppMenu,
    MenuAction {
        action: String,
    },
    OpenFloatingMenu {
        x: f64,
        y: f64,
        width: f64,
        items: Vec<FloatingMenuItem>,
    },
    WindowDrag,
    WindowMinimize,
    WindowToggleMaximize,
    WindowClose,
    WindowResizeDrag {
        direction: String,
    },

    // Internal about: pages
    GetConfig,
    SaveConfig {
        config: Box<AppConfig>,
    },
    GetPrivacyReport,
    RunPrivacyCheck,
    GetNewTabData,
    AddSpeedDial {
        title: String,
        url: String,
        icon: String,
    },
    RemoveSpeedDial {
        url: String,
    },
    GetReaderArticle,
    PickDownloadsFolder,

    // RAM Saver & Performance
    FreeRamNow,
    MuteAllBackground,
    SetMaxLoadedTabs {
        max_loaded_tabs: usize,
    },
    SetLazyBackgroundTabs {
        enabled: bool,
    },

    // Goon Corner & Boss-Key Panic
    OpenGoonCorner,
    TogglePanicMode,
    ListGoonStash {
        category: Option<String>,
    },
    UpsertGoonStash {
        title: String,
        url: String,
        category: String,
        notes: String,
    },
    DeleteGoonStash {
        id: i64,
    },
    ShredGoonCorner,

    // Events pushed from inject_page.js
    PageMeta {
        tab_id: String,
        favicon: Option<String>,
        audio_playing: Option<bool>,
        mixed_content: Option<bool>,
        #[serde(default)]
        dom_ready: Option<bool>,
    },
    PageSpaNav {
        tab_id: String,
        url: String,
        title: String,
    },
    PageBlockedIncrement {
        tab_id: String,
        count: u64,
    },
    PageFindResult {
        tab_id: String,
        current: usize,
        total: usize,
    },
    PageReaderExtracted {
        tab_id: String,
        article: ReaderArticle,
    },
    PageShortcut {
        ctrl: bool,
        shift: bool,
        alt: bool,
        key: String,
    },
    PageRegionSelected {
        region: CaptureRegion,
    },
    OpenLinkInSplit {
        url: String,
    },
    PageToast {
        message: String,
    },

    // Next-Gen Browser Features
    ToggleSplitView {
        partner_tab_id: Option<String>,
    },
    CloseSplitView,
    SwapSplitPanes,
    SetSplitRatio {
        ratio: f64,
    },
    SwitchWorkspace {
        workspace_id: Option<String>,
    },
    ToggleCompactMode,
    SetCompactReveal {
        revealed: bool,
    },
    ToggleForceDark,
    TogglePip,
    ToggleNotesPanel,
    ListNotes {
        query: Option<String>,
    },
    UpsertNote {
        id: Option<i64>,
        title: String,
        content: String,
        source_url: String,
    },
    DeleteNote {
        id: i64,
    },
    CopyCleanUrl,
    PageFullscreen {
        active: bool,
    },
    ToggleFullscreen,

    // Extensions / Add-ons
    ListExtensions,
    InstallXpiFile,
    InstallAmoAddon {
        download_url: String,
    },
    SearchAmoAddons {
        query: String,
    },
    ToggleExtension {
        id: String,
        enabled: bool,
    },
    RemoveExtension {
        id: String,
    },
    OpenExtensionPopup {
        ext_id: String,
        x: f64,
        y: f64,
    },
    OpenExtensionOptions {
        ext_id: String,
    },
    ExtStorageSet {
        ext_id: String,
        items: std::collections::HashMap<String, serde_json::Value>,
    },
    ExtStorageRemove {
        ext_id: String,
        keys: Vec<String>,
    },
    ExtStorageClear {
        ext_id: String,
    },
}

/// Returns true only when the IPC message originates from a trusted internal `about:*` / `rustplorer://about/*` page.
pub fn is_internal_about_origin(origin_url: &str, tab_url: &str) -> bool {
    let tab_low = tab_url.trim().to_ascii_lowercase();
    let tab_is_about =
        tab_low.starts_with("about:") || tab_low.starts_with("rustplorer://about/");
    if !tab_is_about {
        return false;
    }
    let orig_trimmed = origin_url.trim();
    if orig_trimmed.is_empty() || orig_trimmed.chars().any(|c| c.is_control()) {
        return false;
    }
    let orig_low = orig_trimmed.to_ascii_lowercase();
    orig_low.starts_with("rustplorer://about/")
        || orig_low.starts_with("http://rustplorer.about/")
        || orig_low.starts_with("https://rustplorer.about/")
}

/// Returns true when the IPC message originates from an extension popup or extension page.
pub fn is_extension_origin(origin_url: &str, tab_url: &str) -> bool {
    let check = |s: &str| {
        let trimmed = s.trim();
        if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
            return false;
        }
        let low = trimmed.to_ascii_lowercase();
        low.starts_with("ext-popup:")
            || low.starts_with("rustplorer://ext/")
            || low.starts_with("http://rustplorer.ext/")
            || low.starts_with("https://rustplorer.ext/")
    };
    check(origin_url) || check(tab_url)
}

/// Returns true when the given hostname targets the custom `rustplorer.*` WebView2 host namespace.
pub fn is_rustplorer_custom_host(host: &str) -> bool {
    let lower = host.trim().to_ascii_lowercase();
    lower == "rustplorer" || lower.starts_with("rustplorer.")
}

/// Validates navigation / new-tab link URLs emitted from pages.
pub fn is_safe_web_link_url(url: &str, allow_internal: bool) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return false;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    match parsed.scheme() {
        "http" | "https" => {
            let Some(host) = parsed.host_str() else {
                return false;
            };
            let host_low = host.to_ascii_lowercase();
            if is_rustplorer_custom_host(&host_low) {
                return allow_internal
                    && (host_low == "rustplorer.about" || host_low == "rustplorer.ext");
            }
            true
        }
        "about" => allow_internal,
        "rustplorer" => {
            allow_internal && matches!(parsed.host_str(), Some("about" | "ext"))
        }
        _ => false,
    }
}

fn normalize_internal_about_target(url: &str) -> String {
    let no_frag = url.trim().split('#').next().unwrap_or("").trim();
    let lower = no_frag.to_ascii_lowercase();
    if let Some(rest) = lower
        .strip_prefix("rustplorer://ext/")
        .or_else(|| lower.strip_prefix("http://rustplorer.ext/"))
        .or_else(|| lower.strip_prefix("https://rustplorer.ext/"))
    {
        let clean = rest.split('?').next().unwrap_or(rest).trim_end_matches('/');
        return format!("rustplorer://ext/{clean}");
    }
    let resolved = crate::browser::protocol::resolve_about_to_protocol(no_frag);
    crate::browser::protocol::protocol_to_display_about(&resolved)
}

/// Enforces URL scheme and internal-page origin boundaries inside a content tab's navigation handler.
/// External pages cannot navigate (or iframe-navigate) to `rustplorer://*`, `http(s)://rustplorer.*`,
/// `file://*`, `javascript:*`, `vbscript:*`, or privileged `about:*` pages unless explicitly authorized by the host.
pub fn is_allowed_tab_navigation(url: &str, authorized_internal_url: Option<&str>) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("javascript:") || lower.starts_with("vbscript:") {
        return false;
    }
    if lower.starts_with("about:") {
        if lower == "about:blank"
            || lower.starts_with("about:blank#")
            || lower.starts_with("about:blank?")
            || lower == "about:srcdoc"
            || lower.starts_with("about:srcdoc#")
            || lower.starts_with("about:srcdoc?")
        {
            return true;
        }
        let target = normalize_internal_about_target(trimmed);
        return authorized_internal_url
            .map(|auth| normalize_internal_about_target(auth) == target)
            .unwrap_or(false);
    }
    if lower.starts_with("chrome-error://") {
        return true;
    }
    if lower.starts_with("data:") || lower.starts_with("blob:") {
        return true;
    }
    if lower.starts_with("file:") {
        return authorized_internal_url
            .map(|auth| auth.trim().to_ascii_lowercase().starts_with("file:"))
            .unwrap_or(false);
    }

    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    match parsed.scheme() {
        "rustplorer" => {
            let host = parsed.host_str();
            if host != Some("about") && host != Some("ext") {
                return false;
            }
            let target = normalize_internal_about_target(trimmed);
            authorized_internal_url
                .map(|auth| normalize_internal_about_target(auth) == target)
                .unwrap_or(false)
        }
        "http" | "https" => {
            let Some(host) = parsed.host_str() else {
                return false;
            };
            let host_low = host.to_ascii_lowercase();
            if is_rustplorer_custom_host(&host_low) {
                if host_low != "rustplorer.about" && host_low != "rustplorer.ext" {
                    return false;
                }
                let target = normalize_internal_about_target(trimmed);
                return authorized_internal_url
                    .map(|auth| normalize_internal_about_target(auth) == target)
                    .unwrap_or(false);
            }
            true
        }
        _ => false,
    }
}

/// Enforces privilege separation between external web pages, internal `about:` pages, and the trusted Chrome UI.
pub fn is_command_allowed_from_content(cmd: &ChromeCommand, is_internal: bool) -> bool {
    match cmd {
        ChromeCommand::PageMeta { .. }
        | ChromeCommand::PageBlockedIncrement { .. }
        | ChromeCommand::PageFindResult { .. }
        | ChromeCommand::PageReaderExtracted { .. }
        | ChromeCommand::PageRegionSelected { .. }
        | ChromeCommand::PageShortcut { .. }
        | ChromeCommand::PageToast { .. }
        | ChromeCommand::PageFullscreen { .. }
        | ChromeCommand::ExtStorageSet { .. }
        | ChromeCommand::ExtStorageRemove { .. }
        | ChromeCommand::ExtStorageClear { .. } => true,
        ChromeCommand::PageSpaNav { url, .. } => is_safe_web_link_url(url, is_internal),
        ChromeCommand::OpenLinkInTab { url, .. } => is_safe_web_link_url(url, is_internal),
        ChromeCommand::OpenLinkInSplit { url } => is_safe_web_link_url(url, is_internal),
        _ if is_internal => matches!(
            cmd,
            ChromeCommand::GetConfig
                | ChromeCommand::SaveConfig { .. }
                | ChromeCommand::GetPrivacyReport
                | ChromeCommand::RunPrivacyCheck
                | ChromeCommand::GetNewTabData
                | ChromeCommand::AddSpeedDial { .. }
                | ChromeCommand::RemoveSpeedDial { .. }
                | ChromeCommand::GetReaderArticle
                | ChromeCommand::PickDownloadsFolder
                | ChromeCommand::ListHistory { .. }
                | ChromeCommand::DeleteHistoryEntry { .. }
                | ChromeCommand::DeleteHistoryDomain { .. }
                | ChromeCommand::DeleteHistoryDay { .. }
                | ChromeCommand::ListBookmarks { .. }
                | ChromeCommand::UpsertBookmark { .. }
                | ChromeCommand::RemoveBookmark { .. }
                | ChromeCommand::ExportBookmarksHtml
                | ChromeCommand::ImportBookmarksHtml
                | ChromeCommand::ListDownloads
                | ChromeCommand::CancelDownload { .. }
                | ChromeCommand::RetryDownload { .. }
                | ChromeCommand::OpenDownloadFile { .. }
                | ChromeCommand::ShowDownloadInFolder { .. }
                | ChromeCommand::DeleteDownload { .. }
                | ChromeCommand::ListGoonStash { .. }
                | ChromeCommand::UpsertGoonStash { .. }
                | ChromeCommand::DeleteGoonStash { .. }
                | ChromeCommand::ShredGoonCorner
                | ChromeCommand::AllowHttpsFallback { .. }
                | ChromeCommand::Navigate { .. }
                | ChromeCommand::NewTab { .. }
                | ChromeCommand::UpdateReaderPrefs { .. }
                | ChromeCommand::ToggleReaderMode
                | ChromeCommand::ListExtensions
                | ChromeCommand::InstallXpiFile
                | ChromeCommand::InstallAmoAddon { .. }
                | ChromeCommand::SearchAmoAddons { .. }
                | ChromeCommand::ToggleExtension { .. }
                | ChromeCommand::RemoveExtension { .. }
                | ChromeCommand::OpenExtensionPopup { .. }
                | ChromeCommand::OpenExtensionOptions { .. }
        ),
        _ => false,
    }
}

/// Returns true only when `tab_url` is the internal `about:addons` page.
pub fn is_addons_tab_url(tab_url: &str) -> bool {
    let low = tab_url.trim().to_ascii_lowercase();
    low == "about:addons"
        || low.starts_with("about:addons?")
        || low == "rustplorer://about/addons"
        || low.starts_with("rustplorer://about/addons?")
}

/// Enforces strict command allowlisting for extension toolbar popup windows (`ext-popup:<id>`).
pub fn is_ext_popup_command_allowed(popup_ext_id: &str, cmd: &ChromeCommand) -> bool {
    match cmd {
        ChromeCommand::CloseAppMenu | ChromeCommand::ToggleSiteShield { .. } => true,
        ChromeCommand::ExtStorageSet { ext_id, .. }
        | ChromeCommand::ExtStorageRemove { ext_id, .. }
        | ChromeCommand::ExtStorageClear { ext_id }
        | ChromeCommand::OpenExtensionOptions { ext_id } => ext_id == popup_ext_id,
        ChromeCommand::ToggleExtension { id, .. } => id == popup_ext_id,
        ChromeCommand::OpenLinkInTab { url, .. } => is_safe_web_link_url(url, false),
        ChromeCommand::NewTab {
            url: Some(target_url),
            ..
        } => target_url.trim().eq_ignore_ascii_case("about:addons"),
        _ => false,
    }
}

/// Full UI state snapshot pushed to the browser chrome WebView.
#[derive(Debug, Clone, Serialize)]
pub struct ChromeStateSnapshot {
    pub is_private: bool,
    pub tabs: Vec<TabState>,
    pub active_tab_id: Option<String>,
    pub groups: Vec<TabGroup>,
    pub tab_layout: TabLayout,
    pub sidebar_width: u32,
    pub show_bookmarks_bar: bool,
    pub toolbar_bookmarks: Vec<Bookmark>,
    pub active_is_bookmarked: bool,
    pub active_host: String,
    pub active_host_whitelisted: bool,
    pub adblock_enabled: bool,
    pub https_only: bool,
    pub theme: crate::config::ThemeMode,
    pub accent_color: String,
    pub active_history_stack: Vec<HistoryNavEntry>,
    pub active_history_index: usize,
    pub active_downloads_count: usize,
    pub loaded_tabs_count: usize,
    pub sleeping_tabs_count: usize,
    pub estimated_saved_mb: usize,
    pub max_loaded_tabs: usize,
    pub goon_corner_enabled: bool,
    pub panic_active: bool,
    pub panic_decoy_title: String,
    pub panic_decoy_mode: String,
    pub is_maximized: bool,
    pub split_tab_id: Option<String>,
    pub split_ratio: f64,
    pub active_workspace: Option<String>,
    pub compact_mode: bool,
    pub compact_reveal: bool,
    pub active_force_dark: bool,
    pub notes_panel_open: bool,
    pub live_ram_mb: usize,
    pub live_process_count: usize,
    pub lazy_background_tabs: bool,
    pub is_fullscreen: bool,
    pub extensions: Vec<ExtensionToolbarItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FloatingMenuItem {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub kbd: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub danger: bool,
    #[serde(default)]
    pub separator: bool,
    #[serde(default)]
    pub payload: Option<serde_json::Value>,
}

/// Events pushed from Rust host to the chrome WebView or internal `about:` pages.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum HostEvent {
    StateSync {
        state: ChromeStateSnapshot,
    },
    AutocompleteResults {
        query: String,
        items: Vec<AutocompleteItem>,
    },
    FindMatches {
        current: usize,
        total: usize,
    },
    OpenQuickTabSearch,
    OpenCommandPalette,
    OpenFindBar,
    OpenBookmarkPopover,
    OpenModal {
        modal_id: String,
    },
    FocusOmnibox,
    StartRegionScreenshot,
    Toast {
        message: String,
        kind: String,
    },
    NotesData {
        notes: Vec<QuickNote>,
    },
    ScreenshotDone {
        result: ScreenshotResult,
    },
    BookmarksData {
        bookmarks: Vec<Bookmark>,
        folders: Vec<String>,
    },
    HistoryData {
        entries: Vec<HistoryEntry>,
    },
    DownloadsData {
        downloads: Vec<DownloadRecord>,
    },
    ConfigData {
        config: AppConfig,
    },
    PrivacyReport {
        report: Box<PrivacyReport>,
    },
    NewTabData {
        config: AppConfig,
        recent: Vec<HistoryEntry>,
    },
    ReaderData {
        article: Option<ReaderArticle>,
        prefs: crate::config::ReaderConfig,
    },
    GoonData {
        stash: Vec<GoonStashItem>,
        config: crate::config::GoonCornerConfig,
    },
    PanicModeChanged {
        active: bool,
        decoy_title: String,
        decoy_mode: String,
    },
    ExtensionsData {
        extensions: Vec<ExtensionInfo>,
    },
    AmoSearchResults {
        query: String,
        results: Vec<AmoAddonResult>,
        error: Option<String>,
    },
}
