pub mod internal_pages;

use crate::config::{AppConfig, ReaderTheme, TabLayout};
use crate::core::omnibox::AutocompleteItem;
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
}

/// Returns true only when the IPC message originates from a trusted internal `about:*` / `rustplorer://about/*` page.
pub fn is_internal_about_origin(origin_url: &str, tab_url: &str) -> bool {
    let tab_low = tab_url.trim().to_ascii_lowercase();
    let tab_is_about =
        tab_low.starts_with("about:") || tab_low.starts_with("rustplorer://about/");
    if !tab_is_about {
        return false;
    }
    let orig_low = origin_url.trim().to_ascii_lowercase();
    orig_low.is_empty()
        || orig_low.starts_with("rustplorer://about/")
        || orig_low.starts_with("http://rustplorer.about/")
        || orig_low.starts_with("https://rustplorer.about/")
}

/// Validates navigation / new-tab link URLs emitted from pages.
pub fn is_safe_web_link_url(url: &str, allow_internal: bool) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return true;
    }
    if allow_internal && (lower.starts_with("about:") || lower.starts_with("rustplorer://about/")) {
        return true;
    }
    false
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
        | ChromeCommand::PageFullscreen { .. } => true,
        ChromeCommand::PageSpaNav { url, .. } => is_safe_web_link_url(url, is_internal),
        ChromeCommand::OpenLinkInTab { url, .. } => is_safe_web_link_url(url, is_internal),
        ChromeCommand::OpenLinkInSplit { url } => is_safe_web_link_url(url, is_internal),
        _ if is_internal => matches!(
            cmd,
            ChromeCommand::GetConfig
                | ChromeCommand::SaveConfig { .. }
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
        ),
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
}
