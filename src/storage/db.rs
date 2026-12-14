use crate::error::Result;
use rusqlite::Connection;
use std::path::Path;

/// SQLite persistence layer backed by bundled rusqlite.
pub struct Database {
    pub(crate) conn: Connection,
}

impl Database {
    /// Opens or creates the SQLite database at `path`, configuring WAL mode and running migrations.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        Self::configure_and_migrate(conn)
    }

    /// Opens an in-memory SQLite database (useful for tests or ephemeral fallback).
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::configure_and_migrate(conn)
    }

    fn configure_and_migrate(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA foreign_keys = ON;
            PRAGMA busy_timeout = 5000;
            PRAGMA temp_store = MEMORY;
            PRAGMA cache_size = -1000;

            CREATE TABLE IF NOT EXISTS bookmarks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                url TEXT NOT NULL UNIQUE,
                folder TEXT NOT NULL DEFAULT 'Bookmarks Toolbar',
                tags TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                url TEXT NOT NULL UNIQUE,
                title TEXT NOT NULL DEFAULT '',
                favicon TEXT NOT NULL DEFAULT '',
                visit_count INTEGER NOT NULL DEFAULT 1,
                last_visited INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_history_last_visited ON history(last_visited DESC);

            CREATE TABLE IF NOT EXISTS downloads (
                id TEXT PRIMARY KEY,
                url TEXT NOT NULL,
                filename TEXT NOT NULL,
                path TEXT NOT NULL,
                total_bytes INTEGER NOT NULL DEFAULT 0,
                received_bytes INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL DEFAULT 'in_progress',
                started_at INTEGER NOT NULL,
                completed_at INTEGER
            );
            CREATE INDEX IF NOT EXISTS idx_downloads_started_at ON downloads(started_at DESC);

            CREATE TABLE IF NOT EXISTS site_permissions (
                host TEXT PRIMARY KEY,
                zoom_level REAL NOT NULL DEFAULT 1.0,
                shield_whitelisted INTEGER NOT NULL DEFAULT 0,
                https_exception INTEGER NOT NULL DEFAULT 0,
                force_dark INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS quick_notes (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                content TEXT NOT NULL,
                source_url TEXT NOT NULL DEFAULT '',
                updated_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_quick_notes_updated ON quick_notes(updated_at DESC);

            CREATE TABLE IF NOT EXISTS session_groups (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                color TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS session_tabs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                window_idx INTEGER NOT NULL DEFAULT 0,
                tab_order INTEGER NOT NULL DEFAULT 0,
                url TEXT NOT NULL,
                title TEXT NOT NULL DEFAULT '',
                favicon TEXT NOT NULL DEFAULT '',
                pinned INTEGER NOT NULL DEFAULT 0,
                group_id TEXT,
                is_sleeping INTEGER NOT NULL DEFAULT 0,
                active INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS app_meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS goon_stash (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                url TEXT NOT NULL UNIQUE,
                category TEXT NOT NULL DEFAULT 'Main Stash',
                notes TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS extensions (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                version TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                enabled INTEGER NOT NULL DEFAULT 1,
                install_dir TEXT NOT NULL,
                source_url TEXT NOT NULL DEFAULT '',
                manifest_json TEXT NOT NULL,
                popup_path TEXT,
                options_path TEXT,
                icon_path TEXT,
                compat_status TEXT NOT NULL DEFAULT 'full',
                compat_notes TEXT NOT NULL DEFAULT '',
                installed_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS extension_storage (
                ext_id TEXT NOT NULL,
                key TEXT NOT NULL,
                value_json TEXT NOT NULL,
                PRIMARY KEY (ext_id, key),
                FOREIGN KEY (ext_id) REFERENCES extensions(id) ON DELETE CASCADE
            );
            ",
        )?;

        // Idempotent migration for existing databases created prior to force_dark
        let _ = conn.execute(
            "ALTER TABLE site_permissions ADD COLUMN force_dark INTEGER NOT NULL DEFAULT 0",
            [],
        );

        Ok(Self { conn })
    }

    /// Reclaims idle SQLite page cache and runs a passive WAL checkpoint.
    pub fn shrink_memory(&self) {
        let _ = self
            .conn
            .execute_batch("PRAGMA shrink_memory; PRAGMA wal_checkpoint(PASSIVE);");
    }
}
