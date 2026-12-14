use crate::storage::downloads::{DownloadRecord, DownloadStatus};
use crate::storage::StorageService;
use chrono::Utc;
use futures_util::StreamExt;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio::runtime::Handle;
use tracing::warn;
use uuid::Uuid;

const STATUS_IN_PROGRESS: u8 = 0;
const STATUS_COMPLETED: u8 = 1;
const STATUS_FAILED: u8 = 2;
const STATUS_CANCELLED: u8 = 3;

fn status_from_u8(v: u8) -> DownloadStatus {
    match v {
        STATUS_COMPLETED => DownloadStatus::Completed,
        STATUS_FAILED => DownloadStatus::Failed,
        STATUS_CANCELLED => DownloadStatus::Cancelled,
        _ => DownloadStatus::InProgress,
    }
}

#[derive(Debug, Clone)]
pub struct ActiveDownload {
    pub record: DownloadRecord,
    pub cancel_flag: Arc<AtomicBool>,
    pub live_received: Arc<AtomicU64>,
    pub live_total: Arc<AtomicU64>,
    pub live_status: Arc<AtomicU8>,
    pub is_private: bool,
}

impl ActiveDownload {
    fn snapshot_record(&self) -> DownloadRecord {
        let mut rec = self.record.clone();
        let recv = self.live_received.load(Ordering::Relaxed);
        let tot = self.live_total.load(Ordering::Relaxed);
        let st = status_from_u8(self.live_status.load(Ordering::Relaxed));
        if recv > rec.received_bytes {
            rec.received_bytes = recv;
        }
        if tot > 0 {
            rec.total_bytes = tot;
        }
        if rec.status == DownloadStatus::InProgress && st != DownloadStatus::InProgress {
            rec.status = st;
        }
        rec
    }
}

/// Coordinates native WebView downloads and reqwest-backed retries/cancellations.
pub struct DownloadManager {
    active: HashMap<String, ActiveDownload>,
    storage: StorageService,
    runtime: Handle,
    http_client: reqwest::Client,
    on_update: Arc<dyn Fn() + Send + Sync>,
}

impl DownloadManager {
    pub fn new(
        storage: StorageService,
        runtime: Handle,
        on_update: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let http_client = reqwest::Client::builder()
            .user_agent("Rustplorer/0.1")
            .build()
            .unwrap_or_default();
        Self {
            active: HashMap::new(),
            storage,
            runtime,
            http_client,
            on_update,
        }
    }

    pub fn http_client(&self) -> &reqwest::Client {
        &self.http_client
    }

    pub fn active_count(&self) -> usize {
        self.active
            .values()
            .filter(|d| {
                d.record.status == DownloadStatus::InProgress
                    && d.live_status.load(Ordering::Relaxed) == STATUS_IN_PROGRESS
            })
            .count()
    }

    /// Drops non-private downloads that have finished streaming/transferring (already persisted to SQLite).
    pub fn prune_finished(&mut self) {
        self.active.retain(|_, d| {
            let st = d.live_status.load(Ordering::Relaxed);
            let still_in_progress =
                d.record.status == DownloadStatus::InProgress && st == STATUS_IN_PROGRESS;
            still_in_progress || d.is_private
        });
    }

    /// Returns a lightweight snapshot of currently tracked downloads for merging off-thread.
    pub fn active_records_snapshot(&self) -> Vec<DownloadRecord> {
        self.active.values().map(ActiveDownload::snapshot_record).collect()
    }

    /// Registers a download intercepted from wry's `with_download_started_handler`.
    pub fn register_webview_download(
        &mut self,
        url: String,
        dest_path: PathBuf,
        is_private: bool,
    ) -> String {
        let id = Uuid::new_v4().to_string();
        let filename = dest_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("download")
            .to_string();

        let record = DownloadRecord {
            id: id.clone(),
            url,
            filename,
            path: dest_path.to_string_lossy().to_string(),
            total_bytes: 0,
            received_bytes: 0,
            status: DownloadStatus::InProgress,
            started_at: Utc::now().timestamp(),
            completed_at: None,
        };

        if !is_private {
            self.storage.insert_download_fire_and_forget(record.clone());
        }

        self.active.insert(
            id.clone(),
            ActiveDownload {
                record,
                cancel_flag: Arc::new(AtomicBool::new(false)),
                live_received: Arc::new(AtomicU64::new(0)),
                live_total: Arc::new(AtomicU64::new(0)),
                live_status: Arc::new(AtomicU8::new(STATUS_IN_PROGRESS)),
                is_private,
            },
        );
        (self.on_update)();
        id
    }

    /// Updates status when wry's `with_download_completed_handler` fires.
    pub fn complete_webview_download(&mut self, url: &str, path: Option<PathBuf>, succeeded: bool) {
        let matching_id = self
            .active
            .iter()
            .find(|(_, d)| d.record.url == url && d.record.status == DownloadStatus::InProgress)
            .map(|(k, _)| k.clone());

        if let Some(id) = matching_id {
            let mut should_remove = false;
            if let Some(entry) = self.active.get_mut(&id) {
                if let Some(p) = path {
                    entry.record.path = p.to_string_lossy().to_string();
                    if let Ok(meta) = std::fs::metadata(&p) {
                        entry.record.total_bytes = meta.len();
                        entry.record.received_bytes = meta.len();
                        entry.live_total.store(meta.len(), Ordering::Relaxed);
                        entry.live_received.store(meta.len(), Ordering::Relaxed);
                    }
                }
                let (st_enum, st_u8) = if entry.cancel_flag.load(Ordering::Relaxed) {
                    (DownloadStatus::Cancelled, STATUS_CANCELLED)
                } else if succeeded {
                    (DownloadStatus::Completed, STATUS_COMPLETED)
                } else {
                    (DownloadStatus::Failed, STATUS_FAILED)
                };
                entry.record.status = st_enum;
                entry.live_status.store(st_u8, Ordering::Relaxed);
                entry.record.completed_at = Some(Utc::now().timestamp());

                if !entry.is_private {
                    self.storage.update_download_progress_fire_and_forget(
                        id.clone(),
                        entry.record.received_bytes,
                        entry.record.total_bytes,
                        entry.record.status.clone(),
                    );
                    should_remove = true;
                }
            }
            if should_remove {
                self.active.remove(&id);
            }
            (self.on_update)();
        }
    }

    /// Starts or retries an async streaming download via `reqwest` with live progress & cancel support.
    pub fn start_managed_download(
        &mut self,
        url: String,
        dest_dir: PathBuf,
        existing_id: Option<String>,
        is_private: bool,
    ) -> String {
        let id = existing_id.unwrap_or_else(|| Uuid::new_v4().to_string());
        let filename = derive_filename_from_url(&url);
        let dest_path = ensure_unique_path(&dest_dir, &filename);

        let record = DownloadRecord {
            id: id.clone(),
            url: url.clone(),
            filename,
            path: dest_path.to_string_lossy().to_string(),
            total_bytes: 0,
            received_bytes: 0,
            status: DownloadStatus::InProgress,
            started_at: Utc::now().timestamp(),
            completed_at: None,
        };

        let cancel_flag = Arc::new(AtomicBool::new(false));
        let live_received = Arc::new(AtomicU64::new(0));
        let live_total = Arc::new(AtomicU64::new(0));
        let live_status = Arc::new(AtomicU8::new(STATUS_IN_PROGRESS));
        if !is_private {
            self.storage.insert_download_fire_and_forget(record.clone());
        }
        self.active.insert(
            id.clone(),
            ActiveDownload {
                record,
                cancel_flag: cancel_flag.clone(),
                live_received: live_received.clone(),
                live_total: live_total.clone(),
                live_status: live_status.clone(),
                is_private,
            },
        );
        (self.on_update)();

        let storage = self.storage.clone();
        let on_update = self.on_update.clone();
        let client = self.http_client.clone();
        let dl_id = id.clone();

        self.runtime.spawn(async move {
            let result = stream_download(
                &client,
                &url,
                &dest_path,
                &dl_id,
                cancel_flag.clone(),
                &live_received,
                &live_total,
                &storage,
                is_private,
                &on_update,
            )
            .await;

            let (final_status, final_u8) = if cancel_flag.load(Ordering::Relaxed) {
                let _ = tokio::fs::remove_file(&dest_path).await;
                (DownloadStatus::Cancelled, STATUS_CANCELLED)
            } else if result.is_ok() {
                (DownloadStatus::Completed, STATUS_COMPLETED)
            } else {
                if let Err(ref e) = result {
                    warn!("Managed download failed ({url}): {e}");
                }
                (DownloadStatus::Failed, STATUS_FAILED)
            };

            let final_bytes = tokio::fs::metadata(&dest_path)
                .await
                .map(|m| m.len())
                .unwrap_or(0);
            live_received.store(final_bytes, Ordering::Relaxed);
            live_total.store(final_bytes, Ordering::Relaxed);
            live_status.store(final_u8, Ordering::Relaxed);

            if !is_private {
                storage.update_download_progress_fire_and_forget(
                    dl_id,
                    final_bytes,
                    final_bytes,
                    final_status,
                );
            }
            on_update();
        });

        id
    }

    pub fn cancel_download(&mut self, id: &str) {
        if let Some(dl) = self.active.get_mut(id) {
            dl.cancel_flag.store(true, Ordering::Relaxed);
            dl.live_status.store(STATUS_CANCELLED, Ordering::Relaxed);
            dl.record.status = DownloadStatus::Cancelled;
            if !dl.is_private {
                let recv = dl.live_received.load(Ordering::Relaxed);
                let tot = dl.live_total.load(Ordering::Relaxed);
                self.storage.update_download_progress_fire_and_forget(
                    id.to_string(),
                    recv,
                    tot,
                    DownloadStatus::Cancelled,
                );
            }
            (self.on_update)();
        }
    }

    pub fn merge_with_persisted(&self, persisted: Vec<DownloadRecord>) -> Vec<DownloadRecord> {
        merge_download_records(persisted, self.active_records_snapshot())
    }
}

pub fn merge_download_records(
    persisted: Vec<DownloadRecord>,
    active: Vec<DownloadRecord>,
) -> Vec<DownloadRecord> {
    let mut by_id: HashMap<String, DownloadRecord> =
        persisted.into_iter().map(|r| (r.id.clone(), r)).collect();
    for rec in active {
        by_id.insert(rec.id.clone(), rec);
    }
    let mut list: Vec<DownloadRecord> = by_id.into_values().collect();
    list.sort_by_key(|a| std::cmp::Reverse(a.started_at));
    list
}

#[allow(clippy::too_many_arguments)]
async fn stream_download(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    id: &str,
    cancel_flag: Arc<AtomicBool>,
    live_received: &AtomicU64,
    live_total: &AtomicU64,
    storage: &StorageService,
    is_private: bool,
    on_update: &Arc<dyn Fn() + Send + Sync>,
) -> anyhow::Result<()> {
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let resp = client.get(url).send().await?.error_for_status()?;
    let total_bytes = resp.content_length().unwrap_or(0);
    live_total.store(total_bytes, Ordering::Relaxed);

    let mut file = tokio::fs::File::create(dest).await?;
    let mut stream = resp.bytes_stream();
    let mut received: u64 = 0;
    let mut last_notify_bytes: u64 = 0;
    let mut last_notify_at = Instant::now();

    while let Some(chunk_res) = stream.next().await {
        if cancel_flag.load(Ordering::Relaxed) {
            return Ok(());
        }
        let chunk = chunk_res?;
        file.write_all(&chunk).await?;
        received += chunk.len() as u64;
        live_received.store(received, Ordering::Relaxed);

        if received.saturating_sub(last_notify_bytes) >= 256 * 1024
            && last_notify_at.elapsed() >= Duration::from_millis(250)
        {
            last_notify_bytes = received;
            last_notify_at = Instant::now();
            if !is_private {
                storage.update_download_progress_fire_and_forget(
                    id.to_string(),
                    received,
                    total_bytes,
                    DownloadStatus::InProgress,
                );
            }
            on_update();
        }
    }

    file.flush().await?;
    Ok(())
}

fn is_windows_reserved_name(stem: &str) -> bool {
    let upper = stem.trim_end_matches(' ').to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Sanitizes an untrusted download filename against path traversal, control chars,
/// trailing dots/spaces, and Windows reserved device names.
pub fn sanitize_download_filename(raw: &str) -> String {
    let mapped: String = raw
        .chars()
        .filter(|&c| !c.is_control())
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            _ => c,
        })
        .collect();
    let trimmed = mapped.trim_start_matches(' ').trim_end_matches(['.', ' ']);
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return "download.bin".to_string();
    }
    let base_stem = trimmed.split('.').next().unwrap_or("");
    if is_windows_reserved_name(base_stem) {
        format!("_{trimmed}")
    } else {
        trimmed.to_string()
    }
}

pub fn derive_filename_from_url(url_str: &str) -> String {
    if let Ok(u) = url::Url::parse(url_str) {
        if let Some(seg) = u.path_segments().and_then(|mut s| s.next_back()) {
            return sanitize_download_filename(seg);
        }
    }
    "download.bin".to_string()
}

pub fn ensure_unique_path(dir: &Path, filename: &str) -> PathBuf {
    let clean = sanitize_download_filename(filename);
    let candidate = dir.join(&clean);
    if !candidate.exists() {
        return candidate;
    }

    let path = Path::new(&clean);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("download");
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");

    for idx in 1..1000 {
        let numbered = if ext.is_empty() {
            format!("{stem} ({idx})")
        } else {
            format!("{stem} ({idx}).{ext}")
        };
        let p = dir.join(numbered);
        if !p.exists() {
            return p;
        }
    }
    dir.join(format!("{stem}_{}", Uuid::new_v4()))
}

fn is_unc_path_str(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    low.starts_with(r"\\?\unc\")
        || low.starts_with("//?/unc/")
        || (s.starts_with(r"\\") && !s.starts_with(r"\\?\"))
        || s.starts_with("//")
}

/// Validates that `path` exists, is not a UNC path, and resolves inside `downloads_dir`.
pub fn validate_path_in_downloads_dir(
    path: &str,
    downloads_dir: &Path,
) -> crate::error::Result<PathBuf> {
    if path.trim().is_empty() || path.contains('\0') || is_unc_path_str(path) {
        return Err(crate::error::BrowserError::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "Invalid or UNC download path blocked",
        )));
    }
    let canon_dir = std::fs::canonicalize(downloads_dir)?;
    let canon_path = std::fs::canonicalize(Path::new(path))?;

    if is_unc_path_str(&canon_dir.to_string_lossy()) || is_unc_path_str(&canon_path.to_string_lossy())
    {
        return Err(crate::error::BrowserError::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "UNC download path blocked",
        )));
    }
    if !canon_path.starts_with(&canon_dir) || canon_path == canon_dir {
        return Err(crate::error::BrowserError::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "Path is outside configured downloads directory",
        )));
    }

    #[cfg(target_os = "windows")]
    {
        let s = canon_path.to_string_lossy();
        if let Some(rest) = s.strip_prefix(r"\\?\") {
            return Ok(PathBuf::from(rest));
        }
    }
    Ok(canon_path)
}

/// Opens a downloaded file with the OS default application after validating containment in `downloads_dir`.
pub fn open_downloaded_file(path: &str, downloads_dir: &Path) -> crate::error::Result<()> {
    let safe_path = validate_path_in_downloads_dir(path, downloads_dir)?;
    open::that(&safe_path).map_err(|e| crate::error::BrowserError::Io(std::io::Error::other(e)))
}

/// Opens the OS file manager highlighting the downloaded file after validating containment in `downloads_dir`.
pub fn show_downloaded_in_folder(path: &str, downloads_dir: &Path) -> crate::error::Result<()> {
    let safe_path = validate_path_in_downloads_dir(path, downloads_dir)?;
    #[cfg(target_os = "windows")]
    {
        let arg = format!("/select,{}", safe_path.to_string_lossy());
        std::process::Command::new("explorer")
            .arg(arg)
            .spawn()?;
    }
    #[cfg(target_os = "linux")]
    {
        let parent = safe_path.parent().unwrap_or_else(|| Path::new("."));
        std::process::Command::new("xdg-open")
            .arg(parent)
            .spawn()?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("-R")
            .arg(&safe_path)
            .spawn()?;
    }
    Ok(())
}
