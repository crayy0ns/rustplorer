use crate::core::extensions::{AmoAddonResult, ExtensionRecord};
use crate::core::shortcuts::ShortcutAction;
use crate::core::tabs::TabId;
use crate::ipc::HostEvent;
use std::path::PathBuf;
use tao::window::WindowId;
use wry::PageLoadEvent;

/// Application-wide events dispatched via `tao::event_loop::EventLoopProxy`.
pub enum AppEvent {
    ChromeIpc {
        window_id: WindowId,
        raw: String,
    },
    ContentIpc {
        window_id: WindowId,
        tab_id: TabId,
        origin_url: String,
        raw: String,
    },
    TitleChanged {
        window_id: WindowId,
        tab_id: TabId,
        title: String,
    },
    PageLoad {
        window_id: WindowId,
        tab_id: TabId,
        event: PageLoadEvent,
        url: String,
    },
    NewWindowReq {
        window_id: WindowId,
        url: String,
    },
    DownloadStarted {
        window_id: WindowId,
        url: String,
        path: PathBuf,
    },
    DownloadCompleted {
        window_id: WindowId,
        url: String,
        path: Option<PathBuf>,
        succeeded: bool,
    },
    PushHostEvent {
        window_id: WindowId,
        tab_id: Option<TabId>,
        event: Box<HostEvent>,
    },
    DownloadsUpdated,
    HibernationTick,
    HttpsBlocked {
        window_id: WindowId,
        tab_id: TabId,
        target_url: String,
        host: String,
    },
    AdBlocked {
        window_id: WindowId,
        tab_id: TabId,
    },
    ApplyTabZoom {
        window_id: WindowId,
        tab_id: TabId,
        zoom_level: f64,
        force_dark: bool,
    },
    PageFullscreen {
        window_id: WindowId,
        active: bool,
    },
    MemoryStatsUpdated {
        total_mb: usize,
        process_count: usize,
    },
    BookmarksReloaded {
        window_id: WindowId,
        bookmarks: Vec<crate::storage::bookmarks::Bookmark>,
        folders: Vec<String>,
        push_to_page: bool,
    },
    RetryDownloadReady {
        window_id: WindowId,
        id: String,
        url: String,
    },
    ShortcutTriggered {
        window_id: WindowId,
        action: ShortcutAction,
    },
    DismissOverlays {
        window_id: WindowId,
    },
    PopupReady {
        window_id: WindowId,
        popup_window_id: WindowId,
    },
    RevealTabIfReady {
        window_id: WindowId,
        tab_id: TabId,
    },
    AmoSearchDone {
        window_id: WindowId,
        tab_id: Option<TabId>,
        query: String,
        results: Vec<AmoAddonResult>,
        error: Option<String>,
    },
    XpiInstallDone {
        window_id: WindowId,
        tab_id: Option<TabId>,
        result: Box<std::result::Result<ExtensionRecord, String>>,
    },
}
