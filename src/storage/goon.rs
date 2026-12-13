use crate::error::{BrowserError, Result};
use crate::storage::db::Database;
use chrono::Utc;
use rusqlite::params;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GoonStashItem {
    pub id: i64,
    pub title: String,
    pub url: String,
    pub category: String,
    pub notes: String,
    pub created_at: i64,
}

impl Database {
    /// Adds or updates an entry in the isolated Goon Corner vault.
    pub fn upsert_goon_stash(
        &self,
        title: &str,
        url: &str,
        category: &str,
        notes: &str,
    ) -> Result<GoonStashItem> {
        let now = Utc::now().timestamp();
        let clean_cat = if category.trim().is_empty() {
            "Main Stash"
        } else {
            category.trim()
        };
        let clean_title = if title.trim().is_empty() {
            url.trim()
        } else {
            title.trim()
        };

        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO goon_stash (title, url, category, notes, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(url) DO UPDATE SET
               title = excluded.title,
               category = excluded.category,
               notes = excluded.notes
             RETURNING id, title, url, category, notes, created_at",
        )?;
        let mut rows = stmt.query(params![clean_title, url.trim(), clean_cat, notes.trim(), now])?;
        if let Some(row) = rows.next()? {
            Ok(GoonStashItem {
                id: row.get(0)?,
                title: row.get(1)?,
                url: row.get(2)?,
                category: row.get(3)?,
                notes: row.get(4)?,
                created_at: row.get(5)?,
            })
        } else {
            Err(BrowserError::Database(rusqlite::Error::QueryReturnedNoRows))
        }
    }

    pub fn list_goon_stash(&self, category: Option<&str>) -> Result<Vec<GoonStashItem>> {
        let mut sql = String::from(
            "SELECT id, title, url, category, notes, created_at FROM goon_stash WHERE 1=1",
        );
        let mut bound: Vec<String> = Vec::new();
        if let Some(c) = category.filter(|s| !s.trim().is_empty() && *s != "All") {
            sql.push_str(" AND category = ?");
            bound.push(c.trim().to_string());
        }
        sql.push_str(" ORDER BY created_at DESC");

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(bound.iter()), |row| {
            Ok(GoonStashItem {
                id: row.get(0)?,
                title: row.get(1)?,
                url: row.get(2)?,
                category: row.get(3)?,
                notes: row.get(4)?,
                created_at: row.get(5)?,
            })
        })?;

        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn delete_goon_stash(&self, id: i64) -> Result<()> {
        let mut stmt = self
            .conn
            .prepare_cached("DELETE FROM goon_stash WHERE id = ?1")?;
        stmt.execute(params![id])?;
        Ok(())
    }

    pub fn clear_goon_stash(&self) -> Result<usize> {
        let mut stmt = self.conn.prepare_cached("DELETE FROM goon_stash")?;
        let deleted = stmt.execute([])?;
        Ok(deleted)
    }
}
