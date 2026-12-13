use crate::storage::downloads::{DownloadRecord, DownloadStatus};
use crate::storage::StorageService;
use chrono::Utc;
use futures_util::StreamExt;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use tokio::runtime::Handle;
use tracing::warn;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct ActiveDownload {
    pub record: DownloadRecord,
    pub cancel_flag: Arc<AtomicBool>,
    pub is_private: bool,
}

/// Coordinates native WebView downloads and reqwest-backed retries/cancellations.
pub struct DownloadManager {
    active: HashMap<String, ActiveDownload>,
    storage: StorageService,
    runtime: Handle,
    on_update: Arc<dyn Fn() + Send + Sync>,
}

impl DownloadManager {
    pub fn new(
        storage: StorageService,
        runtime: Handle,
        on_update: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self {
            active: HashMap::new(),
            storage,
            runtime,
            on_update,
        }
    }

    pub fn active_count(&self) -> usize {
        self.active
            .values()
            .filter(|d| d.record.status == DownloadStatus::InProgress)
            .count()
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
            if let Some(entry) = self.active.get_mut(&id) {
                if let Some(p) = path {
                    entry.record.path = p.to_string_lossy().to_string();
                    if let Ok(meta) = std::fs::metadata(&p) {
                        entry.record.total_bytes = meta.len();
                        entry.record.received_bytes = meta.len();
                    }
                }
                entry.record.status = if entry.cancel_flag.load(Ordering::Relaxed) {
                    DownloadStatus::Cancelled
                } else if succeeded {
                    DownloadStatus::Completed
                } else {
                    DownloadStatus::Failed
                };
                entry.record.completed_at = Some(Utc::now().timestamp());

                if !entry.is_private {
                    self.storage.update_download_progress_fire_and_forget(
                        id,
                        entry.record.received_bytes,
                        entry.record.total_bytes,
                        entry.record.status.clone(),
                    );
                }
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
        if !is_private {
            self.storage.insert_download_fire_and_forget(record.clone());
        }
        self.active.insert(
            id.clone(),
            ActiveDownload {
                record,
                cancel_flag: cancel_flag.clone(),
                is_private,
            },
        );
        (self.on_update)();

        let storage = self.storage.clone();
        let on_update = self.on_update.clone();
        let dl_id = id.clone();

        self.runtime.spawn(async move {
            let result = stream_download(
                &url,
                &dest_path,
                &dl_id,
                cancel_flag.clone(),
                &storage,
                is_private,
                &on_update,
            )
            .await;

            let final_status = if cancel_flag.load(Ordering::Relaxed) {
                let _ = tokio::fs::remove_file(&dest_path).await;
                DownloadStatus::Cancelled
            } else if result.is_ok() {
                DownloadStatus::Completed
            } else {
                if let Err(ref e) = result {
                    warn!("Managed download failed ({url}): {e}");
                }
                DownloadStatus::Failed
            };

            let final_bytes = tokio::fs::metadata(&dest_path)
                .await
                .map(|m| m.len())
                .unwrap_or(0);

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
            dl.record.status = DownloadStatus::Cancelled;
            if !dl.is_private {
                self.storage.update_download_progress_fire_and_forget(
                    id.to_string(),
                    dl.record.received_bytes,
                    dl.record.total_bytes,
                    DownloadStatus::Cancelled,
                );
            }
            (self.on_update)();
        }
    }

    pub fn merge_with_persisted(&self, persisted: Vec<DownloadRecord>) -> Vec<DownloadRecord> {
        let mut by_id: HashMap<String, DownloadRecord> =
            persisted.into_iter().map(|r| (r.id.clone(), r)).collect();
        for (id, active) in &self.active {
            by_id.insert(id.clone(), active.record.clone());
        }
        let mut list: Vec<DownloadRecord> = by_id.into_values().collect();
        list.sort_by_key(|a| std::cmp::Reverse(a.started_at));
        list
    }
}

async fn stream_download(
    url: &str,
    dest: &Path,
    id: &str,
    cancel_flag: Arc<AtomicBool>,
    storage: &StorageService,
    is_private: bool,
    on_update: &Arc<dyn Fn() + Send + Sync>,
) -> anyhow::Result<()> {
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let client = reqwest::Client::builder()
        .user_agent("Rustplorer/0.1")
        .build()?;
    let resp = client.get(url).send().await?.error_for_status()?;
    let total_bytes = resp.content_length().unwrap_or(0);

    let mut file = tokio::fs::File::create(dest).await?;
    let mut stream = resp.bytes_stream();
    let mut received: u64 = 0;
    let mut last_notify: u64 = 0;

    while let Some(chunk_res) = stream.next().await {
        if cancel_flag.load(Ordering::Relaxed) {
            return Ok(());
        }
        let chunk = chunk_res?;
        file.write_all(&chunk).await?;
        received += chunk.len() as u64;

        if received.saturating_sub(last_notify) >= 128 * 1024 {
            last_notify = received;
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

pub fn derive_filename_from_url(url_str: &str) -> String {
    if let Ok(u) = url::Url::parse(url_str) {
        if let Some(seg) = u.path_segments().and_then(|mut s| s.next_back()) {
            if !seg.trim().is_empty() {
                return seg.to_string();
            }
        }
    }
    "download.bin".to_string()
}

pub fn ensure_unique_path(dir: &Path, filename: &str) -> PathBuf {
    let clean: String = filename
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            _ => c,
        })
        .collect();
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

/// Opens a downloaded file with the OS default application.
pub fn open_downloaded_file(path: &str) -> crate::error::Result<()> {
    open::that(path).map_err(|e| crate::error::BrowserError::Io(std::io::Error::other(e)))
}

/// Opens the OS file manager highlighting the downloaded file.
pub fn show_downloaded_in_folder(path: &str) -> crate::error::Result<()> {
    let p = Path::new(path);
    #[cfg(target_os = "windows")]
    {
        let arg = format!("/select,{}", p.to_string_lossy());
        std::process::Command::new("explorer")
            .arg(arg)
            .spawn()?;
    }
    #[cfg(target_os = "linux")]
    {
        let parent = p.parent().unwrap_or_else(|| Path::new("."));
        std::process::Command::new("xdg-open")
            .arg(parent)
            .spawn()?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("-R")
            .arg(p)
            .spawn()?;
    }
    Ok(())
}
