use crate::error::Result;
use crate::storage::db::Database;
use crate::storage::history::ClearTimeRange;
use chrono::Utc;
use rusqlite::params;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DownloadStatus {
    InProgress,
    Completed,
    Failed,
    Cancelled,
}

impl DownloadStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            DownloadStatus::InProgress => "in_progress",
            DownloadStatus::Completed => "completed",
            DownloadStatus::Failed => "failed",
            DownloadStatus::Cancelled => "cancelled",
        }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn from_str(s: &str) -> Self {
        match s {
            "completed" => DownloadStatus::Completed,
            "failed" => DownloadStatus::Failed,
            "cancelled" => DownloadStatus::Cancelled,
            _ => DownloadStatus::InProgress,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadRecord {
    pub id: String,
    pub url: String,
    pub filename: String,
    pub path: String,
    pub total_bytes: u64,
    pub received_bytes: u64,
    pub status: DownloadStatus,
    pub started_at: i64,
    pub completed_at: Option<i64>,
}

impl Database {
    pub fn insert_download(&self, record: &DownloadRecord) -> Result<()> {
        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO downloads (id, url, filename, path, total_bytes, received_bytes, status, started_at, completed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
               path = excluded.path,
               total_bytes = excluded.total_bytes,
               received_bytes = excluded.received_bytes,
               status = excluded.status,
               completed_at = excluded.completed_at",
        )?;
        stmt.execute(params![
            record.id,
            record.url,
            record.filename,
            record.path,
            record.total_bytes as i64,
            record.received_bytes as i64,
            record.status.as_str(),
            record.started_at,
            record.completed_at,
        ])?;
        Ok(())
    }

    pub fn update_download_progress(
        &self,
        id: &str,
        received_bytes: u64,
        total_bytes: u64,
        status: DownloadStatus,
    ) -> Result<()> {
        let completed_at = match status {
            DownloadStatus::Completed | DownloadStatus::Failed | DownloadStatus::Cancelled => {
                Some(Utc::now().timestamp())
            }
            DownloadStatus::InProgress => None,
        };

        let mut stmt = self.conn.prepare_cached(
            "UPDATE downloads
             SET received_bytes = ?1,
                 total_bytes = CASE WHEN ?2 > 0 THEN ?2 ELSE total_bytes END,
                 status = ?3,
                 completed_at = COALESCE(?4, completed_at)
             WHERE id = ?5",
        )?;
        stmt.execute(params![
            received_bytes as i64,
            total_bytes as i64,
            status.as_str(),
            completed_at,
            id
        ])?;
        Ok(())
    }

    pub fn list_downloads(&self) -> Result<Vec<DownloadRecord>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, url, filename, path, total_bytes, received_bytes, status, started_at, completed_at
             FROM downloads
             ORDER BY started_at DESC",
        )?;

        let rows = stmt.query_map([], |row| {
            let total: i64 = row.get(4)?;
            let received: i64 = row.get(5)?;
            let status_str: String = row.get(6)?;
            Ok(DownloadRecord {
                id: row.get(0)?,
                url: row.get(1)?,
                filename: row.get(2)?,
                path: row.get(3)?,
                total_bytes: total.max(0) as u64,
                received_bytes: received.max(0) as u64,
                status: DownloadStatus::from_str(&status_str),
                started_at: row.get(7)?,
                completed_at: row.get(8)?,
            })
        })?;

        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn delete_download(&self, id: &str) -> Result<()> {
        let mut stmt = self
            .conn
            .prepare_cached("DELETE FROM downloads WHERE id = ?1")?;
        stmt.execute(params![id])?;
        Ok(())
    }

    pub fn clear_downloads_range(&self, range: ClearTimeRange) -> Result<usize> {
        let cutoff = range.cutoff_timestamp();
        let mut stmt = self
            .conn
            .prepare_cached("DELETE FROM downloads WHERE started_at >= ?1")?;
        let deleted = stmt.execute(params![cutoff])?;
        Ok(deleted)
    }
}
