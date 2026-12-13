use crate::error::Result;
use crate::storage::db::Database;
use rusqlite::params;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionGroupRecord {
    pub id: String,
    pub name: String,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionTabRecord {
    pub window_idx: usize,
    pub tab_order: usize,
    pub url: String,
    pub title: String,
    pub favicon: String,
    pub pinned: bool,
    pub group_id: Option<String>,
    pub is_sleeping: bool,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SessionSnapshot {
    pub groups: Vec<SessionGroupRecord>,
    pub tabs: Vec<SessionTabRecord>,
    pub was_unclean_exit: bool,
}

impl Database {
    /// Marks whether the previous run exited cleanly (`clean_exit = "1"` or `"0"`).
    pub fn set_clean_exit(&self, clean: bool) -> Result<()> {
        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO app_meta (key, value) VALUES ('clean_exit', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )?;
        stmt.execute(params![if clean { "1" } else { "0" }])?;
        Ok(())
    }

    /// Returns true if a previous session existed and did not mark clean_exit = 1.
    pub fn was_unclean_exit(&self) -> Result<bool> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT value FROM app_meta WHERE key = 'clean_exit'")?;
        let mut rows = stmt.query([])?;
        if let Some(row) = rows.next()? {
            let val: String = row.get(0)?;
            Ok(val == "0")
        } else {
            Ok(false)
        }
    }

    /// Atomically replaces the saved session snapshot (tabs, pinned tabs, and groups).
    pub fn save_session(
        &self,
        groups: &[SessionGroupRecord],
        tabs: &[SessionTabRecord],
    ) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM session_tabs", [])?;
        tx.execute("DELETE FROM session_groups", [])?;

        {
            let mut grp_stmt = tx.prepare_cached(
                "INSERT INTO session_groups (id, name, color) VALUES (?1, ?2, ?3)",
            )?;
            for grp in groups {
                grp_stmt.execute(params![grp.id, grp.name, grp.color])?;
            }
        }

        {
            let mut tab_stmt = tx.prepare_cached(
                "INSERT INTO session_tabs (window_idx, tab_order, url, title, favicon, pinned, group_id, is_sleeping, active)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            for tab in tabs {
                tab_stmt.execute(params![
                    tab.window_idx as i64,
                    tab.tab_order as i64,
                    tab.url,
                    tab.title,
                    tab.favicon,
                    if tab.pinned { 1 } else { 0 },
                    tab.group_id,
                    if tab.is_sleeping { 1 } else { 0 },
                    if tab.active { 1 } else { 0 },
                ])?;
            }
        }

        tx.commit()?;
        Ok(())
    }

    pub fn load_session(&self) -> Result<SessionSnapshot> {
        let was_unclean_exit = self.was_unclean_exit()?;

        let mut grp_stmt = self
            .conn
            .prepare_cached("SELECT id, name, color FROM session_groups")?;
        let grp_rows = grp_stmt.query_map([], |row| {
            Ok(SessionGroupRecord {
                id: row.get(0)?,
                name: row.get(1)?,
                color: row.get(2)?,
            })
        })?;
        let mut groups = Vec::new();
        for grp in grp_rows {
            groups.push(grp?);
        }

        let mut tab_stmt = self.conn.prepare_cached(
            "SELECT window_idx, tab_order, url, title, favicon, pinned, group_id, is_sleeping, active
             FROM session_tabs
             ORDER BY window_idx ASC, tab_order ASC",
        )?;
        let tab_rows = tab_stmt.query_map([], |row| {
            Ok(SessionTabRecord {
                window_idx: row.get::<_, i64>(0)?.max(0) as usize,
                tab_order: row.get::<_, i64>(1)?.max(0) as usize,
                url: row.get(2)?,
                title: row.get(3)?,
                favicon: row.get(4)?,
                pinned: row.get::<_, i64>(5)? != 0,
                group_id: row.get(6)?,
                is_sleeping: row.get::<_, i64>(7)? != 0,
                active: row.get::<_, i64>(8)? != 0,
            })
        })?;
        let mut tabs = Vec::new();
        for tab in tab_rows {
            tabs.push(tab?);
        }

        Ok(SessionSnapshot {
            groups,
            tabs,
            was_unclean_exit,
        })
    }
}
