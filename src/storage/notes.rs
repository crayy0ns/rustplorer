use crate::error::Result;
use crate::storage::db::Database;
use chrono::Utc;
use rusqlite::params;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct QuickNote {
    pub id: i64,
    pub title: String,
    pub content: String,
    pub source_url: String,
    pub updated_at: i64,
}

impl Database {
    pub fn list_notes(&self, query: Option<&str>) -> Result<Vec<QuickNote>> {
        let q = query.map(|s| s.trim()).filter(|s| !s.is_empty());
        let mut notes = Vec::new();
        if let Some(needle) = q {
            let pattern = format!("%{}%", needle.to_ascii_lowercase());
            let mut stmt = self.conn.prepare_cached(
                "SELECT id, title, content, source_url, updated_at
                 FROM quick_notes
                 WHERE lower(title) LIKE ?1 OR lower(content) LIKE ?1 OR lower(source_url) LIKE ?1
                 ORDER BY updated_at DESC, id DESC
                 LIMIT 200",
            )?;
            let rows = stmt.query_map(params![pattern], |row| {
                Ok(QuickNote {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    content: row.get(2)?,
                    source_url: row.get(3)?,
                    updated_at: row.get(4)?,
                })
            })?;
            for r in rows {
                notes.push(r?);
            }
        } else {
            let mut stmt = self.conn.prepare_cached(
                "SELECT id, title, content, source_url, updated_at
                 FROM quick_notes
                 ORDER BY updated_at DESC, id DESC
                 LIMIT 200",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok(QuickNote {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    content: row.get(2)?,
                    source_url: row.get(3)?,
                    updated_at: row.get(4)?,
                })
            })?;
            for r in rows {
                notes.push(r?);
            }
        }
        Ok(notes)
    }

    pub fn upsert_note(
        &self,
        id: Option<i64>,
        title: &str,
        content: &str,
        source_url: &str,
    ) -> Result<i64> {
        let now = Utc::now().timestamp();
        let clean_title = if title.trim().is_empty() {
            "Untitled Note"
        } else {
            title.trim()
        };
        if let Some(nid) = id {
            let mut upd_stmt = self.conn.prepare_cached(
                "UPDATE quick_notes SET title = ?1, content = ?2, source_url = ?3, updated_at = ?4 WHERE id = ?5",
            )?;
            let updated = upd_stmt.execute(params![clean_title, content, source_url.trim(), now, nid])?;
            if updated > 0 {
                return Ok(nid);
            }
        }
        let mut ins_stmt = self.conn.prepare_cached(
            "INSERT INTO quick_notes (title, content, source_url, updated_at) VALUES (?1, ?2, ?3, ?4)",
        )?;
        ins_stmt.execute(params![clean_title, content, source_url.trim(), now])?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn delete_note(&self, id: i64) -> Result<usize> {
        let mut stmt = self
            .conn
            .prepare_cached("DELETE FROM quick_notes WHERE id = ?1")?;
        let count = stmt.execute(params![id])?;
        Ok(count)
    }
}
