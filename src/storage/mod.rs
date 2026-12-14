pub mod bookmarks;
pub mod db;
pub mod downloads;
pub mod extensions;
pub mod goon;
pub mod history;
pub mod notes;
pub mod permissions;
pub mod session;

use crate::core::extensions::ExtensionRecord;
use crate::error::{BrowserError, Result};
use bookmarks::Bookmark;
use db::Database;
use downloads::{DownloadRecord, DownloadStatus};
use goon::GoonStashItem;
use history::{ClearTimeRange, HistoryEntry};
use notes::QuickNote;
use permissions::SitePermissions;
use session::{SessionGroupRecord, SessionSnapshot, SessionTabRecord};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;
use tracing::warn;

type Reply<T> = mpsc::Sender<Result<T>>;

enum DbCmd {
    UpsertBookmark {
        title: String,
        url: String,
        folder: String,
        tags: String,
        reply: Reply<Bookmark>,
    },
    DeleteBookmark {
        id: i64,
        reply: Reply<()>,
    },
    DeleteBookmarkByUrl {
        url: String,
        reply: Reply<()>,
    },
    GetBookmarkByUrl {
        url: String,
        reply: Reply<Option<Bookmark>>,
    },
    ListBookmarks {
        query: Option<String>,
        folder: Option<String>,
        reply: Reply<Vec<Bookmark>>,
    },
    ListBookmarkFolders {
        reply: Reply<Vec<String>>,
    },
    ExportBookmarksHtml {
        reply: Reply<String>,
    },
    ImportBookmarksHtml {
        html: String,
        reply: Reply<usize>,
    },
    RecordHistory {
        url: String,
        title: String,
        favicon: String,
    },
    UpdateHistoryMeta {
        url: String,
        title: String,
        favicon: String,
    },
    ListHistory {
        query: Option<String>,
        limit: usize,
        reply: Reply<Vec<HistoryEntry>>,
    },
    DeleteHistoryEntry {
        id: i64,
        reply: Reply<()>,
    },
    DeleteHistoryByDomain {
        domain: String,
        reply: Reply<usize>,
    },
    DeleteHistoryByDay {
        day: String,
        reply: Reply<usize>,
    },
    ClearHistoryRange {
        range: ClearTimeRange,
        reply: Reply<usize>,
    },
    InsertDownload {
        record: DownloadRecord,
    },
    UpdateDownloadProgress {
        id: String,
        received_bytes: u64,
        total_bytes: u64,
        status: DownloadStatus,
    },
    ListDownloads {
        reply: Reply<Vec<DownloadRecord>>,
    },
    DeleteDownload {
        id: String,
        reply: Reply<()>,
    },
    ClearDownloadsRange {
        range: ClearTimeRange,
        reply: Reply<usize>,
    },
    GetSitePermissions {
        host: String,
        reply: Reply<SitePermissions>,
    },
    SetSiteZoom {
        host: String,
        zoom: f64,
    },
    SetShieldWhitelisted {
        host: String,
        whitelisted: bool,
        reply: Reply<()>,
    },
    SetHttpsException {
        host: String,
        allowed: bool,
        reply: Reply<()>,
    },
    SetSiteForceDark {
        host: String,
        enabled: bool,
        reply: Reply<()>,
    },
    ListNotes {
        query: Option<String>,
        reply: Reply<Vec<QuickNote>>,
    },
    UpsertNote {
        id: Option<i64>,
        title: String,
        content: String,
        source_url: String,
        reply: Reply<i64>,
    },
    DeleteNote {
        id: i64,
        reply: Reply<usize>,
    },
    ListWhitelistedHosts {
        reply: Reply<Vec<String>>,
    },
    ListHttpsExceptions {
        reply: Reply<Vec<String>>,
    },
    SetCleanExit {
        clean: bool,
        reply: Reply<()>,
    },
    SaveSession {
        groups: Vec<SessionGroupRecord>,
        tabs: Vec<SessionTabRecord>,
        reply: Reply<()>,
    },
    SaveSessionFireAndForget {
        groups: Vec<SessionGroupRecord>,
        tabs: Vec<SessionTabRecord>,
    },
    LoadSession {
        reply: Reply<SessionSnapshot>,
    },
    UpsertGoonStash {
        title: String,
        url: String,
        category: String,
        notes: String,
        reply: Reply<GoonStashItem>,
    },
    ListGoonStash {
        category: Option<String>,
        reply: Reply<Vec<GoonStashItem>>,
    },
    DeleteGoonStash {
        id: i64,
        reply: Reply<()>,
    },
    ClearGoonStash {
        reply: Reply<usize>,
    },
    ListExtensions {
        reply: Reply<Vec<ExtensionRecord>>,
    },
    UpsertExtension {
        ext: Box<ExtensionRecord>,
        reply: Reply<()>,
    },
    SetExtensionEnabled {
        id: String,
        enabled: bool,
        reply: Reply<()>,
    },
    DeleteExtension {
        id: String,
        reply: Reply<()>,
    },
    GetExtStorage {
        ext_id: String,
        reply: Reply<HashMap<String, serde_json::Value>>,
    },
    ListAllExtStorage {
        reply: Reply<HashMap<String, HashMap<String, serde_json::Value>>>,
    },
    SetExtStorage {
        ext_id: String,
        items: HashMap<String, serde_json::Value>,
    },
    RemoveExtStorage {
        ext_id: String,
        keys: Vec<String>,
    },
    ClearExtStorage {
        ext_id: String,
    },
    ShrinkMemory,
    Shutdown,
}

enum QueryCmd {
    Run(Box<dyn FnOnce() + Send>),
    Shutdown,
}

/// Non-blocking SQLite service running on a dedicated background worker thread.
#[derive(Clone)]
pub struct StorageService {
    tx: Sender<DbCmd>,
    query_tx: Sender<QueryCmd>,
}

pub struct StorageHandle {
    pub service: StorageService,
    join_handle: Option<JoinHandle<()>>,
    query_handle: Option<JoinHandle<()>>,
}

impl StorageHandle {
    pub fn shutdown(mut self) {
        let _ = self.service.query_tx.send(QueryCmd::Shutdown);
        if let Some(handle) = self.query_handle.take() {
            let _ = handle.join();
        }
        let _ = self.service.tx.send(DbCmd::Shutdown);
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

impl StorageService {
    /// Spawns the dedicated SQLite worker thread opening `db_path`.
    pub fn start(db_path: PathBuf) -> Result<StorageHandle> {
        let db = Database::open(&db_path)?;
        let (tx, rx) = mpsc::channel::<DbCmd>();
        let (query_tx, query_rx) = mpsc::channel::<QueryCmd>();

        let join_handle = std::thread::Builder::new()
            .name("rustplorer-sqlite".to_string())
            .spawn(move || {
                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        DbCmd::UpsertBookmark {
                            title,
                            url,
                            folder,
                            tags,
                            reply,
                        } => {
                            let _ = reply.send(db.upsert_bookmark(&title, &url, &folder, &tags));
                        }
                        DbCmd::DeleteBookmark { id, reply } => {
                            let _ = reply.send(db.delete_bookmark(id));
                        }
                        DbCmd::DeleteBookmarkByUrl { url, reply } => {
                            let _ = reply.send(db.delete_bookmark_by_url(&url));
                        }
                        DbCmd::GetBookmarkByUrl { url, reply } => {
                            let _ = reply.send(db.get_bookmark_by_url(&url));
                        }
                        DbCmd::ListBookmarks {
                            query,
                            folder,
                            reply,
                        } => {
                            let _ = reply
                                .send(db.list_bookmarks(query.as_deref(), folder.as_deref()));
                        }
                        DbCmd::ListBookmarkFolders { reply } => {
                            let _ = reply.send(db.list_bookmark_folders());
                        }
                        DbCmd::ExportBookmarksHtml { reply } => {
                            let _ = reply.send(db.export_bookmarks_netscape_html());
                        }
                        DbCmd::ImportBookmarksHtml { html, reply } => {
                            let _ = reply.send(db.import_bookmarks_netscape_html(&html));
                        }
                        DbCmd::RecordHistory {
                            url,
                            title,
                            favicon,
                        } => {
                            if let Err(e) = db.record_history_visit(&url, &title, &favicon) {
                                warn!("Failed to record history: {e}");
                            }
                        }
                        DbCmd::UpdateHistoryMeta {
                            url,
                            title,
                            favicon,
                        } => {
                            if let Err(e) = db.update_history_metadata(&url, &title, &favicon) {
                                warn!("Failed to update history metadata: {e}");
                            }
                        }
                        DbCmd::ListHistory {
                            query,
                            limit,
                            reply,
                        } => {
                            let _ = reply.send(db.list_history(query.as_deref(), limit));
                        }
                        DbCmd::DeleteHistoryEntry { id, reply } => {
                            let _ = reply.send(db.delete_history_entry(id));
                        }
                        DbCmd::DeleteHistoryByDomain { domain, reply } => {
                            let _ = reply.send(db.delete_history_by_domain(&domain));
                        }
                        DbCmd::DeleteHistoryByDay { day, reply } => {
                            let _ = reply.send(db.delete_history_by_day(&day));
                        }
                        DbCmd::ClearHistoryRange { range, reply } => {
                            let _ = reply.send(db.clear_history_range(range));
                        }
                        DbCmd::InsertDownload { record } => {
                            if let Err(e) = db.insert_download(&record) {
                                warn!("Failed to insert download: {e}");
                            }
                        }
                        DbCmd::UpdateDownloadProgress {
                            id,
                            received_bytes,
                            total_bytes,
                            status,
                        } => {
                            if let Err(e) = db.update_download_progress(
                                &id,
                                received_bytes,
                                total_bytes,
                                status,
                            ) {
                                warn!("Failed to update download progress: {e}");
                            }
                        }
                        DbCmd::ListDownloads { reply } => {
                            let _ = reply.send(db.list_downloads());
                        }
                        DbCmd::DeleteDownload { id, reply } => {
                            let _ = reply.send(db.delete_download(&id));
                        }
                        DbCmd::ClearDownloadsRange { range, reply } => {
                            let _ = reply.send(db.clear_downloads_range(range));
                        }
                        DbCmd::GetSitePermissions { host, reply } => {
                            let _ = reply.send(db.get_site_permissions(&host));
                        }
                        DbCmd::SetSiteZoom { host, zoom } => {
                            if let Err(e) = db.set_site_zoom(&host, zoom) {
                                warn!("Failed to persist zoom: {e}");
                            }
                        }
                        DbCmd::SetShieldWhitelisted {
                            host,
                            whitelisted,
                            reply,
                        } => {
                            let _ = reply.send(db.set_shield_whitelisted(&host, whitelisted));
                        }
                        DbCmd::SetHttpsException {
                            host,
                            allowed,
                            reply,
                        } => {
                            let _ = reply.send(db.set_https_exception(&host, allowed));
                        }
                        DbCmd::SetSiteForceDark {
                            host,
                            enabled,
                            reply,
                        } => {
                            let _ = reply.send(db.set_site_force_dark(&host, enabled));
                        }
                        DbCmd::ListNotes { query, reply } => {
                            let _ = reply.send(db.list_notes(query.as_deref()));
                        }
                        DbCmd::UpsertNote {
                            id,
                            title,
                            content,
                            source_url,
                            reply,
                        } => {
                            let _ = reply.send(db.upsert_note(id, &title, &content, &source_url));
                        }
                        DbCmd::DeleteNote { id, reply } => {
                            let _ = reply.send(db.delete_note(id));
                        }
                        DbCmd::ListWhitelistedHosts { reply } => {
                            let _ = reply.send(db.list_whitelisted_hosts());
                        }
                        DbCmd::ListHttpsExceptions { reply } => {
                            let _ = reply.send(db.list_https_exceptions());
                        }
                        DbCmd::SetCleanExit { clean, reply } => {
                            let _ = reply.send(db.set_clean_exit(clean));
                        }
                        DbCmd::SaveSession {
                            groups,
                            tabs,
                            reply,
                        } => {
                            let _ = reply.send(db.save_session(&groups, &tabs));
                        }
                        DbCmd::SaveSessionFireAndForget { groups, tabs } => {
                            if let Err(e) = db.save_session(&groups, &tabs) {
                                warn!("Failed to checkpoint session: {e}");
                            }
                        }
                        DbCmd::LoadSession { reply } => {
                            let _ = reply.send(db.load_session());
                        }
                        DbCmd::UpsertGoonStash {
                            title,
                            url,
                            category,
                            notes,
                            reply,
                        } => {
                            let _ = reply.send(db.upsert_goon_stash(&title, &url, &category, &notes));
                        }
                        DbCmd::ListGoonStash { category, reply } => {
                            let _ = reply.send(db.list_goon_stash(category.as_deref()));
                        }
                        DbCmd::DeleteGoonStash { id, reply } => {
                            let _ = reply.send(db.delete_goon_stash(id));
                        }
                        DbCmd::ClearGoonStash { reply } => {
                            let _ = reply.send(db.clear_goon_stash());
                        }
                        DbCmd::ListExtensions { reply } => {
                            let _ = reply.send(db.list_extensions());
                        }
                        DbCmd::UpsertExtension { ext, reply } => {
                            let _ = reply.send(db.upsert_extension(&ext));
                        }
                        DbCmd::SetExtensionEnabled { id, enabled, reply } => {
                            let _ = reply.send(db.set_extension_enabled(&id, enabled));
                        }
                        DbCmd::DeleteExtension { id, reply } => {
                            let _ = reply.send(db.delete_extension(&id));
                        }
                        DbCmd::GetExtStorage { ext_id, reply } => {
                            let _ = reply.send(db.get_ext_storage(&ext_id));
                        }
                        DbCmd::ListAllExtStorage { reply } => {
                            let _ = reply.send(db.list_all_ext_storage());
                        }
                        DbCmd::SetExtStorage { ext_id, items } => {
                            if let Err(e) = db.set_ext_storage(&ext_id, &items) {
                                warn!("Failed to persist ext storage: {e}");
                            }
                        }
                        DbCmd::RemoveExtStorage { ext_id, keys } => {
                            if let Err(e) = db.remove_ext_storage(&ext_id, &keys) {
                                warn!("Failed to remove ext storage: {e}");
                            }
                        }
                        DbCmd::ClearExtStorage { ext_id } => {
                            if let Err(e) = db.clear_ext_storage(&ext_id) {
                                warn!("Failed to clear ext storage: {e}");
                            }
                        }
                        DbCmd::ShrinkMemory => {
                            db.shrink_memory();
                        }
                        DbCmd::Shutdown => break,
                    }
                }
            })
            .map_err(BrowserError::Io)?;

        let query_handle = std::thread::Builder::new()
            .name("rustplorer-query".to_string())
            .spawn(move || {
                while let Ok(cmd) = query_rx.recv() {
                    match cmd {
                        QueryCmd::Run(job) => job(),
                        QueryCmd::Shutdown => break,
                    }
                }
            })
            .map_err(BrowserError::Io)?;

        Ok(StorageHandle {
            service: Self { tx, query_tx },
            join_handle: Some(join_handle),
            query_handle: Some(query_handle),
        })
    }

    fn request<T>(&self, build: impl FnOnce(Reply<T>) -> DbCmd) -> Result<T> {
        let (r_tx, r_rx) = mpsc::channel();
        self.tx
            .send(build(r_tx))
            .map_err(|e| BrowserError::Channel(e.to_string()))?;
        r_rx.recv()
            .map_err(|e| BrowserError::Channel(e.to_string()))?
    }

    /// Dispatches a read/query on the persistent background query worker without spawning a thread per call.
    pub fn spawn_query<T: Send + 'static>(
        &self,
        work: impl FnOnce(StorageService) -> Result<T> + Send + 'static,
        on_done: impl FnOnce(Result<T>) + Send + 'static,
    ) {
        let svc = self.clone();
        let _ = self.query_tx.send(QueryCmd::Run(Box::new(move || {
            let res = work(svc);
            on_done(res);
        })));
    }

    pub fn record_history_fire_and_forget(&self, url: String, title: String, favicon: String) {
        let _ = self.tx.send(DbCmd::RecordHistory {
            url,
            title,
            favicon,
        });
    }

    pub fn update_history_meta_fire_and_forget(&self, url: String, title: String, favicon: String) {
        let _ = self.tx.send(DbCmd::UpdateHistoryMeta {
            url,
            title,
            favicon,
        });
    }

    pub fn insert_download_fire_and_forget(&self, record: DownloadRecord) {
        let _ = self.tx.send(DbCmd::InsertDownload { record });
    }

    pub fn update_download_progress_fire_and_forget(
        &self,
        id: String,
        received_bytes: u64,
        total_bytes: u64,
        status: DownloadStatus,
    ) {
        let _ = self.tx.send(DbCmd::UpdateDownloadProgress {
            id,
            received_bytes,
            total_bytes,
            status,
        });
    }

    pub fn set_site_zoom_fire_and_forget(&self, host: String, zoom: f64) {
        let _ = self.tx.send(DbCmd::SetSiteZoom { host, zoom });
    }

    pub fn shrink_memory_fire_and_forget(&self) {
        let _ = self.tx.send(DbCmd::ShrinkMemory);
    }

    pub fn save_session_fire_and_forget(
        &self,
        groups: Vec<SessionGroupRecord>,
        tabs: Vec<SessionTabRecord>,
    ) {
        let _ = self
            .tx
            .send(DbCmd::SaveSessionFireAndForget { groups, tabs });
    }

    pub fn upsert_bookmark(
        &self,
        title: String,
        url: String,
        folder: String,
        tags: String,
    ) -> Result<Bookmark> {
        self.request(|reply| DbCmd::UpsertBookmark {
            title,
            url,
            folder,
            tags,
            reply,
        })
    }

    pub fn delete_bookmark(&self, id: i64) -> Result<()> {
        self.request(|reply| DbCmd::DeleteBookmark { id, reply })
    }

    pub fn delete_bookmark_by_url(&self, url: String) -> Result<()> {
        self.request(|reply| DbCmd::DeleteBookmarkByUrl { url, reply })
    }

    pub fn get_bookmark_by_url(&self, url: String) -> Result<Option<Bookmark>> {
        self.request(|reply| DbCmd::GetBookmarkByUrl { url, reply })
    }

    pub fn list_bookmarks(
        &self,
        query: Option<String>,
        folder: Option<String>,
    ) -> Result<Vec<Bookmark>> {
        self.request(|reply| DbCmd::ListBookmarks {
            query,
            folder,
            reply,
        })
    }

    pub fn list_bookmark_folders(&self) -> Result<Vec<String>> {
        self.request(|reply| DbCmd::ListBookmarkFolders { reply })
    }

    pub fn export_bookmarks_html(&self) -> Result<String> {
        self.request(|reply| DbCmd::ExportBookmarksHtml { reply })
    }

    pub fn import_bookmarks_html(&self, html: String) -> Result<usize> {
        self.request(|reply| DbCmd::ImportBookmarksHtml { html, reply })
    }

    pub fn list_history(&self, query: Option<String>, limit: usize) -> Result<Vec<HistoryEntry>> {
        self.request(|reply| DbCmd::ListHistory {
            query,
            limit,
            reply,
        })
    }

    pub fn delete_history_entry(&self, id: i64) -> Result<()> {
        self.request(|reply| DbCmd::DeleteHistoryEntry { id, reply })
    }

    pub fn delete_history_by_domain(&self, domain: String) -> Result<usize> {
        self.request(|reply| DbCmd::DeleteHistoryByDomain { domain, reply })
    }

    pub fn delete_history_by_day(&self, day: String) -> Result<usize> {
        self.request(|reply| DbCmd::DeleteHistoryByDay { day, reply })
    }

    pub fn clear_history_range(&self, range: ClearTimeRange) -> Result<usize> {
        self.request(|reply| DbCmd::ClearHistoryRange { range, reply })
    }

    pub fn list_downloads(&self) -> Result<Vec<DownloadRecord>> {
        self.request(|reply| DbCmd::ListDownloads { reply })
    }

    pub fn delete_download(&self, id: String) -> Result<()> {
        self.request(|reply| DbCmd::DeleteDownload { id, reply })
    }

    pub fn clear_downloads_range(&self, range: ClearTimeRange) -> Result<usize> {
        self.request(|reply| DbCmd::ClearDownloadsRange { range, reply })
    }

    pub fn get_site_permissions(&self, host: String) -> Result<SitePermissions> {
        self.request(|reply| DbCmd::GetSitePermissions { host, reply })
    }

    pub fn set_shield_whitelisted(&self, host: String, whitelisted: bool) -> Result<()> {
        self.request(|reply| DbCmd::SetShieldWhitelisted {
            host,
            whitelisted,
            reply,
        })
    }

    pub fn set_https_exception(&self, host: String, allowed: bool) -> Result<()> {
        self.request(|reply| DbCmd::SetHttpsException {
            host,
            allowed,
            reply,
        })
    }

    pub fn list_whitelisted_hosts(&self) -> Result<Vec<String>> {
        self.request(|reply| DbCmd::ListWhitelistedHosts { reply })
    }

    pub fn list_https_exceptions(&self) -> Result<Vec<String>> {
        self.request(|reply| DbCmd::ListHttpsExceptions { reply })
    }

    pub fn set_clean_exit(&self, clean: bool) -> Result<()> {
        self.request(|reply| DbCmd::SetCleanExit { clean, reply })
    }

    pub fn save_session(
        &self,
        groups: Vec<SessionGroupRecord>,
        tabs: Vec<SessionTabRecord>,
    ) -> Result<()> {
        self.request(|reply| DbCmd::SaveSession {
            groups,
            tabs,
            reply,
        })
    }

    pub fn load_session(&self) -> Result<SessionSnapshot> {
        self.request(|reply| DbCmd::LoadSession { reply })
    }

    pub fn upsert_goon_stash(
        &self,
        title: String,
        url: String,
        category: String,
        notes: String,
    ) -> Result<GoonStashItem> {
        self.request(|reply| DbCmd::UpsertGoonStash {
            title,
            url,
            category,
            notes,
            reply,
        })
    }

    pub fn list_goon_stash(&self, category: Option<String>) -> Result<Vec<GoonStashItem>> {
        self.request(|reply| DbCmd::ListGoonStash { category, reply })
    }

    pub fn delete_goon_stash(&self, id: i64) -> Result<()> {
        self.request(|reply| DbCmd::DeleteGoonStash { id, reply })
    }

    pub fn clear_goon_stash(&self) -> Result<usize> {
        self.request(|reply| DbCmd::ClearGoonStash { reply })
    }

    pub fn set_site_force_dark(&self, host: String, enabled: bool) -> Result<()> {
        self.request(|reply| DbCmd::SetSiteForceDark {
            host,
            enabled,
            reply,
        })
    }

    pub fn list_notes(&self, query: Option<String>) -> Result<Vec<QuickNote>> {
        self.request(|reply| DbCmd::ListNotes { query, reply })
    }

    pub fn upsert_note(
        &self,
        id: Option<i64>,
        title: String,
        content: String,
        source_url: String,
    ) -> Result<i64> {
        self.request(|reply| DbCmd::UpsertNote {
            id,
            title,
            content,
            source_url,
            reply,
        })
    }

    pub fn delete_note(&self, id: i64) -> Result<usize> {
        self.request(|reply| DbCmd::DeleteNote { id, reply })
    }

    pub fn list_extensions(&self) -> Result<Vec<ExtensionRecord>> {
        self.request(|reply| DbCmd::ListExtensions { reply })
    }

    pub fn upsert_extension(&self, ext: ExtensionRecord) -> Result<()> {
        self.request(|reply| DbCmd::UpsertExtension {
            ext: Box::new(ext),
            reply,
        })
    }

    pub fn set_extension_enabled(&self, id: String, enabled: bool) -> Result<()> {
        self.request(|reply| DbCmd::SetExtensionEnabled { id, enabled, reply })
    }

    pub fn delete_extension(&self, id: String) -> Result<()> {
        self.request(|reply| DbCmd::DeleteExtension { id, reply })
    }

    pub fn get_ext_storage(&self, ext_id: String) -> Result<HashMap<String, serde_json::Value>> {
        self.request(|reply| DbCmd::GetExtStorage { ext_id, reply })
    }

    pub fn list_all_ext_storage(
        &self,
    ) -> Result<HashMap<String, HashMap<String, serde_json::Value>>> {
        self.request(|reply| DbCmd::ListAllExtStorage { reply })
    }

    pub fn set_ext_storage_fire_and_forget(
        &self,
        ext_id: String,
        items: HashMap<String, serde_json::Value>,
    ) {
        let _ = self.tx.send(DbCmd::SetExtStorage { ext_id, items });
    }

    pub fn remove_ext_storage_fire_and_forget(&self, ext_id: String, keys: Vec<String>) {
        let _ = self.tx.send(DbCmd::RemoveExtStorage { ext_id, keys });
    }

    pub fn clear_ext_storage_fire_and_forget(&self, ext_id: String) {
        let _ = self.tx.send(DbCmd::ClearExtStorage { ext_id });
    }
}
