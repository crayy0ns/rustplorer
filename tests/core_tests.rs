use chrono::{Duration, Utc};
use rustplorer::browser::download_manager::{
    derive_filename_from_url, ensure_unique_path, merge_download_records,
    sanitize_download_filename, validate_path_in_downloads_dir, DownloadManager,
};
use rustplorer::config::{AppConfig, ThemeMode};
use rustplorer::core::adblock::{strip_tracking_params, AdBlocker};
use rustplorer::core::memory::measure_browser_memory;
use rustplorer::core::omnibox::{autocomplete, fuzzy_score, parse_input, AutocompleteKind, OmniboxResolution};
use rustplorer::core::reader::{sanitize_reader_html, ReaderArticle, ReaderStore};
use rustplorer::core::shortcuts::{parse_shortcut_str, ShortcutAction, ShortcutMap};
use rustplorer::core::tabs::{sanitize_favicon, TabManager, TabState};
use rustplorer::ipc::{
    is_allowed_tab_navigation, is_command_allowed_from_content, is_internal_about_origin,
    is_safe_web_link_url, ChromeCommand,
};
use rustplorer::storage::db::Database;
use rustplorer::storage::downloads::{DownloadRecord, DownloadStatus};
use rustplorer::storage::history::ClearTimeRange;
use rustplorer::storage::session::{SessionGroupRecord, SessionTabRecord};
use rustplorer::storage::StorageService;
use std::collections::HashSet;
use std::sync::{mpsc, Arc};
use tempfile::TempDir;

#[test]
fn test_omnibox_input_parsing_and_shortcuts() {
    let mut cfg = AppConfig::default();

    // Internal about:
    assert_eq!(
        parse_input("about:settings", &cfg),
        OmniboxResolution::InternalAbout {
            about_url: "about:settings".into()
        }
    );

    // Localhost & IP with port
    assert_eq!(
        parse_input("localhost:8080/api", &cfg),
        OmniboxResolution::Url {
            url: "http://localhost:8080/api".into(),
            upgraded_https: false
        }
    );
    assert_eq!(
        parse_input("127.0.0.1:3000", &cfg),
        OmniboxResolution::Url {
            url: "http://127.0.0.1:3000".into(),
            upgraded_https: false
        }
    );

    // Domain defaults to https
    assert_eq!(
        parse_input("rust-lang.org", &cfg),
        OmniboxResolution::Url {
            url: "https://rust-lang.org".into(),
            upgraded_https: false
        }
    );

    // Keyword search shortcuts
    match parse_input("@yt rust async", &cfg) {
        OmniboxResolution::Search {
            engine_name,
            query,
            url,
        } => {
            assert_eq!(engine_name, "YouTube");
            assert_eq!(query, "rust async");
            assert!(url.contains("youtube.com"));
            assert!(url.contains("rust+async"));
        }
        other => panic!("Unexpected resolution: {other:?}"),
    }

    match parse_input("@gh tokio", &cfg) {
        OmniboxResolution::Search { engine_name, url, .. } => {
            assert_eq!(engine_name, "GitHub");
            assert!(url.contains("github.com/search?q=tokio"));
        }
        other => panic!("Unexpected resolution: {other:?}"),
    }

    // HTTPS-Only mode upgrades explicit http:// for non-local hosts
    cfg.privacy.https_only = true;
    assert_eq!(
        parse_input("http://example.com/path", &cfg),
        OmniboxResolution::Url {
            url: "https://example.com/path".into(),
            upgraded_https: true
        }
    );

    // Local http is not upgraded
    assert_eq!(
        parse_input("http://localhost:5000", &cfg),
        OmniboxResolution::Url {
            url: "http://localhost:5000".into(),
            upgraded_https: false
        }
    );

    // Plain search query uses default search engine
    match parse_input("how to write a browser in rust", &cfg) {
        OmniboxResolution::Search {
            engine_name, url, ..
        } => {
            assert_eq!(engine_name, "DuckDuckGo");
            assert!(url.starts_with("https://duckduckgo.com/?q="));
        }
        other => panic!("Unexpected resolution: {other:?}"),
    }
}

#[test]
fn test_omnibox_fuzzy_autocomplete() {
    let cfg = AppConfig::default();
    assert!(fuzzy_score("gh", "github.com").is_some());
    assert!(fuzzy_score("xyz", "github.com").is_none());

    let db = Database::open_in_memory().unwrap();
    let bm = db
        .upsert_bookmark("Rust Book", "https://doc.rust-lang.org/book/", "Bookmarks Toolbar", "rust")
        .unwrap();
    db.record_history_visit("https://crates.io/crates/wry", "wry - crates.io", "")
        .unwrap();
    let hist = db.list_history(None, 50).unwrap();

    let mut open_tab = TabState::new("https://docs.rs/tao/latest/tao/".into(), None);
    open_tab.title = "tao - Rust".into();

    let results = autocomplete("rust", &cfg, &[open_tab], &[bm], &hist, 10);
    assert!(!results.is_empty());
    assert!(results
        .iter()
        .any(|r| r.kind == AutocompleteKind::OpenTab || r.kind == AutocompleteKind::Bookmark));
}

#[test]
fn test_adblocker_easylist_rules_and_exceptions() {
    let mut blocker = AdBlocker::new();
    blocker.parse_rules(
        "
        ! Custom rules
        ||tracker.example.com^
        @@||allowed.tracker.example.com^
        /banner-ad-
        ",
    );

    // Built-in tracker blocked on third-party page
    assert!(blocker.should_block(
        "https://www.google-analytics.com/analytics.js",
        "news.ycombinator.com",
        false
    ));
    // Custom rule blocked
    assert!(blocker.should_block(
        "https://sub.tracker.example.com/pixel.js",
        "example.org",
        false
    ));
    // Exception rule allows
    assert!(!blocker.should_block(
        "https://allowed.tracker.example.com/ok.js",
        "example.org",
        false
    ));
    // Whitelisted host skips blocking
    assert!(!blocker.should_block(
        "https://www.google-analytics.com/analytics.js",
        "news.ycombinator.com",
        true
    ));
    // Internal pages never blocked
    assert!(!blocker.should_block("rustplorer://about/newtab", "", false));
}

#[test]
fn test_sqlite_bookmarks_and_netscape_html_roundtrip() {
    let db = Database::open_in_memory().unwrap();
    db.upsert_bookmark(
        "Rust Lang",
        "https://www.rust-lang.org/",
        "Bookmarks Toolbar",
        "rust,sys",
    )
    .unwrap();
    db.upsert_bookmark(
        "DuckDuckGo",
        "https://duckduckgo.com/",
        "Privacy",
        "search",
    )
    .unwrap();

    let exported = db.export_bookmarks_netscape_html().unwrap();
    assert!(exported.contains("NETSCAPE-Bookmark-file-1"));
    assert!(exported.contains("https://www.rust-lang.org/"));
    assert!(exported.contains("TAGS=\"rust,sys\""));

    let db2 = Database::open_in_memory().unwrap();
    let count = db2.import_bookmarks_netscape_html(&exported).unwrap();
    assert_eq!(count, 2);

    let imported = db2.list_bookmarks(Some("rust"), None).unwrap();
    assert_eq!(imported.len(), 1);
    assert_eq!(imported[0].folder, "Bookmarks Toolbar");
    assert_eq!(imported[0].tags, "rust,sys");
}

#[test]
fn test_sqlite_history_downloads_permissions_and_session() {
    let db = Database::open_in_memory().unwrap();

    // History
    db.record_history_visit("https://example.com/a", "Example A", "")
        .unwrap();
    db.record_history_visit("https://example.com/a", "Example A", "")
        .unwrap();
    db.record_history_visit("https://rust-lang.org/", "Rust", "")
        .unwrap();
    let entries = db.list_history(None, 20).unwrap();
    assert_eq!(entries.len(), 2);
    let ex = entries.iter().find(|e| e.url.contains("example.com")).unwrap();
    assert_eq!(ex.visit_count, 2);

    assert_eq!(db.delete_history_by_domain("example.com").unwrap(), 1);
    assert_eq!(db.list_history(None, 20).unwrap().len(), 1);
    assert_eq!(db.clear_history_range(ClearTimeRange::LastHour).unwrap(), 1);
    assert!(db.list_history(None, 20).unwrap().is_empty());

    // Downloads
    let dl = DownloadRecord {
        id: "dl-1".into(),
        url: "https://example.com/file.zip".into(),
        filename: "file.zip".into(),
        path: "/tmp/file.zip".into(),
        total_bytes: 1024,
        received_bytes: 512,
        status: DownloadStatus::InProgress,
        started_at: Utc::now().timestamp(),
        completed_at: None,
    };
    db.insert_download(&dl).unwrap();
    db.update_download_progress("dl-1", 1024, 1024, DownloadStatus::Completed)
        .unwrap();
    let dls = db.list_downloads().unwrap();
    assert_eq!(dls.len(), 1);
    assert_eq!(dls[0].status, DownloadStatus::Completed);

    // Per-site zoom & shield permissions
    db.set_site_zoom("docs.rs", 1.25).unwrap();
    db.set_shield_whitelisted("docs.rs", true).unwrap();
    db.set_https_exception("intranet.local", true).unwrap();
    let perms = db.get_site_permissions("docs.rs").unwrap();
    assert!((perms.zoom_level - 1.25).abs() < 0.001);
    assert!(perms.shield_whitelisted);
    assert_eq!(db.list_https_exceptions().unwrap(), vec!["intranet.local"]);

    // Session & crash recovery flag
    db.set_clean_exit(false).unwrap();
    assert!(db.was_unclean_exit().unwrap());
    db.save_session(
        &[SessionGroupRecord {
            id: "work".into(),
            name: "Work".into(),
            color: "#3b82f6".into(),
        }],
        &[SessionTabRecord {
            window_idx: 0,
            tab_order: 0,
            url: "https://github.com".into(),
            title: "GitHub".into(),
            favicon: "".into(),
            pinned: true,
            group_id: Some("work".into()),
            is_sleeping: false,
            active: true,
        }],
    )
    .unwrap();
    let snap = db.load_session().unwrap();
    assert!(snap.was_unclean_exit);
    assert_eq!(snap.groups.len(), 1);
    assert_eq!(snap.tabs.len(), 1);
    assert!(snap.tabs[0].pinned);
}

#[test]
fn test_config_toml_roundtrip_and_shortcuts() {
    let dir = TempDir::new().unwrap();
    let cfg_path = dir.path().join("config.toml");

    let mut cfg = AppConfig::default();
    cfg.appearance.theme = ThemeMode::Light;
    cfg.appearance.accent_color = "#123456".into();
    cfg.privacy.https_only = true;
    cfg.save(&cfg_path).unwrap();

    let loaded = AppConfig::load_or_default(&cfg_path).unwrap();
    assert_eq!(loaded.appearance.theme, ThemeMode::Light);
    assert_eq!(loaded.appearance.accent_color, "#123456");
    assert!(loaded.privacy.https_only);

    assert_eq!(
        parse_shortcut_str("Ctrl+Shift+T"),
        Some((true, true, false, "T".into()))
    );
    assert_eq!(
        parse_shortcut_str("Ctrl++"),
        Some((true, false, false, "+".into()))
    );
    let map = ShortcutMap::from_config(&loaded.shortcuts);
    assert_eq!(
        map.match_js(true, true, false, "T"),
        Some(ShortcutAction::ReopenClosedTab)
    );
    assert_eq!(
        map.match_js(false, false, false, "F12"),
        Some(ShortcutAction::DevTools)
    );
}

#[test]
fn test_tab_manager_pin_reorder_undo_and_sleep() {
    let defaults = AppConfig::default().tabs.default_groups;
    let mut tm = TabManager::new(&defaults);

    let t1 = tm.open_tab("https://one.example".into(), None, true);
    let t2 = tm.open_tab("https://two.example".into(), Some("work".into()), false);
    let t3 = tm.open_tab("https://three.example".into(), None, true);

    // Pin t2 -> moves to front
    assert!(tm.toggle_pin(&t2));
    assert_eq!(tm.tabs[0].id, t2);

    // Close t1 -> reopen via undo stack
    tm.close_tab(&t1);
    assert_eq!(tm.tabs.len(), 2);
    let reopened = tm.reopen_closed_tab().unwrap();
    assert_eq!(tm.get_tab(&reopened).unwrap().url, "https://one.example");

    // Hibernation candidates: make t3 old and inactive (reopened is active)
    tm.get_tab_mut(&t3).unwrap().last_active = Utc::now() - Duration::minutes(45);
    let candidates = tm.hibernation_candidates(30, Utc::now());
    assert_eq!(candidates, vec![t3]);
}

#[test]
fn test_reader_html_sanitization() {
    let dirty = r#"<article><h1>Title</h1><script>alert(1)</script><p onclick="steal()">Hello</p><a href="javascript:void(0)">Link</a></article>"#;
    let clean = sanitize_reader_html(dirty);
    assert!(!clean.contains("<script>"));
    assert!(!clean.contains("onclick="));
    assert!(!clean.contains("javascript:"));
    assert!(clean.contains("<h1>Title</h1>"));
}

#[test]
fn test_spa_navigation_history_cap_and_back_forward_preservation() {
    let mut tab = TabState::new("https://youtube.com".into(), None);
    tab.update_spa_url("https://youtube.com/watch?v=1", "Video 1");
    tab.update_spa_url("https://youtube.com/watch?v=2", "Video 2");
    assert_eq!(tab.history_stack.len(), 3);
    assert!(tab.can_go_back);
    assert!(!tab.can_go_forward);

    // Going back + simulated redirect via is_history_nav preserves forward entry
    let back_url = tab.go_back().unwrap();
    assert_eq!(back_url, "https://youtube.com/watch?v=1");
    tab.is_history_nav = true;
    tab.update_spa_url("https://youtube.com/watch?v=1&t=5s", "Video 1");
    assert!(tab.can_go_forward);
    assert_eq!(tab.history_stack.len(), 3);

    // History stack capped at 50 entries
    for i in 0..70 {
        tab.push_navigation(&format!("https://example.com/{i}"), "Page");
    }
    assert_eq!(tab.history_stack.len(), 50);

    // Oversized base64 favicon rejected
    let huge_fav = format!("data:image/png;base64,{}", "A".repeat(10_000));
    assert_eq!(sanitize_favicon(&huge_fav), "");
    assert_eq!(sanitize_favicon("https://example.com/favicon.ico"), "https://example.com/favicon.ico");
}

#[test]
fn test_lru_ram_eviction_and_manual_free_ram() {
    let defaults = AppConfig::default().tabs.default_groups;
    let mut tm = TabManager::new(&defaults);
    let t1 = tm.open_tab("https://a.example".into(), None, false);
    let t2 = tm.open_tab("https://b.example".into(), None, false);
    let t3 = tm.open_tab("https://c.example".into(), None, false);
    let t4 = tm.open_tab("https://d.example".into(), None, true);

    tm.get_tab_mut(&t1).unwrap().last_active = Utc::now() - Duration::minutes(20);
    tm.get_tab_mut(&t2).unwrap().last_active = Utc::now() - Duration::minutes(10);
    tm.get_tab_mut(&t3).unwrap().last_active = Utc::now() - Duration::minutes(5);

    let loaded: HashSet<String> = [t1.clone(), t2.clone(), t3.clone(), t4.clone()]
        .into_iter()
        .collect();

    // Cap at 2 loaded tabs -> oldest 2 background tabs (t1, t2) should be evicted
    let evict = tm.lru_eviction_candidates(2, &loaded);
    assert_eq!(evict, vec![t1.clone(), t2.clone()]);

    // Free RAM Now returns all 3 background tabs
    let all_bg = tm.all_background_sleep_candidates();
    assert_eq!(all_bg.len(), 3);
    assert!(!all_bg.contains(&t4));
}

#[test]
fn test_goon_stash_isolation_and_new_shortcuts() {
    let db = Database::open_in_memory().unwrap();
    db.upsert_goon_stash("Private Stream", "https://example.org/stream", "Streams", "hd")
        .unwrap();

    let stash = db.list_goon_stash(Some("Streams")).unwrap();
    assert_eq!(stash.len(), 1);
    assert_eq!(stash[0].title, "Private Stream");

    // Must not appear in normal bookmarks or history
    assert!(db.list_bookmarks(None, None).unwrap().is_empty());
    assert!(db.list_history(None, 50).unwrap().is_empty());

    assert_eq!(db.clear_goon_stash().unwrap(), 1);
    assert!(db.list_goon_stash(None).unwrap().is_empty());

    let cfg = AppConfig::default();
    let map = ShortcutMap::from_config(&cfg.shortcuts);
    assert_eq!(map.match_js(false, false, false, "F9"), Some(ShortcutAction::PanicBossKey));
    assert_eq!(map.match_js(true, true, false, "M"), Some(ShortcutAction::FreeRamNow));
    assert_eq!(map.match_js(true, true, false, "G"), Some(ShortcutAction::OpenGoonCorner));
}

#[test]
fn test_ipc_privilege_separation_and_safe_links() {
    // Origin checks: empty/external origins must NEVER bypass privilege separation
    assert!(is_internal_about_origin("rustplorer://about/settings", "about:settings"));
    assert!(is_internal_about_origin("http://rustplorer.about/newtab", "about:newtab"));
    assert!(is_internal_about_origin("https://rustplorer.about/goon", "about:goon"));
    assert!(!is_internal_about_origin("", "about:history"));
    assert!(!is_internal_about_origin("https://rustplorer.about.evil.com/", "about:settings"));
    assert!(!is_internal_about_origin("https://evil.com/", "about:settings"));
    assert!(!is_internal_about_origin("rustplorer://about/settings", "https://evil.com/"));

    // Safe link validation
    assert!(is_safe_web_link_url("https://example.org/page", false));
    assert!(is_safe_web_link_url("http://localhost:3000", false));
    assert!(!is_safe_web_link_url("javascript:alert(1)", true));
    assert!(!is_safe_web_link_url("file:///C:/Windows/win.ini", true));
    assert!(!is_safe_web_link_url("about:settings", false));
    assert!(is_safe_web_link_url("about:settings", true));

    // External content pages cannot run privileged host commands
    let open_dl = ChromeCommand::OpenDownloadFile {
        path: "C:\\Windows\\System32\\calc.exe".into(),
    };
    let get_hist = ChromeCommand::ListHistory {
        query: None,
        limit: Some(50),
    };
    let clear_data = ChromeCommand::ClearBrowsingData {
        range: ClearTimeRange::AllTime,
        history: true,
        cookies: true,
        cache: true,
        downloads: true,
    };
    let save_cfg = ChromeCommand::SaveConfig {
        config: Box::new(AppConfig::default()),
    };
    assert!(!is_command_allowed_from_content(&open_dl, false));
    assert!(!is_command_allowed_from_content(&get_hist, false));
    assert!(!is_command_allowed_from_content(&clear_data, false));
    assert!(!is_command_allowed_from_content(&save_cfg, false));

    // Internal about: pages are permitted to manage history, bookmarks, downloads & config
    assert!(is_command_allowed_from_content(&open_dl, true));
    assert!(is_command_allowed_from_content(&get_hist, true));
    assert!(is_command_allowed_from_content(&save_cfg, true));
    // ClearBrowsingData & WindowClose remain Chrome-UI-only even vs internal pages
    assert!(!is_command_allowed_from_content(&clear_data, true));
    assert!(!is_command_allowed_from_content(&ChromeCommand::WindowClose, true));

    // Middle-click / safe web link commands from external pages work only for http/https
    assert!(is_command_allowed_from_content(
        &ChromeCommand::OpenLinkInTab {
            url: "https://rust-lang.org".into(),
            active: false,
        },
        false
    ));
    assert!(!is_command_allowed_from_content(
        &ChromeCommand::OpenLinkInTab {
            url: "file:///C:/secret.txt".into(),
            active: false,
        },
        false
    ));
    assert!(!is_command_allowed_from_content(
        &ChromeCommand::OpenLinkInTab {
            url: "about:goon".into(),
            active: false,
        },
        false
    ));
}

#[test]
fn test_tracking_param_stripping() {
    let dirty = "https://example.com/article?id=42&utm_source=twitter&fbclid=abc123&gclid=xyz#section";
    let clean = strip_tracking_params(dirty);
    assert_eq!(clean, "https://example.com/article?id=42#section");

    let only_trackers = "https://example.org/?utm_medium=email&mc_cid=99";
    assert_eq!(strip_tracking_params(only_trackers), "https://example.org/");

    assert_eq!(strip_tracking_params("about:settings"), "about:settings");
}

#[test]
fn test_quick_notes_and_force_dark_sqlite() {
    let db = Database::open_in_memory().unwrap();
    let id1 = db
        .upsert_note(None, "Rust Architecture", "Check WebView2 IPC boundary", "https://rust-lang.org")
        .unwrap();
    let id2 = db
        .upsert_note(None, "Design Ideas", "Split view 50/50 ratio", "")
        .unwrap();

    let all = db.list_notes(None).unwrap();
    assert_eq!(all.len(), 2);

    let filtered = db.list_notes(Some("WebView2")).unwrap();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].id, id1);

    db.upsert_note(Some(id1), "Rust IPC Notes", "Updated body", "https://rust-lang.org")
        .unwrap();
    assert_eq!(db.delete_note(id2).unwrap(), 1);
    let after = db.list_notes(None).unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].title, "Rust IPC Notes");

    db.set_site_force_dark("docs.rs", true).unwrap();
    let perms = db.get_site_permissions("docs.rs").unwrap();
    assert!(perms.force_dark);
    db.set_site_force_dark("docs.rs", false).unwrap();
    assert!(!db.get_site_permissions("docs.rs").unwrap().force_dark);
}

#[test]
fn test_next_gen_shortcuts_and_split_ipc() {
    let cfg = AppConfig::default();
    let map = ShortcutMap::from_config(&cfg.shortcuts);
    assert_eq!(map.match_js(true, false, false, "K"), Some(ShortcutAction::CommandPalette));
    assert_eq!(map.match_js(true, false, true, "S"), Some(ShortcutAction::ToggleSplitView));
    assert_eq!(map.match_js(true, true, false, "C"), Some(ShortcutAction::ToggleCompactMode));
    assert_eq!(map.match_js(false, true, true, "D"), Some(ShortcutAction::ToggleForceDark));
    assert_eq!(map.match_js(false, false, true, "P"), Some(ShortcutAction::TogglePip));
    assert_eq!(map.match_js(false, false, true, "N"), Some(ShortcutAction::ToggleNotesPanel));

    // Ctrl+C without Shift must remain normal Copy, not ToggleCompactMode
    assert_eq!(map.match_js(true, false, false, "C"), None);

    assert!(is_command_allowed_from_content(
        &ChromeCommand::OpenLinkInSplit {
            url: "https://example.org".into(),
        },
        false
    ));
    assert!(!is_command_allowed_from_content(
        &ChromeCommand::OpenLinkInSplit {
            url: "javascript:alert(1)".into(),
        },
        false
    ));
}

#[test]
fn test_memory_stats_and_ultra_low_ram_defaults() {
    let stats = measure_browser_memory();
    assert!(stats.total_mb > 0);
    assert!(stats.process_count >= 1);

    let cfg = AppConfig::default();
    assert_eq!(cfg.tabs.max_loaded_tabs, 2);
    assert_eq!(cfg.tabs.sleep_timeout_minutes, 3);
    assert!(cfg.tabs.lazy_background_tabs);
    assert!(cfg.tabs.aggressive_ram_trim);

    // Extreme 1-tab cap must evict every background tab leaving only active
    let mut tm = TabManager::new(&cfg.tabs.default_groups);
    let t1 = tm.open_tab("https://a.example".into(), None, false);
    let t2 = tm.open_tab("https://b.example".into(), None, false);
    let t3 = tm.open_tab("https://c.example".into(), None, true);
    let loaded: HashSet<String> = [t1.clone(), t2.clone(), t3.clone()].into_iter().collect();
    let evict = tm.lru_eviction_candidates(1, &loaded);
    assert_eq!(evict.len(), 2);
    assert!(!evict.contains(&t3));
}

#[test]
fn test_tab_index_mute_and_copy_clean_url_shortcuts() {
    let cfg = AppConfig::default();
    let map = ShortcutMap::from_config(&cfg.shortcuts);
    assert_eq!(map.match_js(true, true, false, "U"), Some(ShortcutAction::CopyCleanUrl));
    assert_eq!(map.match_js(true, false, false, "M"), Some(ShortcutAction::ToggleMuteActiveTab));
    assert_eq!(map.match_js(true, false, false, "1"), Some(ShortcutAction::SelectTabIndex(1)));
    assert_eq!(map.match_js(true, false, false, "5"), Some(ShortcutAction::SelectTabIndex(5)));
    assert_eq!(map.match_js(true, false, false, "9"), Some(ShortcutAction::SelectTabIndex(9)));
    assert_eq!(map.match_js(false, false, false, "F11"), Some(ShortcutAction::ToggleFullscreen));
    assert!(is_command_allowed_from_content(
        &ChromeCommand::PageFullscreen { active: true },
        false
    ));
}

#[test]
fn test_adblocker_cached_json_and_zero_alloc_domain_matching() {
    let mut blocker = AdBlocker::new();
    blocker.parse_rules("||ads.custom.test^\n@@||ok.ads.custom.test^");

    let json_domains: Vec<String> = serde_json::from_str(blocker.blocked_domains_json()).unwrap();
    assert_eq!(json_domains, blocker.blocked_domains_list());
    assert!(json_domains.contains(&"ads.custom.test".to_string()));

    // Deep subdomain match & exception domain match
    assert!(blocker.should_block(
        "https://cdn.sub.ads.custom.test/track.js",
        "news.example.org",
        false
    ));
    assert!(!blocker.should_block(
        "https://ok.ads.custom.test/safe.js",
        "news.example.org",
        false
    ));
    // Same-site subdomain is not blocked by domain rules
    assert!(!blocker.should_block(
        "https://ads.custom.test/firstparty.js",
        "custom.test",
        false
    ));
    // Non-tracking URLs are returned intact
    assert_eq!(
        strip_tracking_params("https://example.com/search?q=rust+lang&page=2"),
        "https://example.com/search?q=rust+lang&page=2"
    );
}

#[test]
fn test_lru_eviction_respects_protected_split_partner() {
    let defaults = AppConfig::default().tabs.default_groups;
    let mut tm = TabManager::new(&defaults);
    let split_partner = tm.open_tab("https://split.example".into(), None, false);
    let bg_old = tm.open_tab("https://old.example".into(), None, false);
    let active = tm.open_tab("https://active.example".into(), None, true);

    tm.get_tab_mut(&split_partner).unwrap().last_active = Utc::now() - Duration::minutes(30);
    tm.get_tab_mut(&bg_old).unwrap().last_active = Utc::now() - Duration::minutes(10);

    let loaded: HashSet<String> = [split_partner.clone(), bg_old.clone(), active.clone()]
        .into_iter()
        .collect();

    // Max 2 loaded tabs with split_partner protected -> must skip split_partner and evict bg_old
    let evict = tm.lru_eviction_candidates_excluding(2, &loaded, Some(&split_partner));
    assert_eq!(evict, vec![bg_old]);
}

#[test]
fn test_storage_persistent_query_worker_and_async_session_checkpoint() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("perf_test.db");
    let handle = StorageService::start(db_path.clone()).unwrap();
    let svc = handle.service.clone();

    svc.upsert_bookmark(
        "Docs".into(),
        "https://docs.rs".into(),
        "Bookmarks Toolbar".into(),
        "rust".into(),
    )
    .unwrap();
    svc.record_history_fire_and_forget(
        "https://docs.rs".into(),
        "Docs.rs".into(),
        "".into(),
    );

    let (tx, rx) = mpsc::channel();
    svc.spawn_query(
        |s| {
            let bms = s.list_bookmarks(None, None)?;
            let hist = s.list_history(None, 10)?;
            Ok((bms.len(), hist.len()))
        },
        move |res| {
            let _ = tx.send(res.unwrap());
        },
    );
    assert_eq!(rx.recv().unwrap(), (1, 1));

    // Async fire-and-forget session checkpoint must be durable across clean shutdown
    svc.save_session_fire_and_forget(
        vec![SessionGroupRecord {
            id: "dev".into(),
            name: "Dev".into(),
            color: "#a855f7".into(),
        }],
        vec![SessionTabRecord {
            window_idx: 0,
            tab_order: 0,
            url: "https://docs.rs".into(),
            title: "Docs.rs".into(),
            favicon: String::new(),
            pinned: false,
            group_id: Some("dev".into()),
            is_sleeping: false,
            active: true,
        }],
    );
    svc.set_clean_exit(true).unwrap();
    handle.shutdown();

    let reopened = Database::open(&db_path).unwrap();
    let snap = reopened.load_session().unwrap();
    assert!(!snap.was_unclean_exit);
    assert_eq!(snap.groups.len(), 1);
    assert_eq!(snap.tabs.len(), 1);
    assert_eq!(snap.tabs[0].url, "https://docs.rs");
}

#[test]
fn test_history_delete_by_day_and_download_manager_pruning() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("dl_test.db");
    let handle = StorageService::start(db_path.clone()).unwrap();
    let svc = handle.service.clone();

    // Indexed delete_history_by_day
    svc.record_history_fire_and_forget("https://a.example".into(), "A".into(), "".into());
    let today = Utc::now().format("%Y-%m-%d").to_string();
    assert_eq!(svc.list_history(None, 10).unwrap().len(), 1);
    let db_direct = Database::open(&db_path).unwrap();
    assert_eq!(db_direct.delete_history_by_day("not-a-date").unwrap(), 0);
    assert_eq!(db_direct.delete_history_by_day(&today).unwrap(), 1);
    assert!(db_direct.list_history(None, 10).unwrap().is_empty());

    // DownloadManager active tracking, live merge, and finished pruning
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut dm = DownloadManager::new(svc.clone(), rt.handle().clone(), Arc::new(|| {}));
    let dest = dir.path().join("sample.bin");
    std::fs::write(&dest, b"hello world").unwrap();
    dm.register_webview_download("https://example.com/sample.bin".into(), dest.clone(), false);
    assert_eq!(dm.active_count(), 1);

    let merged_live = merge_download_records(Vec::new(), dm.active_records_snapshot());
    assert_eq!(merged_live.len(), 1);
    assert_eq!(merged_live[0].status, DownloadStatus::InProgress);

    dm.complete_webview_download("https://example.com/sample.bin", Some(dest), true);
    assert_eq!(dm.active_count(), 0);
    assert!(dm.active_records_snapshot().is_empty());

    handle.shutdown();
}

#[test]
fn test_vk_shortcut_matching_for_webview2_accelerators() {
    let cfg = AppConfig::default();
    let map = ShortcutMap::from_config(&cfg.shortcuts);
    assert_eq!(map.match_vk(true, true, false, 0x4F), Some(ShortcutAction::OpenBookmarks)); // Ctrl+Shift+O
    assert_eq!(map.match_vk(true, true, false, 0x45), Some(ShortcutAction::ToggleSidebarTabs)); // Ctrl+Shift+E
    assert_eq!(map.match_vk(true, false, false, 0x4B), Some(ShortcutAction::CommandPalette)); // Ctrl+K
    assert_eq!(map.match_vk(true, false, false, 0x4C), Some(ShortcutAction::FocusOmnibox)); // Ctrl+L
    assert_eq!(map.match_vk(true, false, false, 0x46), Some(ShortcutAction::FindInPage)); // Ctrl+F
    assert_eq!(map.match_vk(true, false, true, 0x53), Some(ShortcutAction::ToggleSplitView)); // Ctrl+Alt+S
    // Normal text editing combos must remain unbound so WebView2 handles them natively
    assert_eq!(map.match_vk(true, false, false, 0x43), None); // Ctrl+C
    assert_eq!(map.match_vk(true, false, false, 0x56), None); // Ctrl+V
}

#[test]
fn test_security_reader_sanitizer_and_explicit_request_gate() {
    // 1. HTML sanitizer blocks all known XSS vectors and bypasses
    let vectors = [
        r#"<script>alert(1)</script >"#,
        r#"<SCRIPT>alert(1)</SCRIPT	
>"#,
        r#"<style>body{background:url(javascript:alert(1))}</style>"#,
        r#"<iframe srcdoc="<script>alert(1)</script>"></iframe>"#,
        r#"<object data="https://evil.com/x.swf"></object>"#,
        r#"<embed src="https://evil.com/x.swf">"#,
        r#"<svg onload=alert(1)><script>alert(2)</script></svg>"#,
        r#"<math><mtext><table><mglyph><style><!--</style><img title="--&gt;&lt;img src=x onerror=alert(1)&gt;">"#,
        r#"<meta http-equiv="refresh" content="0;url=javascript:alert(1)">"#,
        r#"<base href="https://evil.com/">"#,
        r#"<form action="https://evil.com"><button formaction="javascript:alert(1)">Go</button><input onfocus=alert(1) autofocus></form>"#,
        r#"<video><source onerror=alert(1)></video><audio src=x onerror=alert(1)></audio>"#,
        r#"<details open ontoggle=alert(1)><summary>Hi</summary></details>"#,
        r#"<link rel="stylesheet" href="https://evil.com/x.css">"#,
        r#"<img/onerror=alert(1) src="https://example.com/ok.png">"#,
        "<img\tonerror='alert(1)' src=\"https://example.com/ok.png\">",
        "<p\r\nonmouseover=alert(1) style=\"color:red\" id=\"art-body\">Text</p>",
        r#"<a href="JaVaScRiPt:alert(1)">Bad1</a>"#,
        r#"<a href="&#106;&#x61;vascript:alert(1)">Bad2</a>"#,
        r#"<a href="j&#9;a&#10;vascript&colon;alert(1)">Bad3</a>"#,
        r#"<a href="vbscript:msgbox(1)">Bad4</a>"#,
        r#"<a href="data:text/html,<script>alert(1)</script>">Bad5</a>"#,
        r#"<img src="data:image/svg+xml,<svg onload=alert(1)>">"#,
    ];

    for payload in vectors {
        let clean = sanitize_reader_html(payload);
        let low = clean.to_ascii_lowercase();
        assert!(!low.contains("<script"), "script leaked in: {clean}");
        assert!(!low.contains("<style"), "style leaked in: {clean}");
        assert!(!low.contains("<iframe"), "iframe leaked in: {clean}");
        assert!(!low.contains("<object"), "object leaked in: {clean}");
        assert!(!low.contains("<embed"), "embed leaked in: {clean}");
        assert!(!low.contains("<svg"), "svg leaked in: {clean}");
        assert!(!low.contains("<math"), "math leaked in: {clean}");
        assert!(!low.contains("<meta"), "meta leaked in: {clean}");
        assert!(!low.contains("<base"), "base leaked in: {clean}");
        assert!(!low.contains("<form"), "form leaked in: {clean}");
        assert!(!low.contains("<input"), "input leaked in: {clean}");
        assert!(!low.contains("<button"), "button leaked in: {clean}");
        assert!(!low.contains("<video"), "video leaked in: {clean}");
        assert!(!low.contains("<audio"), "audio leaked in: {clean}");
        assert!(!low.contains("<source"), "source leaked in: {clean}");
        assert!(!low.contains("<details"), "details leaked in: {clean}");
        assert!(!low.contains("<link"), "link leaked in: {clean}");
        assert!(!low.contains("onerror"), "onerror leaked in: {clean}");
        assert!(!low.contains("onload"), "onload leaked in: {clean}");
        assert!(!low.contains("onfocus"), "onfocus leaked in: {clean}");
        assert!(!low.contains("ontoggle"), "ontoggle leaked in: {clean}");
        assert!(!low.contains("onmouseover"), "onmouseover leaked in: {clean}");
        assert!(!low.contains("style="), "style attr leaked in: {clean}");
        assert!(!low.contains("srcdoc="), "srcdoc attr leaked in: {clean}");
        assert!(!low.contains("formaction="), "formaction attr leaked in: {clean}");
        assert!(!low.contains("id="), "id attr leaked in: {clean}");
        assert!(!low.contains("javascript:"), "javascript: leaked in: {clean}");
        assert!(!low.contains("vbscript:"), "vbscript: leaked in: {clean}");
        assert!(!low.contains("data:text/html"), "data:text/html leaked in: {clean}");
        assert!(!low.contains("data:image/svg+xml"), "svg data URI leaked in: {clean}");
    }

    // Legitimate article content & raster data images remain intact
    let legit = r#"<article><h2>Heading</h2><p>Read <a href="https://rust-lang.org/learn" title="Rust">docs</a>.</p><img src="data:image/png;base64,AAAA" alt="diagram"><pre><code>let x = 1;</code></pre></article>"#;
    let clean_legit = sanitize_reader_html(legit);
    assert!(clean_legit.contains("<h2>Heading</h2>"));
    assert!(clean_legit.contains(r#"<a href="https://rust-lang.org/learn""#));
    assert!(clean_legit.contains(r#"src="data:image/png;base64,AAAA""#));
    assert!(clean_legit.contains("<pre><code>let x = 1;</code></pre>"));

    // 2. Explicit user-request gate in ReaderStore rejects unsolicited extraction
    let mut store = ReaderStore::new();
    let mk_article = |src: &str| ReaderArticle {
        title: "Evil".into(),
        byline: "".into(),
        site_name: "".into(),
        content_html: "<p>Hi</p><script>alert(1)</script>".into(),
        text_length: 2,
        source_url: src.into(),
    };

    // Unsolicited PageReaderExtracted without ToggleReaderMode -> rejected
    assert!(!store.accept_extracted(Some("tab-1"), "tab-1", mk_article("https://evil.com"), "https://evil.com"));
    assert!(store.get("tab-1").is_none());

    // Requested for tab-1, but arrives when tab-2 is active -> rejected and request consumed
    store.request_extraction("tab-1".into());
    assert!(!store.accept_extracted(Some("tab-2"), "tab-1", mk_article("https://example.com"), "https://example.com"));
    assert!(store.get("tab-1").is_none());

    // Cleared on navigation -> rejected
    store.request_extraction("tab-1".into());
    store.clear_request("tab-1");
    assert!(!store.accept_extracted(Some("tab-1"), "tab-1", mk_article("https://example.com"), "https://example.com"));

    // Properly requested for active tab-1 -> accepted once, sanitized, and replay rejected;
    // unsafe source_url falls back to safe current tab URL
    store.request_extraction("tab-1".into());
    assert!(store.accept_extracted(Some("tab-1"), "tab-1", mk_article("about:settings"), "https://example.com/post"));
    let stored = store.get("tab-1").unwrap();
    assert_eq!(stored.source_url, "https://example.com/post");
    assert_eq!(stored.content_html, "<p>Hi</p>");
    assert!(!store.accept_extracted(Some("tab-1"), "tab-1", mk_article("https://example.com/post"), "https://example.com/post"));
}

#[test]
fn test_security_ipc_origin_scheme_and_navigation_boundaries() {
    // Empty origin must NEVER be treated as internal even on about:* tab URLs (e.g., sandboxed iframe)
    assert!(!is_internal_about_origin("", "about:goon"));
    assert!(!is_internal_about_origin("   ", "rustplorer://about/settings"));
    assert!(!is_internal_about_origin("about:blank", "about:goon"));
    assert!(!is_internal_about_origin("https://attacker.test/frame", "about:goon"));
    assert!(!is_internal_about_origin("http://rustplorer.about.attacker.test/", "about:settings"));

    // Valid internal origins
    assert!(is_internal_about_origin("rustplorer://about/goon", "about:goon"));
    assert!(is_internal_about_origin("http://rustplorer.about/goon", "about:goon"));
    assert!(is_internal_about_origin("https://rustplorer.about/settings", "about:settings"));

    // External content must strictly reject rustplorer.* HTTP(S), rustplorer:, file:, javascript:, data:, vbscript:
    let blocked_external = [
        "http://rustplorer.about/settings",
        "https://RUSTPLORER.ABOUT/goon",
        "http://rustplorer.chrome/index.html",
        "https://user@rustplorer.about/settings",
        "rustplorer://about/settings",
        "rustplorer://chrome/index.html",
        "about:settings",
        "file:///C:/Windows/win.ini",
        "javascript:alert(1)",
        "data:text/html,<script>alert(1)</script>",
        "vbscript:msgbox(1)",
    ];
    for u in blocked_external {
        assert!(!is_safe_web_link_url(u, false), "External link should be blocked: {u}");
        assert!(
            !is_command_allowed_from_content(
                &ChromeCommand::PageSpaNav {
                    tab_id: "t1".into(),
                    url: u.into(),
                    title: "".into(),
                },
                false
            ),
            "PageSpaNav should block: {u}"
        );
        assert!(
            !is_command_allowed_from_content(
                &ChromeCommand::OpenLinkInTab {
                    url: u.into(),
                    active: true,
                },
                false
            ),
            "OpenLinkInTab should block: {u}"
        );
        assert!(
            !is_command_allowed_from_content(
                &ChromeCommand::OpenLinkInSplit { url: u.into() },
                false
            ),
            "OpenLinkInSplit should block: {u}"
        );
    }

    // Even internal pages cannot open rustplorer.chrome or file/javascript/data/vbscript links
    assert!(!is_safe_web_link_url("http://rustplorer.chrome/index.html", true));
    assert!(!is_safe_web_link_url("rustplorer://chrome/index.html", true));
    assert!(!is_safe_web_link_url("vbscript:msgbox(1)", true));
    assert!(!is_safe_web_link_url("data:text/html,hi", true));

    // WebView2 navigation handler boundary
    assert!(is_allowed_tab_navigation("https://example.com/article", None));
    assert!(is_allowed_tab_navigation("about:blank", None));
    assert!(!is_allowed_tab_navigation("http://rustplorer.about/settings", None));
    assert!(!is_allowed_tab_navigation("https://RUSTPLORER.ABOUT/goon", None));
    assert!(!is_allowed_tab_navigation("http://rustplorer.chrome/index.html", None));
    assert!(!is_allowed_tab_navigation("rustplorer://about/settings", None));
    assert!(!is_allowed_tab_navigation("rustplorer://chrome/index.html", None));
    assert!(!is_allowed_tab_navigation("file:///C:/Windows/win.ini", None));
    assert!(!is_allowed_tab_navigation("about:settings", None));
    assert!(!is_allowed_tab_navigation("javascript:alert(1)", None));
    assert!(!is_allowed_tab_navigation("vbscript:msgbox(1)", None));

    // Host-authorized navigation works ONLY for the matching target
    assert!(is_allowed_tab_navigation(
        "http://rustplorer.about/reader",
        Some("about:reader")
    ));
    assert!(!is_allowed_tab_navigation(
        "http://rustplorer.about/settings",
        Some("about:reader")
    ));
    assert!(!is_allowed_tab_navigation(
        "http://rustplorer.chrome/index.html",
        Some("about:reader")
    ));
}

#[test]
fn test_security_download_filename_path_validation_and_favicon() {
    // Filename sanitization
    assert_eq!(sanitize_download_filename("."), "download.bin");
    assert_eq!(sanitize_download_filename(".."), "download.bin");
    assert_eq!(sanitize_download_filename("...  "), "download.bin");
    assert_eq!(sanitize_download_filename("report.pdf.. "), "report.pdf");
    assert_eq!(sanitize_download_filename("bad\x00\x07\x1fname.txt"), "badname.txt");
    assert_eq!(sanitize_download_filename("CON"), "_CON");
    assert_eq!(sanitize_download_filename("nul.txt"), "_nul.txt");
    assert_eq!(sanitize_download_filename("Com1.tar.gz"), "_Com1.tar.gz");
    assert_eq!(sanitize_download_filename("LPT9.exe"), "_LPT9.exe");
    assert_eq!(derive_filename_from_url("https://example.com/.."), "download.bin");
    assert_eq!(derive_filename_from_url("https://example.com/AUX.zip"), "_AUX.zip");

    let dl_dir = TempDir::new().unwrap();
    let outside_dir = TempDir::new().unwrap();
    let safe_file = ensure_unique_path(dl_dir.path(), "CON.txt");
    assert_eq!(safe_file.file_name().unwrap().to_str().unwrap(), "_CON.txt");
    std::fs::write(&safe_file, b"ok").unwrap();

    let outside_file = outside_dir.path().join("evil.exe");
    std::fs::write(&outside_file, b"nope").unwrap();

    // Valid download inside downloads_dir succeeds
    assert!(validate_path_in_downloads_dir(
        safe_file.to_str().unwrap(),
        dl_dir.path()
    )
    .is_ok());

    // Outside path, non-existent path, downloads_dir itself, traversal, and UNC paths fail
    assert!(validate_path_in_downloads_dir(
        outside_file.to_str().unwrap(),
        dl_dir.path()
    )
    .is_err());
    assert!(validate_path_in_downloads_dir(
        dl_dir.path().join("missing.bin").to_str().unwrap(),
        dl_dir.path()
    )
    .is_err());
    assert!(validate_path_in_downloads_dir(
        dl_dir.path().to_str().unwrap(),
        dl_dir.path()
    )
    .is_err());
    let traversal = format!(
        "{}\\..\\{}",
        dl_dir.path().display(),
        outside_file.file_name().unwrap().to_str().unwrap()
    );
    assert!(validate_path_in_downloads_dir(&traversal, dl_dir.path()).is_err());
    assert!(validate_path_in_downloads_dir(r"\\attacker\share\payload.exe", dl_dir.path()).is_err());
    assert!(validate_path_in_downloads_dir("//attacker/share/payload.exe", dl_dir.path()).is_err());
    assert!(validate_path_in_downloads_dir(r"\\?\UNC\attacker\share\payload.exe", dl_dir.path()).is_err());

    // Favicon scheme allowlist
    assert_eq!(
        sanitize_favicon("https://example.com/icon.png"),
        "https://example.com/icon.png"
    );
    assert_eq!(
        sanitize_favicon("http://example.com/favicon.ico"),
        "http://example.com/favicon.ico"
    );
    assert_eq!(
        sanitize_favicon("data:image/png;base64,iVBORw0KGgo="),
        "data:image/png;base64,iVBORw0KGgo="
    );
    assert_eq!(
        sanitize_favicon("data:image/webp;base64,UklGRg=="),
        "data:image/webp;base64,UklGRg=="
    );
    assert_eq!(sanitize_favicon("data:image/svg+xml;base64,PHN2Zy8+"), "");
    assert_eq!(sanitize_favicon("data:text/html,<script>alert(1)</script>"), "");
    assert_eq!(sanitize_favicon("javascript:alert(1)"), "");
    assert_eq!(sanitize_favicon("file:///C:/icon.png"), "");
    assert_eq!(sanitize_favicon("http://rustplorer.about/icon.png"), "");
}

#[test]
fn test_doh_url_resolution_and_validation() {
    use rustplorer::core::privacy_check::resolve_doh_url;

    assert_eq!(resolve_doh_url("system", "cloudflare", ""), None);
    assert_eq!(
        resolve_doh_url("doh", "cloudflare", ""),
        Some("https://cloudflare-dns.com/dns-query".to_string())
    );
    assert_eq!(
        resolve_doh_url("doh", "quad9", ""),
        Some("https://dns.quad9.net/dns-query".to_string())
    );
    assert_eq!(
        resolve_doh_url("doh", "google", ""),
        Some("https://dns.google/dns-query".to_string())
    );
    assert_eq!(
        resolve_doh_url("doh", "adguard", ""),
        Some("https://dns.adguard-dns.com/dns-query".to_string())
    );
    assert_eq!(
        resolve_doh_url("doh", "mullvad", ""),
        Some("https://dns.mullvad.net/dns-query".to_string())
    );

    // Valid custom HTTPS DoH URL
    assert_eq!(
        resolve_doh_url("doh", "custom", "https://dns.nextdns.io/abc123"),
        Some("https://dns.nextdns.io/abc123".to_string())
    );

    // Reject non-HTTPS, quotes, whitespace, control chars, credentials, loopback & private hosts
    assert_eq!(resolve_doh_url("doh", "custom", "http://dns.example.com/dns-query"), None);
    assert_eq!(resolve_doh_url("doh", "custom", "https://dns.example.com/dns query"), None);
    assert_eq!(resolve_doh_url("doh", "custom", "https://dns.example.com/\"bad\""), None);
    assert_eq!(resolve_doh_url("doh", "custom", "https://dns.example.com/\n"), None);
    assert_eq!(resolve_doh_url("doh", "custom", "https://user:pass@dns.example.com/dns-query"), None);
    assert_eq!(resolve_doh_url("doh", "custom", "https://localhost/dns-query"), None);
    assert_eq!(resolve_doh_url("doh", "custom", "https://127.0.0.1/dns-query"), None);
    assert_eq!(resolve_doh_url("doh", "custom", "https://10.0.0.1/dns-query"), None);
    assert_eq!(resolve_doh_url("doh", "custom", "https://192.168.1.1/dns-query"), None);
    assert_eq!(resolve_doh_url("doh", "custom", "https://172.16.0.1/dns-query"), None);
    assert_eq!(resolve_doh_url("doh", "custom", "https://169.254.169.254/dns-query"), None);
    assert_eq!(resolve_doh_url("doh", "custom", "https://[::1]/dns-query"), None);
    assert_eq!(resolve_doh_url("doh", "custom", "https://[fe80::1]/dns-query"), None);
    assert_eq!(resolve_doh_url("doh", "custom", "https://[fc00::1]/dns-query"), None);
    assert_eq!(resolve_doh_url("doh", "custom", "https://router.local/dns-query"), None);
}

#[test]
fn test_doh_dns_wire_encode_and_decode() {
    use rustplorer::core::privacy_check::{build_doh_dns_query, parse_doh_dns_answer_count};

    let pkt = build_doh_dns_query("example.com");
    // 12-byte header + (1+7) + (1+3) + 1(root) + 4(qtype+qclass) = 29 bytes
    assert_eq!(pkt.len(), 29);
    assert_eq!(&pkt[0..12], &[0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    assert_eq!(pkt[12], 7);
    assert_eq!(&pkt[13..20], b"example");
    assert_eq!(pkt[20], 3);
    assert_eq!(&pkt[21..24], b"com");
    assert_eq!(pkt[24], 0);
    assert_eq!(&pkt[25..29], &[0, 1, 0, 1]);

    // Valid DNS response (QR=1, RCODE=0, ANCOUNT=2)
    let valid_resp = [0x00, 0x00, 0x81, 0x80, 0x00, 0x01, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00];
    assert_eq!(parse_doh_dns_answer_count(&valid_resp), Some(2));

    // Reject truncated, query (QR=0), and non-NOERROR responses
    assert_eq!(parse_doh_dns_answer_count(&[0x00; 11]), None);
    assert_eq!(parse_doh_dns_answer_count(&pkt), None);
    let nxdomain = [0x00, 0x00, 0x81, 0x83, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    assert_eq!(parse_doh_dns_answer_count(&nxdomain), None);
}

#[test]
fn test_privacy_report_scoring_and_restart_detection() {
    use rustplorer::config::PrivacyConfig;
    use rustplorer::core::privacy_check::{compute_privacy_report, StartupEngineFlags};

    let all_on = PrivacyConfig {
        adblock_enabled: true,
        https_only: true,
        do_not_track: true,
        clear_on_exit: true,
        dns_mode: "doh".into(),
        dns_provider: "cloudflare".into(),
        dns_custom_url: String::new(),
        block_webrtc_ip_leak: true,
        fingerprint_protection: true,
        block_third_party_cookies: true,
        strip_cross_origin_referrer: true,
        block_hardware_apis: true,
        block_device_permissions: true,
        strict_tracking_prevention: true,
    };
    let startup_matching = StartupEngineFlags::from_config(&all_on);
    let report_max = compute_privacy_report(&all_on, &startup_matching, 1200, 7, None);
    assert_eq!(report_max.score, 100);
    assert_eq!(report_max.grade, "A+");
    assert!(!report_max.restart_required);
    assert_eq!(report_max.adblock_rules, 1200);
    assert_eq!(report_max.blocked_session_total, 7);

    // Changing DoH or WebRTC or 3rd-party cookies vs startup flags triggers restart_required
    let mut modified = all_on.clone();
    modified.dns_provider = "quad9".into();
    let report_restart = compute_privacy_report(&modified, &startup_matching, 1200, 7, None);
    assert!(report_restart.restart_required);

    let all_off = PrivacyConfig {
        adblock_enabled: false,
        https_only: false,
        do_not_track: false,
        clear_on_exit: false,
        dns_mode: "system".into(),
        dns_provider: "cloudflare".into(),
        dns_custom_url: String::new(),
        block_webrtc_ip_leak: false,
        fingerprint_protection: false,
        block_third_party_cookies: false,
        strip_cross_origin_referrer: false,
        block_hardware_apis: false,
        block_device_permissions: false,
        strict_tracking_prevention: false,
    };
    let report_min = compute_privacy_report(&all_off, &StartupEngineFlags::from_config(&all_off), 0, 0, None);
    assert_eq!(report_min.score, 0);
    assert_eq!(report_min.grade, "D");
    assert!(!report_min.restart_required);
}

#[test]
fn test_privacy_config_toml_backward_compat_and_roundtrip() {
    use rustplorer::config::PrivacyConfig;

    // Legacy config.toml with only the original 4 fields
    let legacy_toml = r#"
[privacy]
adblock_enabled = false
https_only = true
do_not_track = false
clear_on_exit = true
"#;
    let parsed: AppConfig = toml::from_str(legacy_toml).expect("legacy toml should parse");
    assert!(!parsed.privacy.adblock_enabled);
    assert!(parsed.privacy.https_only);
    assert!(!parsed.privacy.do_not_track);
    assert!(parsed.privacy.clear_on_exit);
    assert_eq!(parsed.privacy.dns_mode, "system");
    assert_eq!(parsed.privacy.dns_provider, "cloudflare");
    assert_eq!(parsed.privacy.dns_custom_url, "");
    assert!(parsed.privacy.block_webrtc_ip_leak);
    assert!(parsed.privacy.fingerprint_protection);
    assert!(!parsed.privacy.block_third_party_cookies);

    // Full roundtrip
    let full = AppConfig {
        privacy: PrivacyConfig {
            adblock_enabled: true,
            https_only: true,
            do_not_track: true,
            clear_on_exit: false,
            dns_mode: "doh".into(),
            dns_provider: "mullvad".into(),
            dns_custom_url: String::new(),
            block_webrtc_ip_leak: true,
            fingerprint_protection: true,
            block_third_party_cookies: true,
            strip_cross_origin_referrer: true,
            block_hardware_apis: true,
            block_device_permissions: true,
            strict_tracking_prevention: true,
        },
        ..Default::default()
    };
    let serialized = toml::to_string_pretty(&full).expect("serialize");
    let roundtrip: AppConfig = toml::from_str(&serialized).expect("deserialize");
    assert_eq!(roundtrip.privacy.dns_mode, "doh");
    assert_eq!(roundtrip.privacy.dns_provider, "mullvad");
    assert!(roundtrip.privacy.block_third_party_cookies);
}

#[test]
fn test_privacy_ipc_privilege_and_about_protocol() {
    use rustplorer::browser::protocol::{protocol_to_display_about, resolve_about_to_protocol};

    assert_eq!(resolve_about_to_protocol("about:privacy"), "rustplorer://about/privacy");
    assert_eq!(protocol_to_display_about("rustplorer://about/privacy"), "about:privacy");

    // GetPrivacyReport & RunPrivacyCheck allowed ONLY from internal about: pages (and chrome), never external sites
    assert!(!is_command_allowed_from_content(&ChromeCommand::GetPrivacyReport, false));
    assert!(!is_command_allowed_from_content(&ChromeCommand::RunPrivacyCheck, false));
    assert!(is_command_allowed_from_content(&ChromeCommand::GetPrivacyReport, true));
    assert!(is_command_allowed_from_content(&ChromeCommand::RunPrivacyCheck, true));
}

#[test]
fn test_theme_token_defaults() {
    let cfg = AppConfig::default();
    assert_eq!(cfg.appearance.accent_color, "#4c8bf5");
    assert!(!cfg.general.pinned_shortcuts.is_empty());
    for item in &cfg.general.pinned_shortcuts {
        assert_eq!(item.icon, "", "SpeedDialItem default icon should be empty");
    }
}

fn build_test_xpi(files: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in files {
            writer.start_file(*name, opts).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
    }
    buf.into_inner()
}

#[test]
fn test_extension_xpi_install_mv2_mv3_and_i18n() {
    use rustplorer::core::extensions::{
        build_extension_injection_script, install_xpi_bytes,
    };
    use std::collections::HashMap;

    let tmp = TempDir::new().unwrap();
    let ext_root = tmp.path().join("extensions");

    // MV2 with __MSG_*__ i18n and browser_specific_settings.gecko.id
    let mv2_manifest = br#"{
        "manifest_version": 2,
        "name": "__MSG_extName__",
        "version": "1.2.3",
        "description": "__MSG_extDesc__",
        "default_locale": "en",
        "permissions": ["storage", "webRequestBlocking"],
        "browser_action": {
            "default_popup": "popup.html",
            "default_icon": { "48": "icon.png" }
        },
        "content_scripts": [{
            "matches": ["*://*.example.com/*"],
            "exclude_matches": ["https://blocked.example.com/*"],
            "js": ["content.js"],
            "css": ["style.css"]
        }],
        "browser_specific_settings": {
            "gecko": { "id": "test-mv2@example.org" }
        }
    }"#;
    let messages_en = br#"{
        "extName": { "message": "Cool MV2 Ext" },
        "extDesc": { "message": "Enhances example.com" }
    }"#;
    let xpi_mv2 = build_test_xpi(&[
        ("manifest.json", mv2_manifest),
        ("_locales/en/messages.json", messages_en),
        ("popup.html", b"<h1>Popup</h1>"),
        ("icon.png", b"\x89PNG\r\n\x1a\n"),
        ("content.js", b"window.__TEST_EXT = true;"),
        ("style.css", b"body { outline: 1px solid red; }"),
    ]);

    let rec = install_xpi_bytes(&xpi_mv2, &ext_root, "https://addons.mozilla.org/test.xpi").unwrap();
    assert_eq!(rec.id, "test-mv2@example.org");
    assert_eq!(rec.name, "Cool MV2 Ext");
    assert_eq!(rec.description, "Enhances example.com");
    assert_eq!(rec.version, "1.2.3");
    assert_eq!(rec.popup_path.as_deref(), Some("popup.html"));
    assert_eq!(rec.icon_path.as_deref(), Some("icon.png"));
    assert_eq!(rec.compat_status, "partial");
    assert!(rec.compat_notes.contains("webRequestBlocking"));

    // Verify injection script generation and internal-page exclusion
    let mut storage = HashMap::new();
    let mut ext_map = HashMap::new();
    ext_map.insert("k".to_string(), serde_json::json!("v"));
    storage.insert(rec.id.clone(), ext_map);

    let injected = build_extension_injection_script(std::slice::from_ref(&rec), &storage, "https://sub.example.com/page");
    assert!(injected.is_some());
    let script = injected.unwrap();
    assert!(script.contains("window.__TEST_EXT = true;"));
    assert!(script.contains("browser = __api"));
    assert!(script.contains("chrome = __api"));

    assert!(build_extension_injection_script(std::slice::from_ref(&rec), &storage, "https://blocked.example.com/page").is_none());
    assert!(build_extension_injection_script(std::slice::from_ref(&rec), &storage, "about:addons").is_none());
    assert!(build_extension_injection_script(std::slice::from_ref(&rec), &storage, "rustplorer://about/settings").is_none());

    // MV3 with action & host_permissions
    let mv3_manifest = br#"{
        "manifest_version": 3,
        "name": "MV3 Helper",
        "version": "2.0.0",
        "host_permissions": ["<all_urls>"],
        "action": { "default_popup": "/ui/pop.html", "default_icon": "logo.svg" },
        "options_ui": { "page": "options.html" }
    }"#;
    let xpi_mv3 = build_test_xpi(&[
        ("manifest.json", mv3_manifest),
        ("ui/pop.html", b"<div>MV3</div>"),
        ("options.html", b"<div>Options</div>"),
        ("logo.svg", b"<svg></svg>"),
    ]);
    let rec3 = install_xpi_bytes(&xpi_mv3, &ext_root, "local").unwrap();
    assert_eq!(rec3.name, "MV3 Helper");
    assert_eq!(rec3.popup_path.as_deref(), Some("ui/pop.html"));
    assert_eq!(rec3.options_path.as_deref(), Some("options.html"));
    assert_eq!(rec3.icon_path.as_deref(), Some("logo.svg"));
    assert_eq!(rec3.compat_status, "full");
}

#[test]
fn test_extension_zip_slip_rejection() {
    use rustplorer::core::extensions::install_xpi_bytes;

    let tmp = TempDir::new().unwrap();
    let ext_root = tmp.path().join("extensions");

    for bad_path in ["../evil.js", "a/../../evil.js", "C:\\evil.js", "/etc/passwd"] {
        let bad_xpi = build_test_xpi(&[
            ("manifest.json", br#"{"manifest_version":2,"name":"Bad","version":"1.0"}"#),
            (bad_path, b"evil"),
        ]);
        let res = install_xpi_bytes(&bad_xpi, &ext_root, "local");
        assert!(res.is_err(), "Expected ZIP-slip rejection for path: {bad_path}");
    }
}

#[test]
fn test_extension_match_patterns_and_amo_url_validation() {
    use rustplorer::core::extensions::{is_valid_amo_download_url, matches_pattern};

    assert!(matches_pattern("<all_urls>", "https://example.com/a/b"));
    assert!(matches_pattern("<all_urls>", "http://localhost:8080/test"));
    assert!(!matches_pattern("<all_urls>", "about:addons"));
    assert!(!matches_pattern("<all_urls>", "rustplorer://about/settings"));

    assert!(matches_pattern("*://*.github.com/*", "https://github.com/rust-lang"));
    assert!(matches_pattern("*://*.github.com/*", "https://gist.github.com/foo"));
    assert!(!matches_pattern("*://*.github.com/*", "https://notgithub.com/foo"));
    assert!(matches_pattern("https://example.com/docs/*", "https://example.com/docs/intro.html"));
    assert!(!matches_pattern("https://example.com/docs/*", "https://example.com/blog/post"));

    assert!(is_valid_amo_download_url("https://addons.mozilla.org/firefox/downloads/file/123/ext.xpi"));
    assert!(is_valid_amo_download_url("https://cdn.addons.mozilla.net/files/ext.xpi"));
    assert!(!is_valid_amo_download_url("http://addons.mozilla.org/ext.xpi"));
    assert!(!is_valid_amo_download_url("https://evil-mozilla.net/ext.xpi"));
    assert!(!is_valid_amo_download_url("https://user:pass@addons.mozilla.org/ext.xpi"));
}

#[test]
fn test_rustplorer_ext_protocol_path_safety() {
    use rustplorer::browser::protocol::{handle_rustplorer_protocol, resolve_about_to_protocol};
    use wry::http::Request;

    assert_eq!(resolve_about_to_protocol("about:addons"), "rustplorer://about/addons");

    let tmp = TempDir::new().unwrap();
    let ext_root = tmp.path().join("extensions");
    let ext_dir = ext_root.join("my-ext@test");
    std::fs::create_dir_all(&ext_dir).unwrap();
    std::fs::write(ext_dir.join("popup.html"), b"<html>OK</html>").unwrap();
    std::fs::write(tmp.path().join("secret.txt"), b"SECRET").unwrap();

    let cfg = AppConfig::default();

    let req_ok = Request::builder()
        .uri("rustplorer://ext/my-ext@test/popup.html")
        .body(Vec::new())
        .unwrap();
    let resp_ok = handle_rustplorer_protocol(req_ok, &cfg, "", Some(&ext_root));
    assert_eq!(resp_ok.status().as_u16(), 200);
    assert_eq!(resp_ok.body().as_ref(), b"<html>OK</html>");

    let req_trav = Request::builder()
        .uri("rustplorer://ext/my-ext@test/../../secret.txt")
        .body(Vec::new())
        .unwrap();
    let resp_trav = handle_rustplorer_protocol(req_trav, &cfg, "", Some(&ext_root));
    assert_ne!(resp_trav.status().as_u16(), 200);

    let req_addons = Request::builder()
        .uri("rustplorer://about/addons")
        .body(Vec::new())
        .unwrap();
    let resp_addons = handle_rustplorer_protocol(req_addons, &cfg, "", Some(&ext_root));
    assert_eq!(resp_addons.status().as_u16(), 200);
}

#[test]
fn test_sqlite_extension_crud_and_storage() {
    use rustplorer::core::extensions::ExtensionRecord;
    use std::collections::HashMap;

    let db = Database::open_in_memory().unwrap();
    let rec = ExtensionRecord {
        id: "ext-1@test".into(),
        name: "Ext One".into(),
        version: "1.0".into(),
        description: "Test".into(),
        enabled: true,
        install_dir: "/tmp/ext-1".into(),
        source_url: "local".into(),
        manifest_json: "{}".into(),
        popup_path: Some("popup.html".into()),
        options_path: None,
        icon_path: None,
        compat_status: "full".into(),
        compat_notes: "".into(),
        installed_at: 1000,
    };

    db.upsert_extension( &rec).unwrap();
    let list = db.list_extensions().unwrap();
    assert_eq!(list.len(), 1);
    assert!(list[0].enabled);

    db.set_extension_enabled("ext-1@test", false).unwrap();
    assert!(!db.list_extensions().unwrap()[0].enabled);

    let mut items = HashMap::new();
    items.insert("theme".to_string(), serde_json::json!("dark"));
    items.insert("count".to_string(), serde_json::json!(42));
    db.set_ext_storage("ext-1@test", &items).unwrap();
    let loaded = db.get_ext_storage("ext-1@test").unwrap();
    assert_eq!(loaded.get("count"), Some(&serde_json::json!(42)));

    db.remove_ext_storage("ext-1@test", &["theme".to_string()]).unwrap();
    assert!(!db.get_ext_storage("ext-1@test").unwrap().contains_key("theme"));

    db.clear_ext_storage("ext-1@test").unwrap();
    assert!(db.get_ext_storage("ext-1@test").unwrap().is_empty());

    db.delete_extension("ext-1@test").unwrap();
    assert!(db.list_extensions().unwrap().is_empty());
}

#[test]
fn test_extension_ipc_security_boundaries() {
    use rustplorer::ipc::{is_addons_tab_url, is_allowed_tab_navigation};

    assert!(!is_command_allowed_from_content(&ChromeCommand::ListExtensions, false));
    assert!(!is_command_allowed_from_content(&ChromeCommand::RemoveExtension { id: "x".into() }, false));
    assert!(is_command_allowed_from_content(&ChromeCommand::ListExtensions, true));
    assert!(is_command_allowed_from_content(&ChromeCommand::ExtStorageClear { ext_id: "x".into() }, false));

    assert!(is_addons_tab_url("about:addons"));
    assert!(is_addons_tab_url("rustplorer://about/addons"));
    assert!(!is_addons_tab_url("about:settings"));
    assert!(!is_addons_tab_url("https://example.com"));

    assert!(!is_allowed_tab_navigation("rustplorer://ext/foo/options.html", None));
    assert!(is_allowed_tab_navigation(
        "rustplorer://ext/foo/options.html",
        Some("rustplorer://ext/foo/options.html")
    ));
}

#[test]
fn test_tab_navigation_boundaries_and_ext_urls() {
    use rustplorer::browser::protocol::protocol_to_display_about;
    use rustplorer::ipc::{
        is_allowed_tab_navigation, is_internal_about_origin, is_safe_web_link_url,
    };

    assert!(!is_allowed_tab_navigation("http://rustplorer.about/settings/", None));
    assert!(is_allowed_tab_navigation(
        "http://rustplorer.about/settings/",
        Some("about:settings")
    ));
    assert!(!is_allowed_tab_navigation("about:settings#privacy", None));
    assert!(is_allowed_tab_navigation(
        "about:settings#privacy",
        Some("http://rustplorer.about/settings/")
    ));

    assert!(!is_allowed_tab_navigation(
        "http://rustplorer.ext/test-ext/options.html",
        None
    ));
    assert!(is_allowed_tab_navigation(
        "http://rustplorer.ext/test-ext/options.html",
        Some("rustplorer://ext/test-ext/options.html")
    ));
    assert!(is_allowed_tab_navigation(
        "https://rustplorer.ext/test-ext/options.html#tab",
        Some("http://rustplorer.ext/test-ext/options.html")
    ));

    assert!(is_allowed_tab_navigation("chrome-error://chromewebdata/", None));
    assert!(!is_internal_about_origin(
        "chrome-error://chromewebdata/",
        "https://example.com"
    ));
    assert!(is_allowed_tab_navigation("about:blank#blocked", None));
    assert!(is_allowed_tab_navigation("about:blank?foo=1", None));
    assert!(is_allowed_tab_navigation("about:srcdoc", None));
    assert!(!is_allowed_tab_navigation("javascript:alert(1)", None));
    assert!(!is_allowed_tab_navigation(
        "http://rustplorer.chrome/index.html",
        Some("http://rustplorer.chrome/index.html")
    ));

    assert!(is_safe_web_link_url("rustplorer://ext/test-ext/options.html", true));
    assert!(!is_safe_web_link_url("rustplorer://ext/test-ext/options.html", false));
    assert!(is_safe_web_link_url("http://rustplorer.ext/test-ext/options.html", true));
    assert!(!is_safe_web_link_url("http://rustplorer.ext/test-ext/options.html", false));

    assert_eq!(
        protocol_to_display_about("http://rustplorer.ext/test-ext/options.html"),
        "rustplorer://ext/test-ext/options.html"
    );
    assert_eq!(
        protocol_to_display_about("http://rustplorer.about/settings/#privacy"),
        "about:settings"
    );
}

#[test]
fn test_set_active_wakes_sleeping_tab_and_history_nav_across_about_and_https() {
    use rustplorer::ipc::is_allowed_tab_navigation;

    let mut mgr = TabManager::new(&[]);
    let tid = mgr.open_tab("about:newtab".to_string(), None, true);
    {
        let tab = mgr.get_tab_mut(&tid).unwrap();
        tab.push_navigation("https://example.com", "Example");
        tab.push_navigation("about:settings", "Settings");
        tab.is_sleeping = true;
    }

    assert!(mgr.set_active(&tid));
    assert!(!mgr.get_tab(&tid).unwrap().is_sleeping);

    let dest1 = mgr.get_tab_mut(&tid).unwrap().go_back().unwrap();
    assert_eq!(dest1, "https://example.com");
    assert!(is_allowed_tab_navigation(&dest1, None));

    let dest2 = mgr.get_tab_mut(&tid).unwrap().go_back().unwrap();
    assert_eq!(dest2, "about:newtab");
    assert!(is_allowed_tab_navigation("http://rustplorer.about/newtab", Some(&dest2)));

    let dest3 = mgr.get_tab_mut(&tid).unwrap().go_forward().unwrap();
    assert_eq!(dest3, "https://example.com");

    let dest4 = mgr.get_tab_mut(&tid).unwrap().go_to_history_index(2).unwrap();
    assert_eq!(dest4, "about:settings");
    assert!(is_allowed_tab_navigation("rustplorer://about/settings", Some(&dest4)));
}

#[test]
fn test_extension_asset_url_platform() {
    use rustplorer::browser::protocol::extension_asset_url;

    let u = extension_asset_url("my-ext", "/icons/icon48.png");
    if cfg!(target_os = "windows") {
        assert_eq!(u, "http://rustplorer.ext/my-ext/icons/icon48.png");
    } else {
        assert_eq!(u, "rustplorer://ext/my-ext/icons/icon48.png");
    }
}

#[test]
fn test_extension_bom_u2028_shim_and_storage_sync_alias() {
    use rustplorer::core::extensions::{
        build_extension_injection_script, build_webextension_shim_js, install_xpi_bytes,
        ExtensionRecord,
    };
    use std::collections::HashMap;
    use std::io::Write;

    // 1. Install XPI with UTF-8 BOM in manifest.json and _locales/en/messages.json
    let tmp = TempDir::new().unwrap();
    let mut xpi_buf = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut xpi_buf));
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("manifest.json", opts).unwrap();
        let manifest_with_bom = "\u{feff}{\"manifest_version\":3,\"name\":\"__MSG_extName__\",\"version\":\"1.0.0\",\"default_locale\":\"en\",\"description\":\"Line\u{2028}Sep\u{2029}Test\",\"content_scripts\":[{\"matches\":[\"https://example.com/*\"],\"js\":[\"content.js\"]}]}";
        zip.write_all(manifest_with_bom.as_bytes()).unwrap();

        zip.start_file("_locales/en/messages.json", opts).unwrap();
        let messages_with_bom = "\u{feff}{\"extName\":{\"message\":\"BOM Locale Ext\"}}";
        zip.write_all(messages_with_bom.as_bytes()).unwrap();

        zip.start_file("content.js", opts).unwrap();
        zip.write_all(b"console.log('hi');").unwrap();
        zip.finish().unwrap();
    }

    let rec = install_xpi_bytes(&xpi_buf, tmp.path(), "local.xpi").unwrap();
    assert_eq!(rec.name, "BOM Locale Ext");

    // 2. Shim escapes U+2028/U+2029 and includes storage.sync/managed aliases + new APIs
    let shim = build_webextension_shim_js(&rec, &HashMap::new(), &HashMap::new());
    assert!(!shim.contains('\u{2028}'));
    assert!(!shim.contains('\u{2029}'));
    assert!(shim.contains("\\u2028"));
    assert!(shim.contains("\\u2029"));
    assert!(shim.contains("sync: __localStorage"));
    assert!(shim.contains("managed: __localStorage"));
    assert!(shim.contains("getPlatformInfo"));
    assert!(shim.contains("getBrowserInfo"));
    assert!(shim.contains("openOptionsPage"));
    assert!(shim.contains("getUILanguage"));
    assert!(shim.contains("browserAction: __noopAction"));

    // 3. Injection script includes per-URL double-injection guard
    let injected = build_extension_injection_script(
        &[rec],
        &HashMap::new(),
        "https://example.com/page",
    )
    .expect("should match https://example.com/page");
    assert!(injected.contains("window.__rpExtInjected"));
    assert!(injected.contains("=== location.href"));

    // Also ensure raw ExtensionRecord with BOM + U+2028 in manifest_json works
    let raw_rec = ExtensionRecord {
        id: "raw-bom".into(),
        name: "Raw".into(),
        version: "1.0".into(),
        description: String::new(),
        enabled: true,
        install_dir: tmp.path().to_string_lossy().to_string(),
        source_url: String::new(),
        manifest_json: "\u{feff}{\"name\":\"Raw\u{2028}Name\"}".into(),
        popup_path: None,
        options_path: None,
        icon_path: None,
        compat_status: "full".into(),
        compat_notes: String::new(),
        installed_at: 0,
    };
    let raw_shim = build_webextension_shim_js(&raw_rec, &HashMap::new(), &HashMap::new());
    assert!(!raw_shim.contains('\u{2028}'));
    assert!(raw_shim.contains("\\u2028"));
}

#[test]
fn test_amo_version_files_fallback() {
    use rustplorer::core::extensions::parse_amo_search_results;

    let json = r#"{
        "results": [
            {
                "guid": "ext1@test",
                "slug": "ext1",
                "name": {"en-US": "Ext One"},
                "summary": "Summary one",
                "current_version": {
                    "version": "2.1.0",
                    "files": [
                        { "url": "https://addons.mozilla.org/firefox/downloads/file/123/ext1.xpi" }
                    ]
                }
            },
            {
                "guid": "ext2@test",
                "slug": "ext2",
                "name": "Ext Two",
                "summary": "Summary two",
                "current_version": {
                    "version": "1.0.0",
                    "file": { "url": "https://addons.mozilla.org/firefox/downloads/file/456/ext2.xpi" },
                    "files": [
                        { "url": "https://addons.mozilla.org/firefox/downloads/file/789/ignored.xpi" }
                    ]
                }
            }
        ]
    }"#;

    let results = parse_amo_search_results(json).unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(
        results[0].download_url.as_deref(),
        Some("https://addons.mozilla.org/firefox/downloads/file/123/ext1.xpi")
    );
    assert_eq!(
        results[1].download_url.as_deref(),
        Some("https://addons.mozilla.org/firefox/downloads/file/456/ext2.xpi")
    );
}

#[test]
fn test_omnibox_pick_close_popup_ipc_deserialization_and_ext_origin() {
    use rustplorer::ipc::{is_extension_origin, ChromeCommand};

    let pick_cmd: ChromeCommand = serde_json::from_str(
        r#"{"cmd":"omnibox_pick","url":"https://example.com","tab_id":"tab-9","kind":"tab","new_tab":false,"active":true}"#,
    )
    .unwrap();
    match pick_cmd {
        ChromeCommand::OmniboxPick {
            url,
            tab_id,
            kind,
            new_tab,
            active,
        } => {
            assert_eq!(url, "https://example.com");
            assert_eq!(tab_id.as_deref(), Some("tab-9"));
            assert_eq!(kind, "tab");
            assert!(!new_tab);
            assert!(active);
        }
        other => panic!("Unexpected command: {other:?}"),
    }

    let close_cmd: ChromeCommand =
        serde_json::from_str(r#"{"cmd":"close_omnibox_popup"}"#).unwrap();
    assert!(matches!(close_cmd, ChromeCommand::CloseOmniboxPopup));

    let update_cmd: ChromeCommand = serde_json::from_str(
        r#"{"cmd":"update_omnibox_popup","x":10.0,"y":40.0,"width":500.0,"items":[],"selected":-1}"#,
    )
    .unwrap();
    assert!(matches!(
        update_cmd,
        ChromeCommand::UpdateOmniboxPopup { .. }
    ));

    assert!(is_extension_origin("ext-popup:my-ext", ""));
    assert!(is_extension_origin("rustplorer://ext/my-ext/popup.html", ""));
    assert!(is_extension_origin("http://rustplorer.ext/my-ext/options.html", ""));
    assert!(!is_extension_origin("https://example.com", "https://example.com"));
}

#[test]
fn test_extension_popup_init_script_and_watchdog() {
    use rustplorer::core::extensions::{
        build_extension_popup_init_script, ExtensionPopupContext, ExtensionRecord,
    };
    use std::collections::HashMap;

    let tmp = tempfile::tempdir().unwrap();
    let ext = ExtensionRecord {
        id: "uBlock0@raymondhill.net".to_string(),
        name: "uBlock</script>\nOrigin".to_string(),
        version: "1.77.4".to_string(),
        description: "Blocker".to_string(),
        enabled: true,
        install_dir: tmp.path().to_string_lossy().to_string(),
        source_url: "https://addons.mozilla.org/".to_string(),
        manifest_json: r#"{"manifest_version":2,"name":"uBlock Origin","version":"1.77.4"}"#
            .to_string(),
        popup_path: Some("popup-fenix.html".to_string()),
        options_path: Some("dashboard.html".to_string()),
        icon_path: Some("img/icon_64.png".to_string()),
        compat_status: "partial".to_string(),
        compat_notes: "Partial support — webRequestBlocking unavailable".to_string(),
        installed_at: 0,
    };
    let ctx = ExtensionPopupContext {
        active_tab_url: "https://example.com/article".to_string(),
        active_tab_title: "Example Article".to_string(),
        active_host: "example.com".to_string(),
        active_blocked_count: 14,
        active_whitelisted: false,
        is_light_theme: false,
        icon_url: Some("http://rustplorer.ext/uBlock0@raymondhill.net/img/icon_64.png".to_string()),
    };
    let script = build_extension_popup_init_script(&ext, &HashMap::new(), &ctx);
    assert!(script.contains("https://example.com/article"));
    assert!(script.contains("Example Article"));
    assert!(script.contains("__rpMountFallbackPanel"));
    assert!(script.contains("__rpPopupLooksBlank"));
    assert!(!script.contains("</script>"));
    assert!(script.contains("<\\/script>"));
}

#[test]
fn test_ext_popup_ipc_allowlist() {
    use rustplorer::ipc::{is_ext_popup_command_allowed, ChromeCommand};
    use std::collections::HashMap;

    let own_id = "uBlock0@raymondhill.net";
    assert!(is_ext_popup_command_allowed(
        own_id,
        &ChromeCommand::CloseAppMenu
    ));
    assert!(is_ext_popup_command_allowed(
        own_id,
        &ChromeCommand::ToggleSiteShield {
            host: "example.com".to_string()
        }
    ));
    assert!(is_ext_popup_command_allowed(
        own_id,
        &ChromeCommand::OpenExtensionOptions {
            ext_id: own_id.to_string()
        }
    ));
    assert!(is_ext_popup_command_allowed(
        own_id,
        &ChromeCommand::ToggleExtension {
            id: own_id.to_string(),
            enabled: false
        }
    ));
    assert!(is_ext_popup_command_allowed(
        own_id,
        &ChromeCommand::ExtStorageSet {
            ext_id: own_id.to_string(),
            items: HashMap::new()
        }
    ));
    assert!(is_ext_popup_command_allowed(
        own_id,
        &ChromeCommand::NewTab {
            url: Some("about:addons".to_string()),
            group_id: None,
            active: true
        }
    ));

    // Reject cross-extension IDs, non-addons internal tabs, and privileged commands
    assert!(!is_ext_popup_command_allowed(
        own_id,
        &ChromeCommand::OpenExtensionOptions {
            ext_id: "other@ext".to_string()
        }
    ));
    assert!(!is_ext_popup_command_allowed(
        own_id,
        &ChromeCommand::ToggleExtension {
            id: "other@ext".to_string(),
            enabled: false
        }
    ));
    assert!(!is_ext_popup_command_allowed(
        own_id,
        &ChromeCommand::NewTab {
            url: Some("about:settings".to_string()),
            group_id: None,
            active: true
        }
    ));
    assert!(!is_ext_popup_command_allowed(
        own_id,
        &ChromeCommand::RemoveExtension {
            id: own_id.to_string()
        }
    ));
}
