use crate::config::{AppConfig, SpeedDialItem};
use crate::core::reader::ReaderStore;
use crate::core::tabs::TabId;
use crate::ipc::{ChromeCommand, HostEvent};
use crate::storage::StorageService;
use std::path::Path;
use tao::window::WindowId;
use tracing::warn;

/// Dispatches internal-page (`about:*`) commands without blocking the UI event loop.
/// Results are sent back to the target window/tab via the `send_event` callback.
#[allow(clippy::too_many_arguments)]
pub fn handle_internal_command(
    cmd: ChromeCommand,
    window_id: WindowId,
    tab_id: Option<TabId>,
    storage: &StorageService,
    config: &mut AppConfig,
    config_path: &Path,
    reader_store: &ReaderStore,
    send_to_window: impl Fn(WindowId, Option<TabId>, HostEvent) + Send + Clone + 'static,
) -> bool {
    match cmd {
        ChromeCommand::GetConfig => {
            send_to_window(
                window_id,
                tab_id,
                HostEvent::ConfigData {
                    config: config.clone(),
                },
            );
            true
        }
        ChromeCommand::SaveConfig { config: new_cfg } => {
            *config = *new_cfg;
            if let Err(e) = config.save(config_path) {
                warn!("Failed to save config.toml: {e}");
                send_to_window(
                    window_id,
                    tab_id,
                    HostEvent::Toast {
                        message: format!("Failed to save config: {e}"),
                        kind: "error".into(),
                    },
                );
            } else {
                send_to_window(
                    window_id,
                    tab_id,
                    HostEvent::ConfigData {
                        config: config.clone(),
                    },
                );
                send_to_window(
                    window_id,
                    None,
                    HostEvent::Toast {
                        message: "Settings saved to config.toml".into(),
                        kind: "success".into(),
                    },
                );
            }
            true
        }
        ChromeCommand::GetNewTabData => {
            let cfg_clone = config.clone();
            storage.spawn_query(
                |svc| svc.list_history(None, 8),
                move |res| {
                    let recent = res.unwrap_or_default();
                    send_to_window(
                        window_id,
                        tab_id,
                        HostEvent::NewTabData {
                            config: cfg_clone,
                            recent,
                        },
                    );
                },
            );
            true
        }
        ChromeCommand::AddSpeedDial { title, url, icon } => {
            if !url.trim().is_empty() {
                config.general.pinned_shortcuts.retain(|s| s.url != url);
                config.general.pinned_shortcuts.push(SpeedDialItem {
                    title: if title.trim().is_empty() {
                        url.clone()
                    } else {
                        title
                    },
                    url,
                    icon: if icon.trim().is_empty() {
                        "🌐".to_string()
                    } else {
                        icon
                    },
                });
                if let Err(e) = config.save(config_path) {
                    warn!("Failed to persist speed dial: {e}");
                }
            }
            let cfg_clone = config.clone();
            storage.spawn_query(
                |svc| svc.list_history(None, 8),
                move |res| {
                    send_to_window(
                        window_id,
                        tab_id,
                        HostEvent::NewTabData {
                            config: cfg_clone,
                            recent: res.unwrap_or_default(),
                        },
                    );
                },
            );
            true
        }
        ChromeCommand::RemoveSpeedDial { url } => {
            config.general.pinned_shortcuts.retain(|s| s.url != url);
            if let Err(e) = config.save(config_path) {
                warn!("Failed to persist speed dial removal: {e}");
            }
            let cfg_clone = config.clone();
            storage.spawn_query(
                |svc| svc.list_history(None, 8),
                move |res| {
                    send_to_window(
                        window_id,
                        tab_id,
                        HostEvent::NewTabData {
                            config: cfg_clone,
                            recent: res.unwrap_or_default(),
                        },
                    );
                },
            );
            true
        }
        ChromeCommand::ListBookmarks { query, folder } => {
            storage.spawn_query(
                move |svc| {
                    let bookmarks = svc.list_bookmarks(query, folder)?;
                    let folders = svc.list_bookmark_folders()?;
                    Ok((bookmarks, folders))
                },
                move |res| match res {
                    Ok((bookmarks, folders)) => {
                        send_to_window(
                            window_id,
                            tab_id,
                            HostEvent::BookmarksData { bookmarks, folders },
                        );
                    }
                    Err(e) => warn!("Failed to list bookmarks: {e}"),
                },
            );
            true
        }
        ChromeCommand::ListHistory { query, limit } => {
            let max_rows = limit.unwrap_or(500);
            storage.spawn_query(
                move |svc| svc.list_history(query, max_rows),
                move |res| match res {
                    Ok(entries) => {
                        send_to_window(window_id, tab_id, HostEvent::HistoryData { entries });
                    }
                    Err(e) => warn!("Failed to list history: {e}"),
                },
            );
            true
        }
        ChromeCommand::DeleteHistoryEntry { id } => {
            storage.spawn_query(
                move |svc| {
                    svc.delete_history_entry(id)?;
                    svc.list_history(None, 500)
                },
                move |res| {
                    if let Ok(entries) = res {
                        send_to_window(window_id, tab_id, HostEvent::HistoryData { entries });
                    }
                },
            );
            true
        }
        ChromeCommand::DeleteHistoryDomain { domain } => {
            storage.spawn_query(
                move |svc| {
                    svc.delete_history_by_domain(domain)?;
                    svc.list_history(None, 500)
                },
                move |res| {
                    if let Ok(entries) = res {
                        send_to_window(window_id, tab_id, HostEvent::HistoryData { entries });
                    }
                },
            );
            true
        }
        ChromeCommand::DeleteHistoryDay { day } => {
            storage.spawn_query(
                move |svc| {
                    svc.delete_history_by_day(day)?;
                    svc.list_history(None, 500)
                },
                move |res| {
                    if let Ok(entries) = res {
                        send_to_window(window_id, tab_id, HostEvent::HistoryData { entries });
                    }
                },
            );
            true
        }
        ChromeCommand::GetReaderArticle => {
            let article = tab_id
                .as_deref()
                .and_then(|id| reader_store.get(id))
                .cloned();
            send_to_window(
                window_id,
                tab_id,
                HostEvent::ReaderData {
                    article,
                    prefs: config.reader.clone(),
                },
            );
            true
        }
        ChromeCommand::UpdateReaderPrefs {
            font_family,
            font_size,
            line_width,
            theme,
        } => {
            if let Some(ff) = font_family {
                config.reader.font_family = ff;
            }
            if let Some(fs) = font_size {
                config.reader.font_size = fs.clamp(12, 32);
            }
            if let Some(lw) = line_width {
                config.reader.line_width = lw.clamp(480, 1000);
            }
            if let Some(t) = theme {
                config.reader.theme = t;
            }
            if let Err(e) = config.save(config_path) {
                warn!("Failed to save reader prefs: {e}");
            }
            let article = tab_id
                .as_deref()
                .and_then(|id| reader_store.get(id))
                .cloned();
            send_to_window(
                window_id,
                tab_id,
                HostEvent::ReaderData {
                    article,
                    prefs: config.reader.clone(),
                },
            );
            true
        }
        ChromeCommand::ListGoonStash { category } => {
            let goon_cfg = config.goon_corner.clone();
            storage.spawn_query(
                move |svc| svc.list_goon_stash(category),
                move |res| {
                    send_to_window(
                        window_id,
                        tab_id,
                        HostEvent::GoonData {
                            stash: res.unwrap_or_default(),
                            config: goon_cfg,
                        },
                    );
                },
            );
            true
        }
        ChromeCommand::UpsertGoonStash {
            title,
            url,
            category,
            notes,
        } => {
            let goon_cfg = config.goon_corner.clone();
            storage.spawn_query(
                move |svc| {
                    svc.upsert_goon_stash(title, url, category, notes)?;
                    svc.list_goon_stash(None)
                },
                move |res| {
                    send_to_window(
                        window_id,
                        tab_id,
                        HostEvent::GoonData {
                            stash: res.unwrap_or_default(),
                            config: goon_cfg,
                        },
                    );
                },
            );
            true
        }
        ChromeCommand::DeleteGoonStash { id } => {
            let goon_cfg = config.goon_corner.clone();
            storage.spawn_query(
                move |svc| {
                    svc.delete_goon_stash(id)?;
                    svc.list_goon_stash(None)
                },
                move |res| {
                    send_to_window(
                        window_id,
                        tab_id,
                        HostEvent::GoonData {
                            stash: res.unwrap_or_default(),
                            config: goon_cfg,
                        },
                    );
                },
            );
            true
        }
        _ => false,
    }
}
