use crate::error::Result;
use crate::storage::db::Database;
use chrono::Utc;
use rusqlite::params;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SitePermissions {
    pub host: String,
    pub zoom_level: f64,
    pub shield_whitelisted: bool,
    pub https_exception: bool,
    pub force_dark: bool,
}

impl Default for SitePermissions {
    fn default() -> Self {
        Self {
            host: String::new(),
            zoom_level: 1.0,
            shield_whitelisted: false,
            https_exception: false,
            force_dark: false,
        }
    }
}

impl Database {
    pub fn get_site_permissions(&self, host: &str) -> Result<SitePermissions> {
        if host.trim().is_empty() {
            return Ok(SitePermissions::default());
        }
        let mut stmt = self.conn.prepare_cached(
            "SELECT host, zoom_level, shield_whitelisted, https_exception, COALESCE(force_dark, 0)
             FROM site_permissions WHERE host = ?1",
        )?;
        let mut rows = stmt.query(params![host])?;
        if let Some(row) = rows.next()? {
            Ok(SitePermissions {
                host: row.get(0)?,
                zoom_level: row.get(1)?,
                shield_whitelisted: row.get::<_, i64>(2)? != 0,
                https_exception: row.get::<_, i64>(3)? != 0,
                force_dark: row.get::<_, i64>(4)? != 0,
            })
        } else {
            Ok(SitePermissions {
                host: host.to_string(),
                ..SitePermissions::default()
            })
        }
    }

    pub fn set_site_zoom(&self, host: &str, zoom_level: f64) -> Result<()> {
        if host.trim().is_empty() {
            return Ok(());
        }
        let now = Utc::now().timestamp();
        let clamped = zoom_level.clamp(0.3, 3.0);
        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO site_permissions (host, zoom_level, shield_whitelisted, https_exception, updated_at)
             VALUES (?1, ?2, 0, 0, ?3)
             ON CONFLICT(host) DO UPDATE SET
               zoom_level = excluded.zoom_level,
               updated_at = excluded.updated_at",
        )?;
        stmt.execute(params![host, clamped, now])?;
        Ok(())
    }

    pub fn set_shield_whitelisted(&self, host: &str, whitelisted: bool) -> Result<()> {
        if host.trim().is_empty() {
            return Ok(());
        }
        let now = Utc::now().timestamp();
        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO site_permissions (host, zoom_level, shield_whitelisted, https_exception, updated_at)
             VALUES (?1, 1.0, ?2, 0, ?3)
             ON CONFLICT(host) DO UPDATE SET
               shield_whitelisted = excluded.shield_whitelisted,
               updated_at = excluded.updated_at",
        )?;
        stmt.execute(params![host, if whitelisted { 1 } else { 0 }, now])?;
        Ok(())
    }

    pub fn set_https_exception(&self, host: &str, allowed: bool) -> Result<()> {
        if host.trim().is_empty() {
            return Ok(());
        }
        let now = Utc::now().timestamp();
        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO site_permissions (host, zoom_level, shield_whitelisted, https_exception, updated_at)
             VALUES (?1, 1.0, 0, ?2, ?3)
             ON CONFLICT(host) DO UPDATE SET
               https_exception = excluded.https_exception,
               updated_at = excluded.updated_at",
        )?;
        stmt.execute(params![host, if allowed { 1 } else { 0 }, now])?;
        Ok(())
    }

    pub fn set_site_force_dark(&self, host: &str, enabled: bool) -> Result<()> {
        if host.trim().is_empty() {
            return Ok(());
        }
        let now = Utc::now().timestamp();
        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO site_permissions (host, zoom_level, shield_whitelisted, https_exception, force_dark, updated_at)
             VALUES (?1, 1.0, 0, 0, ?2, ?3)
             ON CONFLICT(host) DO UPDATE SET
               force_dark = excluded.force_dark,
               updated_at = excluded.updated_at",
        )?;
        stmt.execute(params![host, if enabled { 1 } else { 0 }, now])?;
        Ok(())
    }

    pub fn list_whitelisted_hosts(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT host FROM site_permissions WHERE shield_whitelisted = 1")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut hosts = Vec::new();
        for row in rows {
            hosts.push(row?);
        }
        Ok(hosts)
    }

    pub fn list_https_exceptions(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT host FROM site_permissions WHERE https_exception = 1")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut hosts = Vec::new();
        for row in rows {
            hosts.push(row?);
        }
        Ok(hosts)
    }
}
