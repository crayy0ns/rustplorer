use crate::error::Result;
use crate::storage::db::Database;
use chrono::{NaiveDate, TimeZone, Utc};
use rusqlite::params;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub favicon: String,
    pub visit_count: i64,
    pub last_visited: i64,
    pub date_group: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ClearTimeRange {
    LastHour,
    Last24Hours,
    AllTime,
}

impl ClearTimeRange {
    pub fn cutoff_timestamp(self) -> i64 {
        let now = Utc::now().timestamp();
        match self {
            ClearTimeRange::LastHour => now - 3600,
            ClearTimeRange::Last24Hours => now - 86400,
            ClearTimeRange::AllTime => 0,
        }
    }
}

impl Database {
    /// Records a page visit (skips internal blank/ephemeral URLs).
    pub fn record_history_visit(&self, url: &str, title: &str, favicon: &str) -> Result<()> {
        if url.is_empty()
            || url.starts_with("about:")
            || url.starts_with("rustplorer://")
            || url.starts_with("data:")
        {
            return Ok(());
        }

        let now = Utc::now().timestamp();
        let clean_title = if title.trim().is_empty() {
            url
        } else {
            title.trim()
        };

        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO history (url, title, favicon, visit_count, last_visited)
             VALUES (?1, ?2, ?3, 1, ?4)
             ON CONFLICT(url) DO UPDATE SET
               title = CASE WHEN excluded.title != '' THEN excluded.title ELSE history.title END,
               favicon = CASE WHEN excluded.favicon != '' THEN excluded.favicon ELSE history.favicon END,
               visit_count = history.visit_count + 1,
               last_visited = excluded.last_visited",
        )?;
        stmt.execute(params![url, clean_title, favicon, now])?;
        Ok(())
    }

    pub fn update_history_metadata(&self, url: &str, title: &str, favicon: &str) -> Result<()> {
        if url.is_empty() || url.starts_with("about:") || url.starts_with("rustplorer://") {
            return Ok(());
        }
        let mut stmt = self.conn.prepare_cached(
            "UPDATE history
             SET title = CASE WHEN ?1 != '' THEN ?1 ELSE title END,
                 favicon = CASE WHEN ?2 != '' THEN ?2 ELSE favicon END
             WHERE url = ?3",
        )?;
        stmt.execute(params![title.trim(), favicon.trim(), url])?;
        Ok(())
    }

    pub fn list_history(&self, query: Option<&str>, limit: usize) -> Result<Vec<HistoryEntry>> {
        let mut sql = String::from(
            "SELECT id, url, title, favicon, visit_count, last_visited FROM history WHERE 1=1",
        );
        let mut bound: Vec<String> = Vec::new();
        if let Some(q) = query.filter(|s| !s.trim().is_empty()) {
            let pattern = format!("%{}%", q.trim().to_lowercase());
            sql.push_str(" AND (LOWER(title) LIKE ? OR LOWER(url) LIKE ?)");
            bound.push(pattern.clone());
            bound.push(pattern);
        }
        sql.push_str(&format!(" ORDER BY last_visited DESC LIMIT {}", limit.max(1)));

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(bound.iter()), |row| {
            let ts: i64 = row.get(5)?;
            let date_group = Utc
                .timestamp_opt(ts, 0)
                .single()
                .map(|dt| dt.format("%Y-%m-%d").to_string())
                .unwrap_or_else(|| "Unknown".to_string());
            Ok(HistoryEntry {
                id: row.get(0)?,
                url: row.get(1)?,
                title: row.get(2)?,
                favicon: row.get(3)?,
                visit_count: row.get(4)?,
                last_visited: ts,
                date_group,
            })
        })?;

        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn delete_history_entry(&self, id: i64) -> Result<()> {
        let mut stmt = self
            .conn
            .prepare_cached("DELETE FROM history WHERE id = ?1")?;
        stmt.execute(params![id])?;
        Ok(())
    }

    pub fn delete_history_by_domain(&self, domain: &str) -> Result<usize> {
        let needle = format!("%{}%", domain.trim().to_lowercase());
        let mut stmt = self
            .conn
            .prepare_cached("DELETE FROM history WHERE LOWER(url) LIKE ?1")?;
        let deleted = stmt.execute(params![needle])?;
        Ok(deleted)
    }

    pub fn delete_history_by_day(&self, yyyy_mm_dd: &str) -> Result<usize> {
        let Ok(date) = NaiveDate::parse_from_str(yyyy_mm_dd.trim(), "%Y-%m-%d") else {
            return Ok(0);
        };
        let Some(start_naive) = date.and_hms_opt(0, 0, 0) else {
            return Ok(0);
        };
        let start_ts = Utc.from_utc_datetime(&start_naive).timestamp();
        let end_ts = start_ts + 86400;
        let mut stmt = self
            .conn
            .prepare_cached("DELETE FROM history WHERE last_visited >= ?1 AND last_visited < ?2")?;
        let deleted = stmt.execute(params![start_ts, end_ts])?;
        Ok(deleted)
    }

    pub fn clear_history_range(&self, range: ClearTimeRange) -> Result<usize> {
        let cutoff = range.cutoff_timestamp();
        let mut stmt = self
            .conn
            .prepare_cached("DELETE FROM history WHERE last_visited >= ?1")?;
        let deleted = stmt.execute(params![cutoff])?;
        Ok(deleted)
    }
}
