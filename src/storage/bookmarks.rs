use crate::error::Result;
use crate::storage::db::Database;
use chrono::Utc;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Bookmark {
    pub id: i64,
    pub title: String,
    pub url: String,
    pub folder: String,
    pub tags: String,
    pub created_at: i64,
}

impl Database {
    /// Adds or updates a bookmark by URL.
    pub fn upsert_bookmark(
        &self,
        title: &str,
        url: &str,
        folder: &str,
        tags: &str,
    ) -> Result<Bookmark> {
        let now = Utc::now().timestamp();
        let clean_folder = if folder.trim().is_empty() {
            "Bookmarks Toolbar"
        } else {
            folder.trim()
        };
        let clean_title = if title.trim().is_empty() {
            url
        } else {
            title.trim()
        };

        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO bookmarks (title, url, folder, tags, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(url) DO UPDATE SET
               title = excluded.title,
               folder = excluded.folder,
               tags = excluded.tags
             RETURNING id, title, url, folder, tags, created_at",
        )?;
        let mut rows = stmt.query(params![clean_title, url, clean_folder, tags.trim(), now])?;
        if let Some(row) = rows.next()? {
            Ok(Bookmark {
                id: row.get(0)?,
                title: row.get(1)?,
                url: row.get(2)?,
                folder: row.get(3)?,
                tags: row.get(4)?,
                created_at: row.get(5)?,
            })
        } else {
            Err(crate::error::BrowserError::Database(
                rusqlite::Error::QueryReturnedNoRows,
            ))
        }
    }

    pub fn get_bookmark_by_url(&self, url: &str) -> Result<Option<Bookmark>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, title, url, folder, tags, created_at FROM bookmarks WHERE url = ?1",
        )?;
        let mut rows = stmt.query(params![url])?;
        if let Some(row) = rows.next()? {
            Ok(Some(Bookmark {
                id: row.get(0)?,
                title: row.get(1)?,
                url: row.get(2)?,
                folder: row.get(3)?,
                tags: row.get(4)?,
                created_at: row.get(5)?,
            }))
        } else {
            Ok(None)
        }
    }

    pub fn delete_bookmark(&self, id: i64) -> Result<()> {
        let mut stmt = self
            .conn
            .prepare_cached("DELETE FROM bookmarks WHERE id = ?1")?;
        stmt.execute(params![id])?;
        Ok(())
    }

    pub fn delete_bookmark_by_url(&self, url: &str) -> Result<()> {
        let mut stmt = self
            .conn
            .prepare_cached("DELETE FROM bookmarks WHERE url = ?1")?;
        stmt.execute(params![url])?;
        Ok(())
    }

    pub fn list_bookmarks(&self, query: Option<&str>, folder: Option<&str>) -> Result<Vec<Bookmark>> {
        let mut sql =
            String::from("SELECT id, title, url, folder, tags, created_at FROM bookmarks WHERE 1=1");
        let mut bound: Vec<String> = Vec::new();

        if let Some(f) = folder.filter(|s| !s.trim().is_empty() && *s != "All") {
            sql.push_str(" AND folder = ?");
            bound.push(f.to_string());
        }
        if let Some(q) = query.filter(|s| !s.trim().is_empty()) {
            let pattern = format!("%{}%", q.trim().to_lowercase());
            sql.push_str(
                " AND (LOWER(title) LIKE ? OR LOWER(url) LIKE ? OR LOWER(tags) LIKE ?)",
            );
            bound.push(pattern.clone());
            bound.push(pattern.clone());
            bound.push(pattern);
        }
        sql.push_str(" ORDER BY folder ASC, created_at DESC");

        let mut stmt = self.conn.prepare(&sql)?;
        let params_iter = rusqlite::params_from_iter(bound.iter());
        let rows = stmt.query_map(params_iter, |row| {
            Ok(Bookmark {
                id: row.get(0)?,
                title: row.get(1)?,
                url: row.get(2)?,
                folder: row.get(3)?,
                tags: row.get(4)?,
                created_at: row.get(5)?,
            })
        })?;

        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn list_bookmark_folders(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT DISTINCT folder FROM bookmarks ORDER BY folder ASC")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut folders = vec!["Bookmarks Toolbar".to_string(), "Other Bookmarks".to_string()];
        for row in rows {
            let f = row?;
            if !folders.contains(&f) {
                folders.push(f);
            }
        }
        Ok(folders)
    }

    /// Exports all bookmarks in standard Netscape HTML Bookmark format (Firefox/Chrome compatible).
    pub fn export_bookmarks_netscape_html(&self) -> Result<String> {
        let all = self.list_bookmarks(None, None)?;
        let mut grouped: BTreeMap<String, Vec<Bookmark>> = BTreeMap::new();
        for bm in all {
            grouped.entry(bm.folder.clone()).or_default().push(bm);
        }

        let mut html = String::from(
            "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n\
            <!-- This is an automatically generated file.\n\
                 It will be read and overwritten.\n\
                 DO NOT EDIT! -->\n\
            <META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n\
            <TITLE>Bookmarks</TITLE>\n\
            <H1>Bookmarks Menu</H1>\n\
            <DL><p>\n",
        );

        for (folder, items) in grouped {
            let escaped_folder = escape_html(&folder);
            let toolbar_attr = if folder == "Bookmarks Toolbar" {
                " PERSONAL_TOOLBAR_FOLDER=\"true\""
            } else {
                ""
            };
            html.push_str(&format!(
                "    <DT><H3{}>{}</H3>\n    <DL><p>\n",
                toolbar_attr, escaped_folder
            ));
            for bm in items {
                let tags_attr = if bm.tags.is_empty() {
                    String::new()
                } else {
                    format!(" TAGS=\"{}\"", escape_html(&bm.tags))
                };
                html.push_str(&format!(
                    "        <DT><A HREF=\"{}\" ADD_DATE=\"{}\"{}>{}</A>\n",
                    escape_html(&bm.url),
                    bm.created_at,
                    tags_attr,
                    escape_html(&bm.title)
                ));
            }
            html.push_str("    </DL><p>\n");
        }
        html.push_str("</DL><p>\n");
        Ok(html)
    }

    /// Imports bookmarks from standard Netscape HTML Bookmark format. Returns count imported.
    pub fn import_bookmarks_netscape_html(&self, html: &str) -> Result<usize> {
        let mut folder_stack: Vec<String> = vec!["Imported Bookmarks".to_string()];
        let mut imported = 0usize;
        let now = Utc::now().timestamp();
        let tx = self.conn.unchecked_transaction()?;

        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO bookmarks (title, url, folder, tags, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(url) DO UPDATE SET
                   title = excluded.title,
                   folder = excluded.folder,
                   tags = excluded.tags",
            )?;

            for raw_line in html.lines() {
                let line = raw_line.trim();
                let upper = line.to_ascii_uppercase();

                if upper.contains("</DL>") {
                    if folder_stack.len() > 1 {
                        folder_stack.pop();
                    }
                    continue;
                }

                if let Some(h3_start) = upper.find("<H3") {
                    if let Some(gt_rel) = line[h3_start..].find('>') {
                        let after = &line[h3_start + gt_rel + 1..];
                        if let Some(end_rel) = after.to_ascii_uppercase().find("</H3>") {
                            let folder_name = unescape_html(after[..end_rel].trim());
                            if !folder_name.is_empty() {
                                folder_stack.push(folder_name);
                            }
                        }
                    }
                    continue;
                }

                if let Some(a_start) = upper.find("<A ") {
                    if let Some(gt_rel) = line[a_start..].find('>') {
                        let attrs = &line[a_start + 3..a_start + gt_rel];
                        let after = &line[a_start + gt_rel + 1..];
                        let title = if let Some(end_rel) = after.to_ascii_uppercase().find("</A>") {
                            unescape_html(after[..end_rel].trim())
                        } else {
                            String::new()
                        };

                        if let Some(href) = extract_attr(attrs, "HREF") {
                            let url = unescape_html(&href);
                            if !url.is_empty() && !url.starts_with("place:") {
                                let tags = extract_attr(attrs, "TAGS")
                                    .map(|t| unescape_html(&t))
                                    .unwrap_or_default();
                                let folder = folder_stack
                                    .last()
                                    .map(|s| s.as_str())
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or("Imported Bookmarks");
                                let clean_title = if title.trim().is_empty() {
                                    url.as_str()
                                } else {
                                    title.trim()
                                };
                                stmt.execute(params![
                                    clean_title,
                                    url,
                                    folder.trim(),
                                    tags.trim(),
                                    now
                                ])?;
                                imported += 1;
                            }
                        }
                    }
                }
            }
        }

        tx.commit()?;
        Ok(imported)
    }
}

fn extract_attr(attrs: &str, name: &str) -> Option<String> {
    let upper = attrs.to_ascii_uppercase();
    let needle = format!("{}=", name.to_ascii_uppercase());
    let pos = upper.find(&needle)?;
    let rest = attrs[pos + needle.len()..].trim_start();
    if let Some(stripped) = rest.strip_prefix('"') {
        let end = stripped.find('"')?;
        Some(stripped[..end].to_string())
    } else if let Some(stripped) = rest.strip_prefix('\'') {
        let end = stripped.find('\'')?;
        Some(stripped[..end].to_string())
    } else {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        Some(rest[..end].to_string())
    }
}

fn escape_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn unescape_html(input: &str) -> String {
    input
        .replace("&quot;", "\"")
        .replace("&gt;", ">")
        .replace("&lt;", "<")
        .replace("&amp;", "&")
}
