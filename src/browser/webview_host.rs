use crate::browser::download_manager::ensure_unique_path;
use crate::browser::events::AppEvent;
use crate::browser::protocol::{handle_rustplorer_protocol, resolve_about_to_protocol, INJECT_PAGE_JS};
use crate::config::{AppConfig, PrivacyConfig, ThemeMode};
use crate::core::adblock::AdBlocker;
use crate::core::privacy_check::StartupEngineFlags;
use crate::core::shortcuts::ShortcutMap;
use crate::core::tabs::{GroupId, TabId};
use crate::error::{BrowserError, Result};
use crate::ipc::is_allowed_tab_navigation;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use tao::event_loop::EventLoopProxy;
use tao::window::{Window, WindowId};
use tempfile::TempDir;
use url::Url;
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{Rect, WebContext, WebView, WebViewBuilder};

#[cfg(target_os = "linux")]
use tao::platform::unix::WindowExtUnix;
#[cfg(target_os = "linux")]
use wry::WebViewBuilderExtUnix;
#[cfg(target_os = "windows")]
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
};
#[cfg(target_os = "windows")]
use webview2_com::{AcceleratorKeyPressedEventHandler, ContainsFullScreenElementChangedEventHandler};
#[cfg(target_os = "windows")]
use wry::{MemoryUsageLevel, WebViewBuilderExtWindows, WebViewExtWindows};

/// Shared synchronous policy read inside `wry` navigation handlers.
#[derive(Debug, Clone)]
pub struct NavPolicy {
    pub adblock: Arc<AdBlocker>,
    pub adblock_enabled: bool,
    pub https_only: bool,
    pub block_webrtc_ip_leak: bool,
    pub fingerprint_protection: bool,
    pub do_not_track: bool,
    pub whitelisted_hosts: HashSet<String>,
    pub https_exceptions: HashSet<String>,
    pub downloads_dir: PathBuf,
    pub authorized_internal_navs: HashMap<TabId, String>,
}

/// Manages `wry::WebContext` storage partitions for default, container groups, and private browsing.
pub struct ContextPool {
    default_ctx: WebContext,
    container_ctxs: HashMap<GroupId, WebContext>,
    containers_base_dir: PathBuf,
    extensions_dir: PathBuf,
    private_ctx: Option<(WebContext, TempDir)>,
}

impl ContextPool {
    pub fn new(default_dir: PathBuf, containers_base_dir: PathBuf, extensions_dir: PathBuf) -> Self {
        Self {
            default_ctx: WebContext::new(Some(default_dir)),
            container_ctxs: HashMap::new(),
            containers_base_dir,
            extensions_dir,
            private_ctx: None,
        }
    }

    pub fn new_private(extensions_dir: PathBuf) -> Result<Self> {
        let temp_dir = tempfile::tempdir()?;
        let chrome_dir = temp_dir.path().join("chrome");
        let priv_dir = temp_dir.path().join("private");
        let _ = std::fs::create_dir_all(&chrome_dir);
        let _ = std::fs::create_dir_all(&priv_dir);
        let ctx = WebContext::new(Some(priv_dir));
        Ok(Self {
            default_ctx: WebContext::new(Some(chrome_dir)),
            container_ctxs: HashMap::new(),
            containers_base_dir: temp_dir.path().to_path_buf(),
            extensions_dir,
            private_ctx: Some((ctx, temp_dir)),
        })
    }

    pub fn context_for_group(&mut self, group_id: Option<&str>, is_private: bool) -> &mut WebContext {
        if is_private {
            if let Some((ref mut ctx, _)) = self.private_ctx {
                return ctx;
            }
            return &mut self.default_ctx;
        }
        match group_id {
            Some(gid) if !gid.is_empty() => {
                if !self.container_ctxs.contains_key(gid) {
                    let dir = self.containers_base_dir.join(sanitize_dir_segment(gid));
                    let _ = std::fs::create_dir_all(&dir);
                    self.container_ctxs
                        .insert(gid.to_string(), WebContext::new(Some(dir)));
                }
                self.container_ctxs
                    .get_mut(gid)
                    .unwrap_or(&mut self.default_ctx)
            }
            _ => &mut self.default_ctx,
        }
    }

    /// Drops a container's WebContext and deletes its on-disk partition directory.
    pub fn shred_container(&mut self, group_id: &str) {
        self.container_ctxs.remove(group_id);
        let dir = self.containers_base_dir.join(sanitize_dir_segment(group_id));
        if dir.exists() {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Drops in-memory `WebContext` handles for container partitions that currently have zero loaded WebViews.
    pub fn prune_idle_containers(&mut self, active_group_ids: &HashSet<String>) {
        self.container_ctxs
            .retain(|gid, _| active_group_ids.contains(gid));
    }
}

/// Switches WebView2 memory target level between Low (background) and Normal (active).
pub fn set_webview_low_memory(wv: &WebView, low: bool) {
    #[cfg(target_os = "windows")]
    {
        let level = if low {
            MemoryUsageLevel::Low
        } else {
            MemoryUsageLevel::Normal
        };
        let _ = wv.set_memory_usage_level(level);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (wv, low);
    }
}

static STARTUP_ENGINE_FLAGS: OnceLock<StartupEngineFlags> = OnceLock::new();
static SESSION_SEED: OnceLock<u32> = OnceLock::new();

/// Locks and returns the process-wide startup engine privacy flags (initialized once per process).
pub fn locked_startup_engine_flags(config: &PrivacyConfig) -> &'static StartupEngineFlags {
    STARTUP_ENGINE_FLAGS.get_or_init(|| StartupEngineFlags::from_config(config))
}

fn session_seed() -> u32 {
    *SESSION_SEED.get_or_init(|| (uuid::Uuid::new_v4().as_u128() as u32) | 1)
}

/// Builds WebView2 additional browser args using process-locked `StartupEngineFlags`.
pub fn startup_browser_args(config: &AppConfig) -> String {
    let flags = locked_startup_engine_flags(&config.privacy);
    let mut enable_features = String::from(
        "AutomaticLazyFrameLoading,LazyImageLoading,IntensiveWakeUpThrottling,ThrottleDisplayNoneAndVisibilityHiddenCrossOriginIframes",
    );
    if flags.block_third_party_cookies {
        enable_features.push_str(",BlockThirdPartyCookies");
    }

    // Keep browser args consistent across runs so WebView2 reuses the same user data environment & cookies reliably
    let mut args = format!(
        "--renderer-process-limit=3 \
         --process-per-site \
         --js-flags=\"--max-old-space-size=256 --optimize-for-size\" \
         --disk-cache-size=33554432 \
         --media-cache-size=16777216 \
         --disable-features=BackForwardCache,Prerender2,OptimizationHints,Translate,MediaRouter,DialMediaRouteProvider,InterestFeedContentSuggestions,CalculateNativeWinOcclusion \
         --enable-features={enable_features} \
         --disable-extensions \
         --disable-sync \
         --disable-component-update \
         --disable-domain-reliability \
         --disable-breakpad \
         --disable-speech-api \
         --no-pings"
    );
    if config.tabs.block_background_autoplay {
        args.push_str(" --autoplay-policy=document-user-activation-required");
    }
    if let Some(ref doh_url) = flags.dns_endpoint {
        args.push_str(&format!(
            " --dns-over-https-mode=secure --dns-over-https-templates=\"{doh_url}\""
        ));
    }
    if flags.block_webrtc_ip_leak {
        args.push_str(" --force-webrtc-ip-handling-policy=disable_non_proxied_udp");
    }
    args
}

fn sanitize_dir_segment(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn prepare_chrome_builder<'a>(
    ctx: &'a mut WebContext,
    window_id: WindowId,
    url: &str,
    bounds: Option<Rect>,
    config: &Arc<RwLock<AppConfig>>,
    user_chrome_css: &Arc<String>,
    extensions_dir: PathBuf,
    proxy: EventLoopProxy<AppEvent>,
) -> WebViewBuilder<'a> {
    let cfg_proto = config.clone();
    let css_proto = user_chrome_css.clone();
    #[cfg(target_os = "windows")]
    let browser_args = {
        let cfg = config.read().unwrap_or_else(|e| e.into_inner());
        startup_browser_args(&cfg)
    };

    let mut builder = WebViewBuilder::with_web_context(ctx)
        .with_url(url)
        .with_devtools(true)
        .with_clipboard(true)
        .with_custom_protocol("rustplorer".to_string(), move |_id, req| {
            let cfg_guard = cfg_proto.read().unwrap_or_else(|e| e.into_inner());
            handle_rustplorer_protocol(req, &cfg_guard, &css_proto, Some(extensions_dir.as_path()))
        })
        .with_ipc_handler(move |req| {
            let _ = proxy.send_event(AppEvent::ChromeIpc {
                window_id,
                raw: req.body().clone(),
            });
        });

    if let Some(b) = bounds {
        builder = builder.with_bounds(b);
    }

    #[cfg(target_os = "windows")]
    {
        builder = builder
            .with_browser_accelerator_keys(false)
            .with_additional_browser_args(browser_args);
    }

    builder
}

/// Builds the full-window Chrome UI WebView.
#[allow(clippy::too_many_arguments)]
pub fn build_chrome_webview(
    window: &Window,
    window_id: WindowId,
    ctx_pool: &mut ContextPool,
    config: Arc<RwLock<AppConfig>>,
    user_chrome_css: Arc<String>,
    shortcut_map: Arc<RwLock<ShortcutMap>>,
    proxy: EventLoopProxy<AppEvent>,
) -> Result<WebView> {
    let size = window.inner_size().to_logical::<f64>(window.scale_factor());
    let bounds = Rect {
        position: LogicalPosition::new(0.0, 0.0).into(),
        size: LogicalSize::new(size.width.max(100.0), size.height.max(100.0)).into(),
    };

    let ext_dir = ctx_pool.extensions_dir.clone();
    let ctx = ctx_pool.context_for_group(None, false);
    let is_light = {
        let cfg = config.read().unwrap_or_else(|e| e.into_inner());
        cfg.appearance.theme == ThemeMode::Light
    };
    let bg = if is_light {
        (246, 247, 249, 255)
    } else {
        (24, 24, 27, 255)
    };
    let builder = prepare_chrome_builder(
        ctx,
        window_id,
        "rustplorer://chrome/index.html",
        Some(bounds),
        &config,
        &user_chrome_css,
        ext_dir,
        proxy.clone(),
    )
    .with_background_color(bg);

    let wv = build_child_platform(builder, window)?;
    set_webview_low_memory(&wv, true);
    attach_native_accelerator_handler(&wv, window_id, shortcut_map, None, proxy);
    Ok(wv)
}

/// Builds a native root WebView inside a borderless floating popup window (`menu.html` or `popup.html`).
#[allow(clippy::too_many_arguments)]
pub fn build_popup_webview(
    popup_window: &Window,
    parent_window_id: WindowId,
    url: &str,
    init_script: Option<String>,
    is_light_theme: bool,
    ctx_pool: &mut ContextPool,
    config: &Arc<RwLock<AppConfig>>,
    user_chrome_css: &Arc<String>,
    proxy: EventLoopProxy<AppEvent>,
) -> Result<WebView> {
    let ext_dir = ctx_pool.extensions_dir.clone();
    let ctx = ctx_pool.context_for_group(None, false);
    let bg = if is_light_theme {
        (246, 247, 249, 255)
    } else {
        (24, 24, 27, 255)
    };
    let popup_id = popup_window.id();
    let proxy_load = proxy.clone();
    let mut builder = prepare_chrome_builder(
        ctx,
        parent_window_id,
        url,
        None,
        config,
        user_chrome_css,
        ext_dir,
        proxy,
    )
    .with_background_color(bg)
    .with_on_page_load_handler(move |event, _url| {
        if matches!(event, wry::PageLoadEvent::Finished) {
            let _ = proxy_load.send_event(AppEvent::PopupReady {
                window_id: parent_window_id,
                popup_window_id: popup_id,
            });
        }
    });
    if let Some(script) = init_script {
        builder = builder.with_initialization_script(&script);
    }
    builder
        .build(popup_window)
        .map_err(|e| BrowserError::WebView(e.to_string()))
}

/// Builds a content tab WebView inside `window` using the container's `WebContext`.
#[allow(clippy::too_many_arguments)]
pub fn build_tab_webview(
    window: &Window,
    window_id: WindowId,
    tab_id: &TabId,
    initial_url: &str,
    group_id: Option<&str>,
    is_private: bool,
    is_muted: bool,
    bounds: Rect,
    visible: bool,
    ctx_pool: &mut ContextPool,
    config: Arc<RwLock<AppConfig>>,
    nav_policy: Arc<RwLock<NavPolicy>>,
    user_content_css: &str,
    shortcut_map: Arc<RwLock<ShortcutMap>>,
    dismiss_overlay: Arc<AtomicBool>,
    proxy: EventLoopProxy<AppEvent>,
) -> Result<WebView> {
    let resolved_url = resolve_about_to_protocol(initial_url);
    let is_light = {
        let cfg = config.read().unwrap_or_else(|e| e.into_inner());
        cfg.appearance.theme == ThemeMode::Light
    };
    let tab_bg = if is_light {
        (246, 247, 249, 255)
    } else {
        (24, 24, 27, 255)
    };
    #[cfg(target_os = "windows")]
    let browser_args = {
        let cfg = config.read().unwrap_or_else(|e| e.into_inner());
        startup_browser_args(&cfg)
    };
    let ext_dir = ctx_pool.extensions_dir.clone();
    let ctx = ctx_pool.context_for_group(group_id, is_private);

    let cfg_proto = config.clone();
    let tid_ipc = tab_id.clone();
    let proxy_ipc = proxy.clone();

    let tid_title = tab_id.clone();
    let proxy_title = proxy.clone();

    let tid_load = tab_id.clone();
    let proxy_load = proxy.clone();

    let proxy_new_win = proxy.clone();

    let tid_nav = tab_id.clone();
    let nav_policy_clone = nav_policy.clone();
    let proxy_nav = proxy.clone();

    let initial_host = Url::parse(initial_url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
        .unwrap_or_default();
    let top_host = Arc::new(RwLock::new(initial_host));

    let dl_policy = nav_policy.clone();
    let proxy_dl_start = proxy.clone();
    let proxy_dl_done = proxy.clone();

    {
        let mut policy = nav_policy.write().unwrap_or_else(|e| e.into_inner());
        let low = initial_url.trim().to_ascii_lowercase();
        if low.starts_with("about:")
            || low.starts_with("rustplorer://about/")
            || low.starts_with("rustplorer://ext/")
            || low.starts_with("file:")
        {
            policy
                .authorized_internal_navs
                .insert(tab_id.clone(), initial_url.trim().to_string());
        } else {
            policy.authorized_internal_navs.remove(tab_id);
        }
    }

    let init_script = build_init_script(tab_id, is_muted, &nav_policy, user_content_css);

    let mut builder = WebViewBuilder::with_web_context(ctx)
        .with_bounds(bounds)
        .with_visible(visible)
        .with_background_color(tab_bg)
        .with_url(&resolved_url)
        .with_devtools(true)
        .with_clipboard(true)
        .with_hotkeys_zoom(false)
        .with_initialization_script(&init_script)
        .with_custom_protocol("rustplorer".to_string(), move |_id, req| {
            let cfg_guard = cfg_proto.read().unwrap_or_else(|e| e.into_inner());
            handle_rustplorer_protocol(req, &cfg_guard, "", Some(ext_dir.as_path()))
        })
        .with_ipc_handler(move |req| {
            let _ = proxy_ipc.send_event(AppEvent::ContentIpc {
                window_id,
                tab_id: tid_ipc.clone(),
                origin_url: req.uri().to_string(),
                raw: req.body().clone(),
            });
        })
        .with_document_title_changed_handler(move |title| {
            let _ = proxy_title.send_event(AppEvent::TitleChanged {
                window_id,
                tab_id: tid_title.clone(),
                title,
            });
        })
        .with_on_page_load_handler(move |event, url| {
            let _ = proxy_load.send_event(AppEvent::PageLoad {
                window_id,
                tab_id: tid_load.clone(),
                event,
                url,
            });
        })
        .with_new_window_req_handler(move |url| {
            let _ = proxy_new_win.send_event(AppEvent::NewWindowReq { window_id, url });
            false
        })
        .with_navigation_handler(move |url| {
            let policy = nav_policy_clone.read().unwrap_or_else(|e| e.into_inner());
            let authorized = policy.authorized_internal_navs.get(&tid_nav).map(|s| s.as_str());
            if !is_allowed_tab_navigation(&url, authorized) {
                return false;
            }

            let trimmed = url.trim();
            if starts_with_ascii_ci(trimmed, "rustplorer://")
                || starts_with_ascii_ci(trimmed, "http://rustplorer.")
                || starts_with_ascii_ci(trimmed, "https://rustplorer.")
                || starts_with_ascii_ci(trimmed, "data:")
                || starts_with_ascii_ci(trimmed, "blob:")
                || starts_with_ascii_ci(trimmed, "file:")
                || starts_with_ascii_ci(trimmed, "about:")
            {
                return true;
            }

            let req_host = Url::parse(trimmed)
                .ok()
                .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                .unwrap_or_default();

            let current_page_host = top_host.read().unwrap_or_else(|e| e.into_inner()).clone();
            let effective_page_host = if current_page_host.is_empty() {
                req_host.clone()
            } else {
                current_page_host
            };

            let is_whitelisted =
                !effective_page_host.is_empty() && policy.whitelisted_hosts.contains(&effective_page_host);
            if policy.adblock_enabled
                && policy
                    .adblock
                    .should_block(trimmed, &effective_page_host, is_whitelisted)
            {
                let _ = proxy_nav.send_event(AppEvent::AdBlocked {
                    window_id,
                    tab_id: tid_nav.clone(),
                });
                return false;
            }

            if policy.https_only
                && starts_with_ascii_ci(trimmed, "http://")
                && !is_local_host(&req_host)
                && !policy.https_exceptions.contains(&req_host)
            {
                let _ = proxy_nav.send_event(AppEvent::HttpsBlocked {
                    window_id,
                    tab_id: tid_nav.clone(),
                    target_url: url,
                    host: req_host,
                });
                return false;
            }

            if !req_host.is_empty() {
                let mut h_guard = top_host.write().unwrap_or_else(|e| e.into_inner());
                *h_guard = req_host;
            }

            true
        })
        .with_download_started_handler(move |url, download_path| {
            let policy = dl_policy.read().unwrap_or_else(|e| e.into_inner());
            let filename = download_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("download")
                .to_string();
            let dest = ensure_unique_path(&policy.downloads_dir, &filename);
            *download_path = dest.clone();
            let _ = proxy_dl_start.send_event(AppEvent::DownloadStarted {
                window_id,
                url,
                path: dest,
            });
            true
        })
        .with_download_completed_handler(move |url, path, succeeded| {
            let _ = proxy_dl_done.send_event(AppEvent::DownloadCompleted {
                window_id,
                url,
                path,
                succeeded,
            });
        });

    #[cfg(target_os = "windows")]
    {
        builder = builder
            .with_browser_accelerator_keys(false)
            .with_additional_browser_args(browser_args);
    }

    if is_private {
        builder = builder.with_incognito(true);
    }

    let wv = build_child_platform(builder, window)?;
    attach_native_fullscreen_handler(&wv, window_id, proxy.clone());
    attach_native_accelerator_handler(
        &wv,
        window_id,
        shortcut_map,
        Some(dismiss_overlay),
        proxy,
    );
    Ok(wv)
}

#[cfg(target_os = "windows")]
fn attach_native_accelerator_handler(
    wv: &WebView,
    window_id: WindowId,
    shortcut_map: Arc<RwLock<ShortcutMap>>,
    dismiss_overlay: Option<Arc<AtomicBool>>,
    proxy: EventLoopProxy<AppEvent>,
) {
    #[repr(C)]
    #[derive(Default)]
    struct WinMsg {
        hwnd: isize,
        message: u32,
        wparam: usize,
        lparam: isize,
        time: u32,
        pt_x: i32,
        pt_y: i32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetKeyState(n_virt_key: i32) -> i16;
        fn PeekMessageW(
            lp_msg: *mut WinMsg,
            hwnd: isize,
            msg_filter_min: u32,
            msg_filter_max: u32,
            remove_msg: u32,
        ) -> i32;
    }
    const VK_SHIFT: i32 = 0x10;
    const VK_CONTROL: i32 = 0x11;
    const VK_MENU: i32 = 0x12;
    const VK_RCONTROL: i32 = 0xA3;
    const VK_RMENU: i32 = 0xA5;
    const VK_ESCAPE: u32 = 0x1B;
    const WM_CHAR: u32 = 0x0102;
    const WM_DEADCHAR: u32 = 0x0103;
    const WM_SYSCHAR: u32 = 0x0106;
    const WM_SYSDEADCHAR: u32 = 0x0107;
    const PM_REMOVE: u32 = 0x0001;

    let controller = wv.controller();
    let mut token = Default::default();
    unsafe {
        let _ = controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let mut kind = Default::default();
                if args.KeyEventKind(&mut kind).is_err()
                    || (kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                        && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN)
                {
                    return Ok(());
                }
                let mut status = Default::default();
                if args.PhysicalKeyStatus(&mut status).is_err() || status.WasKeyDown.as_bool() {
                    return Ok(());
                }
                let mut vk: u32 = 0;
                if args.VirtualKey(&mut vk).is_err() {
                    return Ok(());
                }

                let ctrl = GetKeyState(VK_CONTROL) < 0;
                let shift = GetKeyState(VK_SHIFT) < 0;
                let alt = GetKeyState(VK_MENU) < 0;
                let ralt = GetKeyState(VK_RMENU) < 0;
                let rctrl = GetKeyState(VK_RCONTROL) < 0;

                if vk == VK_ESCAPE && !ctrl && !shift && !alt {
                    if let Some(ref flag) = dismiss_overlay {
                        if flag.load(Ordering::Relaxed) {
                            let _ = args.SetHandled(true);
                            let _ = proxy.send_event(AppEvent::DismissOverlays { window_id });
                            return Ok(());
                        }
                    }
                }

                // Do not hijack AltGr+<key> (Windows synthesizes Ctrl+Alt with Right Alt)
                if ctrl && alt && ralt && !rctrl {
                    return Ok(());
                }

                let matched = shortcut_map
                    .read()
                    .unwrap_or_else(|e| e.into_inner())
                    .match_vk(ctrl, shift, alt, vk);
                if let Some(action) = matched {
                    let _ = args.SetHandled(true);
                    if ctrl || alt {
                        // Purge WM_CHAR/WM_SYSCHAR queued by TranslateMessage for this shortcut
                        // (e.g. Ctrl+Alt+S -> 'ß' on Turkish-Q / international layouts).
                        let mut msg = WinMsg::default();
                        while PeekMessageW(&mut msg, 0, WM_CHAR, WM_DEADCHAR, PM_REMOVE) != 0 {}
                        while PeekMessageW(&mut msg, 0, WM_SYSCHAR, WM_SYSDEADCHAR, PM_REMOVE) != 0
                        {
                        }
                    }
                    let _ = proxy.send_event(AppEvent::ShortcutTriggered { window_id, action });
                }
                Ok(())
            })),
            &mut token,
        );
    }
}

#[cfg(not(target_os = "windows"))]
fn attach_native_accelerator_handler(
    _wv: &WebView,
    _window_id: WindowId,
    _shortcut_map: Arc<RwLock<ShortcutMap>>,
    _dismiss_overlay: Option<Arc<AtomicBool>>,
    _proxy: EventLoopProxy<AppEvent>,
) {
}

#[cfg(target_os = "windows")]
fn attach_native_fullscreen_handler(
    wv: &WebView,
    window_id: WindowId,
    proxy: EventLoopProxy<AppEvent>,
) {
    let controller = wv.controller();
    unsafe {
        if let Ok(webview) = controller.CoreWebView2() {
            let mut token = Default::default();
            let _ = webview.add_ContainsFullScreenElementChanged(
                &ContainsFullScreenElementChangedEventHandler::create(Box::new(
                    move |sender, _| {
                        if let Some(core) = sender {
                            let mut is_fs = Default::default();
                            if core.ContainsFullScreenElement(&mut is_fs).is_ok() {
                                let _ = proxy.send_event(AppEvent::PageFullscreen {
                                    window_id,
                                    active: is_fs.as_bool(),
                                });
                            }
                        }
                        Ok(())
                    },
                )),
                &mut token,
            );
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn attach_native_fullscreen_handler(
    _wv: &WebView,
    _window_id: WindowId,
    _proxy: EventLoopProxy<AppEvent>,
) {
}

fn build_child_platform(builder: WebViewBuilder<'_>, window: &Window) -> Result<WebView> {
    #[cfg(not(target_os = "linux"))]
    {
        builder
            .build_as_child(window)
            .map_err(|e| BrowserError::WebView(e.to_string()))
    }
    #[cfg(target_os = "linux")]
    {
        let vbox = window.default_vbox().ok_or_else(|| {
            BrowserError::WebView("Linux GTK window missing default_vbox".into())
        })?;
        builder
            .build_gtk(vbox)
            .map_err(|e| BrowserError::WebView(e.to_string()))
    }
}

fn build_init_script(
    tab_id: &str,
    is_muted: bool,
    nav_policy: &Arc<RwLock<NavPolicy>>,
    user_content_css: &str,
) -> String {
    let policy = nav_policy.read().unwrap_or_else(|e| e.into_inner());
    let domains_json = policy.adblock.blocked_domains_json();
    let css_json = serde_json::to_string(user_content_css).unwrap_or_else(|_| "\"\"".into());
    let tab_json = serde_json::to_string(tab_id).unwrap_or_else(|_| "\"\"".into());
    let enabled = policy.adblock_enabled;
    let webrtc_guard = policy.block_webrtc_ip_leak;
    let fp_protect = policy.fingerprint_protection;
    let gpc_dnt = policy.do_not_track;
    let seed = session_seed();

    format!(
        "(() => {{\n\
           if (!window.__rpAccelGuard) {{\n\
             window.__rpAccelGuard = true;\n\
             let ctrlDown = false, altLeftDown = false, lastCtrlLeftAltAt = 0, lastNormalKeyAt = 0;\n\
             window.addEventListener('keydown', (e) => {{\n\
               if (e.code === 'ControlLeft' || e.code === 'ControlRight' || e.key === 'Control') ctrlDown = true;\n\
               if (e.code === 'AltRight' || e.getModifierState?.('AltGraph')) {{ altLeftDown = false; }}\n\
               else if (e.code === 'AltLeft' || e.key === 'Alt') {{ altLeftDown = true; }}\n\
               else if (!['Control','Shift','Meta','AltGraph'].includes(e.key)) {{ lastNormalKeyAt = performance.now(); }}\n\
               if ((ctrlDown && altLeftDown) || (e.ctrlKey && e.altKey && e.code !== 'AltRight' && !e.getModifierState?.('AltGraph'))) {{\n\
                 lastCtrlLeftAltAt = performance.now();\n\
               }}\n\
             }}, true);\n\
             window.addEventListener('keyup', (e) => {{\n\
               if (ctrlDown && altLeftDown) lastCtrlLeftAltAt = performance.now();\n\
               if (e.code === 'ControlLeft' || e.code === 'ControlRight' || e.key === 'Control') ctrlDown = false;\n\
               if (e.code === 'AltLeft' || e.key === 'Alt') altLeftDown = false;\n\
             }}, true);\n\
             window.addEventListener('blur', () => {{ ctrlDown = false; altLeftDown = false; }}, true);\n\
             const suppressChar = (e) => {{\n\
               const now = performance.now();\n\
               if (((ctrlDown && altLeftDown) || (now - lastCtrlLeftAltAt < 140)) && (now - lastNormalKeyAt > 60)) {{\n\
                 e.preventDefault();\n\
               }}\n\
             }};\n\
             document.addEventListener('beforeinput', suppressChar, true);\n\
             document.addEventListener('keypress', suppressChar, true);\n\
           }}\n\
         }})();\n\
         window.__RP_TAB_ID = {tab_json};\n\
         window.__RP_TAB_MUTED = {is_muted};\n\
         window.__RP_ADBLOCK_ENABLED = {enabled};\n\
         window.__RP_ADBLOCK_DOMAINS = {domains_json};\n\
         window.__RP_USER_CONTENT_CSS = {css_json};\n\
         window.__RP_WEBRTC_GUARD = {webrtc_guard};\n\
         window.__RP_FP_PROTECT = {fp_protect};\n\
         window.__RP_GPC_DNT = {gpc_dnt};\n\
         window.__RP_SESSION_SEED = {seed};\n\
         {INJECT_PAGE_JS}"
    )
}

fn starts_with_ascii_ci(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

fn is_local_host(host: &str) -> bool {
    host == "localhost"
        || host == "127.0.0.1"
        || host == "::1"
        || host.ends_with(".local")
        || host.ends_with(".localhost")
}

/// Checks whether a file path is non-empty (helper for clean optional path checks).
pub fn path_exists_non_empty(path: &Path) -> bool {
    !path.as_os_str().is_empty() && path.exists()
}
