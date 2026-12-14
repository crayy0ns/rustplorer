use crate::core::extensions::ExtensionRecord;
use crate::error::Result;
use crate::storage::db::Database;
use rusqlite::params;
use std::collections::HashMap;

impl Database {
    pub fn list_extensions(&self) -> Result<Vec<ExtensionRecord>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, name, version, description, enabled, install_dir, source_url,
                    manifest_json, popup_path, options_path, icon_path,
                    compat_status, compat_notes, installed_at
             FROM extensions
             ORDER BY installed_at DESC, name ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let enabled_i: i64 = row.get(4)?;
            Ok(ExtensionRecord {
                id: row.get(0)?,
                name: row.get(1)?,
                version: row.get(2)?,
                description: row.get(3)?,
                enabled: enabled_i != 0,
                install_dir: row.get(5)?,
                source_url: row.get(6)?,
                manifest_json: row.get(7)?,
                popup_path: row.get(8)?,
                options_path: row.get(9)?,
                icon_path: row.get(10)?,
                compat_status: row.get(11)?,
                compat_notes: row.get(12)?,
                installed_at: row.get(13)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn upsert_extension(&self, ext: &ExtensionRecord) -> Result<()> {
        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO extensions (
                id, name, version, description, enabled, install_dir, source_url,
                manifest_json, popup_path, options_path, icon_path,
                compat_status, compat_notes, installed_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                version = excluded.version,
                description = excluded.description,
                enabled = excluded.enabled,
                install_dir = excluded.install_dir,
                source_url = excluded.source_url,
                manifest_json = excluded.manifest_json,
                popup_path = excluded.popup_path,
                options_path = excluded.options_path,
                icon_path = excluded.icon_path,
                compat_status = excluded.compat_status,
                compat_notes = excluded.compat_notes,
                installed_at = excluded.installed_at",
        )?;
        stmt.execute(params![
            ext.id,
            ext.name,
            ext.version,
            ext.description,
            if ext.enabled { 1i64 } else { 0i64 },
            ext.install_dir,
            ext.source_url,
            ext.manifest_json,
            ext.popup_path,
            ext.options_path,
            ext.icon_path,
            ext.compat_status,
            ext.compat_notes,
            ext.installed_at,
        ])?;
        Ok(())
    }

    pub fn set_extension_enabled(&self, id: &str, enabled: bool) -> Result<()> {
        let mut stmt = self
            .conn
            .prepare_cached("UPDATE extensions SET enabled = ?1 WHERE id = ?2")?;
        stmt.execute(params![if enabled { 1i64 } else { 0i64 }, id])?;
        Ok(())
    }

    pub fn delete_extension(&self, id: &str) -> Result<()> {
        let mut stmt = self
            .conn
            .prepare_cached("DELETE FROM extensions WHERE id = ?1")?;
        stmt.execute(params![id])?;
        Ok(())
    }

    pub fn get_ext_storage(&self, ext_id: &str) -> Result<HashMap<String, serde_json::Value>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT key, value_json FROM extension_storage WHERE ext_id = ?1",
        )?;
        let rows = stmt.query_map(params![ext_id], |row| {
            let k: String = row.get(0)?;
            let v: String = row.get(1)?;
            Ok((k, v))
        })?;
        let mut out = HashMap::new();
        for r in rows {
            let (k, v_str) = r?;
            let val = serde_json::from_str(&v_str).unwrap_or(serde_json::Value::Null);
            out.insert(k, val);
        }
        Ok(out)
    }

    pub fn list_all_ext_storage(
        &self,
    ) -> Result<HashMap<String, HashMap<String, serde_json::Value>>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT ext_id, key, value_json FROM extension_storage")?;
        let rows = stmt.query_map([], |row| {
            let ext_id: String = row.get(0)?;
            let k: String = row.get(1)?;
            let v: String = row.get(2)?;
            Ok((ext_id, k, v))
        })?;
        let mut out: HashMap<String, HashMap<String, serde_json::Value>> = HashMap::new();
        for r in rows {
            let (ext_id, k, v_str) = r?;
            let val = serde_json::from_str(&v_str).unwrap_or(serde_json::Value::Null);
            out.entry(ext_id).or_default().insert(k, val);
        }
        Ok(out)
    }

    pub fn set_ext_storage(
        &self,
        ext_id: &str,
        items: &HashMap<String, serde_json::Value>,
    ) -> Result<()> {
        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO extension_storage (ext_id, key, value_json)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(ext_id, key) DO UPDATE SET value_json = excluded.value_json",
        )?;
        for (k, v) in items {
            let v_json = serde_json::to_string(v)?;
            stmt.execute(params![ext_id, k, v_json])?;
        }
        Ok(())
    }

    pub fn remove_ext_storage(&self, ext_id: &str, keys: &[String]) -> Result<()> {
        let mut stmt = self.conn.prepare_cached(
            "DELETE FROM extension_storage WHERE ext_id = ?1 AND key = ?2",
        )?;
        for k in keys {
            stmt.execute(params![ext_id, k])?;
        }
        Ok(())
    }

    pub fn clear_ext_storage(&self, ext_id: &str) -> Result<()> {
        let mut stmt = self
            .conn
            .prepare_cached("DELETE FROM extension_storage WHERE ext_id = ?1")?;
        stmt.execute(params![ext_id])?;
        Ok(())
    }
}
