use crate::browser::events::AppEvent;
use crate::browser::protocol::{protocol_to_display_about, resolve_about_to_protocol};
use crate::browser::webview_host::{
    build_chrome_webview, build_ext_popup_webview, build_omnibox_popup_webview,
    build_popup_webview, build_tab_webview, build_tab_webview_with_init, set_webview_low_memory,
    ContextPool, NavPolicy,
};
use crate::config::{AppConfig, TabLayout, ThemeMode};
use crate::core::extensions::ExtensionToolbarItem;
use crate::core::reader::ReaderStore;
use crate::core::shortcuts::ShortcutMap;
use crate::core::tabs::{TabId, TabManager};
use crate::error::{BrowserError, Result};
use crate::ipc::{ChromeStateSnapshot, FloatingMenuItem, HostEvent};
use crate::storage::bookmarks::Bookmark;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use tao::dpi::LogicalSize;
use tao::event_loop::{EventLoopProxy, EventLoopWindowTarget};
use tao::window::{Fullscreen, Icon, ResizeDirection, Window, WindowBuilder, WindowId};
use tracing::warn;
use url::Url;
use wry::dpi::{LogicalPosition, LogicalSize as WryLogicalSize};
use wry::{Rect, WebView};

#[cfg(target_os = "windows")]
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};

#[derive(Debug, Clone, Default)]
pub struct OverlayState {
    pub modal_open: bool,
    pub dropdown_height: u32,
    pub find_bar_open: bool,
    pub right_overlay_width: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct RectKey {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl RectKey {
    fn from_rect(rect: &Rect, scale: f64) -> Self {
        let pos = rect.position.to_logical::<f64>(scale);
        let sz = rect.size.to_logical::<f64>(scale);
        Self {
            x: pos.x.round() as i32,
            y: pos.y.round() as i32,
            w: sz.width.round() as i32,
            h: sz.height.round() as i32,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct TabViewState {
    last_bounds: Option<RectKey>,
    last_visible: Option<bool>,
    last_low_memory: Option<bool>,
    awaiting_first_paint: bool,
}

/// Manages a single browser window, its Chrome WebView, and its per-tab content WebViews.
pub struct BrowserWindow {
    pub id: WindowId,
    pub window: Window,
    pub chrome_webview: WebView,
    pub tab_webviews: HashMap<TabId, WebView>,
    pub tab_view_states: HashMap<TabId, TabViewState>,
    pub tabs: TabManager,
    pub is_private: bool,
    pub ctx_pool: ContextPool,
    pub reader_store: ReaderStore,
    pub shortcut_map: Arc<RwLock<ShortcutMap>>,
    pub has_dismissable_overlay: Arc<AtomicBool>,
    pub overlay: OverlayState,
    pub cached_toolbar_bookmarks: Vec<Bookmark>,
    pub cached_extensions: Vec<ExtensionToolbarItem>,
    pub cached_bookmarks_version: u64,
    pub cached_active_bookmarked: bool,
    pub panic_active: bool,
    pub pre_panic_muted_ids: Vec<TabId>,
    pub split_tab_id: Option<TabId>,
    pub split_ratio: f64,
    pub active_workspace: Option<String>,
    pub compact_mode: bool,
    pub compact_reveal: bool,
    pub notes_panel_open: bool,
    pub cached_active_force_dark: bool,
    pub live_ram_mb: usize,
    pub live_process_count: usize,
    pub last_synced_downloads_count: usize,
    pub last_chrome_size: Option<(i32, i32)>,
    pub is_minimized: bool,
    pub last_maximized: bool,
    pub is_fullscreen: bool,
    pub browser_fullscreen: bool,
    pub page_fullscreen: bool,
    pub was_maximized_before_fs: bool,
    pub pre_fs_rect: Option<(i32, i32, i32, i32)>,
    pub menu_popup: Option<(Window, WebView)>,
    pub menu_popup_opened_at: Option<std::time::Instant>,
    pub menu_popup_closed_by_blur_at: Option<std::time::Instant>,
    pub omnibox_popup: Option<(Window, WebView)>,
    pub omnibox_popup_ready: bool,
}

impl BrowserWindow {
    #[allow(clippy::too_many_arguments)]
    pub fn create(
        event_loop: &EventLoopWindowTarget<AppEvent>,
        is_private: bool,
        mut ctx_pool: ContextPool,
        config: Arc<RwLock<AppConfig>>,
        user_chrome_css: Arc<String>,
        shortcut_map: Arc<RwLock<ShortcutMap>>,
        proxy: EventLoopProxy<AppEvent>,
    ) -> Result<Self> {
        let title = if is_private {
            "Rustplorer — Private Browsing"
        } else {
            "Rustplorer"
        };

        let icon = build_app_icon();
        let builder = WindowBuilder::new()
            .with_title(title)
            .with_decorations(false)
            .with_window_icon(icon.clone())
            .with_inner_size(LogicalSize::new(1360.0, 860.0))
            .with_min_inner_size(LogicalSize::new(720.0, 480.0));

        #[cfg(target_os = "windows")]
        let builder = builder
            .with_undecorated_shadow(true)
            .with_taskbar_icon(icon);

        let window = builder
            .build(event_loop)
            .map_err(|e| BrowserError::Window(e.to_string()))?;
        apply_win11_dark_mode(&window);

        let window_id = window.id();
        let chrome_webview = build_chrome_webview(
            &window,
            window_id,
            &mut ctx_pool,
            config.clone(),
            user_chrome_css,
            shortcut_map.clone(),
            proxy,
        )?;

        let default_groups = {
            let cfg = config.read().unwrap_or_else(|e| e.into_inner());
            cfg.tabs.default_groups.clone()
        };

        let last_maximized = window.is_maximized();
        let init_size = window.inner_size().to_logical::<f64>(window.scale_factor());

        Ok(Self {
            id: window_id,
            window,
            chrome_webview,
            tab_webviews: HashMap::new(),
            tab_view_states: HashMap::new(),
            tabs: TabManager::new(&default_groups),
            is_private,
            ctx_pool,
            reader_store: ReaderStore::new(),
            shortcut_map,
            has_dismissable_overlay: Arc::new(AtomicBool::new(false)),
            overlay: OverlayState::default(),
            cached_toolbar_bookmarks: Vec::new(),
            cached_extensions: Vec::new(),
            cached_bookmarks_version: 0,
            cached_active_bookmarked: false,
            panic_active: false,
            pre_panic_muted_ids: Vec::new(),
            split_tab_id: None,
            split_ratio: 0.5,
            active_workspace: None,
            compact_mode: false,
            compact_reveal: false,
            notes_panel_open: false,
            cached_active_force_dark: false,
            live_ram_mb: 0,
            live_process_count: 1,
            last_synced_downloads_count: 0,
            last_chrome_size: Some((
                init_size.width.max(100.0).round() as i32,
                init_size.height.max(100.0).round() as i32,
            )),
            is_minimized: false,
            last_maximized,
            is_fullscreen: false,
            browser_fullscreen: false,
            page_fullscreen: false,
            was_maximized_before_fs: false,
            pre_fs_rect: None,
            menu_popup: None,
            menu_popup_opened_at: None,
            menu_popup_closed_by_blur_at: None,
            omnibox_popup: None,
            omnibox_popup_ready: false,
        })
    }

    /// Toggles browser-initiated fullscreen (F11).
    pub fn set_fullscreen(&mut self, active: bool, config: &AppConfig) {
        self.browser_fullscreen = active;
        if !active {
            self.page_fullscreen = false;
        }
        self.apply_fullscreen_state(config);
    }

    /// Updates page-initiated HTML5 fullscreen without clobbering F11 browser fullscreen.
    pub fn set_page_fullscreen(&mut self, active: bool, config: &AppConfig) {
        if self.page_fullscreen == active {
            return;
        }
        self.page_fullscreen = active;
        self.apply_fullscreen_state(config);
    }

    fn apply_fullscreen_state(&mut self, config: &AppConfig) {
        self.close_menu_popup();
        self.hide_omnibox_popup();
        let active = self.browser_fullscreen || self.page_fullscreen;
        if self.is_fullscreen == active {
            return;
        }
        self.is_fullscreen = active;
        if active {
            self.overlay.modal_open = false;
            self.overlay.dropdown_height = 0;
            self.overlay.find_bar_open = false;
            self.sync_overlay_flag();
            let monitor = self.window.current_monitor();
            self.was_maximized_before_fs = self.window.is_maximized();
            self.pre_fs_rect = capture_window_rect(&self.window);
            if self.was_maximized_before_fs {
                self.window.set_maximized(false);
            }
            self.window
                .set_fullscreen(Some(Fullscreen::Borderless(monitor)));
        } else {
            self.window.set_fullscreen(None);
            let saved_rect = self.pre_fs_rect.take();
            if self.was_maximized_before_fs {
                self.was_maximized_before_fs = false;
                if let Some(rect) = saved_rect {
                    restore_window_rect(&self.window, rect);
                }
                self.window.set_maximized(true);
            } else if let Some(rect) = saved_rect {
                restore_window_rect(&self.window, rect);
            }
            self.last_chrome_size = None;
        }
        self.last_maximized = self.window.is_maximized();
        self.relayout(config);
    }

    pub fn sync_overlay_flag(&self) {
        self.has_dismissable_overlay.store(
            self.overlay.modal_open || self.overlay.find_bar_open,
            Ordering::Relaxed,
        );
    }

    pub fn focus_chrome(&self) {
        self.window.set_focus();
        let _ = self.chrome_webview.focus();
    }

    /// Computes exact content WebView bounds in logical pixels, accounting for layout and overlays.
    pub fn content_bounds(&self, config: &AppConfig) -> Rect {
        let scale = self.window.scale_factor();
        let size = self.window.inner_size().to_logical::<f64>(scale);
        let win_w = size.width.max(300.0);
        let win_h = size.height.max(240.0);

        if self.is_fullscreen {
            return Rect {
                position: LogicalPosition::new(0.0, 0.0).into(),
                size: WryLogicalSize::new(win_w, win_h).into(),
            };
        }

        let bookmarks_h = if config.appearance.show_bookmarks_bar {
            30.0
        } else {
            0.0
        };
        let find_h = if self.overlay.find_bar_open {
            42.0
        } else {
            0.0
        };
        let dropdown_h = self.overlay.dropdown_height as f64;
        let is_max = self.window.is_maximized();
        let frame_pad = if is_max { 0.0 } else { 4.0 };
        let notes_w: f64 = if self.notes_panel_open { 320.0 } else { 0.0 };
        let right_reserve = notes_w.max(self.overlay.right_overlay_width as f64);

        let (left_x, base_top_y) = if self.compact_mode && !self.compact_reveal {
            (frame_pad, 6.0)
        } else {
            match config.appearance.tab_layout {
                TabLayout::Horizontal => (frame_pad, 42.0 + 44.0 + bookmarks_h),
                TabLayout::Vertical => (
                    (config.appearance.sidebar_width as f64).clamp(160.0, win_w * 0.45),
                    44.0 + bookmarks_h,
                ),
            }
        };

        let top_y = (base_top_y + find_h + dropdown_h).min(win_h - 40.0);
        let content_w = (win_w - left_x - frame_pad - right_reserve).max(100.0);
        let content_h = (win_h - top_y - frame_pad).max(40.0);

        Rect {
            position: LogicalPosition::new(left_x, top_y).into(),
            size: WryLogicalSize::new(content_w, content_h).into(),
        }
    }

    /// Computes left & right pane bounds for Split View with a 6px interactive divider gap.
    pub fn split_bounds(&self, config: &AppConfig) -> (Rect, Rect) {
        let scale = self.window.scale_factor();
        let full = self.content_bounds(config);
        let pos = full.position.to_logical::<f64>(scale);
        let sz = full.size.to_logical::<f64>(scale);
        let gap = 6.0;
        let usable_w = (sz.width - gap).max(120.0);
        let ratio = self.split_ratio.clamp(0.25, 0.75);
        let w1 = (usable_w * ratio).round().max(60.0);
        let w2 = (usable_w - w1).max(60.0);

        let left_rect = Rect {
            position: LogicalPosition::new(pos.x, pos.y).into(),
            size: WryLogicalSize::new(w1, sz.height).into(),
        };
        let right_rect = Rect {
            position: LogicalPosition::new(pos.x + w1 + gap, pos.y).into(),
            size: WryLogicalSize::new(w2, sz.height).into(),
        };
        (left_rect, right_rect)
    }

    /// Returns physical-pixel viewport coordinates for screenshot capture.
    pub fn physical_content_rect(&self, config: &AppConfig) -> (i32, i32, i32, i32, u32, u32) {
        let scale = self.window.scale_factor();
        let pos = self
            .window
            .inner_position()
            .unwrap_or_default();
        let bounds = self.content_bounds(config);
        let lp = bounds.position.to_logical::<f64>(scale);
        let ls = bounds.size.to_logical::<f64>(scale);
        (
            pos.x,
            pos.y,
            (lp.x * scale).round() as i32,
            (lp.y * scale).round() as i32,
            (ls.width * scale).round().max(1.0) as u32,
            (ls.height * scale).round().max(1.0) as u32,
        )
    }

    pub fn relayout(&mut self, config: &AppConfig) {
        let scale = self.window.scale_factor();
        let size = self.window.inner_size().to_logical::<f64>(scale);
        let cw = size.width.max(100.0);
        let ch = size.height.max(100.0);
        let chrome_key = (cw.round() as i32, ch.round() as i32);
        if self.last_chrome_size != Some(chrome_key) {
            let full = Rect {
                position: LogicalPosition::new(0.0, 0.0).into(),
                size: WryLogicalSize::new(cw, ch).into(),
            };
            if let Err(e) = self.chrome_webview.set_bounds(full) {
                warn!("Failed to resize chrome webview: {e}");
            } else {
                self.last_chrome_size = Some(chrome_key);
            }
        }

        let active_id = self.tabs.active_tab_id.as_deref().map(str::to_string);
        let valid_split_id = self
            .split_tab_id
            .as_deref()
            .filter(|sid| active_id.as_deref() != Some(*sid) && self.tab_webviews.contains_key(*sid))
            .map(str::to_string);

        if let Some(split_id) = valid_split_id {
            let (left_rect, right_rect) = self.split_bounds(config);
            let left_key = RectKey::from_rect(&left_rect, scale);
            let right_key = RectKey::from_rect(&right_rect, scale);
            for (tid, wv) in &self.tab_webviews {
                let is_left = active_id.as_deref() == Some(tid.as_str());
                let is_right = tid.as_str() == split_id.as_str();
                let low = !(is_left || is_right) || self.panic_active || self.is_minimized;
                let st = self.tab_view_states.entry(tid.clone()).or_default();
                let show = (is_left || is_right)
                    && !self.overlay.modal_open
                    && !self.panic_active
                    && !st.awaiting_first_paint;
                if show {
                    let (target_rect, target_key) = if is_left {
                        (left_rect, left_key)
                    } else {
                        (right_rect, right_key)
                    };
                    if st.last_bounds != Some(target_key) {
                        let _ = wv.set_bounds(target_rect);
                        st.last_bounds = Some(target_key);
                    }
                }
                if st.last_visible != Some(show) {
                    let _ = wv.set_visible(show);
                    st.last_visible = Some(show);
                }
                if st.last_low_memory != Some(low) {
                    set_webview_low_memory(wv, low);
                    st.last_low_memory = Some(low);
                }
            }
        } else {
            let content_rect = self.content_bounds(config);
            let content_key = RectKey::from_rect(&content_rect, scale);
            for (tid, wv) in &self.tab_webviews {
                let is_active = active_id.as_deref() == Some(tid.as_str());
                let low = !is_active || self.panic_active || self.is_minimized;
                let st = self.tab_view_states.entry(tid.clone()).or_default();
                let should_show = is_active
                    && !self.overlay.modal_open
                    && !self.panic_active
                    && !st.awaiting_first_paint;
                if should_show && st.last_bounds != Some(content_key) {
                    let _ = wv.set_bounds(content_rect);
                    st.last_bounds = Some(content_key);
                }
                if st.last_visible != Some(should_show) {
                    let _ = wv.set_visible(should_show);
                    st.last_visible = Some(should_show);
                }
                if st.last_low_memory != Some(low) {
                    set_webview_low_memory(wv, low);
                    st.last_low_memory = Some(low);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_new_tab(
        &mut self,
        url: String,
        group_id: Option<String>,
        make_active: bool,
        config: Arc<RwLock<AppConfig>>,
        nav_policy: Arc<RwLock<NavPolicy>>,
        user_content_css: &str,
        proxy: EventLoopProxy<AppEvent>,
    ) -> Result<TabId> {
        self.open_extension_tab_with_init(
            url,
            group_id,
            make_active,
            None,
            config,
            nav_policy,
            user_content_css,
            proxy,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_extension_tab_with_init(
        &mut self,
        url: String,
        group_id: Option<String>,
        make_active: bool,
        extra_init_script: Option<&str>,
        config: Arc<RwLock<AppConfig>>,
        nav_policy: Arc<RwLock<NavPolicy>>,
        user_content_css: &str,
        proxy: EventLoopProxy<AppEvent>,
    ) -> Result<TabId> {
        let display_url = protocol_to_display_about(&url);
        let tab_id = self.tabs.open_tab(display_url.clone(), group_id.clone(), make_active);

        let cfg_snap = config.read().unwrap_or_else(|e| e.into_inner()).clone();
        if !make_active && cfg_snap.tabs.lazy_background_tabs {
            if let Some(tab) = self.tabs.get_tab_mut(&tab_id) {
                tab.is_sleeping = true;
                tab.is_loading = false;
            }
            return Ok(tab_id);
        }

        let bounds = self.content_bounds(&cfg_snap);
        let wv = build_tab_webview_with_init(
            &self.window,
            self.id,
            &tab_id,
            &display_url,
            group_id.as_deref(),
            self.is_private,
            false,
            bounds,
            false,
            &mut self.ctx_pool,
            config,
            nav_policy,
            user_content_css,
            self.shortcut_map.clone(),
            self.has_dismissable_overlay.clone(),
            proxy.clone(),
            extra_init_script,
        )?;

        let low_mem = !make_active || self.panic_active || self.is_minimized;
        set_webview_low_memory(&wv, low_mem);
        let scale = self.window.scale_factor();
        self.tab_view_states.insert(
            tab_id.clone(),
            TabViewState {
                last_bounds: Some(RectKey::from_rect(&bounds, scale)),
                last_visible: Some(false),
                last_low_memory: Some(low_mem),
                awaiting_first_paint: true,
            },
        );
        self.tab_webviews.insert(tab_id.clone(), wv);
        if make_active {
            if self.page_fullscreen {
                self.page_fullscreen = false;
                self.apply_fullscreen_state(&cfg_snap);
            }
            self.hide_inactive_tabs(&tab_id);
        }
        Self::spawn_tab_reveal_fallback(proxy, self.id, tab_id.clone());
        self.enforce_ram_budget(cfg_snap.tabs.max_loaded_tabs);
        if make_active {
            self.relayout(&cfg_snap);
        }
        Ok(tab_id)
    }

    /// Ensures `tab_id` has a materialized WebView without changing the active tab.
    #[allow(clippy::too_many_arguments)]
    pub fn ensure_tab_materialized(
        &mut self,
        tab_id: &str,
        config: Arc<RwLock<AppConfig>>,
        nav_policy: Arc<RwLock<NavPolicy>>,
        user_content_css: &str,
        proxy: EventLoopProxy<AppEvent>,
    ) -> Result<()> {
        if self.tab_webviews.contains_key(tab_id) {
            if let Some(tab) = self.tabs.get_tab_mut(tab_id) {
                tab.is_sleeping = false;
            }
            return Ok(());
        }
        let cfg_snap = config.read().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(tab) = self.tabs.get_tab(tab_id).cloned() {
            let bounds = self.content_bounds(&cfg_snap);
            let wv = build_tab_webview(
                &self.window,
                self.id,
                &tab.id,
                &tab.url,
                tab.group_id.as_deref(),
                self.is_private,
                tab.is_muted,
                bounds,
                false,
                &mut self.ctx_pool,
                config,
                nav_policy,
                user_content_css,
                self.shortcut_map.clone(),
                self.has_dismissable_overlay.clone(),
                proxy.clone(),
            )?;
            let _ = wv.zoom(tab.zoom_level);
            set_webview_low_memory(&wv, true);
            let scale = self.window.scale_factor();
            self.tab_view_states.insert(
                tab.id.clone(),
                TabViewState {
                    last_bounds: Some(RectKey::from_rect(&bounds, scale)),
                    last_visible: Some(false),
                    last_low_memory: Some(true),
                    awaiting_first_paint: true,
                },
            );
            self.tab_webviews.insert(tab.id.clone(), wv);
            Self::spawn_tab_reveal_fallback(proxy, self.id, tab.id);
        }
        if let Some(tab) = self.tabs.get_tab_mut(tab_id) {
            tab.is_sleeping = false;
            tab.is_loading = !tab.url.starts_with("about:");
        }
        Ok(())
    }

    /// Ensures the active tab has a materialized WebView (waking it up if it was sleeping).
    #[allow(clippy::too_many_arguments)]
    pub fn activate_tab(
        &mut self,
        tab_id: &str,
        config: Arc<RwLock<AppConfig>>,
        nav_policy: Arc<RwLock<NavPolicy>>,
        user_content_css: &str,
        proxy: EventLoopProxy<AppEvent>,
    ) -> Result<()> {
        let prev_active = self.tabs.active_tab_id.clone();
        if !self.tabs.set_active(tab_id) {
            return Ok(());
        }

        if self.split_tab_id.as_deref() == Some(tab_id) {
            self.split_tab_id = None;
        }

        let cfg_snap = config.read().unwrap_or_else(|e| e.into_inner()).clone();
        if prev_active.as_deref() != Some(tab_id) && self.page_fullscreen {
            self.page_fullscreen = false;
            self.apply_fullscreen_state(&cfg_snap);
        }
        if !self.tab_webviews.contains_key(tab_id) {
            if let Some(tab) = self.tabs.get_tab(tab_id).cloned() {
                let bounds = self.content_bounds(&cfg_snap);
                let wv = build_tab_webview(
                    &self.window,
                    self.id,
                    &tab.id,
                    &tab.url,
                    tab.group_id.as_deref(),
                    self.is_private,
                    tab.is_muted,
                    bounds,
                    false,
                    &mut self.ctx_pool,
                    config.clone(),
                    nav_policy,
                    user_content_css,
                    self.shortcut_map.clone(),
                    self.has_dismissable_overlay.clone(),
                    proxy.clone(),
                )?;
                let _ = wv.zoom(tab.zoom_level);
                let scale = self.window.scale_factor();
                self.tab_view_states.insert(
                    tab.id.clone(),
                    TabViewState {
                        last_bounds: Some(RectKey::from_rect(&bounds, scale)),
                        last_visible: Some(false),
                        last_low_memory: Some(self.panic_active || self.is_minimized),
                        awaiting_first_paint: true,
                    },
                );
                self.tab_webviews.insert(tab.id.clone(), wv);
                if let Some(t) = self.tabs.get_tab_mut(tab_id) {
                    t.is_loading = !t.url.starts_with("about:");
                }
                Self::spawn_tab_reveal_fallback(proxy, self.id, tab.id);
            }
        } else {
            let is_loaded = self
                .tabs
                .get_tab(tab_id)
                .map(|t| !t.is_loading)
                .unwrap_or(false);
            if is_loaded {
                if let Some(st) = self.tab_view_states.get_mut(tab_id) {
                    st.awaiting_first_paint = false;
                }
            }
        }

        self.hide_inactive_tabs(tab_id);
        self.enforce_ram_budget(cfg_snap.tabs.max_loaded_tabs);
        self.relayout(&cfg_snap);
        Ok(())
    }

    pub fn register_tab_webview(
        &mut self,
        tab_id: TabId,
        wv: WebView,
        bounds: Rect,
        low_memory: bool,
        proxy: EventLoopProxy<AppEvent>,
    ) {
        set_webview_low_memory(&wv, low_memory);
        let scale = self.window.scale_factor();
        self.tab_view_states.insert(
            tab_id.clone(),
            TabViewState {
                last_bounds: Some(RectKey::from_rect(&bounds, scale)),
                last_visible: Some(false),
                last_low_memory: Some(low_memory),
                awaiting_first_paint: true,
            },
        );
        self.tab_webviews.insert(tab_id.clone(), wv);
        Self::spawn_tab_reveal_fallback(proxy, self.id, tab_id);
    }

    pub fn spawn_tab_reveal_fallback(
        proxy: EventLoopProxy<AppEvent>,
        window_id: WindowId,
        tab_id: TabId,
    ) {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(250));
            let _ = proxy.send_event(AppEvent::RevealTabIfReady { window_id, tab_id });
        });
    }

    pub fn mark_tab_first_paint_ready(&mut self, tab_id: &str, config: &AppConfig) {
        if let Some(st) = self.tab_view_states.get_mut(tab_id) {
            if st.awaiting_first_paint {
                st.awaiting_first_paint = false;
                self.relayout(config);
            }
        }
    }

    fn hide_inactive_tabs(&mut self, active_id: &str) {
        let split_id = self.split_tab_id.clone();
        for (tid, wv) in &self.tab_webviews {
            let keep = tid == active_id || split_id.as_deref() == Some(tid.as_str());
            let low = !keep || self.panic_active || self.is_minimized;
            let st = self.tab_view_states.entry(tid.clone()).or_default();
            let show = keep && !self.overlay.modal_open && !self.panic_active && !st.awaiting_first_paint;
            if st.last_visible != Some(show) {
                let _ = wv.set_visible(show);
                st.last_visible = Some(show);
            }
            if st.last_low_memory != Some(low) {
                set_webview_low_memory(wv, low);
                st.last_low_memory = Some(low);
            }
        }
    }

    pub fn set_window_minimized_memory(&mut self, minimized: bool) {
        if self.is_minimized == minimized {
            return;
        }
        self.is_minimized = minimized;
        if minimized {
            self.hide_omnibox_popup();
            set_webview_low_memory(&self.chrome_webview, true);
            for (tid, wv) in &self.tab_webviews {
                let st = self.tab_view_states.entry(tid.clone()).or_default();
                if st.last_low_memory != Some(true) {
                    set_webview_low_memory(wv, true);
                    st.last_low_memory = Some(true);
                }
            }
        } else {
            let active_id = self.tabs.active_tab_id.clone();
            let split_id = self.split_tab_id.clone();
            for (tid, wv) in &self.tab_webviews {
                let keep = active_id.as_deref() == Some(tid.as_str())
                    || split_id.as_deref() == Some(tid.as_str());
                let low = !keep || self.panic_active;
                let st = self.tab_view_states.entry(tid.clone()).or_default();
                if st.last_low_memory != Some(low) {
                    set_webview_low_memory(wv, low);
                    st.last_low_memory = Some(low);
                }
            }
        }
    }

    pub fn enforce_ram_budget(&mut self, max_loaded: usize) {
        let loaded_ids: HashSet<String> = self.tab_webviews.keys().cloned().collect();
        let to_sleep = self.tabs.lru_eviction_candidates_excluding(
            max_loaded,
            &loaded_ids,
            self.split_tab_id.as_deref(),
        );
        for tid in to_sleep {
            self.sleep_tab(&tid);
        }
        self.prune_unused_containers();
    }

    pub fn free_background_ram(&mut self) -> usize {
        let candidates = self.tabs.all_background_sleep_candidates();
        let mut count = 0usize;
        for tid in candidates {
            if self.split_tab_id.as_deref() == Some(tid.as_str()) {
                continue;
            }
            if self.tab_webviews.remove(&tid).is_some() {
                self.tab_view_states.remove(&tid);
                if let Some(tab) = self.tabs.get_tab_mut(&tid) {
                    tab.is_sleeping = true;
                    tab.is_loading = false;
                }
                count += 1;
            }
        }
        self.prune_unused_containers();
        count
    }

    fn prune_unused_containers(&mut self) {
        let active_groups: HashSet<String> = self
            .tabs
            .tabs
            .iter()
            .filter(|t| self.tab_webviews.contains_key(&t.id))
            .filter_map(|t| t.group_id.clone())
            .collect();
        self.ctx_pool.prune_idle_containers(&active_groups);
    }

    pub fn mute_all_background(&mut self) {
        let active_id = self.tabs.active_tab_id.clone();
        for tab in &mut self.tabs.tabs {
            if Some(&tab.id) != active_id.as_ref() {
                tab.is_muted = true;
                if let Some(wv) = self.tab_webviews.get(&tab.id) {
                    let _ = wv.evaluate_script(
                        "window.__rpSetMuted && window.__rpSetMuted(true);",
                    );
                }
            }
        }
    }

    pub fn toggle_panic_mode(&mut self, config: &AppConfig) {
        if !self.panic_active {
            self.hide_omnibox_popup();
            self.panic_active = true;
            self.pre_panic_muted_ids.clear();
            for tab in &mut self.tabs.tabs {
                if !tab.is_muted {
                    self.pre_panic_muted_ids.push(tab.id.clone());
                    tab.is_muted = true;
                    if let Some(wv) = self.tab_webviews.get(&tab.id) {
                        let _ = wv.evaluate_script(
                            "window.__rpSetMuted && window.__rpSetMuted(true);",
                        );
                    }
                }
            }
            self.relayout(config);
            self.push_host_event(
                None,
                &HostEvent::PanicModeChanged {
                    active: true,
                    decoy_title: config.goon_corner.panic_decoy_title.clone(),
                    decoy_mode: config.goon_corner.panic_decoy_mode.clone(),
                },
            );
        } else {
            self.panic_active = false;
            let to_unmute: HashSet<String> = self.pre_panic_muted_ids.drain(..).collect();
            for tab in &mut self.tabs.tabs {
                if to_unmute.contains(&tab.id) {
                    tab.is_muted = false;
                    if let Some(wv) = self.tab_webviews.get(&tab.id) {
                        let _ = wv.evaluate_script(
                            "window.__rpSetMuted && window.__rpSetMuted(false);",
                        );
                    }
                }
            }
            self.relayout(config);
            self.push_host_event(
                None,
                &HostEvent::PanicModeChanged {
                    active: false,
                    decoy_title: config.goon_corner.panic_decoy_title.clone(),
                    decoy_mode: config.goon_corner.panic_decoy_mode.clone(),
                },
            );
        }
    }

    pub fn sleep_tab(&mut self, tab_id: &str) {
        if self.tabs.active_tab_id.as_deref() == Some(tab_id)
            || self.split_tab_id.as_deref() == Some(tab_id)
        {
            return;
        }
        if self.tab_webviews.remove(tab_id).is_some() {
            self.tab_view_states.remove(tab_id);
            if let Some(tab) = self.tabs.get_tab_mut(tab_id) {
                tab.is_sleeping = true;
                tab.is_loading = false;
            }
        }
    }

    pub fn close_tab(&mut self, tab_id: &str) {
        if self.split_tab_id.as_deref() == Some(tab_id) {
            self.split_tab_id = None;
        }
        self.tab_webviews.remove(tab_id);
        self.tab_view_states.remove(tab_id);
        self.reader_store.remove(tab_id);
        self.tabs.close_tab(tab_id);
        self.prune_unused_containers();
    }

    pub fn navigate_active(&mut self, url: &str) {
        let Some(active_id) = self.tabs.active_tab_id.clone() else {
            return;
        };
        self.reader_store.clear_request(&active_id);
        let resolved = resolve_about_to_protocol(url);
        let display = protocol_to_display_about(&resolved);

        if let Some(tab) = self.tabs.get_tab_mut(&active_id) {
            tab.url = display.clone();
            tab.is_loading = true;
            tab.blocked_count = 0;
            tab.is_history_nav = false;
            tab.is_reader_mode = display.starts_with("about:reader");
            tab.is_https = display.starts_with("https://")
                || display.starts_with("about:")
                || display.starts_with("rustplorer://");
            tab.mixed_content = false;
            tab.push_navigation(&display, &tab.title.clone());
        }

        if let Some(wv) = self.tab_webviews.get(&active_id) {
            if let Err(e) = wv.load_url(&resolved) {
                warn!("Failed to load URL {resolved}: {e}");
            }
        }
    }

    /// Loads a URL from the tab's Back/Forward history stack without truncating forward entries.
    pub fn load_history_url(&mut self, url: &str) {
        let Some(active_id) = self.tabs.active_tab_id.clone() else {
            return;
        };
        self.reader_store.clear_request(&active_id);
        let resolved = resolve_about_to_protocol(url);
        let display = protocol_to_display_about(&resolved);

        if let Some(tab) = self.tabs.get_tab_mut(&active_id) {
            tab.url = display.clone();
            tab.is_loading = true;
            tab.blocked_count = 0;
            tab.is_history_nav = true;
            tab.is_reader_mode = display.starts_with("about:reader");
            tab.is_https = display.starts_with("https://")
                || display.starts_with("about:")
                || display.starts_with("rustplorer://");
            tab.mixed_content = false;
        }

        if let Some(wv) = self.tab_webviews.get(&active_id) {
            if let Err(e) = wv.load_url(&resolved) {
                warn!("Failed to load history URL {resolved}: {e}");
            }
        }
    }

    pub fn active_webview(&self) -> Option<&WebView> {
        let id = self.tabs.active_tab_id.as_ref()?;
        self.tab_webviews.get(id)
    }

    pub fn push_host_event(&self, tab_id: Option<&str>, event: &HostEvent) {
        let Ok(json) = serde_json::to_string(event) else {
            return;
        };
        let script = format!("window.__rpReceive && window.__rpReceive({json});");
        if let Some(tid) = tab_id {
            if let Some(wv) = self.tab_webviews.get(tid) {
                let _ = wv.evaluate_script(&script);
            }
        } else {
            let _ = self.chrome_webview.evaluate_script(&script);
            // Only forward internal-page data events to open about:* tabs; never evaluate on websites.
            let is_internal_data = matches!(
                event,
                HostEvent::BookmarksData { .. }
                    | HostEvent::HistoryData { .. }
                    | HostEvent::DownloadsData { .. }
                    | HostEvent::ConfigData { .. }
                    | HostEvent::PrivacyReport { .. }
                    | HostEvent::NewTabData { .. }
                    | HostEvent::ReaderData { .. }
                    | HostEvent::GoonData { .. }
            );
            if is_internal_data {
                for tab in &self.tabs.tabs {
                    if tab.url.starts_with("about:") || tab.url.starts_with("rustplorer://") {
                        if let Some(wv) = self.tab_webviews.get(&tab.id) {
                            let _ = wv.evaluate_script(&script);
                        }
                    }
                }
            }
        }
    }

    pub fn push_state_sync(&self, config: &AppConfig, nav_policy: &NavPolicy, active_downloads_count: usize) {
        let active_tab = self.tabs.active_tab();
        let active_host = active_tab
            .and_then(|t| Url::parse(&t.url).ok())
            .and_then(|u| u.host_str().map(|s| s.to_ascii_lowercase()))
            .unwrap_or_default();

        let active_host_whitelisted =
            !active_host.is_empty() && nav_policy.whitelisted_hosts.contains(&active_host);

        let (active_history_stack, active_history_index) = active_tab
            .map(|t| (t.history_stack.clone(), t.history_index))
            .unwrap_or_default();

        let loaded_tabs_count = self.tab_webviews.len();
        let sleeping_tabs_count = self.tabs.tabs.iter().filter(|t| t.is_sleeping).count();
        let estimated_saved_mb = sleeping_tabs_count * 165;

        let snap = ChromeStateSnapshot {
            is_private: self.is_private,
            tabs: self.tabs.tabs.clone(),
            active_tab_id: self.tabs.active_tab_id.clone(),
            groups: self.tabs.groups.clone(),
            tab_layout: config.appearance.tab_layout,
            sidebar_width: config.appearance.sidebar_width,
            show_bookmarks_bar: config.appearance.show_bookmarks_bar,
            toolbar_bookmarks: self.cached_toolbar_bookmarks.clone(),
            active_is_bookmarked: self.cached_active_bookmarked,
            active_host,
            active_host_whitelisted,
            adblock_enabled: config.privacy.adblock_enabled,
            https_only: config.privacy.https_only,
            theme: config.appearance.theme,
            accent_color: config.appearance.accent_color.clone(),
            active_history_stack,
            active_history_index,
            active_downloads_count,
            loaded_tabs_count,
            sleeping_tabs_count,
            estimated_saved_mb,
            max_loaded_tabs: config.tabs.max_loaded_tabs,
            goon_corner_enabled: config.goon_corner.enabled,
            panic_active: self.panic_active,
            panic_decoy_title: config.goon_corner.panic_decoy_title.clone(),
            panic_decoy_mode: config.goon_corner.panic_decoy_mode.clone(),
            is_maximized: self.window.is_maximized(),
            split_tab_id: self.split_tab_id.clone(),
            split_ratio: self.split_ratio,
            active_workspace: self.active_workspace.clone(),
            compact_mode: self.compact_mode,
            compact_reveal: self.compact_reveal,
            active_force_dark: self.cached_active_force_dark,
            notes_panel_open: self.notes_panel_open,
            live_ram_mb: self.live_ram_mb,
            live_process_count: self.live_process_count,
            lazy_background_tabs: config.tabs.lazy_background_tabs,
            is_fullscreen: self.is_fullscreen,
            extensions: self.cached_extensions.clone(),
        };

        self.push_host_event(None, &HostEvent::StateSync { state: snap });
    }

    pub fn show_menu_popup(&mut self, popup_window_id: WindowId) {
        if let Some((ref popup_win, ref wv)) = self.menu_popup {
            if popup_win.id() == popup_window_id {
                popup_win.set_visible(true);
                popup_win.set_focus();
                let _ = wv.focus();
                self.menu_popup_opened_at = Some(std::time::Instant::now());
                self.menu_popup_closed_by_blur_at = None;
            }
        }
    }

    pub fn sync_webview_theme_backgrounds(&mut self, theme: ThemeMode) {
        let bg = if theme == ThemeMode::Light {
            (246, 247, 249, 255)
        } else {
            (24, 24, 27, 255)
        };
        let _ = self.chrome_webview.set_background_color(bg);
        for wv in self.tab_webviews.values() {
            let _ = wv.set_background_color(bg);
        }
        self.hide_omnibox_popup();
        self.omnibox_popup = None;
        self.omnibox_popup_ready = false;
    }

    pub fn close_menu_popup(&mut self) {
        self.hide_omnibox_popup();
        if let Some((w, _)) = self.menu_popup.take() {
            w.set_visible(false);
        }
        self.menu_popup_opened_at = None;
    }

    /// Shows or updates the non-focus-stealing floating omnibox autocomplete popup.
    #[allow(clippy::too_many_arguments)]
    pub fn show_omnibox_popup(
        &mut self,
        lx: f64,
        ly: f64,
        width: f64,
        items: &[crate::core::omnibox::AutocompleteItem],
        selected: i32,
        event_loop: &EventLoopWindowTarget<AppEvent>,
        config: &Arc<RwLock<AppConfig>>,
        user_chrome_css: &Arc<String>,
        proxy: EventLoopProxy<AppEvent>,
    ) {
        if items.is_empty()
            || self.is_minimized
            || self.is_fullscreen
            || self.panic_active
            || self.overlay.modal_open
            || !is_browser_window_active(&self.window)
        {
            self.hide_omnibox_popup();
            return;
        }

        let scale = self.window.scale_factor();
        let pos = self
            .window
            .inner_position()
            .unwrap_or_else(|_| tao::dpi::PhysicalPosition::new(0, 0));
        let inner = self.window.inner_size().to_logical::<f64>(scale);
        let win_w = inner.width.max(320.0);
        let win_h = inner.height.max(260.0);

        let popup_w = width.clamp(240.0, (win_w - 16.0).max(240.0));
        let max_h = (win_h - ly - 16.0).clamp(52.0, 380.0);
        let popup_h = (12.0 + (items.len() as f64) * 42.0).clamp(52.0, max_h);
        let clamped_x = lx.clamp(6.0, (win_w - popup_w - 6.0).max(6.0));
        let clamped_y = ly.clamp(6.0, (win_h - popup_h - 6.0).max(6.0));

        let x = pos.x + (clamped_x * scale).round() as i32;
        let y = pos.y + (clamped_y * scale).round() as i32;
        let pw = (popup_w * scale).round() as i32;
        let ph = (popup_h * scale).round() as i32;

        if self.omnibox_popup.is_none() {
            let is_light_theme = {
                let cfg = config.read().unwrap_or_else(|e| e.into_inner());
                cfg.appearance.theme == ThemeMode::Light
            };
            let mut wb = WindowBuilder::new()
                .with_title("Rustplorer Omnibox")
                .with_decorations(false)
                .with_resizable(false)
                .with_transparent(false)
                .with_visible(false)
                .with_inner_size(LogicalSize::new(popup_w, popup_h))
                .with_position(tao::dpi::PhysicalPosition::new(x, y));

            #[cfg(target_os = "windows")]
            {
                wb = wb
                    .with_owner_window(self.window.hwnd())
                    .with_undecorated_shadow(false)
                    .with_skip_taskbar(true);
            }

            let popup_win = match wb.build(event_loop) {
                Ok(w) => w,
                Err(e) => {
                    warn!("Failed to build omnibox popup window: {e}");
                    return;
                }
            };
            apply_omnibox_popup_win32_style(&popup_win, x, y, pw, ph, is_light_theme);

            match build_omnibox_popup_webview(
                &popup_win,
                self.window.id(),
                is_light_theme,
                &mut self.ctx_pool,
                config,
                user_chrome_css,
                proxy,
            ) {
                Ok(wv) => {
                    self.omnibox_popup = Some((popup_win, wv));
                    self.omnibox_popup_ready = true;
                }
                Err(e) => {
                    warn!("Failed to build omnibox popup webview: {e}");
                    return;
                }
            }
        }

        if let Some((ref popup_win, ref wv)) = self.omnibox_popup {
            show_window_noactivate(popup_win, x, y, pw, ph);
            let items_json = serde_json::to_string(items).unwrap_or_else(|_| "[]".into());
            let js = format!(
                "window.__RP_PENDING_AC={{items:{items_json},selected:{selected}}};window.__rpRenderAc&&window.__rpRenderAc({items_json},{selected});"
            );
            let _ = wv.evaluate_script(&js);
        }
    }

    /// Hides the floating omnibox autocomplete popup without destroying its WebView.
    pub fn hide_omnibox_popup(&mut self) {
        if let Some((ref w, _)) = self.omnibox_popup {
            #[cfg(target_os = "windows")]
            {
                #[link(name = "user32")]
                extern "system" {
                    fn ShowWindow(hwnd: isize, n_cmd_show: i32) -> i32;
                }
                const SW_HIDE: i32 = 0;
                unsafe {
                    ShowWindow(w.hwnd(), SW_HIDE);
                }
            }
            w.set_visible(false);
        }
    }

    pub fn is_omnibox_popup_id(&self, id: WindowId) -> bool {
        self.omnibox_popup
            .as_ref()
            .is_some_and(|(w, _)| w.id() == id)
    }

    pub fn destroy_all_popups(&mut self) {
        self.close_menu_popup();
        self.hide_omnibox_popup();
        self.omnibox_popup = None;
        self.omnibox_popup_ready = false;
    }

    pub fn close_menu_popup_from_blur(&mut self) {
        if self.menu_popup.is_some() {
            self.menu_popup_closed_by_blur_at = Some(std::time::Instant::now());
            self.close_menu_popup();
        }
    }

    pub fn menu_popup_recently_closed_by_blur(&self) -> bool {
        self.menu_popup_closed_by_blur_at
            .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(220))
    }

    pub fn is_menu_popup_id(&self, id: WindowId) -> bool {
        self.menu_popup
            .as_ref()
            .is_some_and(|(w, _)| w.id() == id)
    }

    pub fn menu_popup_within_grace(&self) -> bool {
        self.menu_popup_opened_at
            .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(250))
    }

    pub fn open_menu_popup(
        &mut self,
        event_loop: &EventLoopWindowTarget<AppEvent>,
        config: &Arc<RwLock<AppConfig>>,
        user_chrome_css: &Arc<String>,
        proxy: EventLoopProxy<AppEvent>,
    ) {
        let scale = self.window.scale_factor();
        let inner = self.window.inner_size().to_logical::<f64>(scale);
        let win_w = inner.width.max(320.0);
        let win_h = inner.height.max(300.0);

        let top_bar_h = {
            let cfg = config.read().unwrap_or_else(|e| e.into_inner());
            if self.compact_mode && !self.compact_reveal {
                10.0
            } else if cfg.appearance.tab_layout == TabLayout::Vertical {
                44.0
            } else {
                86.0
            }
        };

        let popup_w = 278.0;
        let popup_h = 820.0_f64.min((win_h - top_bar_h - 12.0).max(260.0));
        let lx = win_w - popup_w - 8.0;
        let ly = top_bar_h;

        self.spawn_popup_window(
            event_loop,
            "Rustplorer Menu",
            lx,
            ly,
            popup_w,
            popup_h,
            "rustplorer://chrome/menu.html",
            None,
            config,
            user_chrome_css,
            proxy,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_floating_menu(
        &mut self,
        lx: f64,
        ly: f64,
        width: f64,
        items: &[FloatingMenuItem],
        event_loop: &EventLoopWindowTarget<AppEvent>,
        config: &Arc<RwLock<AppConfig>>,
        user_chrome_css: &Arc<String>,
        proxy: EventLoopProxy<AppEvent>,
    ) {
        let item_count = items.iter().filter(|i| !i.separator).count() as f64;
        let sep_count = items.iter().filter(|i| i.separator).count() as f64;
        let popup_h = (16.0 + item_count * 25.5 + sep_count * 7.0).max(44.0);
        let items_json = serde_json::to_string(items).unwrap_or_else(|_| "[]".into());
        let init_script = format!("window.__RP_POPUP_ITEMS = {items_json};");

        self.spawn_popup_window(
            event_loop,
            "Rustplorer Popup",
            lx,
            ly,
            width,
            popup_h,
            "rustplorer://chrome/popup.html",
            Some(init_script),
            config,
            user_chrome_css,
            proxy,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_extension_popup(
        &mut self,
        title: &str,
        url: &str,
        init_script: String,
        lx: f64,
        ly: f64,
        event_loop: &EventLoopWindowTarget<AppEvent>,
        config: &Arc<RwLock<AppConfig>>,
        user_chrome_css: &Arc<String>,
        proxy: EventLoopProxy<AppEvent>,
    ) {
        self.spawn_popup_window(
            event_loop,
            title,
            lx,
            ly,
            340.0,
            390.0,
            url,
            Some(init_script),
            config,
            user_chrome_css,
            proxy,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_ext_popup_window(
        &mut self,
        ext_id: &str,
        title: &str,
        url: &str,
        init_script: String,
        lx: f64,
        ly: f64,
        event_loop: &EventLoopWindowTarget<AppEvent>,
        config: &Arc<RwLock<AppConfig>>,
        user_chrome_css: &Arc<String>,
        proxy: EventLoopProxy<AppEvent>,
    ) {
        self.spawn_popup_window_inner(
            event_loop,
            title,
            lx,
            ly,
            340.0,
            390.0,
            url,
            Some(init_script),
            Some(ext_id),
            config,
            user_chrome_css,
            proxy,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_popup_window(
        &mut self,
        event_loop: &EventLoopWindowTarget<AppEvent>,
        title: &str,
        lx: f64,
        ly: f64,
        width: f64,
        height: f64,
        url: &str,
        init_script: Option<String>,
        config: &Arc<RwLock<AppConfig>>,
        user_chrome_css: &Arc<String>,
        proxy: EventLoopProxy<AppEvent>,
    ) {
        self.spawn_popup_window_inner(
            event_loop,
            title,
            lx,
            ly,
            width,
            height,
            url,
            init_script,
            None,
            config,
            user_chrome_css,
            proxy,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_popup_window_inner(
        &mut self,
        event_loop: &EventLoopWindowTarget<AppEvent>,
        title: &str,
        lx: f64,
        ly: f64,
        width: f64,
        height: f64,
        url: &str,
        init_script: Option<String>,
        ext_id: Option<&str>,
        config: &Arc<RwLock<AppConfig>>,
        user_chrome_css: &Arc<String>,
        proxy: EventLoopProxy<AppEvent>,
    ) {
        self.close_menu_popup();

        let scale = self.window.scale_factor();
        let pos = self
            .window
            .inner_position()
            .unwrap_or_else(|_| tao::dpi::PhysicalPosition::new(0, 0));
        let inner = self.window.inner_size().to_logical::<f64>(scale);
        let win_w = inner.width.max(320.0);
        let win_h = inner.height.max(260.0);

        let popup_w = width.clamp(160.0, (win_w - 16.0).max(160.0));
        let popup_h = height.clamp(48.0, (win_h - 16.0).max(80.0));
        let clamped_x = lx.clamp(6.0, (win_w - popup_w - 6.0).max(6.0));
        let clamped_y = ly.clamp(6.0, (win_h - popup_h - 6.0).max(6.0));

        let x = pos.x + (clamped_x * scale).round() as i32;
        let y = pos.y + (clamped_y * scale).round() as i32;

        let is_light_theme = {
            let cfg = config.read().unwrap_or_else(|e| e.into_inner());
            cfg.appearance.theme == ThemeMode::Light
        };

        let mut wb = WindowBuilder::new()
            .with_title(title)
            .with_decorations(false)
            .with_resizable(false)
            .with_transparent(false)
            .with_visible(false)
            .with_inner_size(LogicalSize::new(popup_w, popup_h))
            .with_position(tao::dpi::PhysicalPosition::new(x, y));

        #[cfg(target_os = "windows")]
        {
            wb = wb
                .with_owner_window(self.window.hwnd())
                .with_undecorated_shadow(false)
                .with_skip_taskbar(true);
        }

        let popup_win = match wb.build(event_loop) {
            Ok(w) => w,
            Err(e) => {
                warn!("Failed to build popup window: {e}");
                return;
            }
        };
        apply_popup_win32_style(
            &popup_win,
            x,
            y,
            (popup_w * scale).round() as i32,
            (popup_h * scale).round() as i32,
            is_light_theme,
        );

        let parent_wid = self.window.id();
        let wv_res = if let Some(eid) = ext_id {
            build_ext_popup_webview(
                &popup_win,
                parent_wid,
                eid,
                url,
                init_script,
                is_light_theme,
                &mut self.ctx_pool,
                config,
                user_chrome_css,
                proxy,
            )
        } else {
            build_popup_webview(
                &popup_win,
                parent_wid,
                url,
                init_script,
                is_light_theme,
                &mut self.ctx_pool,
                config,
                user_chrome_css,
                proxy,
            )
        };
        match wv_res {
            Ok(wv) => {
                // Keep popup hidden until PopupReady fires on PageLoadEvent::Finished to prevent black flash
                self.menu_popup = Some((popup_win, wv));
                self.menu_popup_opened_at = Some(std::time::Instant::now());
                self.menu_popup_closed_by_blur_at = None;
            }
            Err(e) => {
                warn!("Failed to build popup webview: {e}");
            }
        }
    }

    pub fn begin_resize(&self, dir_str: &str) {
        let dir = match dir_str {
            "n" => ResizeDirection::North,
            "s" => ResizeDirection::South,
            "e" => ResizeDirection::East,
            "w" => ResizeDirection::West,
            "ne" => ResizeDirection::NorthEast,
            "nw" => ResizeDirection::NorthWest,
            "se" => ResizeDirection::SouthEast,
            "sw" => ResizeDirection::SouthWest,
            _ => return,
        };
        let _ = self.window.drag_resize_window(dir);
    }
}

#[cfg(target_os = "windows")]
fn apply_popup_win32_style(window: &Window, x: i32, y: i32, w: i32, h: i32, is_light: bool) {
    #[link(name = "user32")]
    extern "system" {
        fn GetWindowLongW(hwnd: isize, index: i32) -> i32;
        fn SetWindowLongW(hwnd: isize, index: i32, new_long: i32) -> i32;
        fn SetWindowPos(
            hwnd: isize,
            insert_after: isize,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
    }
    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: isize,
            dw_attribute: u32,
            pv_attribute: *const std::ffi::c_void,
            cb_attribute: u32,
        ) -> i32;
    }
    const GWL_STYLE: i32 = -16;
    const GWL_EXSTYLE: i32 = -20;
    const WS_CAPTION: i32 = 0x00C0_0000;
    const WS_THICKFRAME: i32 = 0x0004_0000;
    const WS_BORDER: i32 = 0x0080_0000;
    const WS_SYSMENU: i32 = 0x0008_0000;
    const WS_MINIMIZEBOX: i32 = 0x0002_0000;
    const WS_MAXIMIZEBOX: i32 = 0x0001_0000;
    const WS_POPUP: i32 = i32::MIN;
    const WS_EX_TOPMOST: i32 = 0x0000_0008;
    const WS_EX_WINDOWEDGE: i32 = 0x0000_0100;
    const WS_EX_DLGMODALFRAME: i32 = 0x0000_0001;
    const WS_EX_CLIENTEDGE: i32 = 0x0000_0200;
    const SWP_FRAMECHANGED: u32 = 0x0020;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    let hwnd = window.hwnd();
    let dark: i32 = if is_light { 0 } else { 1 };
    let round: i32 = 2;
    let border_color: u32 = if is_light { 0x00d8_d4d4 } else { 0x0036_2a2a };
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_STYLE);
        let next_style = (style
            & !(WS_CAPTION
                | WS_THICKFRAME
                | WS_BORDER
                | WS_SYSMENU
                | WS_MINIMIZEBOX
                | WS_MAXIMIZEBOX))
            | WS_POPUP;
        SetWindowLongW(hwnd, GWL_STYLE, next_style);
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
        let next_ex =
            ex & !(WS_EX_WINDOWEDGE | WS_EX_DLGMODALFRAME | WS_EX_CLIENTEDGE | WS_EX_TOPMOST);
        SetWindowLongW(hwnd, GWL_EXSTYLE, next_ex);
        SetWindowPos(
            hwnd,
            0,
            x,
            y,
            w,
            h,
            SWP_FRAMECHANGED | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            20,
            (&dark as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            33,
            (&round as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            34,
            (&border_color as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

#[cfg(not(target_os = "windows"))]
fn apply_popup_win32_style(_window: &Window, _x: i32, _y: i32, _w: i32, _h: i32, _is_light: bool) {}

#[cfg(target_os = "windows")]
fn apply_omnibox_popup_win32_style(
    window: &Window,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    is_light: bool,
) {
    #[link(name = "user32")]
    extern "system" {
        fn GetWindowLongW(hwnd: isize, index: i32) -> i32;
        fn SetWindowLongW(hwnd: isize, index: i32, new_long: i32) -> i32;
        fn SetWindowPos(
            hwnd: isize,
            insert_after: isize,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
    }
    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: isize,
            dw_attribute: u32,
            pv_attribute: *const std::ffi::c_void,
            cb_attribute: u32,
        ) -> i32;
    }
    const GWL_STYLE: i32 = -16;
    const GWL_EXSTYLE: i32 = -20;
    const WS_CAPTION: i32 = 0x00C0_0000;
    const WS_THICKFRAME: i32 = 0x0004_0000;
    const WS_BORDER: i32 = 0x0080_0000;
    const WS_SYSMENU: i32 = 0x0008_0000;
    const WS_MINIMIZEBOX: i32 = 0x0002_0000;
    const WS_MAXIMIZEBOX: i32 = 0x0001_0000;
    const WS_POPUP: i32 = i32::MIN;
    const WS_EX_TOPMOST: i32 = 0x0000_0008;
    const WS_EX_WINDOWEDGE: i32 = 0x0000_0100;
    const WS_EX_DLGMODALFRAME: i32 = 0x0000_0001;
    const WS_EX_CLIENTEDGE: i32 = 0x0000_0200;
    const WS_EX_TOOLWINDOW: i32 = 0x0000_0080;
    const WS_EX_NOACTIVATE: i32 = 0x0800_0000;
    const SWP_FRAMECHANGED: u32 = 0x0020;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    let hwnd = window.hwnd();
    let dark: i32 = if is_light { 0 } else { 1 };
    let round: i32 = 2;
    let border_color: u32 = if is_light { 0x00d8_d4d4 } else { 0x0036_2a2a };
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_STYLE);
        let next_style = (style
            & !(WS_CAPTION
                | WS_THICKFRAME
                | WS_BORDER
                | WS_SYSMENU
                | WS_MINIMIZEBOX
                | WS_MAXIMIZEBOX))
            | WS_POPUP;
        SetWindowLongW(hwnd, GWL_STYLE, next_style);
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
        let next_ex = (ex
            & !(WS_EX_WINDOWEDGE | WS_EX_DLGMODALFRAME | WS_EX_CLIENTEDGE | WS_EX_TOPMOST))
            | WS_EX_TOOLWINDOW
            | WS_EX_NOACTIVATE;
        SetWindowLongW(hwnd, GWL_EXSTYLE, next_ex);
        SetWindowPos(
            hwnd,
            0,
            x,
            y,
            w,
            h,
            SWP_FRAMECHANGED | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            20,
            (&dark as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            33,
            (&round as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            34,
            (&border_color as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

#[cfg(not(target_os = "windows"))]
fn apply_omnibox_popup_win32_style(
    _window: &Window,
    _x: i32,
    _y: i32,
    _w: i32,
    _h: i32,
    _is_light: bool,
) {
}

#[cfg(target_os = "windows")]
pub(crate) fn is_browser_window_active(window: &Window) -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn GetForegroundWindow() -> isize;
        fn GetAncestor(hwnd: isize, ga_flags: u32) -> isize;
    }
    const GA_ROOTOWNER: u32 = 3;
    unsafe {
        let fg = GetForegroundWindow();
        if fg == 0 {
            return false;
        }
        let hwnd = window.hwnd();
        fg == hwnd || GetAncestor(fg, GA_ROOTOWNER) == hwnd
    }
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn is_browser_window_active(window: &Window) -> bool {
    window.is_focused()
}

#[cfg(target_os = "windows")]
fn show_window_noactivate(window: &Window, x: i32, y: i32, w: i32, h: i32) {
    #[link(name = "user32")]
    extern "system" {
        fn SetWindowPos(
            hwnd: isize,
            insert_after: isize,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
    }
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_SHOWWINDOW: u32 = 0x0040;
    unsafe {
        SetWindowPos(
            window.hwnd(),
            0,
            x,
            y,
            w.max(1),
            h.max(1),
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

#[cfg(not(target_os = "windows"))]
fn show_window_noactivate(window: &Window, x: i32, y: i32, w: i32, h: i32) {
    window.set_outer_position(tao::dpi::PhysicalPosition::new(x, y));
    window.set_inner_size(tao::dpi::PhysicalSize::new(
        w.max(1) as u32,
        h.max(1) as u32,
    ));
    window.set_visible(true);
}

#[cfg(target_os = "windows")]
fn apply_win11_dark_mode(window: &Window) {
    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: isize,
            dw_attribute: u32,
            pv_attribute: *const std::ffi::c_void,
            cb_attribute: u32,
        ) -> i32;
    }
    let hwnd = window.hwnd();
    let dark: i32 = 1;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            20,
            (&dark as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        );
    }
}

#[cfg(not(target_os = "windows"))]
fn apply_win11_dark_mode(_window: &Window) {}

#[cfg(target_os = "windows")]
fn capture_window_rect(window: &Window) -> Option<(i32, i32, i32, i32)> {
    #[repr(C)]
    struct WinRect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }
    #[link(name = "user32")]
    extern "system" {
        fn GetWindowRect(hwnd: isize, lp_rect: *mut WinRect) -> i32;
    }
    let mut rect = WinRect {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let ok = unsafe { GetWindowRect(window.hwnd(), &mut rect) };
    if ok != 0 && rect.right > rect.left && rect.bottom > rect.top {
        Some((
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
        ))
    } else {
        None
    }
}

#[cfg(not(target_os = "windows"))]
fn capture_window_rect(window: &Window) -> Option<(i32, i32, i32, i32)> {
    let pos = window.outer_position().ok()?;
    let size = window.inner_size();
    Some((pos.x, pos.y, size.width as i32, size.height as i32))
}

#[cfg(target_os = "windows")]
fn restore_window_rect(window: &Window, rect: (i32, i32, i32, i32)) {
    #[link(name = "user32")]
    extern "system" {
        fn SetWindowPos(
            hwnd: isize,
            hwnd_insert_after: isize,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
    }
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_FRAMECHANGED: u32 = 0x0020;
    let (x, y, w, h) = rect;
    unsafe {
        SetWindowPos(
            window.hwnd(),
            0,
            x,
            y,
            w.max(1),
            h.max(1),
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

#[cfg(not(target_os = "windows"))]
fn restore_window_rect(window: &Window, rect: (i32, i32, i32, i32)) {
    let (x, y, w, h) = rect;
    window.set_inner_size(tao::dpi::PhysicalSize::new(
        w.max(1) as u32,
        h.max(1) as u32,
    ));
    window.set_outer_position(tao::dpi::PhysicalPosition::new(x, y));
}

/// Generates a crisp 64x64 anti-aliased RGBA application icon (dark squircle + coral-orange compass ring).
fn build_app_icon() -> Option<Icon> {
    let size: u32 = 64;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let center = (size as f32 - 1.0) * 0.5;

    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 - center;
            let fy = y as f32 - center;
            // Superellipse squircle distance
            let nx = (fx.abs() / 29.0).powi(4);
            let ny = (fy.abs() / 29.0).powi(4);
            let sq = (nx + ny).powf(0.25);
            if sq > 1.04 {
                continue;
            }
            let edge_alpha = ((1.04 - sq) / 0.06).clamp(0.0, 1.0);

            // Base dark obsidian gradient
            let t = (y as f32) / (size as f32);
            let mut r = 24.0 * (1.0 - t) + 15.0 * t;
            let mut g = 22.0 * (1.0 - t) + 14.0 * t;
            let mut b = 34.0 * (1.0 - t) + 22.0 * t;

            // Glowing coral-violet ring
            let dist = (fx * fx + fy * fy).sqrt();
            let ring = (1.0 - ((dist - 17.5).abs() / 3.6)).clamp(0.0, 1.0);
            if ring > 0.0 {
                let grad = ((fx + fy) / 36.0 + 0.5).clamp(0.0, 1.0);
                let ar = 255.0 * (1.0 - grad * 0.25) + 192.0 * (grad * 0.25);
                let ag = 113.0 * (1.0 - grad) + 84.0 * grad;
                let ab = 57.0 * (1.0 - grad) + 252.0 * grad;
                r = r * (1.0 - ring) + ar * ring;
                g = g * (1.0 - ring) + ag * ring;
                b = b * (1.0 - ring) + ab * ring;
            }

            // Inner compass diamond needle
            let rot_x = (fx * std::f32::consts::FRAC_1_SQRT_2 + fy * std::f32::consts::FRAC_1_SQRT_2).abs();
            let rot_y = (-fx * std::f32::consts::FRAC_1_SQRT_2 + fy * std::f32::consts::FRAC_1_SQRT_2).abs();
            let needle = (1.0 - (rot_x / 3.4 + rot_y / 12.0)).clamp(0.0, 1.0);
            if needle > 0.0 {
                let nr = if fy < fx { 255.0 } else { 235.0 };
                let ng = if fy < fx { 136.0 } else { 235.0 };
                let nb = if fy < fx { 77.0 } else { 245.0 };
                let k = (needle * 2.2).clamp(0.0, 1.0);
                r = r * (1.0 - k) + nr * k;
                g = g * (1.0 - k) + ng * k;
                b = b * (1.0 - k) + nb * k;
            }

            let idx = ((y * size + x) * 4) as usize;
            rgba[idx] = r.round().clamp(0.0, 255.0) as u8;
            rgba[idx + 1] = g.round().clamp(0.0, 255.0) as u8;
            rgba[idx + 2] = b.round().clamp(0.0, 255.0) as u8;
            rgba[idx + 3] = (edge_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }

    Icon::from_rgba(rgba, size, size).ok()
}
