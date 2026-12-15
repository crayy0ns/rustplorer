pub mod download_manager;
pub mod events;
pub mod protocol;
pub mod webview_host;
pub mod window;

use crate::browser::download_manager::{
    merge_download_records, open_downloaded_file, show_downloaded_in_folder, DownloadManager,
};
use crate::browser::events::AppEvent;
use crate::browser::protocol::{extension_asset_url, protocol_to_display_about};
use crate::browser::webview_host::{locked_startup_engine_flags, ContextPool, NavPolicy};
use crate::browser::window::BrowserWindow;
use crate::config::paths::AppPaths;
use crate::config::{AppConfig, TabLayout, ThemeMode};
use crate::core::adblock::{strip_tracking_params, AdBlocker};
use crate::core::extensions::{
    build_extension_injection_script, build_extension_page_init_script,
    build_extension_popup_init_script, download_amo_xpi, install_xpi_bytes, search_amo_addons,
    ExtensionInfo, ExtensionPopupContext, ExtensionRecord, ExtensionToolbarItem,
    WebExtensionManifest,
};
use crate::core::memory::{measure_browser_memory, trim_browser_memory};
use crate::core::omnibox::{autocomplete, parse_input, OmniboxResolution};
use crate::core::privacy_check::{
    compute_privacy_report, probe_doh_endpoint, resolve_doh_url, DnsProbeResult,
};
use crate::core::screenshot::{
    capture_viewport_rgba, copy_rgba_to_clipboard, save_png_to_dir, CaptureRegion, ScreenshotResult,
};
use crate::core::shortcuts::{ShortcutAction, ShortcutMap};
use crate::core::tabs::sanitize_favicon;
use crate::error::Result;
use crate::ipc::internal_pages::handle_internal_command;
use crate::ipc::{
    is_addons_tab_url, is_command_allowed_from_content, is_ext_popup_command_allowed,
    is_extension_origin, is_internal_about_origin, is_safe_web_link_url, ChromeCommand, HostEvent,
};
use crate::storage::bookmarks::Bookmark;
use crate::storage::history::ClearTimeRange;
use crate::storage::session::{SessionGroupRecord, SessionTabRecord};
use crate::storage::{StorageHandle, StorageService};
use chrono::Utc;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use tao::event::{ElementState, Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::keyboard::ModifiersState;
use tao::window::WindowId;
use tracing::{info, warn};
use url::Url;
use wry::PageLoadEvent;

/// Launches the Rustplorer desktop browser event loop.
pub fn run_browser() -> Result<()> {
    let paths = AppPaths::resolve();
    paths.ensure_dirs()?;

    let initial_config = AppConfig::load_or_default(&paths.config_file).unwrap_or_else(|e| {
        warn!("Using default config due to load error: {e}");
        AppConfig::default()
    });

    let mut adblock = AdBlocker::new();
    adblock.load_custom_filters(&paths.filters_dir);
    let adblock = Arc::new(adblock);

    let storage_handle = StorageService::start(paths.database_file.clone())?;
    let storage = storage_handle.service.clone();

    let whitelisted_hosts: HashSet<String> = storage
        .list_whitelisted_hosts()
        .unwrap_or_default()
        .into_iter()
        .collect();
    let https_exceptions: HashSet<String> = storage
        .list_https_exceptions()
        .unwrap_or_default()
        .into_iter()
        .collect();

    locked_startup_engine_flags(&initial_config.privacy);

    let nav_policy = Arc::new(RwLock::new(NavPolicy {
        adblock: adblock.clone(),
        adblock_enabled: initial_config.privacy.adblock_enabled,
        https_only: initial_config.privacy.https_only,
        block_webrtc_ip_leak: initial_config.privacy.block_webrtc_ip_leak,
        fingerprint_protection: initial_config.privacy.fingerprint_protection,
        do_not_track: initial_config.privacy.do_not_track,
        whitelisted_hosts,
        https_exceptions,
        downloads_dir: PathBuf::from(&initial_config.downloads.directory),
        authorized_internal_navs: HashMap::new(),
    }));

    let user_chrome_css = Arc::new(paths.read_user_chrome_css());
    let user_content_css = paths.read_user_content_css();

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .max_blocking_threads(2)
        .thread_stack_size(512 * 1024)
        .enable_all()
        .build()
        .map_err(crate::error::BrowserError::Io)?;

    let event_loop: EventLoop<AppEvent> = EventLoopBuilder::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let proxy_dl = proxy.clone();
    let downloads = DownloadManager::new(
        storage.clone(),
        runtime.handle().clone(),
        Arc::new(move || {
            let _ = proxy_dl.send_event(AppEvent::DownloadsUpdated);
        }),
    );

    let all_bookmarks = storage.list_bookmarks(None, None).unwrap_or_default();
    let cached_toolbar_bookmarks: Vec<Bookmark> = all_bookmarks
        .iter()
        .filter(|b| b.folder == "Bookmarks Toolbar")
        .cloned()
        .collect();
    let cached_bookmarked_urls: HashSet<String> =
        all_bookmarks.into_iter().map(|b| b.url).collect();

    let extensions = storage.list_extensions().unwrap_or_default();
    let ext_storage = storage.list_all_ext_storage().unwrap_or_default();
    let http_client = reqwest::Client::builder()
        .user_agent("Rustplorer/0.1 (Firefox-compatible WebExtension Host)")
        .timeout(Duration::from_secs(30))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let shortcut_map = Arc::new(RwLock::new(ShortcutMap::from_config(&initial_config.shortcuts)));
    let config = Arc::new(RwLock::new(initial_config));
    let mut app = BrowserApp {
        paths,
        config,
        nav_policy,
        storage,
        storage_handle: Some(storage_handle),
        downloads,
        windows: HashMap::new(),
        modifiers: HashMap::new(),
        shortcut_map,
        cached_toolbar_bookmarks,
        cached_bookmarked_urls,
        bookmarks_version: 1,
        last_session_hash: None,
        last_adblock_sync: HashMap::new(),
        last_shortcut: None,
        should_exit: false,
        user_chrome_css,
        user_content_css,
        proxy: proxy.clone(),
        runtime,
        extensions,
        ext_storage,
        http_client,
    };

    // Check crash recovery & restore session on startup
    app.startup_restore(&event_loop)?;

    // Measure initial browser memory off the UI thread so first paint is never blocked
    let proxy_mem = proxy.clone();
    std::thread::spawn(move || {
        let stats = measure_browser_memory();
        let _ = proxy_mem.send_event(AppEvent::MemoryStatsUpdated {
            total_mb: stats.total_mb,
            process_count: stats.process_count,
        });
    });

    // Spawn 20s background hibernation, RAM trim, & session checkpoint ticker
    let proxy_tick = proxy.clone();
    std::thread::Builder::new()
        .name("rustplorer-ticker".to_string())
        .spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_secs(20));
            if proxy_tick.send_event(AppEvent::HibernationTick).is_err() {
                break;
            }
        })
        .map_err(crate::error::BrowserError::Io)?;

    event_loop.run(move |event, target, control_flow| {
        *control_flow = ControlFlow::Wait;
        app.handle_event(event, target, control_flow);
    });
}

struct BrowserApp {
    paths: AppPaths,
    config: Arc<RwLock<AppConfig>>,
    nav_policy: Arc<RwLock<NavPolicy>>,
    storage: StorageService,
    storage_handle: Option<StorageHandle>,
    downloads: DownloadManager,
    windows: HashMap<WindowId, BrowserWindow>,
    modifiers: HashMap<WindowId, ModifiersState>,
    shortcut_map: Arc<RwLock<ShortcutMap>>,
    cached_toolbar_bookmarks: Vec<Bookmark>,
    cached_bookmarked_urls: HashSet<String>,
    bookmarks_version: u64,
    last_session_hash: Option<u64>,
    last_adblock_sync: HashMap<WindowId, Instant>,
    last_shortcut: Option<(ShortcutAction, Instant)>,
    should_exit: bool,
    user_chrome_css: Arc<String>,
    user_content_css: String,
    proxy: EventLoopProxy<AppEvent>,
    runtime: tokio::runtime::Runtime,
    extensions: Vec<ExtensionRecord>,
    ext_storage: HashMap<String, HashMap<String, serde_json::Value>>,
    http_client: reqwest::Client,
}

impl BrowserApp {
    fn extension_toolbar_items(&self) -> Vec<ExtensionToolbarItem> {
        self.extensions
            .iter()
            .filter(|e| e.enabled)
            .map(|e| {
                let icon_url = e
                    .icon_path
                    .as_deref()
                    .map(|p| extension_asset_url(&e.id, p));
                ExtensionToolbarItem {
                    id: e.id.clone(),
                    name: e.name.clone(),
                    title: e.name.clone(),
                    icon_url,
                    has_popup: e.popup_path.is_some(),
                    has_options: e.options_path.is_some(),
                    compat_status: e.compat_status.clone(),
                }
            })
            .collect()
    }

    fn extension_infos(&self) -> Vec<ExtensionInfo> {
        self.extensions
            .iter()
            .map(|e| {
                let permissions = serde_json::from_str::<WebExtensionManifest>(
                    e.manifest_json.trim_start_matches('\u{feff}'),
                )
                .map(|m| {
                    let mut perms = m.permissions;
                    perms.extend(m.host_permissions);
                    perms
                })
                .unwrap_or_default();
                let icon_url = e
                    .icon_path
                    .as_deref()
                    .map(|p| extension_asset_url(&e.id, p));
                ExtensionInfo {
                    id: e.id.clone(),
                    name: e.name.clone(),
                    version: e.version.clone(),
                    description: e.description.clone(),
                    enabled: e.enabled,
                    source_url: e.source_url.clone(),
                    popup_path: e.popup_path.clone(),
                    options_path: e.options_path.clone(),
                    icon_url,
                    permissions,
                    compat_status: e.compat_status.clone(),
                    compat_notes: e.compat_notes.clone(),
                    installed_at: e.installed_at,
                }
            })
            .collect()
    }

    fn sync_extensions_to_windows(&mut self) {
        let items = self.extension_toolbar_items();
        let wids: Vec<WindowId> = self.windows.keys().copied().collect();
        for wid in wids {
            if let Some(win) = self.windows.get_mut(&wid) {
                win.cached_extensions = items.clone();
            }
            self.sync_window(wid);
        }
    }

    fn privacy_stats(&self, window_id: WindowId) -> (usize, usize) {
        let adblock_rules = self
            .nav_policy
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .adblock
            .rule_count();
        let blocked_session_total = self
            .windows
            .get(&window_id)
            .map(|w| w.tabs.tabs.iter().map(|t| t.blocked_count as usize).sum())
            .unwrap_or(0);
        (adblock_rules, blocked_session_total)
    }

    fn startup_restore(&mut self, target: &EventLoopWindowTarget<AppEvent>) -> Result<()> {
        let session = self.storage.load_session().unwrap_or_default();
        // Mark session as active (unclean until graceful exit)
        let _ = self.storage.set_clean_exit(false);

        let should_restore = {
            let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
            (cfg.general.restore_session || session.was_unclean_exit) && !session.tabs.is_empty()
        };

        let ctx_pool = ContextPool::new(
            self.paths.default_profile_dir.clone(),
            self.paths.containers_dir.clone(),
            self.paths.extensions_dir.clone(),
        );
        let mut win = BrowserWindow::create(
            target,
            false,
            ctx_pool,
            self.config.clone(),
            self.user_chrome_css.clone(),
            self.shortcut_map.clone(),
            self.proxy.clone(),
        )?;

        if should_restore {
            if session.was_unclean_exit {
                info!("Recovering previous session after unexpected exit");
            }
            for grp in session.groups {
                win.tabs.upsert_group(grp.id, grp.name, grp.color);
            }
            let lazy_pinned = self
                .config
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .tabs
                .lazy_restore_pinned;
            let mut active_tab_id = None;
            for t in session.tabs {
                let tid = win.tabs.open_tab(t.url.clone(), t.group_id.clone(), t.active);
                if let Some(tab) = win.tabs.get_tab_mut(&tid) {
                    tab.title = if t.title.is_empty() { t.url.clone() } else { t.title };
                    tab.favicon = t.favicon;
                    tab.is_pinned = t.pinned;
                    let sleeping = !t.active && (lazy_pinned || !t.pinned);
                    tab.is_sleeping = sleeping;
                    if sleeping {
                        tab.is_loading = false;
                    }
                }
                if t.active {
                    active_tab_id = Some(tid);
                }
            }
            win.tabs.enforce_pinned_prefix();
            if let Some(aid) = active_tab_id.or_else(|| win.tabs.tabs.first().map(|t| t.id.clone())) {
                let _ = win.activate_tab(
                    &aid,
                    self.config.clone(),
                    self.nav_policy.clone(),
                    &self.user_content_css,
                    self.proxy.clone(),
                );
            }
            if !lazy_pinned {
                let pinned_ids: Vec<String> = win
                    .tabs
                    .tabs
                    .iter()
                    .filter(|t| t.is_pinned)
                    .map(|t| t.id.clone())
                    .collect();
                for pid in pinned_ids {
                    if !win.tab_webviews.contains_key(&pid) {
                        if let Some(tab) = win.tabs.get_tab(&pid).cloned() {
                            let cfg = self.config.read().unwrap_or_else(|e| e.into_inner()).clone();
                            let bounds = win.content_bounds(&cfg);
                            if let Ok(wv) = crate::browser::webview_host::build_tab_webview(
                                &win.window,
                                win.id,
                                &tab.id,
                                &tab.url,
                                tab.group_id.as_deref(),
                                false,
                                tab.is_muted,
                                bounds,
                                win.tabs.active_tab_id.as_deref() == Some(&tab.id),
                                &mut win.ctx_pool,
                                self.config.clone(),
                                self.nav_policy.clone(),
                                &self.user_content_css,
                                self.shortcut_map.clone(),
                                win.has_dismissable_overlay.clone(),
                                self.proxy.clone(),
                            ) {
                                let is_active = win.tabs.active_tab_id.as_deref() == Some(&tab.id);
                                let _ = wv.zoom(tab.zoom_level);
                                crate::browser::webview_host::set_webview_low_memory(&wv, !is_active);
                                win.tab_webviews.insert(tab.id, wv);
                            }
                        }
                    }
                }
            }
        } else {
            let home = {
                let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                cfg.general.home_page.clone()
            };
            win.open_new_tab(
                home,
                None,
                true,
                self.config.clone(),
                self.nav_policy.clone(),
                &self.user_content_css,
                self.proxy.clone(),
            )?;
        }

        let wid = win.id;
        win.cached_extensions = self.extension_toolbar_items();
        self.windows.insert(wid, win);
        self.refresh_bookmarks_cache(wid);
        Ok(())
    }

    fn open_new_window(&mut self, target: &EventLoopWindowTarget<AppEvent>, is_private: bool) {
        let pool = if is_private {
            match ContextPool::new_private(self.paths.extensions_dir.clone()) {
                Ok(p) => p,
                Err(e) => {
                    warn!("Failed to create private temp profile: {e}");
                    return;
                }
            }
        } else {
            ContextPool::new(
                self.paths.default_profile_dir.clone(),
                self.paths.containers_dir.clone(),
                self.paths.extensions_dir.clone(),
            )
        };

        match BrowserWindow::create(
            target,
            is_private,
            pool,
            self.config.clone(),
            self.user_chrome_css.clone(),
            self.shortcut_map.clone(),
            self.proxy.clone(),
        ) {
            Ok(mut win) => {
                let home = {
                    let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                    cfg.general.home_page.clone()
                };
                let _ = win.open_new_tab(
                    home,
                    None,
                    true,
                    self.config.clone(),
                    self.nav_policy.clone(),
                    &self.user_content_css,
                    self.proxy.clone(),
                );
                let wid = win.id;
                win.cached_extensions = self.extension_toolbar_items();
                self.windows.insert(wid, win);
                self.refresh_bookmarks_cache(wid);
            }
            Err(e) => warn!("Failed to create window: {e}"),
        }
    }

    fn handle_event(
        &mut self,
        event: Event<AppEvent>,
        target: &EventLoopWindowTarget<AppEvent>,
        control_flow: &mut ControlFlow,
    ) {
        match event {
            Event::WindowEvent {
                window_id,
                event: win_event,
                ..
            } => match win_event {
                WindowEvent::CloseRequested => {
                    let mut closed_popup = false;
                    for win in self.windows.values_mut() {
                        if win.is_menu_popup_id(window_id) {
                            win.close_menu_popup();
                            closed_popup = true;
                            break;
                        }
                        if win.is_omnibox_popup_id(window_id) {
                            win.hide_omnibox_popup();
                            closed_popup = true;
                            break;
                        }
                    }
                    if !closed_popup {
                        self.close_window(window_id);
                    }
                }
                WindowEvent::Focused(focused) => {
                    if !focused {
                        for win in self.windows.values_mut() {
                            if win.is_menu_popup_id(window_id) && !win.menu_popup_within_grace() {
                                win.close_menu_popup_from_blur();
                                break;
                            }
                        }
                        if let Some(win) = self.windows.get_mut(&window_id) {
                            win.hide_omnibox_popup();
                            let _ = win.chrome_webview.evaluate_script(
                                "window.__rpBlurOmnibox && window.__rpBlurOmnibox();",
                            );
                            let moved_to_menu = win
                                .menu_popup
                                .as_ref()
                                .is_some_and(|(mw, _)| mw.is_focused());
                            if !moved_to_menu && !window::is_browser_window_active(&win.window) {
                                win.close_menu_popup_from_blur();
                            }
                        }
                    } else if let Some(win) = self.windows.get_mut(&window_id) {
                        if !win.menu_popup_within_grace() {
                            win.close_menu_popup_from_blur();
                        }
                    }
                }
                WindowEvent::Moved(_) => {
                    if let Some(win) = self.windows.get_mut(&window_id) {
                        win.hide_omnibox_popup();
                    }
                }
                WindowEvent::Resized(size) => {
                    let minimized = size.width == 0 || size.height == 0;
                    let mut entered_minimized = false;
                    let mut need_sync = false;
                    if let Some(win) = self.windows.get_mut(&window_id) {
                        win.hide_omnibox_popup();
                        if win.menu_popup.is_some() {
                            win.close_menu_popup();
                        }
                        let was_minimized = win.is_minimized;
                        if minimized != was_minimized {
                            win.set_window_minimized_memory(minimized);
                            entered_minimized = minimized;
                        }
                        if !minimized {
                            let is_max = win.window.is_maximized();
                            let max_changed = is_max != win.last_maximized;
                            win.last_maximized = is_max;
                            let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                            win.relayout(&cfg);
                            need_sync = was_minimized || max_changed;
                        }
                    }
                    if entered_minimized {
                        let proxy = self.proxy.clone();
                        std::thread::spawn(move || {
                            let stats = trim_browser_memory();
                            let _ = proxy.send_event(AppEvent::MemoryStatsUpdated {
                                total_mb: stats.total_mb,
                                process_count: stats.process_count,
                            });
                        });
                    } else if need_sync {
                        self.sync_window(window_id);
                    }
                }
                WindowEvent::ScaleFactorChanged { .. } => {
                    if let Some(win) = self.windows.get_mut(&window_id) {
                        win.last_chrome_size = None;
                        win.tab_view_states.clear();
                        let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                        win.relayout(&cfg);
                    }
                    self.sync_window(window_id);
                }
                WindowEvent::ModifiersChanged(mods) => {
                    self.modifiers.insert(window_id, mods);
                }
                WindowEvent::KeyboardInput { event: key_ev, .. }
                    if key_ev.state == ElementState::Pressed && !key_ev.repeat =>
                {
                    let mods = self.modifiers.get(&window_id).copied().unwrap_or_default();
                    if key_ev.physical_key == tao::keyboard::KeyCode::Escape
                        && !mods.control_key()
                        && !mods.shift_key()
                        && !mods.alt_key()
                        && !mods.super_key()
                    {
                        if let Some(win) = self.windows.get(&window_id) {
                            if win.overlay.modal_open || win.overlay.find_bar_open {
                                let _ = win.chrome_webview.evaluate_script(
                                    "window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));",
                                );
                                return;
                            }
                        }
                    }
                    let matched = self
                        .shortcut_map
                        .read()
                        .unwrap_or_else(|e| e.into_inner())
                        .match_tao(mods, key_ev.physical_key);
                    if let Some(action) = matched {
                        self.execute_shortcut(window_id, action, target);
                    }
                }
                _ => {}
            },
            Event::UserEvent(app_ev) => {
                self.handle_app_event(app_ev, target);
            }
            _ => {}
        }
        if self.should_exit {
            *control_flow = ControlFlow::Exit;
        }
    }

    fn close_window(&mut self, window_id: WindowId) {
        let is_last_non_private = self
            .windows
            .get(&window_id)
            .map(|w| !w.is_private)
            .unwrap_or(false)
            && self.windows.values().filter(|w| !w.is_private).count() <= 1;
        if is_last_non_private {
            self.persist_session();
        }
        if let Some(win) = self.windows.get_mut(&window_id) {
            win.destroy_all_popups();
        }
        self.windows.remove(&window_id);
        self.modifiers.remove(&window_id);
        self.last_adblock_sync.remove(&window_id);
        if self.windows.is_empty() {
            // Allow WebView2 child controllers to flush cookies/storage SQLite journals before exit
            std::thread::sleep(std::time::Duration::from_millis(280));
            self.shutdown_cleanly();
            self.should_exit = true;
        }
    }

    fn handle_app_event(
        &mut self,
        app_ev: AppEvent,
        target: &EventLoopWindowTarget<AppEvent>,
    ) {
        match app_ev {
            AppEvent::ChromeIpc { window_id, raw } => {
                match serde_json::from_str::<ChromeCommand>(&raw) {
                    Ok(cmd) => self.handle_chrome_command(window_id, None, cmd, target),
                    Err(e) => warn!("Invalid chrome IPC payload: {e} ({raw})"),
                }
            }
            AppEvent::ContentIpc {
                window_id,
                tab_id,
                origin_url,
                raw,
            } => match serde_json::from_str::<ChromeCommand>(&raw) {
                Ok(cmd) => {
                    let tab_url = self
                        .windows
                        .get(&window_id)
                        .and_then(|w| w.tabs.get_tab(&tab_id))
                        .map(|t| t.url.clone())
                        .unwrap_or_default();
                    let is_internal = is_internal_about_origin(&origin_url, &tab_url);
                    if let Some(popup_ext_id) = tab_id.strip_prefix("ext-popup:") {
                        if !is_ext_popup_command_allowed(popup_ext_id, &cmd) {
                            warn!(
                                "Blocked unauthorized IPC from extension popup {}: {:?}",
                                popup_ext_id, cmd
                            );
                            return;
                        }
                        let should_close_popup = matches!(
                            cmd,
                            ChromeCommand::CloseAppMenu
                                | ChromeCommand::OpenExtensionOptions { .. }
                                | ChromeCommand::ToggleExtension { .. }
                                | ChromeCommand::ToggleSiteShield { .. }
                                | ChromeCommand::NewTab { .. }
                                | ChromeCommand::OpenLinkInTab { .. }
                        );
                        self.handle_chrome_command(window_id, Some(tab_id), cmd, target);
                        if should_close_popup {
                            if let Some(win) = self.windows.get_mut(&window_id) {
                                win.close_menu_popup();
                            }
                        }
                        return;
                    }
                    let is_ext_origin = is_extension_origin(&origin_url, &tab_url);
                    let allowed_from_ext = is_ext_origin
                        && matches!(
                            cmd,
                            ChromeCommand::OpenExtensionOptions { .. }
                                | ChromeCommand::ExtStorageSet { .. }
                                | ChromeCommand::ExtStorageRemove { .. }
                                | ChromeCommand::ExtStorageClear { .. }
                                | ChromeCommand::OpenLinkInTab { .. }
                        );
                    if !is_command_allowed_from_content(&cmd, is_internal) && !allowed_from_ext {
                        warn!(
                            "Blocked privileged IPC command from content tab {} (origin={}, url={}): {:?}",
                            tab_id, origin_url, tab_url, cmd
                        );
                        return;
                    }
                    let is_ext_mgmt = matches!(
                        cmd,
                        ChromeCommand::ListExtensions
                            | ChromeCommand::InstallXpiFile
                            | ChromeCommand::InstallAmoAddon { .. }
                            | ChromeCommand::SearchAmoAddons { .. }
                            | ChromeCommand::ToggleExtension { .. }
                            | ChromeCommand::RemoveExtension { .. }
                            | ChromeCommand::OpenExtensionPopup { .. }
                            | ChromeCommand::OpenExtensionOptions { .. }
                    );
                    if is_ext_mgmt
                        && !is_addons_tab_url(&tab_url)
                        && !(is_ext_origin
                            && matches!(cmd, ChromeCommand::OpenExtensionOptions { .. }))
                    {
                        warn!(
                            "Blocked extension management IPC from non-addons tab {} (url={})",
                            tab_id, tab_url
                        );
                        return;
                    }
                    self.handle_chrome_command(window_id, Some(tab_id), cmd, target);
                }
                Err(e) => warn!("Invalid content IPC payload: {e}"),
            },
            AppEvent::TitleChanged {
                window_id,
                tab_id,
                title,
            } => {
                let mut url_for_hist = None;
                let mut favicon_for_hist = String::new();
                let mut skip_hist = false;
                if let Some(win) = self.windows.get_mut(&window_id) {
                    skip_hist = win.is_private;
                    if let Some(tab) = win.tabs.get_tab_mut(&tab_id) {
                        if tab.group_id.as_deref() == Some("goon_corner")
                            || tab.url.starts_with("about:goon")
                        {
                            skip_hist = true;
                        }
                        if !title.trim().is_empty() {
                            tab.title = title.clone();
                            url_for_hist = Some(tab.url.clone());
                            favicon_for_hist = tab.favicon.clone();
                            if let Some(entry) = tab.history_stack.get_mut(tab.history_index) {
                                entry.title = title.clone();
                            }
                        }
                    }
                }
                if !skip_hist {
                    if let Some(u) = url_for_hist {
                        self.storage
                            .update_history_meta_fire_and_forget(u, title, favicon_for_hist);
                    }
                }
                self.sync_window(window_id);
            }
            AppEvent::PageLoad {
                window_id,
                tab_id,
                event,
                url,
            } => {
                let display_url = protocol_to_display_about(&url);
                let is_finished = matches!(event, PageLoadEvent::Finished);
                let mut host_to_restore = None;
                let mut record_visit: Option<(String, String, String)> = None;
                let mut is_active_or_split = false;
                let mut url_changed = false;

                if let Some(win) = self.windows.get_mut(&window_id) {
                    is_active_or_split = win.tabs.active_tab_id.as_deref() == Some(tab_id.as_str())
                        || win.split_tab_id.as_deref() == Some(tab_id.as_str());
                    if let Some(tab) = win.tabs.get_tab_mut(&tab_id) {
                        tab.is_loading = !is_finished;
                        if display_url != tab.url
                            && !display_url.is_empty()
                            && !(display_url == "about:blank" && tab.url != "about:blank")
                        {
                            url_changed = true;
                            tab.url = display_url.clone();
                            tab.is_https = display_url.starts_with("https://")
                                || display_url.starts_with("about:")
                                || display_url.starts_with("rustplorer://");
                            tab.is_reader_mode = display_url.starts_with("about:reader");
                            if tab.is_history_nav {
                                if let Some(entry) = tab.history_stack.get_mut(tab.history_index) {
                                    entry.url = display_url.clone();
                                }
                                tab.is_history_nav = false;
                            } else {
                                tab.push_navigation(&display_url, &tab.title.clone());
                            }
                        } else if is_finished {
                            tab.is_history_nav = false;
                        }
                        let is_goon = tab.group_id.as_deref() == Some("goon_corner")
                            || tab.url.starts_with("about:goon");
                        if is_finished {
                            if !win.is_private && !is_goon {
                                record_visit = Some((
                                    tab.url.clone(),
                                    tab.title.clone(),
                                    tab.favicon.clone(),
                                ));
                            }
                            if let Ok(parsed) = Url::parse(&tab.url) {
                                if let Some(h) = parsed.host_str() {
                                    host_to_restore = Some(h.to_ascii_lowercase());
                                }
                            }
                        }
                    }
                }

                if let Some((u, t, f)) = record_visit {
                    self.storage.record_history_fire_and_forget(u, t, f);
                }

                if let Some(host) = host_to_restore {
                    let proxy = self.proxy.clone();
                    let tid_zoom = tab_id.clone();
                    self.storage.spawn_query(
                        move |svc| svc.get_site_permissions(host),
                        move |res| {
                            if let Ok(perms) = res {
                                let _ = proxy.send_event(AppEvent::ApplyTabZoom {
                                    window_id,
                                    tab_id: tid_zoom,
                                    zoom_level: perms.zoom_level,
                                    force_dark: perms.force_dark,
                                });
                            }
                        },
                    );
                }

                if url_changed {
                    if !display_url.starts_with("about:reader") {
                        if let Some(win) = self.windows.get_mut(&window_id) {
                            win.reader_store.clear_request(&tab_id);
                        }
                    }
                    self.refresh_bookmarks_cache(window_id);
                }
                if is_finished {
                    if display_url != "about:blank" {
                        self.clear_tab_nav_auth(&tab_id);
                    }
                    let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                    if let Some(win) = self.windows.get_mut(&window_id) {
                        win.mark_tab_first_paint_ready(&tab_id, &cfg);
                        if let Some(wv) = win.tab_webviews.get(&tab_id) {
                            if let Some(script) = build_extension_injection_script(
                                &self.extensions,
                                &self.ext_storage,
                                &display_url,
                            ) {
                                let _ = wv.evaluate_script(&script);
                            } else if let Some(rest) =
                                display_url.strip_prefix("rustplorer://ext/")
                            {
                                if let Some((ext_id, _)) = rest.split_once('/') {
                                    if let Some(ext) =
                                        self.extensions.iter().find(|e| e.id == ext_id)
                                    {
                                        let empty = HashMap::new();
                                        let st = self.ext_storage.get(&ext.id).unwrap_or(&empty);
                                        let init_js = build_extension_page_init_script(ext, st);
                                        let _ = wv.evaluate_script(&init_js);
                                    }
                                }
                            }
                        }
                    }
                }
                if is_active_or_split || url_changed || is_finished {
                    self.sync_window(window_id);
                }
            }
            AppEvent::NewWindowReq { window_id, url } => {
                let is_internal = self
                    .windows
                    .get(&window_id)
                    .and_then(|w| w.tabs.active_tab())
                    .map(|t| {
                        let low = t.url.to_ascii_lowercase();
                        low.starts_with("about:") || low.starts_with("rustplorer://about/")
                    })
                    .unwrap_or(false);
                if !is_safe_web_link_url(&url, is_internal) {
                    warn!("Blocked unsafe NewWindowReq URL: {url}");
                    return;
                }
                let clean_url = protocol_to_display_about(&strip_tracking_params(&url));
                if let Some(win) = self.windows.get_mut(&window_id) {
                    let active_group = win.tabs.active_tab().and_then(|t| t.group_id.clone());
                    let _ = win.open_new_tab(
                        clean_url,
                        active_group,
                        true,
                        self.config.clone(),
                        self.nav_policy.clone(),
                        &self.user_content_css,
                        self.proxy.clone(),
                    );
                }
                self.sync_window(window_id);
            }
            AppEvent::DownloadStarted {
                window_id,
                url,
                path,
            } => {
                let is_priv = self
                    .windows
                    .get(&window_id)
                    .map(|w| w.is_private)
                    .unwrap_or(false);
                self.downloads.register_webview_download(url, path, is_priv);
                if let Some(win) = self.windows.get(&window_id) {
                    win.push_host_event(
                        None,
                        &HostEvent::Toast {
                            message: "Download started".into(),
                            kind: "info".into(),
                        },
                    );
                }
                self.sync_window(window_id);
            }
            AppEvent::DownloadCompleted {
                window_id,
                url,
                path,
                succeeded,
            } => {
                self.downloads
                    .complete_webview_download(&url, path, succeeded);
                if let Some(win) = self.windows.get(&window_id) {
                    let msg = if succeeded {
                        "Download completed"
                    } else {
                        "Download failed"
                    };
                    win.push_host_event(
                        None,
                        &HostEvent::Toast {
                            message: msg.into(),
                            kind: if succeeded { "success" } else { "error" }.into(),
                        },
                    );
                }
                self.sync_window(window_id);
            }
            AppEvent::DownloadsUpdated => {
                self.downloads.prune_finished();
                let active_count = self.downloads.active_count();
                let wids: Vec<WindowId> = self.windows.keys().copied().collect();
                for &wid in &wids {
                    let count_changed = self
                        .windows
                        .get(&wid)
                        .is_some_and(|w| w.last_synced_downloads_count != active_count);
                    if count_changed {
                        self.sync_window(wid);
                    }
                }
                let download_page_wids: Vec<WindowId> = self
                    .windows
                    .iter()
                    .filter(|(_, w)| {
                        w.tabs.tabs.iter().any(|t| {
                            !t.is_sleeping
                                && (t.url.starts_with("about:downloads")
                                    || t.url.starts_with("rustplorer://about/downloads"))
                        })
                    })
                    .map(|(&wid, _)| wid)
                    .collect();
                if !download_page_wids.is_empty() {
                    let active_snap = self.downloads.active_records_snapshot();
                    let proxy = self.proxy.clone();
                    self.storage.spawn_query(
                        |svc| svc.list_downloads(),
                        move |res| {
                            if let Ok(persisted) = res {
                                let merged = merge_download_records(persisted, active_snap);
                                for wid in download_page_wids {
                                    let _ = proxy.send_event(AppEvent::PushHostEvent {
                                        window_id: wid,
                                        tab_id: None,
                                        event: Box::new(HostEvent::DownloadsData {
                                            downloads: merged.clone(),
                                        }),
                                    });
                                }
                            }
                        },
                    );
                }
            }
            AppEvent::PushHostEvent {
                window_id,
                tab_id,
                event,
            } => {
                let is_config_update = matches!(*event, HostEvent::ConfigData { .. });
                if let Some(win) = self.windows.get_mut(&window_id) {
                    if let HostEvent::ConfigData { ref config } = *event {
                        // Sync AppConfig, ShortcutMap & NavPolicy if saved from internal page
                        let mut cfg_guard = self.config.write().unwrap_or_else(|e| e.into_inner());
                        *cfg_guard = config.clone();
                        *self.shortcut_map.write().unwrap_or_else(|e| e.into_inner()) =
                            ShortcutMap::from_config(&config.shortcuts);
                        let mut pol = self.nav_policy.write().unwrap_or_else(|e| e.into_inner());
                        pol.adblock_enabled = config.privacy.adblock_enabled;
                        pol.https_only = config.privacy.https_only;
                        pol.block_webrtc_ip_leak = config.privacy.block_webrtc_ip_leak;
                        pol.fingerprint_protection = config.privacy.fingerprint_protection;
                        pol.do_not_track = config.privacy.do_not_track;
                        pol.downloads_dir = PathBuf::from(&config.downloads.directory);
                        win.sync_webview_theme_backgrounds(config.appearance.theme);
                        win.relayout(config);
                    }
                    if let HostEvent::Toast { ref kind, .. } = *event {
                        if kind == "noop" {
                            return;
                        }
                    }
                    if matches!(
                        *event,
                        HostEvent::FocusOmnibox
                            | HostEvent::OpenCommandPalette
                            | HostEvent::OpenFindBar
                            | HostEvent::OpenQuickTabSearch
                            | HostEvent::OpenBookmarkPopover
                            | HostEvent::OpenModal { .. }
                    ) {
                        win.focus_chrome();
                    }
                    win.push_host_event(tab_id.as_deref(), &event);
                }
                if is_config_update {
                    let wids: Vec<WindowId> = self.windows.keys().copied().collect();
                    for &wid in &wids {
                        self.sync_window(wid);
                    }
                }
            }
            AppEvent::HibernationTick => {
                let (enabled, timeout_mins, aggressive_trim) = {
                    let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                    (
                        cfg.tabs.sleep_enabled,
                        cfg.tabs.sleep_timeout_minutes,
                        cfg.tabs.aggressive_ram_trim,
                    )
                };
                if enabled {
                    let now = Utc::now();
                    let wids: Vec<WindowId> = self.windows.keys().copied().collect();
                    for wid in wids {
                        let slept_any = if let Some(win) = self.windows.get_mut(&wid) {
                            let candidates = win.tabs.hibernation_candidates(timeout_mins, now);
                            if candidates.is_empty() {
                                false
                            } else {
                                for cid in candidates {
                                    win.sleep_tab(&cid);
                                }
                                true
                            }
                        } else {
                            false
                        };
                        if slept_any {
                            self.sync_window(wid);
                        }
                    }
                }
                self.storage.shrink_memory_fire_and_forget();
                self.persist_session_if_dirty_async();
                let proxy = self.proxy.clone();
                self.runtime.spawn_blocking(move || {
                    let stats = if aggressive_trim {
                        trim_browser_memory()
                    } else {
                        measure_browser_memory()
                    };
                    let _ = proxy.send_event(AppEvent::MemoryStatsUpdated {
                        total_mb: stats.total_mb,
                        process_count: stats.process_count,
                    });
                });
            }
            AppEvent::PageFullscreen { window_id, active } => {
                let cfg = self.config.read().unwrap_or_else(|e| e.into_inner()).clone();
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.set_page_fullscreen(active, &cfg);
                }
                self.sync_window(window_id);
            }
            AppEvent::MemoryStatsUpdated {
                total_mb,
                process_count,
            } => {
                let wids: Vec<WindowId> = self.windows.keys().copied().collect();
                for wid in wids {
                    let changed = if let Some(win) = self.windows.get_mut(&wid) {
                        let diff =
                            win.live_ram_mb != total_mb || win.live_process_count != process_count;
                        win.live_ram_mb = total_mb;
                        win.live_process_count = process_count;
                        diff
                    } else {
                        false
                    };
                    if changed {
                        self.sync_window(wid);
                    }
                }
            }
            AppEvent::HttpsBlocked {
                window_id,
                tab_id,
                target_url,
                host,
            } => {
                self.authorize_tab_nav(&tab_id, "about:https-warning");
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.reader_store.clear_request(&tab_id);
                    let encoded_url = url::form_urlencoded::byte_serialize(target_url.as_bytes())
                        .collect::<String>();
                    let encoded_host =
                        url::form_urlencoded::byte_serialize(host.as_bytes()).collect::<String>();
                    let warn_url =
                        format!("rustplorer://about/https-warning?url={encoded_url}&host={encoded_host}");
                    if let Some(wv) = win.tab_webviews.get(&tab_id) {
                        let _ = wv.load_url(&warn_url);
                    }
                    if let Some(tab) = win.tabs.get_tab_mut(&tab_id) {
                        tab.url = format!("about:https-warning?host={encoded_host}");
                        tab.is_https = false;
                        tab.is_loading = false;
                    }
                }
                self.sync_window(window_id);
            }
            AppEvent::AdBlocked { window_id, tab_id } => {
                let mut should_sync = false;
                if let Some(win) = self.windows.get_mut(&window_id) {
                    if let Some(tab) = win.tabs.get_tab_mut(&tab_id) {
                        tab.blocked_count += 1;
                    }
                    if win.tabs.active_tab_id.as_deref() == Some(tab_id.as_str()) {
                        let now = Instant::now();
                        let elapsed_ok = self
                            .last_adblock_sync
                            .get(&window_id)
                            .is_none_or(|t| now.duration_since(*t) >= Duration::from_millis(250));
                        if elapsed_ok {
                            self.last_adblock_sync.insert(window_id, now);
                            should_sync = true;
                        }
                    }
                }
                if should_sync {
                    self.sync_window(window_id);
                }
            }
            AppEvent::ApplyTabZoom {
                window_id,
                tab_id,
                zoom_level,
                force_dark,
            } => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    if let Some(tab) = win.tabs.get_tab_mut(&tab_id) {
                        tab.zoom_level = zoom_level;
                    }
                    if let Some(wv) = win.tab_webviews.get(&tab_id) {
                        let _ = wv.zoom(zoom_level);
                        let _ = wv.evaluate_script(&format!(
                            "window.__rpSetForceDark && window.__rpSetForceDark({force_dark});"
                        ));
                    }
                    if win.tabs.active_tab_id.as_deref() == Some(tab_id.as_str()) {
                        win.cached_active_force_dark = force_dark;
                    }
                }
                self.sync_window(window_id);
            }
            AppEvent::BookmarksReloaded {
                window_id,
                bookmarks,
                folders,
                push_to_page,
            } => {
                self.update_bookmarks_cache_from(&bookmarks);
                let wids: Vec<WindowId> = self.windows.keys().copied().collect();
                for wid in wids {
                    self.refresh_bookmarks_cache(wid);
                    self.sync_window(wid);
                }
                if push_to_page {
                    if let Some(win) = self.windows.get(&window_id) {
                        win.push_host_event(
                            None,
                            &HostEvent::BookmarksData { bookmarks, folders },
                        );
                    }
                }
            }
            AppEvent::RetryDownloadReady {
                window_id,
                id,
                url,
            } => {
                let dl_dir = PathBuf::from(
                    &self
                        .config
                        .read()
                        .unwrap_or_else(|e| e.into_inner())
                        .downloads
                        .directory,
                );
                let is_priv = self
                    .windows
                    .get(&window_id)
                    .map(|w| w.is_private)
                    .unwrap_or(false);
                self.downloads
                    .start_managed_download(url, dl_dir, Some(id), is_priv);
            }
            AppEvent::ShortcutTriggered { window_id, action } => {
                self.execute_shortcut(window_id, action, target);
            }
            AppEvent::DismissOverlays { window_id } => {
                if let Some(win) = self.windows.get(&window_id) {
                    if win.overlay.modal_open || win.overlay.find_bar_open {
                        let _ = win.chrome_webview.evaluate_script(
                            "window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));",
                        );
                    }
                }
            }
            AppEvent::PopupReady {
                window_id,
                popup_window_id,
            } => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.show_menu_popup(popup_window_id);
                }
            }
            AppEvent::RevealTabIfReady { window_id, tab_id } => {
                let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.mark_tab_first_paint_ready(&tab_id, &cfg);
                }
            }
            AppEvent::AmoSearchDone {
                window_id,
                tab_id,
                query,
                results,
                error,
            } => {
                if let Some(win) = self.windows.get(&window_id) {
                    win.push_host_event(
                        tab_id.as_deref(),
                        &HostEvent::AmoSearchResults {
                            query,
                            results,
                            error,
                        },
                    );
                }
            }
            AppEvent::XpiInstallDone {
                window_id,
                tab_id,
                result,
            } => match *result {
                Ok(ext) => {
                    let ext_name = ext.name.clone();
                    if let Err(e) = self.storage.upsert_extension(ext) {
                        warn!("Failed to persist installed extension: {e}");
                    }
                    self.extensions = self.storage.list_extensions().unwrap_or_default();
                    self.sync_extensions_to_windows();
                    let infos = self.extension_infos();
                    if let Some(win) = self.windows.get(&window_id) {
                        win.push_host_event(
                            tab_id.as_deref(),
                            &HostEvent::ExtensionsData { extensions: infos },
                        );
                        let msg = format!("Installed extension: {ext_name}");
                        win.push_host_event(
                            None,
                            &HostEvent::Toast {
                                message: msg.clone(),
                                kind: "success".into(),
                            },
                        );
                        if let Some(tid) = tab_id.as_deref() {
                            win.push_host_event(
                                Some(tid),
                                &HostEvent::Toast {
                                    message: msg,
                                    kind: "success".into(),
                                },
                            );
                        }
                    }
                }
                Err(err) => {
                    let infos = self.extension_infos();
                    if let Some(win) = self.windows.get(&window_id) {
                        let msg = format!("Extension install failed: {err}");
                        if let Some(tid) = tab_id.as_deref() {
                            win.push_host_event(
                                Some(tid),
                                &HostEvent::ExtensionsData { extensions: infos },
                            );
                            win.push_host_event(
                                Some(tid),
                                &HostEvent::Toast {
                                    message: msg.clone(),
                                    kind: "error".into(),
                                },
                            );
                        }
                        win.push_host_event(
                            None,
                            &HostEvent::Toast {
                                message: msg,
                                kind: "error".into(),
                            },
                        );
                    }
                }
            },
        }
    }

    fn handle_chrome_command(
        &mut self,
        window_id: WindowId,
        source_tab_id: Option<String>,
        cmd: ChromeCommand,
        target: &EventLoopWindowTarget<AppEvent>,
    ) {
        // First delegate internal `about:` page commands if handled there
        {
            let is_config_mutation = matches!(cmd, ChromeCommand::SaveConfig { .. });
            let proxy = self.proxy.clone();
            let mut cfg_guard = self.config.write().unwrap_or_else(|e| e.into_inner());
            let config_path = self.paths.config_file.clone();
            let handled = if let Some(win) = self.windows.get(&window_id) {
                handle_internal_command(
                    cmd.clone(),
                    window_id,
                    source_tab_id.clone(),
                    &self.storage,
                    &mut cfg_guard,
                    &config_path,
                    &win.reader_store,
                    move |wid, tid, ev| {
                        let _ = proxy.send_event(AppEvent::PushHostEvent {
                            window_id: wid,
                            tab_id: tid,
                            event: Box::new(ev),
                        });
                    },
                )
            } else {
                false
            };
            if handled {
                if is_config_mutation {
                    *self.shortcut_map.write().unwrap_or_else(|e| e.into_inner()) =
                        ShortcutMap::from_config(&cfg_guard.shortcuts);
                    let mut pol = self.nav_policy.write().unwrap_or_else(|e| e.into_inner());
                    pol.adblock_enabled = cfg_guard.privacy.adblock_enabled;
                    pol.https_only = cfg_guard.privacy.https_only;
                    pol.block_webrtc_ip_leak = cfg_guard.privacy.block_webrtc_ip_leak;
                    pol.fingerprint_protection = cfg_guard.privacy.fingerprint_protection;
                    pol.do_not_track = cfg_guard.privacy.do_not_track;
                    pol.downloads_dir = PathBuf::from(&cfg_guard.downloads.directory);
                    drop(pol);
                    if let Some(win) = self.windows.get_mut(&window_id) {
                        win.sync_webview_theme_backgrounds(cfg_guard.appearance.theme);
                        win.relayout(&cfg_guard);
                    }
                    drop(cfg_guard);
                    self.sync_window(window_id);
                }
                return;
            }
        }

        if !matches!(
            cmd,
            ChromeCommand::ToggleAppMenu
                | ChromeCommand::OpenFloatingMenu { .. }
                | ChromeCommand::RequestStateSync
                | ChromeCommand::SetCompactReveal { .. }
                | ChromeCommand::PageMeta { .. }
                | ChromeCommand::PageSpaNav { .. }
                | ChromeCommand::PageBlockedIncrement { .. }
                | ChromeCommand::PageFindResult { .. }
                | ChromeCommand::PageReaderExtracted { .. }
                | ChromeCommand::PageToast { .. }
                | ChromeCommand::PageFullscreen { .. }
        ) {
            if let Some(win) = self.windows.get_mut(&window_id) {
                win.close_menu_popup();
            }
        }
        if matches!(
            cmd,
            ChromeCommand::SelectTab { .. }
                | ChromeCommand::NewTab { .. }
                | ChromeCommand::CloseTab { .. }
                | ChromeCommand::Navigate { .. }
                | ChromeCommand::GoBack
                | ChromeCommand::GoForward
                | ChromeCommand::JumpHistory { .. }
                | ChromeCommand::Reload { .. }
                | ChromeCommand::GoHome
                | ChromeCommand::ToggleAppMenu
                | ChromeCommand::OpenFloatingMenu { .. }
                | ChromeCommand::OpenExtensionPopup { .. }
                | ChromeCommand::WindowDrag
                | ChromeCommand::WindowMinimize
                | ChromeCommand::WindowToggleMaximize
                | ChromeCommand::ToggleTabLayout
                | ChromeCommand::ToggleFullscreen
                | ChromeCommand::TogglePanicMode
                | ChromeCommand::SwitchWorkspace { .. }
                | ChromeCommand::ToggleSplitView { .. }
                | ChromeCommand::SetOverlayState {
                    modal_open: true,
                    ..
                }
        ) {
            if let Some(win) = self.windows.get_mut(&window_id) {
                win.hide_omnibox_popup();
            }
        }

        match cmd {
            ChromeCommand::RequestStateSync => {
                self.refresh_bookmarks_cache(window_id);
                self.sync_window(window_id);
            }
            ChromeCommand::ToggleAppMenu => {
                let (had_popup, closed_by_blur) = self
                    .windows
                    .get(&window_id)
                    .map(|w| {
                        (
                            w.menu_popup.is_some(),
                            w.menu_popup_recently_closed_by_blur(),
                        )
                    })
                    .unwrap_or((false, false));
                if had_popup {
                    if let Some(win) = self.windows.get_mut(&window_id) {
                        win.close_menu_popup();
                    }
                } else if !closed_by_blur {
                    let cfg = self.config.clone();
                    let css = self.user_chrome_css.clone();
                    let proxy = self.proxy.clone();
                    if let Some(win) = self.windows.get_mut(&window_id) {
                        win.open_menu_popup(target, &cfg, &css, proxy);
                    }
                }
            }
            ChromeCommand::OpenFloatingMenu { x, y, width, items } => {
                let cfg = self.config.clone();
                let css = self.user_chrome_css.clone();
                let proxy = self.proxy.clone();
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.open_floating_menu(x, y, width, &items, target, &cfg, &css, proxy);
                }
            }
            ChromeCommand::CloseAppMenu => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.close_menu_popup();
                }
            }
            ChromeCommand::MenuAction { action } => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.close_menu_popup();
                }
                match action.as_str() {
                    "command_palette" => {
                        if let Some(win) = self.windows.get(&window_id) {
                            win.focus_chrome();
                            win.push_host_event(None, &HostEvent::OpenCommandPalette);
                        }
                    }
                    "new_tab" => self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::NewTab {
                            url: None,
                            group_id: None,
                            active: true,
                        },
                        target,
                    ),
                    "new_window" => {
                        self.handle_chrome_command(window_id, None, ChromeCommand::NewWindow, target)
                    }
                    "new_private" => self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::NewPrivateWindow,
                        target,
                    ),
                    "goon_corner" => self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::OpenGoonCorner,
                        target,
                    ),
                    "panic_mode" => self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::TogglePanicMode,
                        target,
                    ),
                    "split_view" => self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::ToggleSplitView {
                            partner_tab_id: None,
                        },
                        target,
                    ),
                    "swap_split" => self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::SwapSplitPanes,
                        target,
                    ),
                    "compact_mode" => self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::ToggleCompactMode,
                        target,
                    ),
                    "force_dark" => self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::ToggleForceDark,
                        target,
                    ),
                    "pip" => {
                        self.handle_chrome_command(window_id, None, ChromeCommand::TogglePip, target)
                    }
                    "notes_panel" => self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::ToggleNotesPanel,
                        target,
                    ),
                    "free_ram" => self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::FreeRamNow,
                        target,
                    ),
                    "bookmarks" => self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::NewTab {
                            url: Some("about:bookmarks".into()),
                            group_id: None,
                            active: true,
                        },
                        target,
                    ),
                    "toggle_bookmarks_bar" => self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::ToggleBookmarksBar,
                        target,
                    ),
                    "history" => self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::NewTab {
                            url: Some("about:history".into()),
                            group_id: None,
                            active: true,
                        },
                        target,
                    ),
                    "downloads" => self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::NewTab {
                            url: Some("about:downloads".into()),
                            group_id: None,
                            active: true,
                        },
                        target,
                    ),
                    "screenshot_viewport" => self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::CaptureScreenshot {
                            mode: "viewport".into(),
                            region: None,
                            copy_only: false,
                        },
                        target,
                    ),
                    "screenshot_region" => self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::CaptureScreenshot {
                            mode: "region".into(),
                            region: None,
                            copy_only: false,
                        },
                        target,
                    ),
                    "find_in_page" => {
                        if let Some(win) = self.windows.get_mut(&window_id) {
                            win.overlay.find_bar_open = true;
                            win.sync_overlay_flag();
                            let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                            win.relayout(&cfg);
                            win.focus_chrome();
                            win.push_host_event(None, &HostEvent::OpenFindBar);
                        }
                    }
                    "reader_mode" => self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::ToggleReaderMode,
                        target,
                    ),
                    "devtools" => self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::ToggleDevTools,
                        target,
                    ),
                    "clear_data" => {
                        if let Some(win) = self.windows.get(&window_id) {
                            win.focus_chrome();
                            win.push_host_event(
                                None,
                                &HostEvent::OpenModal {
                                    modal_id: "modal-clear-data".into(),
                                },
                            );
                        }
                    }
                    "groups" => {
                        if let Some(win) = self.windows.get(&window_id) {
                            win.focus_chrome();
                            win.push_host_event(
                                None,
                                &HostEvent::OpenModal {
                                    modal_id: "modal-groups".into(),
                                },
                            );
                        }
                    }
                    "settings" => self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::NewTab {
                            url: Some("about:settings".into()),
                            group_id: None,
                            active: true,
                        },
                        target,
                    ),
                    "addons" | "extensions" => self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::NewTab {
                            url: Some("about:addons".into()),
                            group_id: None,
                            active: true,
                        },
                        target,
                    ),
                    "privacy_check" => self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::NewTab {
                            url: Some("about:privacy".into()),
                            group_id: None,
                            active: true,
                        },
                        target,
                    ),
                    _ => {}
                }
            }
            ChromeCommand::GetPrivacyReport => {
                let privacy_cfg = {
                    self.config
                        .read()
                        .unwrap_or_else(|e| e.into_inner())
                        .privacy
                        .clone()
                };
                let startup_flags = locked_startup_engine_flags(&privacy_cfg).clone();
                let (adblock_rules, blocked_session_total) = self.privacy_stats(window_id);
                let report = compute_privacy_report(
                    &privacy_cfg,
                    &startup_flags,
                    adblock_rules,
                    blocked_session_total,
                    None,
                );
                if let Some(win) = self.windows.get(&window_id) {
                    win.push_host_event(
                        source_tab_id.as_deref(),
                        &HostEvent::PrivacyReport {
                            report: Box::new(report),
                        },
                    );
                }
            }
            ChromeCommand::RunPrivacyCheck => {
                let privacy_cfg = {
                    self.config
                        .read()
                        .unwrap_or_else(|e| e.into_inner())
                        .privacy
                        .clone()
                };
                let startup_flags = locked_startup_engine_flags(&privacy_cfg).clone();
                let (adblock_rules, blocked_session_total) = self.privacy_stats(window_id);

                if let Some(doh_url) = resolve_doh_url(
                    &privacy_cfg.dns_mode,
                    &privacy_cfg.dns_provider,
                    &privacy_cfg.dns_custom_url,
                ) {
                    let http_client = self.downloads.http_client().clone();
                    let proxy = self.proxy.clone();
                    self.runtime.spawn(async move {
                        let probe = probe_doh_endpoint(&http_client, &doh_url).await;
                        let report = compute_privacy_report(
                            &privacy_cfg,
                            &startup_flags,
                            adblock_rules,
                            blocked_session_total,
                            Some(probe),
                        );
                        let _ = proxy.send_event(AppEvent::PushHostEvent {
                            window_id,
                            tab_id: source_tab_id,
                            event: Box::new(HostEvent::PrivacyReport {
                                report: Box::new(report),
                            }),
                        });
                    });
                } else {
                    let is_doh = privacy_cfg.dns_mode.trim().eq_ignore_ascii_case("doh");
                    let probe = DnsProbeResult {
                        mode: if is_doh { "doh".into() } else { "system".into() },
                        endpoint: None,
                        ok: !is_doh,
                        latency_ms: None,
                        answer_count: None,
                        detail: if is_doh {
                            "DoH selected, but custom URL is invalid or non-public HTTPS".into()
                        } else {
                            "System DNS active (no DoH endpoint configured)".into()
                        },
                    };
                    let report = compute_privacy_report(
                        &privacy_cfg,
                        &startup_flags,
                        adblock_rules,
                        blocked_session_total,
                        Some(probe),
                    );
                    if let Some(win) = self.windows.get(&window_id) {
                        win.push_host_event(
                            source_tab_id.as_deref(),
                            &HostEvent::PrivacyReport {
                                report: Box::new(report),
                            },
                        );
                    }
                }
            }
            ChromeCommand::NewTab {
                url,
                group_id,
                active,
            } => {
                let target_url = url.unwrap_or_else(|| {
                    self.config
                        .read()
                        .unwrap_or_else(|e| e.into_inner())
                        .general
                        .home_page
                        .clone()
                });
                let target_low = target_url.trim().to_ascii_lowercase();
                if target_low.starts_with("rustplorer://chrome")
                    || target_low.starts_with("http://rustplorer.chrome")
                    || target_low.starts_with("https://rustplorer.chrome")
                    || (source_tab_id.is_some() && !is_safe_web_link_url(&target_url, true))
                {
                    warn!("Blocked unsafe NewTab URL: {target_url}");
                    return;
                }
                if let Some(win) = self.windows.get_mut(&window_id) {
                    let effective_group = group_id.or_else(|| win.active_workspace.clone());
                    let _ = win.open_new_tab(
                        target_url,
                        effective_group,
                        active,
                        self.config.clone(),
                        self.nav_policy.clone(),
                        &self.user_content_css,
                        self.proxy.clone(),
                    );
                }
                self.refresh_bookmarks_cache(window_id);
                self.sync_window(window_id);
            }
            ChromeCommand::OpenLinkInTab { url, active } => {
                let (is_internal, inherited_group) = self
                    .windows
                    .get(&window_id)
                    .and_then(|w| source_tab_id.as_deref().and_then(|sid| w.tabs.get_tab(sid)))
                    .map(|t| {
                        let lower = t.url.to_ascii_lowercase();
                        (
                            lower.starts_with("about:") || lower.starts_with("rustplorer://about/"),
                            t.group_id.clone(),
                        )
                    })
                    .unwrap_or((source_tab_id.is_none(), None));
                if !is_safe_web_link_url(&url, is_internal) {
                    warn!("Blocked unsafe OpenLinkInTab URL: {url}");
                    return;
                }
                let cleaned_url = strip_tracking_params(&url);
                let clean_url = protocol_to_display_about(&cleaned_url);
                if let Some(win) = self.windows.get_mut(&window_id) {
                    let _ = win.open_new_tab(
                        clean_url,
                        inherited_group,
                        active,
                        self.config.clone(),
                        self.nav_policy.clone(),
                        &self.user_content_css,
                        self.proxy.clone(),
                    );
                }
                self.refresh_bookmarks_cache(window_id);
                self.sync_window(window_id);
            }
            ChromeCommand::CloseTab { tab_id } => {
                self.clear_tab_nav_auth(&tab_id);
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.close_tab(&tab_id);
                    if win.tabs.tabs.is_empty() {
                        let home = self
                            .config
                            .read()
                            .unwrap_or_else(|e| e.into_inner())
                            .general
                            .home_page
                            .clone();
                        let _ = win.open_new_tab(
                            home,
                            None,
                            true,
                            self.config.clone(),
                            self.nav_policy.clone(),
                            &self.user_content_css,
                            self.proxy.clone(),
                        );
                    } else if let Some(aid) = win.tabs.active_tab_id.clone() {
                        let _ = win.activate_tab(
                            &aid,
                            self.config.clone(),
                            self.nav_policy.clone(),
                            &self.user_content_css,
                            self.proxy.clone(),
                        );
                    }
                }
                self.refresh_bookmarks_cache(window_id);
                self.sync_window(window_id);
            }
            ChromeCommand::SelectTab { tab_id } => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    let _ = win.activate_tab(
                        &tab_id,
                        self.config.clone(),
                        self.nav_policy.clone(),
                        &self.user_content_css,
                        self.proxy.clone(),
                    );
                }
                self.refresh_bookmarks_cache(window_id);
                self.refresh_active_site_prefs(window_id);
                self.sync_window(window_id);
            }
            ChromeCommand::ReopenClosedTab => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    if let Some(tid) = win.tabs.reopen_closed_tab() {
                        let _ = win.activate_tab(
                            &tid,
                            self.config.clone(),
                            self.nav_policy.clone(),
                            &self.user_content_css,
                            self.proxy.clone(),
                        );
                    }
                }
                self.refresh_bookmarks_cache(window_id);
                self.sync_window(window_id);
            }
            ChromeCommand::TogglePinTab { tab_id } => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.tabs.toggle_pin(&tab_id);
                }
                self.sync_window(window_id);
            }
            ChromeCommand::ReorderTab { tab_id, to_index } => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.tabs.reorder_tab(&tab_id, to_index);
                }
                self.sync_window(window_id);
            }
            ChromeCommand::AssignTabGroup { tab_id, group_id } => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.tabs.assign_group(&tab_id, group_id.clone());
                    // Rebuild webview under the container WebContext if non-private
                    if !win.is_private {
                        if let Some(tab) = win.tabs.get_tab(&tab_id).cloned() {
                            let is_active = win.tabs.active_tab_id.as_deref() == Some(&tab_id);
                            let is_split = win.split_tab_id.as_deref() == Some(&tab_id);
                            win.tab_webviews.remove(&tab_id);
                            win.tab_view_states.remove(&tab_id);
                            let cfg = self.config.read().unwrap_or_else(|e| e.into_inner()).clone();
                            let bounds = win.content_bounds(&cfg);
                            if let Ok(wv) = crate::browser::webview_host::build_tab_webview(
                                &win.window,
                                win.id,
                                &tab.id,
                                &tab.url,
                                group_id.as_deref(),
                                false,
                                tab.is_muted,
                                bounds,
                                false,
                                &mut win.ctx_pool,
                                self.config.clone(),
                                self.nav_policy.clone(),
                                &self.user_content_css,
                                self.shortcut_map.clone(),
                                win.has_dismissable_overlay.clone(),
                                self.proxy.clone(),
                            ) {
                                let _ = wv.zoom(tab.zoom_level);
                                let low = !(is_active || is_split) || win.panic_active || win.is_minimized;
                                win.register_tab_webview(
                                    tab.id,
                                    wv,
                                    bounds,
                                    low,
                                    self.proxy.clone(),
                                );
                            }
                            win.enforce_ram_budget(cfg.tabs.max_loaded_tabs);
                            win.relayout(&cfg);
                        }
                    }
                }
                self.sync_window(window_id);
            }
            ChromeCommand::UpsertGroup { id, name, color } => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.tabs.upsert_group(id.clone(), name.clone(), color.clone());
                }
                {
                    let mut cfg = self.config.write().unwrap_or_else(|e| e.into_inner());
                    if let Some(g) = cfg.tabs.default_groups.iter_mut().find(|g| g.id == id) {
                        g.name = name;
                        g.color = color;
                    } else {
                        cfg.tabs.default_groups.push(crate::config::TabGroupConfig {
                            id,
                            name,
                            color,
                        });
                    }
                    let _ = cfg.save(&self.paths.config_file);
                }
                self.sync_window(window_id);
            }
            ChromeCommand::SleepTab { tab_id } => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.sleep_tab(&tab_id);
                }
                self.sync_window(window_id);
            }
            ChromeCommand::ToggleMuteTab { tab_id } => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    let new_muted = if let Some(tab) = win.tabs.get_tab_mut(&tab_id) {
                        tab.is_muted = !tab.is_muted;
                        tab.is_muted
                    } else {
                        false
                    };
                    if let Some(wv) = win.tab_webviews.get(&tab_id) {
                        let _ = wv.evaluate_script(&format!(
                            "window.__rpSetMuted && window.__rpSetMuted({new_muted});"
                        ));
                    }
                }
                self.sync_window(window_id);
            }
            ChromeCommand::DuplicateTab { tab_id } => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    if let Some(tab) = win.tabs.get_tab(&tab_id).cloned() {
                        let _ = win.open_new_tab(
                            tab.url,
                            tab.group_id,
                            true,
                            self.config.clone(),
                            self.nav_policy.clone(),
                            &self.user_content_css,
                            self.proxy.clone(),
                        );
                    }
                }
                self.sync_window(window_id);
            }
            ChromeCommand::Navigate { url } => {
                let target_url = {
                    let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                    match parse_input(&url, &cfg) {
                        OmniboxResolution::InternalAbout { about_url } => about_url,
                        OmniboxResolution::Url { url: u, .. } => strip_tracking_params(&u),
                        OmniboxResolution::Search { url: u, .. } => u,
                    }
                };
                let target_low = target_url.to_ascii_lowercase();
                if target_low.starts_with("rustplorer://chrome")
                    || target_low.starts_with("http://rustplorer.chrome")
                    || target_low.starts_with("https://rustplorer.chrome")
                    || (source_tab_id.is_some() && !is_safe_web_link_url(&target_url, true))
                {
                    warn!("Blocked unsafe Navigate URL: {target_url}");
                    return;
                }
                let active_id = self
                    .windows
                    .get(&window_id)
                    .and_then(|w| w.tabs.active_tab_id.clone());
                if let Some(aid) = active_id {
                    self.ensure_tab_materialized_active(window_id, &aid);
                    self.authorize_tab_nav(&aid, &target_url);
                }
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.navigate_active(&target_url);
                }
                self.refresh_bookmarks_cache(window_id);
                self.refresh_active_site_prefs(window_id);
                self.sync_window(window_id);
            }
            ChromeCommand::GoBack => {
                self.handle_history_nav(window_id, |t| t.go_back());
            }
            ChromeCommand::GoForward => {
                self.handle_history_nav(window_id, |t| t.go_forward());
            }
            ChromeCommand::JumpHistory { index } => {
                self.handle_history_nav(window_id, |t| t.go_to_history_index(index));
            }
            ChromeCommand::Reload { hard } => {
                let active_info = self.windows.get_mut(&window_id).and_then(|win| {
                    let aid = win.tabs.active_tab_id.clone()?;
                    win.reader_store.clear_request(&aid);
                    let cur_url = win.tabs.get_tab_mut(&aid).map(|tab| {
                        tab.is_loading = true;
                        tab.url.clone()
                    })?;
                    Some((aid, cur_url))
                });
                if let Some((aid, cur_url)) = active_info {
                    self.ensure_tab_materialized_active(window_id, &aid);
                    self.authorize_tab_nav(&aid, &cur_url);
                    if let Some(win) = self.windows.get(&window_id) {
                        if let Some(wv) = win.tab_webviews.get(&aid) {
                            if hard {
                                let _ = wv.evaluate_script("location.reload(true);");
                            } else {
                                let _ = wv.reload();
                            }
                        }
                    }
                }
                self.sync_window(window_id);
            }
            ChromeCommand::StopLoading => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    if let Some(aid) = win.tabs.active_tab_id.clone() {
                        if let Some(tab) = win.tabs.get_tab_mut(&aid) {
                            tab.is_loading = false;
                        }
                        if let Some(wv) = win.tab_webviews.get(&aid) {
                            let _ = wv.evaluate_script("window.stop();");
                        }
                    }
                }
                self.sync_window(window_id);
            }
            ChromeCommand::GoHome => {
                let home = self
                    .config
                    .read()
                    .unwrap_or_else(|e| e.into_inner())
                    .general
                    .home_page
                    .clone();
                if let Some(aid) = self
                    .windows
                    .get(&window_id)
                    .and_then(|w| w.tabs.active_tab_id.clone())
                {
                    self.ensure_tab_materialized_active(window_id, &aid);
                    self.authorize_tab_nav(&aid, &home);
                }
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.navigate_active(&home);
                }
                self.sync_window(window_id);
            }
            ChromeCommand::OmniboxQuery { query } => {
                let cfg = self.config.read().unwrap_or_else(|e| e.into_inner()).clone();
                let open_tabs = self
                    .windows
                    .get(&window_id)
                    .map(|w| w.tabs.tabs.clone())
                    .unwrap_or_default();
                let proxy = self.proxy.clone();
                self.storage.spawn_query(
                    |svc| {
                        let bookmarks = svc.list_bookmarks(None, None)?;
                        let history = svc.list_history(None, 250)?;
                        Ok((bookmarks, history))
                    },
                    move |res| {
                        let (bookmarks, history) = res.unwrap_or_default();
                        let items =
                            autocomplete(&query, &cfg, &open_tabs, &bookmarks, &history, 10);
                        let _ = proxy.send_event(AppEvent::PushHostEvent {
                            window_id,
                            tab_id: None,
                            event: Box::new(HostEvent::AutocompleteResults { query, items }),
                        });
                    },
                );
            }
            ChromeCommand::UpdateOmniboxPopup {
                x,
                y,
                width,
                items,
                selected,
            } => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.show_omnibox_popup(
                        x,
                        y,
                        width,
                        &items,
                        selected,
                        target,
                        &self.config,
                        &self.user_chrome_css,
                        self.proxy.clone(),
                    );
                }
            }
            ChromeCommand::CloseOmniboxPopup => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.hide_omnibox_popup();
                }
            }
            ChromeCommand::OmniboxPick {
                url,
                tab_id,
                kind,
                new_tab,
                active,
            } => {
                if kind == "search_shortcut" {
                    if let Some(win) = self.windows.get(&window_id) {
                        if let Ok(json_url) = serde_json::to_string(&url) {
                            let js = format!(
                                "window.__rpSetOmniboxText && window.__rpSetOmniboxText({json_url});"
                            );
                            let _ = win.chrome_webview.evaluate_script(&js);
                        }
                    }
                    return;
                }
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.hide_omnibox_popup();
                    let _ = win.chrome_webview.evaluate_script(
                        "window.__rpBlurOmnibox && window.__rpBlurOmnibox();",
                    );
                }
                if kind == "open_tab" || kind == "tab" {
                    if let Some(tid) = tab_id {
                        self.handle_chrome_command(
                            window_id,
                            None,
                            ChromeCommand::SelectTab { tab_id: tid },
                            target,
                        );
                        return;
                    }
                }
                if new_tab {
                    self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::NewTab {
                            url: Some(url),
                            group_id: None,
                            active,
                        },
                        target,
                    );
                } else {
                    self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::Navigate { url },
                        target,
                    );
                }
            }
            ChromeCommand::ToggleSiteShield { host } => {
                let clean = host.trim().to_ascii_lowercase();
                if !clean.is_empty() {
                    let currently = {
                        let pol = self.nav_policy.read().unwrap_or_else(|e| e.into_inner());
                        pol.whitelisted_hosts.contains(&clean)
                    };
                    let new_state = !currently;
                    {
                        let mut pol = self.nav_policy.write().unwrap_or_else(|e| e.into_inner());
                        if new_state {
                            pol.whitelisted_hosts.insert(clean.clone());
                        } else {
                            pol.whitelisted_hosts.remove(&clean);
                        }
                    }
                    let proxy = self.proxy.clone();
                    self.storage.spawn_query(
                        move |svc| svc.set_shield_whitelisted(clean, new_state),
                        move |res| {
                            if let Err(e) = res {
                                warn!("Failed to persist shield whitelist: {e}");
                            }
                            let _ = proxy;
                        },
                    );
                    if let Some(win) = self.windows.get(&window_id) {
                        if let Some(wv) = win.active_webview() {
                            let _ = wv.reload();
                        }
                    }
                }
                self.sync_window(window_id);
            }
            ChromeCommand::AllowHttpsFallback { host, url } => {
                if !is_safe_web_link_url(&url, false) {
                    warn!("Blocked unsafe AllowHttpsFallback URL: {url}");
                    return;
                }
                if let Some(ref sid) = source_tab_id {
                    let from_warning_page = self
                        .windows
                        .get(&window_id)
                        .and_then(|w| w.tabs.get_tab(sid))
                        .map(|t| t.url.to_ascii_lowercase().starts_with("about:https-warning"))
                        .unwrap_or(false);
                    if !from_warning_page {
                        warn!("Blocked AllowHttpsFallback from non-warning tab {sid}");
                        return;
                    }
                }
                let parsed_host = Url::parse(&url)
                    .ok()
                    .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                    .unwrap_or_default();
                let clean = if !parsed_host.is_empty() {
                    parsed_host
                } else {
                    host.trim().to_ascii_lowercase()
                };
                if !clean.is_empty() {
                    {
                        let mut pol = self.nav_policy.write().unwrap_or_else(|e| e.into_inner());
                        pol.https_exceptions.insert(clean.clone());
                    }
                    self.storage.spawn_query(
                        move |svc| svc.set_https_exception(clean, true),
                        |res| {
                            if let Err(e) = res {
                                warn!("Failed to persist HTTPS exception: {e}");
                            }
                        },
                    );
                }
                if let Some(aid) = self
                    .windows
                    .get(&window_id)
                    .and_then(|w| w.tabs.active_tab_id.clone())
                {
                    self.ensure_tab_materialized_active(window_id, &aid);
                    self.authorize_tab_nav(&aid, &url);
                }
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.navigate_active(&url);
                }
                self.sync_window(window_id);
            }
            ChromeCommand::ClearBrowsingData {
                range,
                history,
                cookies,
                cache,
                downloads,
            } => {
                if history || downloads {
                    self.storage.spawn_query(
                        move |svc| {
                            if history {
                                let _ = svc.clear_history_range(range)?;
                            }
                            if downloads {
                                let _ = svc.clear_downloads_range(range)?;
                            }
                            Ok(())
                        },
                        |res| {
                            if let Err(e) = res {
                                warn!("Failed to clear browsing data: {e}");
                            }
                        },
                    );
                }
                if cookies || cache {
                    if let Some(win) = self.windows.get(&window_id) {
                        for wv in win.tab_webviews.values() {
                            if cookies {
                                let _ = wv.evaluate_script(
                                    "document.cookie.split(';').forEach(c => { document.cookie = c.replace(/^ +/, '').replace(/=.*/, '=;expires=' + new Date(0).toUTCString() + ';path=/'); }); localStorage.clear(); sessionStorage.clear();",
                                );
                            }
                            if cache {
                                let _ = wv.clear_all_browsing_data();
                            }
                        }
                    }
                }
                if let Some(win) = self.windows.get(&window_id) {
                    win.push_host_event(
                        None,
                        &HostEvent::Toast {
                            message: "Selected browsing data cleared".into(),
                            kind: "success".into(),
                        },
                    );
                }
                self.sync_window(window_id);
            }
            ChromeCommand::NewWindow => {
                self.open_new_window(target, false);
            }
            ChromeCommand::NewPrivateWindow => {
                self.open_new_window(target, true);
            }
            ChromeCommand::UpsertBookmark {
                title,
                url,
                folder,
                tags,
            } => {
                let proxy = self.proxy.clone();
                self.storage.spawn_query(
                    move |svc| {
                        let _ = svc.upsert_bookmark(title, url, folder, tags)?;
                        let bookmarks = svc.list_bookmarks(None, None)?;
                        let folders = svc.list_bookmark_folders()?;
                        Ok((bookmarks, folders))
                    },
                    move |res| {
                        if let Ok((bookmarks, folders)) = res {
                            let _ = proxy.send_event(AppEvent::BookmarksReloaded {
                                window_id,
                                bookmarks,
                                folders,
                                push_to_page: true,
                            });
                        }
                    },
                );
            }
            ChromeCommand::RemoveBookmark { url, id } => {
                let proxy = self.proxy.clone();
                self.storage.spawn_query(
                    move |svc| {
                        if let Some(bid) = id {
                            svc.delete_bookmark(bid)?;
                        } else if let Some(u) = url {
                            svc.delete_bookmark_by_url(u)?;
                        }
                        let bookmarks = svc.list_bookmarks(None, None)?;
                        let folders = svc.list_bookmark_folders()?;
                        Ok((bookmarks, folders))
                    },
                    move |res| {
                        if let Ok((bookmarks, folders)) = res {
                            let _ = proxy.send_event(AppEvent::BookmarksReloaded {
                                window_id,
                                bookmarks,
                                folders,
                                push_to_page: true,
                            });
                        }
                    },
                );
            }
            ChromeCommand::ToggleBookmarksBar => {
                {
                    let mut cfg = self.config.write().unwrap_or_else(|e| e.into_inner());
                    cfg.appearance.show_bookmarks_bar = !cfg.appearance.show_bookmarks_bar;
                    let _ = cfg.save(&self.paths.config_file);
                    if let Some(win) = self.windows.get_mut(&window_id) {
                        win.relayout(&cfg);
                    }
                }
                self.refresh_bookmarks_cache(window_id);
                self.sync_window(window_id);
            }
            ChromeCommand::ExportBookmarksHtml => {
                if let Ok(html) = self.storage.export_bookmarks_html() {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name("rustplorer_bookmarks.html")
                        .add_filter("HTML Bookmarks", &["html", "htm"])
                        .save_file()
                    {
                        let msg = match std::fs::write(&path, html) {
                            Ok(()) => format!("Bookmarks exported to {}", path.display()),
                            Err(e) => format!("Export failed: {e}"),
                        };
                        if let Some(win) = self.windows.get(&window_id) {
                            win.push_host_event(
                                None,
                                &HostEvent::Toast {
                                    message: msg,
                                    kind: "info".into(),
                                },
                            );
                        }
                    }
                }
            }
            ChromeCommand::ImportBookmarksHtml => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("HTML Bookmarks", &["html", "htm"])
                    .pick_file()
                {
                    let proxy = self.proxy.clone();
                    self.storage.spawn_query(
                        move |svc| {
                            let html = std::fs::read_to_string(&path)?;
                            let count = svc.import_bookmarks_html(html)?;
                            let bookmarks = svc.list_bookmarks(None, None)?;
                            let folders = svc.list_bookmark_folders()?;
                            Ok((count, bookmarks, folders))
                        },
                        move |res| {
                            if let Ok((count, bookmarks, folders)) = res {
                                let _ = proxy.send_event(AppEvent::BookmarksReloaded {
                                    window_id,
                                    bookmarks,
                                    folders,
                                    push_to_page: true,
                                });
                                let _ = proxy.send_event(AppEvent::PushHostEvent {
                                    window_id,
                                    tab_id: None,
                                    event: Box::new(HostEvent::Toast {
                                        message: format!("Imported {count} bookmarks"),
                                        kind: "success".into(),
                                    }),
                                });
                            }
                        },
                    );
                }
            }
            ChromeCommand::ListDownloads => {
                let active_snap = self.downloads.active_records_snapshot();
                let proxy = self.proxy.clone();
                self.storage.spawn_query(
                    |svc| svc.list_downloads(),
                    move |res| {
                        if let Ok(persisted) = res {
                            let merged = merge_download_records(persisted, active_snap);
                            let _ = proxy.send_event(AppEvent::PushHostEvent {
                                window_id,
                                tab_id: source_tab_id,
                                event: Box::new(HostEvent::DownloadsData { downloads: merged }),
                            });
                        }
                    },
                );
            }
            ChromeCommand::CancelDownload { id } => {
                self.downloads.cancel_download(&id);
            }
            ChromeCommand::RetryDownload { id } => {
                let proxy = self.proxy.clone();
                self.storage.spawn_query(
                    move |svc| {
                        let persisted = svc.list_downloads()?;
                        Ok(persisted.into_iter().find(|d| d.id == id))
                    },
                    move |res| {
                        if let Ok(Some(rec)) = res {
                            let _ = proxy.send_event(AppEvent::RetryDownloadReady {
                                window_id,
                                id: rec.id,
                                url: rec.url,
                            });
                        }
                    },
                );
            }
            ChromeCommand::OpenDownloadFile { path } => {
                let downloads_dir = PathBuf::from(
                    &self
                        .config
                        .read()
                        .unwrap_or_else(|e| e.into_inner())
                        .downloads
                        .directory,
                );
                if let Err(e) = open_downloaded_file(&path, &downloads_dir) {
                    warn!("Open download failed: {e}");
                }
            }
            ChromeCommand::ShowDownloadInFolder { path } => {
                let downloads_dir = PathBuf::from(
                    &self
                        .config
                        .read()
                        .unwrap_or_else(|e| e.into_inner())
                        .downloads
                        .directory,
                );
                if let Err(e) = show_downloaded_in_folder(&path, &downloads_dir) {
                    warn!("Show in folder failed: {e}");
                }
            }
            ChromeCommand::DeleteDownload { id } => {
                let active_snap = self.downloads.active_records_snapshot();
                let proxy = self.proxy.clone();
                self.storage.spawn_query(
                    move |svc| {
                        svc.delete_download(id)?;
                        svc.list_downloads()
                    },
                    move |res| {
                        if let Ok(persisted) = res {
                            let merged = merge_download_records(persisted, active_snap);
                            let _ = proxy.send_event(AppEvent::PushHostEvent {
                                window_id,
                                tab_id: source_tab_id,
                                event: Box::new(HostEvent::DownloadsData { downloads: merged }),
                            });
                        }
                    },
                );
            }
            ChromeCommand::FindInPage {
                query,
                case_sensitive,
                highlight_all,
            } => {
                if let Some(win) = self.windows.get(&window_id) {
                    if let Some(wv) = win.active_webview() {
                        let q_json = serde_json::to_string(&query).unwrap_or_else(|_| "\"\"".into());
                        let _ = wv.evaluate_script(&format!(
                            "window.__rpFind && window.__rpFind({q_json}, {{ caseSensitive: {case_sensitive}, highlightAll: {highlight_all} }});"
                        ));
                    }
                }
            }
            ChromeCommand::FindNext => {
                if let Some(win) = self.windows.get(&window_id) {
                    if let Some(wv) = win.active_webview() {
                        let _ = wv.evaluate_script("window.__rpFindNext && window.__rpFindNext();");
                    }
                }
            }
            ChromeCommand::FindPrev => {
                if let Some(win) = self.windows.get(&window_id) {
                    if let Some(wv) = win.active_webview() {
                        let _ = wv.evaluate_script("window.__rpFindPrev && window.__rpFindPrev();");
                    }
                }
            }
            ChromeCommand::CloseFindBar => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.overlay.find_bar_open = false;
                    win.sync_overlay_flag();
                    let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                    win.relayout(&cfg);
                    if let Some(wv) = win.active_webview() {
                        let _ = wv.evaluate_script(
                            "window.__rpFindClear && window.__rpFindClear();",
                        );
                    }
                }
            }
            ChromeCommand::ToggleReaderMode => {
                self.toggle_reader_mode(window_id);
            }
            ChromeCommand::SetZoom { delta, reset } => {
                self.apply_zoom(window_id, delta, reset);
            }
            ChromeCommand::CaptureScreenshot {
                mode,
                region,
                copy_only,
            } => {
                if mode == "region" && region.is_none() {
                    if let Some(win) = self.windows.get_mut(&window_id) {
                        win.overlay.modal_open = false;
                        win.sync_overlay_flag();
                        let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                        win.relayout(&cfg);
                        if let Some(wv) = win.active_webview() {
                            let _ = wv.evaluate_script(
                                "window.__rpStartRegionSelect && window.__rpStartRegionSelect();",
                            );
                        }
                    }
                } else {
                    self.perform_screenshot(window_id, region, copy_only);
                }
            }
            ChromeCommand::ToggleDevTools => {
                if let Some(win) = self.windows.get(&window_id) {
                    if let Some(wv) = win.active_webview() {
                        if wv.is_devtools_open() {
                            wv.close_devtools();
                        } else {
                            wv.open_devtools();
                        }
                    }
                }
            }
            ChromeCommand::ToggleTabLayout => {
                {
                    let mut cfg = self.config.write().unwrap_or_else(|e| e.into_inner());
                    cfg.appearance.tab_layout = match cfg.appearance.tab_layout {
                        TabLayout::Horizontal => TabLayout::Vertical,
                        TabLayout::Vertical => TabLayout::Horizontal,
                    };
                    let _ = cfg.save(&self.paths.config_file);
                    if let Some(win) = self.windows.get_mut(&window_id) {
                        win.relayout(&cfg);
                    }
                }
                self.sync_window(window_id);
            }
            ChromeCommand::SetSidebarWidth { width } => {
                {
                    let mut cfg = self.config.write().unwrap_or_else(|e| e.into_inner());
                    cfg.appearance.sidebar_width = width.clamp(160, 460);
                    let _ = cfg.save(&self.paths.config_file);
                    if let Some(win) = self.windows.get_mut(&window_id) {
                        win.relayout(&cfg);
                    }
                }
                self.sync_window(window_id);
            }
            ChromeCommand::SetOverlayState {
                modal_open,
                dropdown_height,
                find_bar_open,
                right_overlay_width,
            } => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    if modal_open {
                        win.close_menu_popup();
                    }
                    let changed = win.overlay.modal_open != modal_open
                        || win.overlay.dropdown_height != dropdown_height
                        || win.overlay.find_bar_open != find_bar_open
                        || win.overlay.right_overlay_width != right_overlay_width;
                    if changed {
                        win.overlay.modal_open = modal_open;
                        win.overlay.dropdown_height = dropdown_height;
                        win.overlay.find_bar_open = find_bar_open;
                        win.overlay.right_overlay_width = right_overlay_width;
                        win.sync_overlay_flag();
                        let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                        win.relayout(&cfg);
                    }
                }
            }
            ChromeCommand::WindowDrag => {
                if let Some(win) = self.windows.get(&window_id) {
                    let _ = win.window.drag_window();
                }
            }
            ChromeCommand::WindowMinimize => {
                if let Some(win) = self.windows.get(&window_id) {
                    win.window.set_minimized(true);
                }
            }
            ChromeCommand::WindowToggleMaximize => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    let next = !win.window.is_maximized();
                    win.window.set_maximized(next);
                    win.last_maximized = next;
                    let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                    win.relayout(&cfg);
                }
                self.sync_window(window_id);
            }
            ChromeCommand::WindowClose => {
                self.close_window(window_id);
            }
            ChromeCommand::WindowResizeDrag { direction } => {
                if let Some(win) = self.windows.get(&window_id) {
                    win.begin_resize(&direction);
                }
            }
            ChromeCommand::PickDownloadsFolder => {
                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                    let mut cfg = self.config.write().unwrap_or_else(|e| e.into_inner());
                    cfg.downloads.directory = folder.to_string_lossy().to_string();
                    let _ = cfg.save(&self.paths.config_file);
                    let mut pol = self.nav_policy.write().unwrap_or_else(|e| e.into_inner());
                    pol.downloads_dir = folder;
                    if let Some(win) = self.windows.get(&window_id) {
                        win.push_host_event(
                            source_tab_id.as_deref(),
                            &HostEvent::ConfigData {
                                config: cfg.clone(),
                            },
                        );
                    }
                }
            }
            ChromeCommand::FreeRamNow => {
                let slept_count = if let Some(win) = self.windows.get_mut(&window_id) {
                    win.free_background_ram()
                } else {
                    0
                };
                self.storage.shrink_memory_fire_and_forget();
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let before = measure_browser_memory();
                    let after = trim_browser_memory();
                    let _ = proxy.send_event(AppEvent::MemoryStatsUpdated {
                        total_mb: after.total_mb,
                        process_count: after.process_count,
                    });
                    let _ = proxy.send_event(AppEvent::PushHostEvent {
                        window_id,
                        tab_id: None,
                        event: Box::new(HostEvent::Toast {
                            message: format!(
                                "RAM Freed: {} MB -> {} MB ({slept_count} tab(s) slept)",
                                before.total_mb, after.total_mb
                            ),
                            kind: "success".into(),
                        }),
                    });
                });
                self.sync_window(window_id);
            }
            ChromeCommand::MuteAllBackground => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.mute_all_background();
                    win.push_host_event(
                        None,
                        &HostEvent::Toast {
                            message: "Muted all background tabs".into(),
                            kind: "info".into(),
                        },
                    );
                }
                self.sync_window(window_id);
            }
            ChromeCommand::SetMaxLoadedTabs { max_loaded_tabs } => {
                {
                    let mut cfg = self.config.write().unwrap_or_else(|e| e.into_inner());
                    cfg.tabs.max_loaded_tabs = max_loaded_tabs;
                    let _ = cfg.save(&self.paths.config_file);
                }
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.enforce_ram_budget(max_loaded_tabs);
                }
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let stats = trim_browser_memory();
                    let _ = proxy.send_event(AppEvent::MemoryStatsUpdated {
                        total_mb: stats.total_mb,
                        process_count: stats.process_count,
                    });
                });
                self.sync_window(window_id);
            }
            ChromeCommand::SetLazyBackgroundTabs { enabled } => {
                {
                    let mut cfg = self.config.write().unwrap_or_else(|e| e.into_inner());
                    cfg.tabs.lazy_background_tabs = enabled;
                    let _ = cfg.save(&self.paths.config_file);
                }
                self.sync_window(window_id);
            }
            ChromeCommand::OpenGoonCorner => {
                self.open_or_focus_goon_corner(window_id);
            }
            ChromeCommand::TogglePanicMode => {
                let cfg = self.config.read().unwrap_or_else(|e| e.into_inner()).clone();
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.toggle_panic_mode(&cfg);
                }
                self.sync_window(window_id);
            }
            ChromeCommand::ShredGoonCorner => {
                self.shred_goon_corner(window_id);
            }
            ChromeCommand::PageMeta {
                tab_id,
                favicon,
                audio_playing,
                mixed_content,
                dom_ready,
            } => {
                let target_tab_id = source_tab_id.clone().unwrap_or(tab_id);
                let mut changed = false;
                let mut hist_update = None;
                if dom_ready == Some(true) {
                    let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                    if let Some(win) = self.windows.get_mut(&window_id) {
                        win.mark_tab_first_paint_ready(&target_tab_id, &cfg);
                    }
                }
                if let Some(win) = self.windows.get_mut(&window_id) {
                    let mut skip_hist = win.is_private;
                    if let Some(tab) = win.tabs.get_tab_mut(&target_tab_id) {
                        if tab.group_id.as_deref() == Some("goon_corner")
                            || tab.url.starts_with("about:goon")
                        {
                            skip_hist = true;
                        }
                        if dom_ready == Some(true) && tab.is_loading {
                            tab.is_loading = false;
                            changed = true;
                        }
                        if let Some(fav) = favicon {
                            let clean_fav = sanitize_favicon(&fav);
                            if !clean_fav.is_empty() && tab.favicon != clean_fav {
                                tab.favicon = clean_fav.clone();
                                changed = true;
                                if !skip_hist {
                                    hist_update =
                                        Some((tab.url.clone(), tab.title.clone(), clean_fav));
                                }
                            }
                        }
                        if let Some(playing) = audio_playing {
                            if tab.is_audio_playing != playing {
                                tab.is_audio_playing = playing;
                                changed = true;
                            }
                        }
                        if let Some(mc) = mixed_content {
                            if tab.mixed_content != mc {
                                tab.mixed_content = mc;
                                changed = true;
                            }
                        }
                    }
                }
                if let Some((u, t, f)) = hist_update {
                    self.storage.update_history_meta_fire_and_forget(u, t, f);
                }
                if changed {
                    self.sync_window(window_id);
                }
            }
            ChromeCommand::PageSpaNav { tab_id, url, title } => {
                let target_tab_id = source_tab_id.clone().unwrap_or(tab_id);
                let is_internal = self
                    .windows
                    .get(&window_id)
                    .and_then(|w| w.tabs.get_tab(&target_tab_id))
                    .map(|t| {
                        let low = t.url.to_ascii_lowercase();
                        low.starts_with("about:") || low.starts_with("rustplorer://about/")
                    })
                    .unwrap_or(false);
                if !is_safe_web_link_url(&url, is_internal) {
                    warn!("Blocked unsafe PageSpaNav URL: {url}");
                    return;
                }
                let display_url = protocol_to_display_about(&url);
                let mut record_visit: Option<(String, String, String)> = None;
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.reader_store.clear_request(&target_tab_id);
                    let is_priv = win.is_private;
                    if let Some(tab) = win.tabs.get_tab_mut(&target_tab_id) {
                        tab.update_spa_url(&display_url, &title);
                        let is_goon = tab.group_id.as_deref() == Some("goon_corner")
                            || tab.url.starts_with("about:goon");
                        if !is_priv && !is_goon {
                            record_visit = Some((
                                tab.url.clone(),
                                tab.title.clone(),
                                tab.favicon.clone(),
                            ));
                        }
                    }
                    if let Some(wv) = win.tab_webviews.get(&target_tab_id) {
                        if let Some(script) = build_extension_injection_script(
                            &self.extensions,
                            &self.ext_storage,
                            &display_url,
                        ) {
                            let _ = wv.evaluate_script(&script);
                        }
                    }
                }
                if let Some((u, t, f)) = record_visit {
                    self.storage.record_history_fire_and_forget(u, t, f);
                }
                self.refresh_bookmarks_cache(window_id);
                self.sync_window(window_id);
            }
            ChromeCommand::PageBlockedIncrement { tab_id, count } => {
                let target_tab_id = source_tab_id.clone().unwrap_or(tab_id);
                if let Some(win) = self.windows.get_mut(&window_id) {
                    if let Some(tab) = win.tabs.get_tab_mut(&target_tab_id) {
                        tab.blocked_count = tab.blocked_count.saturating_add(count);
                    }
                }
                self.sync_window(window_id);
            }
            ChromeCommand::PageFindResult {
                tab_id: _,
                current,
                total,
            } => {
                if let Some(win) = self.windows.get(&window_id) {
                    win.push_host_event(None, &HostEvent::FindMatches { current, total });
                }
            }
            ChromeCommand::PageReaderExtracted { tab_id, article } => {
                let target_tab_id = source_tab_id.clone().unwrap_or(tab_id);
                let mut accepted = false;
                if let Some(win) = self.windows.get_mut(&window_id) {
                    let active_id = win.tabs.active_tab_id.clone();
                    let fallback_url = win
                        .tabs
                        .get_tab(&target_tab_id)
                        .map(|t| t.url.clone())
                        .unwrap_or_default();
                    if !win.reader_store.accept_extracted(
                        active_id.as_deref(),
                        &target_tab_id,
                        article,
                        &fallback_url,
                    ) {
                        warn!(
                            "Rejected unsolicited or unsafe PageReaderExtracted for tab {target_tab_id}"
                        );
                        return;
                    }
                    if let Some(tab) = win.tabs.get_tab_mut(&target_tab_id) {
                        tab.is_reader_mode = true;
                        tab.url = "about:reader".to_string();
                    }
                    accepted = true;
                }
                if accepted {
                    self.authorize_tab_nav(&target_tab_id, "about:reader");
                    if let Some(win) = self.windows.get(&window_id) {
                        if let Some(wv) = win.tab_webviews.get(&target_tab_id) {
                            let _ = wv.load_url("rustplorer://about/reader");
                        }
                    }
                    self.sync_window(window_id);
                }
            }
            ChromeCommand::PageShortcut {
                ctrl,
                shift,
                alt,
                key,
            } => {
                let matched = self
                    .shortcut_map
                    .read()
                    .unwrap_or_else(|e| e.into_inner())
                    .match_js(ctrl, shift, alt, &key);
                if let Some(action) = matched {
                    self.execute_shortcut(window_id, action, target);
                }
            }
            ChromeCommand::PageRegionSelected { region } => {
                self.perform_screenshot(window_id, Some(region), false);
            }
            ChromeCommand::PageToast { message } => {
                if let Some(win) = self.windows.get(&window_id) {
                    win.push_host_event(
                        None,
                        &HostEvent::Toast {
                            message,
                            kind: "info".into(),
                        },
                    );
                }
            }
            ChromeCommand::OpenLinkInSplit { url } => {
                let (is_internal, inherited_group) = self
                    .windows
                    .get(&window_id)
                    .and_then(|w| source_tab_id.as_deref().and_then(|sid| w.tabs.get_tab(sid)))
                    .map(|t| {
                        let lower = t.url.to_ascii_lowercase();
                        (
                            lower.starts_with("about:") || lower.starts_with("rustplorer://about/"),
                            t.group_id.clone(),
                        )
                    })
                    .unwrap_or((source_tab_id.is_none(), None));
                if !is_safe_web_link_url(&url, is_internal) {
                    warn!("Blocked unsafe OpenLinkInSplit URL: {url}");
                    return;
                }
                let cleaned_url = strip_tracking_params(&url);
                let clean_url = protocol_to_display_about(&cleaned_url);
                let cfg = self.config.read().unwrap_or_else(|e| e.into_inner()).clone();
                if let Some(win) = self.windows.get_mut(&window_id) {
                    if let Ok(new_tid) = win.open_new_tab(
                        clean_url,
                        inherited_group,
                        false,
                        self.config.clone(),
                        self.nav_policy.clone(),
                        &self.user_content_css,
                        self.proxy.clone(),
                    ) {
                        let _ = win.ensure_tab_materialized(
                            &new_tid,
                            self.config.clone(),
                            self.nav_policy.clone(),
                            &self.user_content_css,
                            self.proxy.clone(),
                        );
                        win.split_tab_id = Some(new_tid);
                        if let Some(aid) = win.tabs.active_tab_id.clone() {
                            let _ = win.activate_tab(
                                &aid,
                                self.config.clone(),
                                self.nav_policy.clone(),
                                &self.user_content_css,
                                self.proxy.clone(),
                            );
                        }
                        win.relayout(&cfg);
                    }
                }
                self.sync_window(window_id);
            }
            ChromeCommand::ToggleSplitView { partner_tab_id } => {
                self.toggle_split_view(window_id, partner_tab_id);
            }
            ChromeCommand::CloseSplitView => {
                let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.split_tab_id = None;
                    win.relayout(&cfg);
                }
                drop(cfg);
                self.sync_window(window_id);
            }
            ChromeCommand::SwapSplitPanes => {
                let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                if let Some(win) = self.windows.get_mut(&window_id) {
                    if let (Some(left), Some(right)) =
                        (win.tabs.active_tab_id.clone(), win.split_tab_id.clone())
                    {
                        if win.tabs.set_active(&right) {
                            win.split_tab_id = Some(left);
                            let _ = win.ensure_tab_materialized(
                                &right,
                                self.config.clone(),
                                self.nav_policy.clone(),
                                &self.user_content_css,
                                self.proxy.clone(),
                            );
                            win.relayout(&cfg);
                        }
                    }
                }
                drop(cfg);
                self.refresh_bookmarks_cache(window_id);
                self.refresh_active_site_prefs(window_id);
                self.sync_window(window_id);
            }
            ChromeCommand::SetSplitRatio { ratio } => {
                let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.split_ratio = ratio.clamp(0.25, 0.75);
                    win.relayout(&cfg);
                }
                drop(cfg);
                self.sync_window(window_id);
            }
            ChromeCommand::SwitchWorkspace { workspace_id } => {
                self.switch_workspace(window_id, workspace_id);
            }
            ChromeCommand::ToggleCompactMode => {
                let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.compact_mode = !win.compact_mode;
                    win.compact_reveal = false;
                    win.relayout(&cfg);
                }
                drop(cfg);
                self.sync_window(window_id);
            }
            ChromeCommand::SetCompactReveal { revealed } => {
                let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                let mut changed = false;
                if let Some(win) = self.windows.get_mut(&window_id) {
                    if win.compact_mode && win.compact_reveal != revealed {
                        win.compact_reveal = revealed;
                        win.relayout(&cfg);
                        changed = true;
                    }
                }
                drop(cfg);
                if changed {
                    self.sync_window(window_id);
                }
            }
            ChromeCommand::ToggleForceDark => {
                self.toggle_force_dark(window_id);
            }
            ChromeCommand::TogglePip => {
                if let Some(win) = self.windows.get(&window_id) {
                    if let Some(wv) = win.active_webview() {
                        let _ = wv.evaluate_script(
                            "window.__rpTogglePip && window.__rpTogglePip();",
                        );
                    }
                }
            }
            ChromeCommand::ToggleNotesPanel => {
                let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                let mut now_open = false;
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.notes_panel_open = !win.notes_panel_open;
                    now_open = win.notes_panel_open;
                    win.relayout(&cfg);
                }
                drop(cfg);
                if now_open {
                    self.push_notes_list(window_id, None);
                }
                self.sync_window(window_id);
            }
            ChromeCommand::ListNotes { query } => {
                self.push_notes_list(window_id, query);
            }
            ChromeCommand::UpsertNote {
                id,
                title,
                content,
                source_url,
            } => {
                let proxy = self.proxy.clone();
                self.storage.spawn_query(
                    move |svc| {
                        let _ = svc.upsert_note(id, title, content, source_url)?;
                        svc.list_notes(None)
                    },
                    move |res| {
                        if let Ok(notes) = res {
                            let _ = proxy.send_event(AppEvent::PushHostEvent {
                                window_id,
                                tab_id: None,
                                event: Box::new(HostEvent::NotesData { notes }),
                            });
                            let _ = proxy.send_event(AppEvent::PushHostEvent {
                                window_id,
                                tab_id: None,
                                event: Box::new(HostEvent::Toast {
                                    message: "Note saved".into(),
                                    kind: "success".into(),
                                }),
                            });
                        }
                    },
                );
            }
            ChromeCommand::DeleteNote { id } => {
                let proxy = self.proxy.clone();
                self.storage.spawn_query(
                    move |svc| {
                        let _ = svc.delete_note(id)?;
                        svc.list_notes(None)
                    },
                    move |res| {
                        if let Ok(notes) = res {
                            let _ = proxy.send_event(AppEvent::PushHostEvent {
                                window_id,
                                tab_id: None,
                                event: Box::new(HostEvent::NotesData { notes }),
                            });
                        }
                    },
                );
            }
            ChromeCommand::CopyCleanUrl => {
                if let Some(win) = self.windows.get(&window_id) {
                    if let Some(tab) = win.tabs.active_tab() {
                        let clean = strip_tracking_params(&tab.url);
                        if let Ok(mut cb) = arboard::Clipboard::new() {
                            if cb.set_text(clean).is_ok() {
                                win.push_host_event(
                                    None,
                                    &HostEvent::Toast {
                                        message: "Clean URL copied to clipboard".into(),
                                        kind: "success".into(),
                                    },
                                );
                            }
                        }
                    }
                }
            }
            ChromeCommand::PageFullscreen { active } => {
                let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.set_page_fullscreen(active, &cfg);
                }
                drop(cfg);
                self.sync_window(window_id);
            }
            ChromeCommand::ToggleFullscreen => {
                let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                if let Some(win) = self.windows.get_mut(&window_id) {
                    let next = !win.browser_fullscreen;
                    win.set_fullscreen(next, &cfg);
                }
                drop(cfg);
                self.sync_window(window_id);
            }
            ChromeCommand::ListExtensions => {
                let infos = self.extension_infos();
                if let Some(win) = self.windows.get(&window_id) {
                    win.push_host_event(
                        source_tab_id.as_deref(),
                        &HostEvent::ExtensionsData { extensions: infos },
                    );
                }
            }
            ChromeCommand::InstallXpiFile => {
                let ext_dir = self.paths.extensions_dir.clone();
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    if let Some(file_path) = rfd::FileDialog::new()
                        .add_filter("Firefox Extension", &["xpi", "zip"])
                        .pick_file()
                    {
                        let res = std::fs::read(&file_path)
                            .map_err(|e| e.to_string())
                            .and_then(|bytes| {
                                install_xpi_bytes(
                                    &bytes,
                                    &ext_dir,
                                    &file_path.to_string_lossy(),
                                )
                                .map_err(|e| e.to_string())
                            });
                        let _ = proxy.send_event(AppEvent::XpiInstallDone {
                            window_id,
                            tab_id: source_tab_id,
                            result: Box::new(res),
                        });
                    }
                });
            }
            ChromeCommand::InstallAmoAddon { download_url } => {
                let client = self.http_client.clone();
                let ext_dir = self.paths.extensions_dir.clone();
                let proxy = self.proxy.clone();
                self.runtime.spawn(async move {
                    let res = match download_amo_xpi(&client, &download_url).await {
                        Ok(bytes) => install_xpi_bytes(&bytes, &ext_dir, &download_url)
                            .map_err(|e| e.to_string()),
                        Err(e) => Err(e.to_string()),
                    };
                    let _ = proxy.send_event(AppEvent::XpiInstallDone {
                        window_id,
                        tab_id: source_tab_id,
                        result: Box::new(res),
                    });
                });
            }
            ChromeCommand::SearchAmoAddons { query } => {
                let client = self.http_client.clone();
                let proxy = self.proxy.clone();
                self.runtime.spawn(async move {
                    match search_amo_addons(&client, &query).await {
                        Ok(results) => {
                            let _ = proxy.send_event(AppEvent::AmoSearchDone {
                                window_id,
                                tab_id: source_tab_id,
                                query,
                                results,
                                error: None,
                            });
                        }
                        Err(e) => {
                            let _ = proxy.send_event(AppEvent::AmoSearchDone {
                                window_id,
                                tab_id: source_tab_id,
                                query,
                                results: Vec::new(),
                                error: Some(e.to_string()),
                            });
                        }
                    }
                });
            }
            ChromeCommand::ToggleExtension { id, enabled } => {
                if let Err(e) = self.storage.set_extension_enabled(id.clone(), enabled) {
                    warn!("Failed to toggle extension {id}: {e}");
                }
                self.extensions = self.storage.list_extensions().unwrap_or_default();
                self.sync_extensions_to_windows();
                let infos = self.extension_infos();
                if let Some(win) = self.windows.get(&window_id) {
                    win.push_host_event(
                        source_tab_id.as_deref(),
                        &HostEvent::ExtensionsData { extensions: infos },
                    );
                }
            }
            ChromeCommand::RemoveExtension { id } => {
                let ext_dir_to_remove = self
                    .extensions
                    .iter()
                    .find(|e| e.id == id)
                    .map(|e| e.install_dir.clone());
                if let Err(e) = self.storage.delete_extension(id.clone()) {
                    warn!("Failed to delete extension {id} from DB: {e}");
                }
                self.ext_storage.remove(&id);
                if let Some(dir_str) = ext_dir_to_remove {
                    if let (Ok(root_canon), Ok(target_canon)) = (
                        std::fs::canonicalize(&self.paths.extensions_dir),
                        std::fs::canonicalize(&dir_str),
                    ) {
                        if target_canon.starts_with(&root_canon) && target_canon != root_canon {
                            let _ = std::fs::remove_dir_all(&target_canon);
                        }
                    }
                }
                self.extensions = self.storage.list_extensions().unwrap_or_default();
                self.sync_extensions_to_windows();
                let infos = self.extension_infos();
                if let Some(win) = self.windows.get(&window_id) {
                    win.push_host_event(
                        source_tab_id.as_deref(),
                        &HostEvent::ExtensionsData { extensions: infos },
                    );
                }
            }
            ChromeCommand::OpenExtensionPopup { ext_id, x, y } => {
                if let Some(ext) = self
                    .extensions
                    .iter()
                    .find(|e| e.id == ext_id && e.enabled)
                    .cloned()
                {
                    if let Some(popup_rel) = ext.popup_path.as_deref() {
                        let url = format!(
                            "rustplorer://ext/{}/{}",
                            ext.id,
                            popup_rel.trim_start_matches('/')
                        );
                        let empty = HashMap::new();
                        let st = self.ext_storage.get(&ext.id).unwrap_or(&empty);
                        let (is_light_theme, active_tab_url, active_tab_title, active_blocked_count) =
                            if let Some(win) = self.windows.get(&window_id) {
                                if source_tab_id.is_none() && win.menu_popup_recently_closed_by_blur()
                                {
                                    return;
                                }
                                let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                                let is_light = cfg.appearance.theme == ThemeMode::Light;
                                let (turl, ttitle, tblocked) = win
                                    .tabs
                                    .active_tab()
                                    .map(|t| (t.url.clone(), t.title.clone(), t.blocked_count))
                                    .unwrap_or_default();
                                (is_light, turl, ttitle, tblocked)
                            } else {
                                (false, String::new(), String::new(), 0)
                            };
                        let active_host = Url::parse(&active_tab_url)
                            .ok()
                            .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                            .unwrap_or_default();
                        let active_whitelisted = !active_host.is_empty()
                            && self
                                .nav_policy
                                .read()
                                .unwrap_or_else(|e| e.into_inner())
                                .whitelisted_hosts
                                .contains(&active_host);
                        let icon_url = ext
                            .icon_path
                            .as_deref()
                            .map(|p| extension_asset_url(&ext.id, p));
                        let popup_ctx = ExtensionPopupContext {
                            active_tab_url,
                            active_tab_title,
                            active_host,
                            active_blocked_count,
                            active_whitelisted,
                            is_light_theme,
                            icon_url,
                        };
                        let init_script = build_extension_popup_init_script(&ext, st, &popup_ctx);
                        let title = ext.name.clone();
                        if let Some(win) = self.windows.get_mut(&window_id) {
                            let (popup_x, popup_y) = if source_tab_id.is_some() {
                                let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
                                let scale = win.window.scale_factor();
                                let pos = win
                                    .content_bounds(&cfg)
                                    .position
                                    .to_logical::<f64>(scale);
                                (x + pos.x, y + pos.y)
                            } else {
                                (x, y)
                            };
                            win.open_ext_popup_window(
                                &ext.id,
                                &title,
                                &url,
                                init_script,
                                popup_x,
                                popup_y,
                                target,
                                &self.config,
                                &self.user_chrome_css,
                                self.proxy.clone(),
                            );
                        }
                    }
                }
            }
            ChromeCommand::OpenExtensionOptions { ext_id } => {
                if let Some(ext) = self.extensions.iter().find(|e| e.id == ext_id).cloned() {
                    if let Some(opt_rel) = ext.options_path.as_deref() {
                        let url = format!(
                            "rustplorer://ext/{}/{}",
                            ext.id,
                            opt_rel.trim_start_matches('/')
                        );
                        let empty = HashMap::new();
                        let st = self.ext_storage.get(&ext.id).unwrap_or(&empty);
                        let init_script = build_extension_page_init_script(&ext, st);
                        if let Some(win) = self.windows.get_mut(&window_id) {
                            let effective_group = win.active_workspace.clone();
                            let _ = win.open_extension_tab_with_init(
                                url,
                                effective_group,
                                true,
                                Some(&init_script),
                                self.config.clone(),
                                self.nav_policy.clone(),
                                &self.user_content_css,
                                self.proxy.clone(),
                            );
                        }
                        self.refresh_bookmarks_cache(window_id);
                        self.sync_window(window_id);
                    }
                }
            }
            ChromeCommand::ExtStorageSet { ext_id, items } => {
                if self.extensions.iter().any(|e| e.id == ext_id) {
                    let entry = self.ext_storage.entry(ext_id.clone()).or_default();
                    for (k, v) in &items {
                        entry.insert(k.clone(), v.clone());
                    }
                    self.storage.set_ext_storage_fire_and_forget(ext_id, items);
                }
            }
            ChromeCommand::ExtStorageRemove { ext_id, keys } => {
                if self.extensions.iter().any(|e| e.id == ext_id) {
                    if let Some(entry) = self.ext_storage.get_mut(&ext_id) {
                        for k in &keys {
                            entry.remove(k);
                        }
                    }
                    self.storage
                        .remove_ext_storage_fire_and_forget(ext_id, keys);
                }
            }
            ChromeCommand::ExtStorageClear { ext_id }
                if self.extensions.iter().any(|e| e.id == ext_id) =>
            {
                self.ext_storage.remove(&ext_id);
                self.storage.clear_ext_storage_fire_and_forget(ext_id);
            }
            _ => {}
        }
    }

    fn execute_shortcut(
        &mut self,
        window_id: WindowId,
        action: ShortcutAction,
        target: &EventLoopWindowTarget<AppEvent>,
    ) {
        let now = Instant::now();
        if let Some((last_act, last_time)) = self.last_shortcut {
            if last_act == action && now.duration_since(last_time) < Duration::from_millis(60) {
                return;
            }
        }
        self.last_shortcut = Some((action, now));

        match action {
            ShortcutAction::NewTab => {
                self.handle_chrome_command(
                    window_id,
                    None,
                    ChromeCommand::NewTab {
                        url: None,
                        group_id: None,
                        active: true,
                    },
                    target,
                );
            }
            ShortcutAction::CloseTab => {
                let active = self
                    .windows
                    .get(&window_id)
                    .and_then(|w| w.tabs.active_tab_id.clone());
                if let Some(tid) = active {
                    self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::CloseTab { tab_id: tid },
                        target,
                    );
                }
            }
            ShortcutAction::ReopenClosedTab => {
                self.handle_chrome_command(
                    window_id,
                    None,
                    ChromeCommand::ReopenClosedTab,
                    target,
                );
            }
            ShortcutAction::NextTab | ShortcutAction::PrevTab => {
                let delta = if action == ShortcutAction::NextTab { 1 } else { -1 };
                if let Some(win) = self.windows.get_mut(&window_id) {
                    if let Some(next_id) = win.tabs.cycle_tab(delta) {
                        let _ = win.activate_tab(
                            &next_id,
                            self.config.clone(),
                            self.nav_policy.clone(),
                            &self.user_content_css,
                            self.proxy.clone(),
                        );
                    }
                }
                self.refresh_bookmarks_cache(window_id);
                self.sync_window(window_id);
            }
            ShortcutAction::QuickTabSearch => {
                if let Some(win) = self.windows.get(&window_id) {
                    win.focus_chrome();
                    win.push_host_event(None, &HostEvent::OpenQuickTabSearch);
                }
            }
            ShortcutAction::NewWindow => self.open_new_window(target, false),
            ShortcutAction::NewPrivateWindow => self.open_new_window(target, true),
            ShortcutAction::FocusOmnibox => {
                if let Some(win) = self.windows.get(&window_id) {
                    win.focus_chrome();
                    win.push_host_event(None, &HostEvent::FocusOmnibox);
                }
            }
            ShortcutAction::Reload => {
                self.handle_chrome_command(
                    window_id,
                    None,
                    ChromeCommand::Reload { hard: false },
                    target,
                );
            }
            ShortcutAction::HardReload => {
                self.handle_chrome_command(
                    window_id,
                    None,
                    ChromeCommand::Reload { hard: true },
                    target,
                );
            }
            ShortcutAction::Back => {
                self.handle_chrome_command(window_id, None, ChromeCommand::GoBack, target);
            }
            ShortcutAction::Forward => {
                self.handle_chrome_command(window_id, None, ChromeCommand::GoForward, target);
            }
            ShortcutAction::Home => {
                self.handle_chrome_command(window_id, None, ChromeCommand::GoHome, target);
            }
            ShortcutAction::FindInPage => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.overlay.find_bar_open = true;
                    win.sync_overlay_flag();
                    let cfg = self.config.read().unwrap_or_else(|e| e.into_inner()).clone();
                    win.relayout(&cfg);
                    win.focus_chrome();
                    win.push_host_event(None, &HostEvent::OpenFindBar);
                }
            }
            ShortcutAction::BookmarkPage => {
                if let Some(win) = self.windows.get(&window_id) {
                    win.focus_chrome();
                    win.push_host_event(None, &HostEvent::OpenBookmarkPopover);
                }
            }
            ShortcutAction::ToggleBookmarksBar => {
                self.handle_chrome_command(
                    window_id,
                    None,
                    ChromeCommand::ToggleBookmarksBar,
                    target,
                );
            }
            ShortcutAction::OpenHistory => {
                self.handle_chrome_command(
                    window_id,
                    None,
                    ChromeCommand::NewTab {
                        url: Some("about:history".into()),
                        group_id: None,
                        active: true,
                    },
                    target,
                );
            }
            ShortcutAction::OpenDownloads => {
                self.handle_chrome_command(
                    window_id,
                    None,
                    ChromeCommand::NewTab {
                        url: Some("about:downloads".into()),
                        group_id: None,
                        active: true,
                    },
                    target,
                );
            }
            ShortcutAction::OpenBookmarks => {
                self.handle_chrome_command(
                    window_id,
                    None,
                    ChromeCommand::NewTab {
                        url: Some("about:bookmarks".into()),
                        group_id: None,
                        active: true,
                    },
                    target,
                );
            }
            ShortcutAction::OpenSettings => {
                self.handle_chrome_command(
                    window_id,
                    None,
                    ChromeCommand::NewTab {
                        url: Some("about:settings".into()),
                        group_id: None,
                        active: true,
                    },
                    target,
                );
            }
            ShortcutAction::ReaderMode => self.toggle_reader_mode(window_id),
            ShortcutAction::ZoomIn => self.apply_zoom(window_id, Some(0.1), false),
            ShortcutAction::ZoomOut => self.apply_zoom(window_id, Some(-0.1), false),
            ShortcutAction::ZoomReset => self.apply_zoom(window_id, None, true),
            ShortcutAction::DevTools => {
                self.handle_chrome_command(window_id, None, ChromeCommand::ToggleDevTools, target);
            }
            ShortcutAction::ToggleSidebarTabs => {
                self.handle_chrome_command(
                    window_id,
                    None,
                    ChromeCommand::ToggleTabLayout,
                    target,
                );
            }
            ShortcutAction::Screenshot => {
                self.perform_screenshot(window_id, None, false);
            }
            ShortcutAction::FreeRamNow => {
                self.handle_chrome_command(window_id, None, ChromeCommand::FreeRamNow, target);
            }
            ShortcutAction::OpenGoonCorner => {
                self.open_or_focus_goon_corner(window_id);
            }
            ShortcutAction::PanicBossKey => {
                let cfg = self.config.read().unwrap_or_else(|e| e.into_inner()).clone();
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.toggle_panic_mode(&cfg);
                }
                self.sync_window(window_id);
            }
            ShortcutAction::CommandPalette => {
                if let Some(win) = self.windows.get(&window_id) {
                    win.focus_chrome();
                    win.push_host_event(None, &HostEvent::OpenCommandPalette);
                }
            }
            ShortcutAction::ToggleSplitView => {
                self.toggle_split_view(window_id, None);
            }
            ShortcutAction::ToggleCompactMode => {
                self.handle_chrome_command(window_id, None, ChromeCommand::ToggleCompactMode, target);
            }
            ShortcutAction::ToggleForceDark => {
                self.toggle_force_dark(window_id);
            }
            ShortcutAction::TogglePip => {
                self.handle_chrome_command(window_id, None, ChromeCommand::TogglePip, target);
            }
            ShortcutAction::ToggleNotesPanel => {
                self.handle_chrome_command(window_id, None, ChromeCommand::ToggleNotesPanel, target);
            }
            ShortcutAction::CopyCleanUrl => {
                self.handle_chrome_command(window_id, None, ChromeCommand::CopyCleanUrl, target);
            }
            ShortcutAction::ToggleMuteActiveTab => {
                let active_id = self
                    .windows
                    .get(&window_id)
                    .and_then(|w| w.tabs.active_tab_id.clone());
                if let Some(tid) = active_id {
                    self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::ToggleMuteTab { tab_id: tid },
                        target,
                    );
                }
            }
            ShortcutAction::SelectTabIndex(pos) => {
                let target_id = self.windows.get(&window_id).and_then(|w| {
                    if w.tabs.tabs.is_empty() {
                        return None;
                    }
                    let idx = if pos >= 9 {
                        w.tabs.tabs.len().saturating_sub(1)
                    } else {
                        pos.saturating_sub(1).min(w.tabs.tabs.len().saturating_sub(1))
                    };
                    w.tabs.tabs.get(idx).map(|t| t.id.clone())
                });
                if let Some(tid) = target_id {
                    self.handle_chrome_command(
                        window_id,
                        None,
                        ChromeCommand::SelectTab { tab_id: tid },
                        target,
                    );
                }
            }
            ShortcutAction::ToggleFullscreen => {
                self.handle_chrome_command(window_id, None, ChromeCommand::ToggleFullscreen, target);
            }
        }
    }

    fn toggle_split_view(&mut self, window_id: WindowId, partner_tab_id: Option<String>) {
        let cfg = self.config.read().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(win) = self.windows.get_mut(&window_id) {
            if partner_tab_id.is_none() && win.split_tab_id.is_some() {
                win.split_tab_id = None;
                if let Some(aid) = win.tabs.active_tab_id.clone() {
                    let _ = win.activate_tab(
                        &aid,
                        self.config.clone(),
                        self.nav_policy.clone(),
                        &self.user_content_css,
                        self.proxy.clone(),
                    );
                }
                win.relayout(&cfg);
            } else {
                let active_id = win.tabs.active_tab_id.clone();
                let target_partner = partner_tab_id
                    .filter(|p| Some(p.as_str()) != active_id.as_deref() && win.tabs.get_tab(p).is_some())
                    .or_else(|| {
                        win.tabs
                            .tabs
                            .iter()
                            .rev()
                            .find(|t| {
                                Some(t.id.as_str()) != active_id.as_deref()
                                    && (win.active_workspace.is_none()
                                        || t.group_id == win.active_workspace)
                            })
                            .map(|t| t.id.clone())
                    })
                    .or_else(|| {
                        let home = cfg.general.home_page.clone();
                        win.open_new_tab(
                            home,
                            win.active_workspace.clone(),
                            false,
                            self.config.clone(),
                            self.nav_policy.clone(),
                            &self.user_content_css,
                            self.proxy.clone(),
                        )
                        .ok()
                    });

                if let Some(pid) = target_partner {
                    let _ = win.ensure_tab_materialized(
                        &pid,
                        self.config.clone(),
                        self.nav_policy.clone(),
                        &self.user_content_css,
                        self.proxy.clone(),
                    );
                    win.split_tab_id = Some(pid);
                    if let Some(aid) = active_id {
                        let _ = win.activate_tab(
                            &aid,
                            self.config.clone(),
                            self.nav_policy.clone(),
                            &self.user_content_css,
                            self.proxy.clone(),
                        );
                    }
                    win.relayout(&cfg);
                }
            }
        }
        self.sync_window(window_id);
    }

    fn switch_workspace(&mut self, window_id: WindowId, workspace_id: Option<String>) {
        let cfg = self.config.read().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(win) = self.windows.get_mut(&window_id) {
            win.active_workspace = workspace_id.clone();
            win.split_tab_id = None;
            let active_matches = win
                .tabs
                .active_tab()
                .map(|t| workspace_id.is_none() || t.group_id == workspace_id)
                .unwrap_or(false);
            if !active_matches {
                let candidate = win
                    .tabs
                    .tabs
                    .iter()
                    .filter(|t| workspace_id.is_none() || t.group_id == workspace_id)
                    .max_by_key(|t| t.last_active)
                    .map(|t| t.id.clone());
                if let Some(cid) = candidate {
                    let _ = win.activate_tab(
                        &cid,
                        self.config.clone(),
                        self.nav_policy.clone(),
                        &self.user_content_css,
                        self.proxy.clone(),
                    );
                } else {
                    let _ = win.open_new_tab(
                        cfg.general.home_page.clone(),
                        workspace_id,
                        true,
                        self.config.clone(),
                        self.nav_policy.clone(),
                        &self.user_content_css,
                        self.proxy.clone(),
                    );
                }
            } else if let Some(aid) = win.tabs.active_tab_id.clone() {
                let _ = win.activate_tab(
                    &aid,
                    self.config.clone(),
                    self.nav_policy.clone(),
                    &self.user_content_css,
                    self.proxy.clone(),
                );
            } else {
                win.relayout(&cfg);
            }
        }
        self.refresh_bookmarks_cache(window_id);
        self.refresh_active_site_prefs(window_id);
        self.sync_window(window_id);
    }

    fn toggle_force_dark(&mut self, window_id: WindowId) {
        let mut persist: Option<(String, bool)> = None;
        if let Some(win) = self.windows.get_mut(&window_id) {
            let next = !win.cached_active_force_dark;
            win.cached_active_force_dark = next;
            if let Some(wv) = win.active_webview() {
                let _ = wv.evaluate_script(&format!(
                    "window.__rpSetForceDark && window.__rpSetForceDark({next});"
                ));
            }
            if !win.is_private {
                if let Some(host) = win
                    .tabs
                    .active_tab()
                    .and_then(|t| Url::parse(&t.url).ok())
                    .and_then(|u| u.host_str().map(|s| s.to_ascii_lowercase()))
                {
                    persist = Some((host, next));
                }
            }
        }
        if let Some((host, enabled)) = persist {
            self.storage.spawn_query(
                move |svc| svc.set_site_force_dark(host, enabled),
                |_| {},
            );
        }
        self.sync_window(window_id);
    }

    fn refresh_active_site_prefs(&self, window_id: WindowId) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let Some(tab) = win.tabs.active_tab() else {
            return;
        };
        let Some(host) = Url::parse(&tab.url)
            .ok()
            .and_then(|u| u.host_str().map(|s| s.to_ascii_lowercase()))
        else {
            return;
        };
        let tid = tab.id.clone();
        let proxy = self.proxy.clone();
        self.storage.spawn_query(
            move |svc| svc.get_site_permissions(host),
            move |res| {
                if let Ok(perms) = res {
                    let _ = proxy.send_event(AppEvent::ApplyTabZoom {
                        window_id,
                        tab_id: tid,
                        zoom_level: perms.zoom_level,
                        force_dark: perms.force_dark,
                    });
                }
            },
        );
    }

    fn push_notes_list(&self, window_id: WindowId, query: Option<String>) {
        let proxy = self.proxy.clone();
        self.storage.spawn_query(
            move |svc| svc.list_notes(query),
            move |res| {
                if let Ok(notes) = res {
                    let _ = proxy.send_event(AppEvent::PushHostEvent {
                        window_id,
                        tab_id: None,
                        event: Box::new(HostEvent::NotesData { notes }),
                    });
                }
            },
        );
    }

    fn open_or_focus_goon_corner(&mut self, window_id: WindowId) {
        let enabled = self
            .config
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .goon_corner
            .enabled;
        if !enabled {
            return;
        }
        if let Some(win) = self.windows.get_mut(&window_id) {
            if let Some(existing_id) = win
                .tabs
                .tabs
                .iter()
                .find(|t| t.url.starts_with("about:goon"))
                .map(|t| t.id.clone())
            {
                let _ = win.activate_tab(
                    &existing_id,
                    self.config.clone(),
                    self.nav_policy.clone(),
                    &self.user_content_css,
                    self.proxy.clone(),
                );
            } else {
                let _ = win.open_new_tab(
                    "about:goon".into(),
                    Some("goon_corner".into()),
                    true,
                    self.config.clone(),
                    self.nav_policy.clone(),
                    &self.user_content_css,
                    self.proxy.clone(),
                );
            }
        }
        self.refresh_bookmarks_cache(window_id);
        self.sync_window(window_id);
    }

    fn shred_goon_corner(&mut self, window_id: WindowId) {
        let _ = self.storage.clear_goon_stash();
        if let Some(win) = self.windows.get_mut(&window_id) {
            let to_close: Vec<String> = win
                .tabs
                .tabs
                .iter()
                .filter(|t| {
                    t.group_id.as_deref() == Some("goon_corner") || t.url.starts_with("about:goon")
                })
                .map(|t| t.id.clone())
                .collect();
            for tid in to_close {
                win.close_tab(&tid);
            }
            win.ctx_pool.shred_container("goon_corner");
            if win.tabs.tabs.is_empty() {
                let home = self
                    .config
                    .read()
                    .unwrap_or_else(|e| e.into_inner())
                    .general
                    .home_page
                    .clone();
                let _ = win.open_new_tab(
                    home,
                    None,
                    true,
                    self.config.clone(),
                    self.nav_policy.clone(),
                    &self.user_content_css,
                    self.proxy.clone(),
                );
            } else if let Some(aid) = win.tabs.active_tab_id.clone() {
                let _ = win.activate_tab(
                    &aid,
                    self.config.clone(),
                    self.nav_policy.clone(),
                    &self.user_content_css,
                    self.proxy.clone(),
                );
            }
            win.push_host_event(
                None,
                &HostEvent::Toast {
                    message: "Goon Corner wiped & container shredded".into(),
                    kind: "info".into(),
                },
            );
        }
        self.refresh_bookmarks_cache(window_id);
        self.sync_window(window_id);
    }

    fn ensure_tab_materialized_active(&mut self, window_id: WindowId, tab_id: &str) {
        if let Some(win) = self.windows.get_mut(&window_id) {
            if !win.tab_webviews.contains_key(tab_id) {
                let _ = win.activate_tab(
                    tab_id,
                    self.config.clone(),
                    self.nav_policy.clone(),
                    &self.user_content_css,
                    self.proxy.clone(),
                );
            }
        }
    }

    fn handle_history_nav(
        &mut self,
        window_id: WindowId,
        step: impl FnOnce(&mut crate::core::tabs::TabState) -> Option<String>,
    ) {
        let nav_auth = self.windows.get_mut(&window_id).and_then(|win| {
            let aid = win.tabs.active_tab_id.clone()?;
            let dest = win.tabs.get_tab_mut(&aid).and_then(step)?;
            Some((aid, dest))
        });
        if let Some((aid, dest)) = nav_auth {
            self.ensure_tab_materialized_active(window_id, &aid);
            self.authorize_tab_nav(&aid, &dest);
            if let Some(win) = self.windows.get_mut(&window_id) {
                win.load_history_url(&dest);
            }
        }
        self.refresh_bookmarks_cache(window_id);
        self.sync_window(window_id);
    }

    fn authorize_tab_nav(&self, tab_id: &str, url: &str) {
        let low = url.trim().to_ascii_lowercase();
        let mut policy = self.nav_policy.write().unwrap_or_else(|e| e.into_inner());
        if low.starts_with("about:")
            || low.starts_with("rustplorer://about/")
            || low.starts_with("http://rustplorer.about/")
            || low.starts_with("https://rustplorer.about/")
            || low.starts_with("rustplorer://ext/")
            || low.starts_with("http://rustplorer.ext/")
            || low.starts_with("https://rustplorer.ext/")
            || low.starts_with("file:")
        {
            policy
                .authorized_internal_navs
                .insert(tab_id.to_string(), url.trim().to_string());
        } else {
            policy.authorized_internal_navs.remove(tab_id);
        }
    }

    fn clear_tab_nav_auth(&self, tab_id: &str) {
        let mut policy = self.nav_policy.write().unwrap_or_else(|e| e.into_inner());
        policy.authorized_internal_navs.remove(tab_id);
    }

    fn toggle_reader_mode(&mut self, window_id: WindowId) {
        let mut exit_target: Option<(String, String)> = None;
        if let Some(win) = self.windows.get_mut(&window_id) {
            let Some(active_id) = win.tabs.active_tab_id.clone() else {
                return;
            };
            let (is_already_reader, is_internal_page) = win
                .tabs
                .get_tab(&active_id)
                .map(|t| {
                    let low = t.url.to_ascii_lowercase();
                    (
                        t.is_reader_mode,
                        low.starts_with("about:") || low.starts_with("rustplorer://"),
                    )
                })
                .unwrap_or((false, false));
            if is_already_reader {
                win.reader_store.clear_request(&active_id);
                if let Some(article) = win.reader_store.get(&active_id).cloned() {
                    if let Some(tab) = win.tabs.get_tab_mut(&active_id) {
                        tab.is_reader_mode = false;
                    }
                    if is_safe_web_link_url(&article.source_url, false) {
                        exit_target = Some((active_id, article.source_url));
                    } else {
                        exit_target = Some((active_id, "about:newtab".to_string()));
                    }
                }
            } else if !is_internal_page {
                if let Some(wv) = win.tab_webviews.get(&active_id) {
                    win.reader_store.request_extraction(active_id.clone());
                    let _ = wv.evaluate_script(
                        "window.__rpExtractReader && window.__rpExtractReader();",
                    );
                }
            }
        }
        if let Some((aid, dest)) = exit_target {
            self.authorize_tab_nav(&aid, &dest);
            if let Some(win) = self.windows.get_mut(&window_id) {
                win.navigate_active(&dest);
            }
            self.sync_window(window_id);
        }
    }

    fn apply_zoom(&mut self, window_id: WindowId, delta: Option<f64>, reset: bool) {
        let mut persist: Option<(String, f64)> = None;
        if let Some(win) = self.windows.get_mut(&window_id) {
            let Some(active_id) = win.tabs.active_tab_id.clone() else {
                return;
            };
            if let Some(tab) = win.tabs.get_tab_mut(&active_id) {
                let next = if reset {
                    1.0
                } else {
                    ((tab.zoom_level + delta.unwrap_or(0.0)) * 100.0).round() / 100.0
                }
                .clamp(0.3, 3.0);
                tab.zoom_level = next;
                if let Some(wv) = win.tab_webviews.get(&active_id) {
                    let _ = wv.zoom(next);
                }
                if !win.is_private {
                    if let Ok(u) = Url::parse(&tab.url) {
                        if let Some(host) = u.host_str() {
                            persist = Some((host.to_ascii_lowercase(), next));
                        }
                    }
                }
            }
        }
        if let Some((host, zoom)) = persist {
            self.storage.set_site_zoom_fire_and_forget(host, zoom);
        }
        self.sync_window(window_id);
    }

    fn perform_screenshot(
        &self,
        window_id: WindowId,
        region: Option<CaptureRegion>,
        copy_only: bool,
    ) {
        let Some(win) = self.windows.get(&window_id) else {
            return;
        };
        let cfg = self.config.read().unwrap_or_else(|e| e.into_inner()).clone();
        let (wx, wy, cx, cy, cw, ch) = win.physical_content_rect(&cfg);
        let dl_dir = PathBuf::from(&cfg.downloads.directory);
        let proxy = self.proxy.clone();

        std::thread::spawn(move || {
            match capture_viewport_rgba(wx, wy, cx, cy, cw, ch, region) {
                Ok(rgba) => {
                    let w = rgba.width();
                    let h = rgba.height();
                    let copied = copy_rgba_to_clipboard(&rgba).is_ok();
                    let saved_path = if copy_only {
                        None
                    } else {
                        save_png_to_dir(&rgba, &dl_dir)
                            .ok()
                            .map(|p| p.to_string_lossy().to_string())
                    };
                    let msg = match (&saved_path, copied) {
                        (Some(p), true) => format!("Screenshot saved ({p}) & copied to clipboard"),
                        (Some(p), false) => format!("Screenshot saved to {p}"),
                        (None, true) => "Screenshot copied to clipboard".to_string(),
                        (None, false) => "Screenshot captured".to_string(),
                    };
                    let _ = proxy.send_event(AppEvent::PushHostEvent {
                        window_id,
                        tab_id: None,
                        event: Box::new(HostEvent::ScreenshotDone {
                            result: ScreenshotResult {
                                saved_path,
                                copied_to_clipboard: copied,
                                width: w,
                                height: h,
                            },
                        }),
                    });
                    let _ = proxy.send_event(AppEvent::PushHostEvent {
                        window_id,
                        tab_id: None,
                        event: Box::new(HostEvent::Toast {
                            message: msg,
                            kind: "success".into(),
                        }),
                    });
                }
                Err(e) => {
                    let _ = proxy.send_event(AppEvent::PushHostEvent {
                        window_id,
                        tab_id: None,
                        event: Box::new(HostEvent::Toast {
                            message: format!("Screenshot failed: {e}"),
                            kind: "error".into(),
                        }),
                    });
                }
            }
        });
    }

    fn update_bookmarks_cache_from(&mut self, all: &[Bookmark]) {
        self.cached_toolbar_bookmarks = all
            .iter()
            .filter(|b| b.folder == "Bookmarks Toolbar")
            .cloned()
            .collect();
        self.cached_bookmarked_urls = all.iter().map(|b| b.url.clone()).collect();
        self.bookmarks_version = self.bookmarks_version.wrapping_add(1);
    }

    fn refresh_bookmarks_cache(&mut self, window_id: WindowId) {
        if let Some(win) = self.windows.get_mut(&window_id) {
            if win.cached_bookmarks_version != self.bookmarks_version {
                win.cached_toolbar_bookmarks = self.cached_toolbar_bookmarks.clone();
                win.cached_bookmarks_version = self.bookmarks_version;
            }
            let active_url = win
                .tabs
                .active_tab()
                .map(|t| t.url.as_str())
                .unwrap_or("");
            win.cached_active_bookmarked =
                !active_url.is_empty() && self.cached_bookmarked_urls.contains(active_url);
        }
    }

    fn sync_window(&mut self, window_id: WindowId) {
        let active_dl = self.downloads.active_count();
        if let Some(win) = self.windows.get_mut(&window_id) {
            win.last_synced_downloads_count = active_dl;
            let cfg = self.config.read().unwrap_or_else(|e| e.into_inner());
            let pol = self.nav_policy.read().unwrap_or_else(|e| e.into_inner());
            win.push_state_sync(&cfg, &pol, active_dl);
        }
    }

    fn collect_session_snapshot(&self) -> (Vec<SessionGroupRecord>, Vec<SessionTabRecord>, u64) {
        let mut all_groups: Vec<SessionGroupRecord> = Vec::new();
        let mut all_tabs: Vec<SessionTabRecord> = Vec::new();
        let mut seen_groups: HashSet<String> = HashSet::new();

        for (idx, win) in self
            .windows
            .values()
            .filter(|w| !w.is_private)
            .enumerate()
        {
            let (groups, tabs) = win.tabs.to_session_records(idx);
            for g in groups {
                if seen_groups.insert(g.id.clone()) {
                    all_groups.push(g);
                }
            }
            all_tabs.extend(tabs.into_iter().filter(|t| {
                t.group_id.as_deref() != Some("goon_corner") && !t.url.starts_with("about:goon")
            }));
        }

        let mut hasher = DefaultHasher::new();
        all_groups.len().hash(&mut hasher);
        for g in &all_groups {
            g.id.hash(&mut hasher);
            g.name.hash(&mut hasher);
            g.color.hash(&mut hasher);
        }
        all_tabs.len().hash(&mut hasher);
        for t in &all_tabs {
            t.window_idx.hash(&mut hasher);
            t.tab_order.hash(&mut hasher);
            t.url.hash(&mut hasher);
            t.title.hash(&mut hasher);
            t.pinned.hash(&mut hasher);
            t.group_id.hash(&mut hasher);
            t.is_sleeping.hash(&mut hasher);
            t.active.hash(&mut hasher);
        }
        (all_groups, all_tabs, hasher.finish())
    }

    fn persist_session(&mut self) {
        let (all_groups, all_tabs, hash) = self.collect_session_snapshot();
        self.last_session_hash = Some(hash);
        if let Err(e) = self.storage.save_session(all_groups, all_tabs) {
            warn!("Failed to persist session: {e}");
        }
    }

    fn persist_session_if_dirty_async(&mut self) {
        let (all_groups, all_tabs, hash) = self.collect_session_snapshot();
        if self.last_session_hash == Some(hash) {
            return;
        }
        self.last_session_hash = Some(hash);
        self.storage.save_session_fire_and_forget(all_groups, all_tabs);
    }

    fn shutdown_cleanly(&mut self) {
        let clear_on_exit = self
            .config
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .privacy
            .clear_on_exit;

        if clear_on_exit {
            let _ = self.storage.clear_history_range(ClearTimeRange::AllTime);
            let _ = self.storage.save_session(Vec::new(), Vec::new());
        } else if !self.windows.is_empty() {
            self.persist_session();
        }
        let _ = self.storage.set_clean_exit(true);
        if let Some(handle) = self.storage_handle.take() {
            handle.shutdown();
        }
    }
}
